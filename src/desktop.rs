//! One local view over the same conversation, worker and permission broker.
pub(crate) mod attachments;
mod chrome;
mod controls;
pub(crate) mod diagram;
mod guidance;
mod shell;
#[cfg(test)]
mod tests;
mod timetable;
use crate::{
    agent::{
        WindowsAccess,
        worker::{self, StepState},
    },
    config::Config,
    conversation,
    interaction::{Actions, state_name},
    permissions::{ApprovalNotice, Capability, Lifetime},
    task::{Executors, Progress, TaskEventKind, TaskManager, TaskState},
};
use serde::{Deserialize, Serialize};
pub(crate) use shell::launch;
pub(crate) use shell::select_google_client;
use std::{io, sync::Arc};
use tokio::sync::{mpsc, watch};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    #[serde(skip_deserializing)]
    Guide(guidance::Start),
    #[serde(skip_deserializing)]
    GuideDecision {
        id: String,
        allow: bool,
    },
    Ready,
    Timetable {
        request: timetable::Request,
    },
    Skills {
        request: crate::skills::desktop::Command,
    },
    Toolbox {
        request: controls::Command,
    },
    ConnectChrome {
        #[serde(default)]
        remember: bool,
    },
    DisconnectChrome {},
    ConnectGoogle {},
    CalendarReads {
        session: bool,
    },
    CancelGoogle {},
    #[cfg(debug_assertions)]
    Sample,
    #[serde(skip_deserializing)]
    QuickAsk {
        text: String,
    },
    Ask {
        text: String,
        #[serde(default)]
        images: Vec<String>,
    },
    System,
    Folder {
        path: String,
    },
    Cancel,
    Revoke,
    Decide {
        id: String,
        allow: bool,
    },
    Checkpoint,
    SetGeminiKey {
        key: crate::voice::GeminiKey,
        #[serde(default)]
        remember: bool,
    },
    ForgetGeminiKey {},
    Voice,
    Talk,
    Interrupt,
    StopVoice,
}
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Event {
    Skills {
        data: serde_json::Value,
    },
    ProfileChanged,
    CalendarReads {
        session: bool,
    },
    Timetable {
        data: serde_json::Value,
    },
    Toolbox {
        data: serde_json::Value,
    },
    GuideApproval {
        id: String,
        preview: String,
    },
    GuideEnded,
    Diagram {
        diagram: diagram::Diagram,
    },
    QuickRejected,
    QuickSent {
        text: String,
    },
    Ready {
        model: String,
        effort: String,
        details: bool,
        folders: bool,
        calendar: crate::google::CalendarStatus,
        gemini_configured: bool,
        gemini_saved: bool,
    },
    GeminiConfigured {
        configured: bool,
        saved: bool,
    },
    VoiceError {
        message: String,
    },
    Calendar {
        calendar: crate::google::CalendarStatus,
        connecting: bool,
        error: Option<String>,
    },
    GoogleWaiting {
        seconds: u64,
    },
    Activity {
        area: &'static str,
        text: String,
    },
    Delta {
        text: String,
    },
    Answer {
        text: String,
        usage: String,
    },
    Task {
        id: String,
        objective: Option<&'static str>,
        state: &'static str,
        steps: Vec<Step>,
        result: Option<String>,
        error: Option<String>,
    },
    Permission {
        id: String,
        path: String,
        seconds: u64,
    },
    Chrome {
        status: &'static str,
        code: Option<String>,
        error: Option<&'static str>,
    },
    ChromeApproval {
        id: String,
        preview: String,
        session: bool,
        seconds: u64,
    },
    GoogleApproval {
        id: String,
        preview: String,
        write: bool,
        seconds: u64,
    },
    Dismiss,
    Voice {
        state: &'static str,
    },
    Busy {
        active: bool,
    },
    Error {
        message: &'static str,
    },
}
#[derive(Clone, Serialize)]
struct Step {
    tool: &'static str,
    label: &'static str,
    state: &'static str,
    historical: bool,
}
type View = Arc<dyn Fn(Event) + Send + Sync>;
#[derive(Clone, Copy, Default)]
pub(crate) struct Access {
    pub details: bool,
    pub folders: bool,
    pub inspection: bool,
    pub vision: bool,
    pub google: bool,
    pub google_writes: bool,
}
impl Access {
    fn calendar(self) -> crate::google::CalendarStatus {
        crate::google::calendar_setup(self.google, self.google_writes)
    }
    fn enable(self, broker: &crate::permissions::Permissions) {
        if self.folders || self.google {
            broker.enable();
        }
        if self.google {
            broker.enable_google();
            if self.google_writes {
                broker.enable_google_writes();
            }
        }
    }
}
tokio::task_local! {static VIEW: View;}
#[cfg(test)]
pub(crate) async fn with_diagram_fixture(
    sink: mpsc::UnboundedSender<serde_json::Value>,
    future: impl std::future::Future<Output = ()>,
) {
    VIEW.scope(
        Arc::new(move |event| {
            if let Event::Diagram { diagram } = event {
                sink.send(serde_json::to_value(diagram).unwrap()).unwrap()
            }
        }),
        future,
    )
    .await
}

pub(crate) fn google_waiting(seconds: u64) {
    let _ = VIEW.try_with(|view| view(Event::GoogleWaiting { seconds }));
}
fn activity(view: &View, area: &'static str, text: impl Into<String>) {
    view(Event::Activity {
        area,
        text: text.into(),
    });
}
pub(crate) fn skill(text: &'static str) {
    let _ = VIEW.try_with(|v| activity(v, "skill", text));
}
pub(crate) fn voice(state: &'static str) {
    let _ = VIEW.try_with(|v| v(Event::Voice { state }));
}
pub(crate) struct Stream(View);
pub(crate) fn stream() -> Option<Stream> {
    VIEW.try_with(|v| {
        activity(v, "model", "Native ChatGPT request");
        Stream(v.clone())
    })
    .ok()
}
impl io::Write for Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        (self.0)(Event::Delta {
            text: String::from_utf8_lossy(data).into_owned(),
        });
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn snapshot(manager: &TaskManager, id: &str) -> Option<Event> {
    let status = manager.get_task_status(Some(id)).ok()?;
    let steps = status
        .worker
        .iter()
        .flat_map(|plan| &plan.steps)
        .map(|step| Step {
            label: step.description,
            tool: step.tool,
            historical: step.historical,
            state: match &step.outcome {
                StepState::Pending => "planned",
                StepState::Running => "running",
                StepState::Completed { .. } => "verified",
                StepState::Failed { .. } => "failed",
                StepState::Blocked { .. } => "blocked",
                StepState::Cancelled => "cancelled",
                StepState::Uncertain { .. } => "uncertain",
            },
        })
        .collect();
    let result = if status.state == TaskState::Completed {
        manager.get_task_result(Some(id)).ok().flatten().map(|r| {
            let (text, truncated) = crate::interaction::excerpt(&r.text);
            if truncated || r.truncated {
                format!("{text} … (excerpt)")
            } else {
                text
            }
        })
    } else {
        None
    };
    Some(Event::Task {
        id: id.into(),
        objective: status.worker.as_ref().map(|w| w.objective),
        state: state_name(status.state),
        steps,
        result,
        error: status.error.map(|e| format!("{:?}", e.kind)),
    })
}

fn metadata_only(n: &ApprovalNotice) -> bool {
    n.permission.as_ref().is_some_and(|p| {
        p.capability == Capability::FilesystemMetadata
            && p.lifetime == Lifetime::Task
            && p.directory
            && !p.routine
            && p.related.is_empty()
            && p.path.is_absolute()
            && p.path
                .to_str()
                .is_some_and(|s| !s.chars().any(char::is_control))
    })
}
#[derive(Default)]
struct Dialog(Option<(String, u64)>);
impl Dialog {
    fn take(&mut self, id: &str) -> Option<u64> {
        if self.0.as_ref()?.0 != id {
            return None;
        }
        self.0.take().map(|(_, code)| code)
    }
    fn present(
        &mut self,
        manager: &TaskManager,
        view: &View,
        notice: Option<ApprovalNotice>,
        folders: bool,
        guide: Option<guidance::Mode>,
    ) {
        self.0 = None;
        view(Event::Dismiss);
        let Some(n) = notice else { return };
        let broker = manager.permissions();
        if broker.guide_pending(n.code) {
            if let Some(mode) = guide
                && let Some(random) = crate::permissions::random::<16>()
            {
                let id = format!("{:032x}", u128::from_le_bytes(random));
                let preview = if let Some(p) = &n.permission {
                    let target = p.path.to_string_lossy();
                    let target = crate::terminal::safe_text(&target);
                    mode.preview(&target)
                } else {
                    crate::terminal::safe_text(&n.summary).into_owned()
                };
                self.0 = Some((id.clone(), n.code));
                view(Event::GuideApproval { id, preview });
            } else {
                broker.decide(n.code, false);
            }
            return;
        }
        let google = n.permission.is_none()
            && broker.google_pending(n.code)
            && (!n.multiline || broker.google_writes());
        let chrome = chrome::preview(&n, broker);
        if (google || chrome.is_some() || (folders && metadata_only(&n)))
            && let Some(random) = crate::permissions::random::<16>()
        {
            let id = format!("{:032x}", u128::from_le_bytes(random));
            self.0 = Some((id.clone(), n.code));
            if let Some((preview, session)) = chrome {
                activity(view, "permission", "Chrome approval requested");
                view(Event::ChromeApproval {
                    id,
                    preview,
                    session,
                    seconds: n.valid_seconds,
                });
                return;
            }
            if google {
                activity(view, "permission", "Google Workspace approval requested");
                view(Event::GoogleApproval {
                    id,
                    preview: crate::terminal::safe_text(&n.summary).into_owned(),
                    write: n.multiline,
                    seconds: n.valid_seconds,
                });
                return;
            }
            activity(view, "permission", "Task metadata access requested");
            view(Event::Permission {
                id,
                path: n.permission.unwrap().path.display().to_string(),
                seconds: n.valid_seconds,
            });
        } else {
            manager.permissions().decide(n.code, false);
            activity(
                view,
                "permission",
                "Unsupported scope denied. Use the CLI for other access.",
            );
        }
    }
}

fn progress(view: &View, progress: Progress) {
    let area = match progress {
        Progress::WorkerStep(..) | Progress::FilesystemScan { .. } => "worker",
        Progress::NativeToolRequested(..) | Progress::NativeToolFinished(..) => "tool",
        Progress::TurnStarted | Progress::ModelTurn(..) => "model",
        _ => return,
    };
    activity(view, area, progress.to_string());
}
enum Foreground {
    Timetable(timetable::Request),
    ClearReview,
    Skills(crate::skills::desktop::Command),
    ChatGptLogin { new: bool },
    SelectProfile(u32),
    Guide(guidance::Start),
    Prompt(String, Vec<String>),
    Voice(Option<Arc<crate::voice::GeminiKey>>),
    ConnectGoogle,
    CalendarReads(bool),
}

async fn serve(
    config: Config,
    access: Access,
    mut input: mpsc::Receiver<Input>,
    mut quit: watch::Receiver<bool>,
    view: View,
) {
    let (manager, worker) = TaskManager::new();
    let executors = Executors::new(config.clone());
    let frontend = async move {
        let broker = manager.permissions();
        access.enable(broker);
        let Access {
            details, folders, ..
        } = access;
        let google = access;
        let mut notices = broker.notices();
        let mut events = manager.subscribe();
        let (stop, mut signal) = watch::channel(0u64);
        let (messages, mut prompts) = mpsc::channel::<Foreground>(1);
        let (audio, mut voice_commands) = mpsc::channel(4);
        let mut busy = false;
        let mut connecting = false;
        let mut pairing = chrome::Pairing::restore();
        let mut chrome_tick = tokio::time::interval(std::time::Duration::from_millis(750));
        chrome_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut gemini_key = None;
        let mut dialog = Dialog::default();
        let access = if details {
            WindowsAccess::Detailed
        } else {
            WindowsAccess::Basic
        };
        let actions = Actions {
            manager: &manager,
            files: None,
            config: Some(&config),
            windows_access: access,
            desktop: Default::default(),
        };
        let mut session = conversation::Session::new(&config);
        let mut catalogue = crate::skills::desktop::Catalog::default();
        let mut toolbox = controls::Toolbox::new(config.notifications);
        let mut guide_ui = None;
        let (finished, mut done) = mpsc::channel(1);
        let foreground = async {
            let mut chrome_context: Option<(
                std::sync::Weak<crate::agent::browser::live::Connection>,
                conversation::Session,
            )> = None;
            while let Some(message) = prompts.recv().await {
                if matches!(message, Foreground::ClearReview) {
                    catalogue.clear();
                    continue;
                }
                if let Foreground::Timetable(request) = message {
                    let data =
                        timetable::run(request, &mut session, &config, &actions, &mut signal).await;
                    view(Event::Timetable { data });
                } else if let Foreground::CalendarReads(session) = message {
                    let input = if session {
                        "calendar session"
                    } else {
                        "calendar ask"
                    };
                    match crate::google::local_policy(broker, input, false).await {
                        Ok(_) => view(Event::CalendarReads { session }),
                        Err(_) => view(Event::Error {
                            message: "Calendar read policy was not changed. Check the account and permissions.",
                        }),
                    }
                } else if let Foreground::Skills(command) = message {
                    if let Some(event) =
                        controls::skills(&mut catalogue, &config.skills, command, &mut signal).await
                    {
                        view(event);
                    }
                } else if let Foreground::SelectProfile(number) = message {
                    if crate::chatgpt::Client::new(&config)
                        .and_then(|client| client.select_profile(number))
                        .is_ok()
                    {
                        session = conversation::Session::new(&config);
                        chrome_context = None;
                        view(Event::ProfileChanged);
                    } else {
                        view(Event::Error {
                            message: "Could not change profiles.",
                        });
                    }
                    view(controls::profiles(&config));
                } else if let Foreground::ChatGptLogin { new } = message {
                    let result = match crate::chatgpt::Client::new(&config) {
                        Ok(client) => tokio::select! {
                            _ = signal.changed() => Err(crate::error::Error::Cancelled),
                            result = client.login(None, new, true) => result,
                        },
                        Err(error) => Err(error),
                    };
                    if result.is_ok() {
                        session = conversation::Session::new(&config);
                        chrome_context = None;
                        view(Event::ProfileChanged);
                    } else {
                        view(Event::Error {
                            message: "ChatGPT sign-in cancelled or unsuccessful. Check your connection and try again.",
                        });
                    }
                    view(controls::profiles(&config));
                } else if let Foreground::ConnectGoogle = message {
                    let result =
                        crate::google::connect_desktop(google.google_writes, &mut signal).await;
                    let error = result.err().map(|error| match error {
                        crate::error::Error::Cancelled => "Google sign-in cancelled.".into(),
                        crate::error::Error::Setup(message)
                        | crate::error::Error::ChatGpt(message) => message,
                        crate::error::Error::Turn(message) => message.into(),
                        _ => "Google sign-in failed. Check your network and try again.".into(),
                    });
                    view(Event::Calendar {
                        calendar: google.calendar(),
                        connecting: false,
                        error,
                    });
                } else if let Foreground::Guide(start) = message {
                    let ui = guide_ui
                        .get_or_insert_with(|| crate::agent::application_ui::Session::new(access));
                    guidance::run(
                        start,
                        guidance::Context {
                            ui,
                            broker,
                            chat: &mut session,
                            config: &config,
                        },
                        &mut signal,
                    )
                    .await;
                    broker.end_guidance(folders || google.google);
                    view(Event::GuideEnded);
                } else if let Foreground::Prompt(text, images) = message {
                    // Keep regular conversation history intact and isolate each paired profile.
                    let session = if let Some(connection) = broker.chrome() {
                        let current = Arc::downgrade(&connection);
                        if chrome_context
                            .as_ref()
                            .is_none_or(|(last, _)| !last.ptr_eq(&current))
                        {
                            chrome_context = Some((current, conversation::Session::new(&config)));
                        }
                        &mut chrome_context.as_mut().unwrap().1
                    } else {
                        &mut session
                    };
                    let has_images = !images.is_empty();
                    let result = if !has_images {
                        session
                            .reply(&config, &actions, &text, true, &mut signal)
                            .await
                    } else {
                        match tokio::task::spawn_blocking(move || attachments::validate(images))
                            .await
                        {
                            _ if signal.has_changed().unwrap_or(true) => {
                                Err(crate::error::Error::Cancelled)
                            }
                            Ok(Ok(images)) => {
                                session
                                    .reply_with_images(
                                        &config,
                                        &actions,
                                        &text,
                                        &mut signal,
                                        images,
                                    )
                                    .await
                            }
                            Ok(Err(message)) => Err(crate::error::Error::Turn(message)),
                            Err(_) => {
                                Err(crate::error::Error::Turn("Local image validation failed."))
                            }
                        }
                    };
                    match result {
                        Ok(answer) => view(Event::Answer {
                            text: answer.text,
                            usage: answer.usage.summary(),
                        }),
                        Err(crate::error::Error::Turn(message)) => view(Event::Error { message }),
                        Err(crate::error::Error::Cancelled) => view(Event::Error {
                            message: if has_images {
                                "Image request cancelled. Images already sent to ChatGPT cannot be recalled."
                            } else {
                                "Request cancelled."
                            },
                        }),
                        Err(_) => view(Event::Error {
                            message: "ChatGPT request failed. Check sign-in, model availability and network.",
                        }),
                    }
                } else if let Foreground::Voice(key) = message {
                    let r = crate::voice::desktop(
                        &manager,
                        &config,
                        access,
                        &mut voice_commands,
                        key.as_deref(),
                    )
                    .await;
                    voice("off");
                    while voice_commands.try_recv().is_ok() {}
                    if let Err(error) = r {
                        let message = match error {
                            crate::error::Error::Setup(message) => message,
                            crate::error::Error::Turn(message) => message.into(),
                            _ => "Gemini Live could not start. Check the connection and try again."
                                .into(),
                        };
                        view(Event::VoiceError { message });
                    }
                }
                signal.borrow_and_update();
                if finished.send(()).await.is_err() {
                    break;
                }
            }
        };
        let controls = async {
            let mut speaking = false;
            let mut guiding = None;
            let mut quick_prior: Option<Option<crate::task::TaskId>> = None;
            let latest = || {
                manager
                    .find_task(crate::task::TaskTarget::Latest)
                    .map(|t| t.id)
            };
            loop {
                tokio::select! {
                    biased;
                    _=quit.changed()=>break,
                    _=done.recv()=>{
                        // A short delegated task can finish before the event receiver runs.
                        if let Some(before) = quick_prior.take()
                            && let Some(id) = latest()
                            && before.as_ref()!=Some(&id)
                            && let Some(task)=snapshot(&manager,id.as_str()) {
                            view(task);
                        }
                        busy=false;speaking=false;connecting=false;guiding=None;view(Event::Busy{active:false});
                    }
                    _=chrome_tick.tick(), if pairing.is_some() || broker.browser_enabled()=>{
                        if pairing.is_some(){
                            chrome::Pairing::check(&mut pairing,broker,&view);
                        } else if let Some(pipe)=broker.chrome() && !pipe.connected(){
                            if pipe.active() {
                                pipe.revoke();
                                manager.cancel_all();
                                if busy {stop.send_modify(|v|*v+=1);}
                            }
                            if !busy && !manager.has_active() && broker.detach_chrome(folders || google.google){
                                chrome::forget();
                                chrome::disconnected(&view,Some("Chrome disconnected. Select Connect Chrome for a fresh code."));
                            }
                        }
                    }
                    Ok(())=notices.changed()=>{
                        let notice=notices.borrow_and_update().clone();
                        dialog.present(&manager,&view,notice,folders,guiding);
                        if let Some((_, code)) = dialog.0.as_ref() {
                            toolbox.notify(crate::notifications::Attention::Approval(*code));
                        }
                    }
                    event=events.recv()=>match event {
                        Ok(event)=>{
                            let id=event.id.as_str();
                            match event.kind {
                                TaskEventKind::State(state)=>{
                                    if state == TaskState::Failed {
                                        toolbox.notify(crate::notifications::Attention::Failure);
                                    }
                                    if let Some(task)=snapshot(&manager,id){
                                        if matches!(state,TaskState::Completed|TaskState::Failed|TaskState::Cancelled)
                                            && let Event::Task{steps,..}=&task {
                                            for step in steps.iter().filter(|s|s.state!="planned" && !s.historical) {
                                                activity(&view,"tool",format!("{} · {}",step.tool,step.state));
                                            }
                                        }
                                        view(task)
                                    }
                                    let area=match state{TaskState::Completed=>"done",TaskState::Failed=>"error",TaskState::Queued=>"plan",_=>"worker"};
                                    activity(&view,area,format!("Task {}",state_name(state)));
                                }
                                TaskEventKind::Progress(p)=>{
                                    progress(&view,p);
                                    if matches!(p,Progress::WorkerStep(..)) && let Some(task)=snapshot(&manager,id){view(task)}
                                }
                                TaskEventKind::Output(_)=>{}
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                            for (s,_) in manager.recent_tasks(16){if let Some(t)=snapshot(&manager,s.id.as_str()){view(t)}}
                        }
                        Err(_)=>break
                    },
                    command=input.recv()=>match command {
                        None=>break,
                        Some(Input::Ready)=>{
                            chrome::Pairing::status(&pairing,broker,&view);
                            let saved = crate::voice::GeminiKey::saved();
                            let gemini_saved = matches!(saved, Ok(Some(_)));
                            let gemini_configured = gemini_key.is_some() || gemini_saved || (saved.is_ok() && crate::voice::GeminiKey::configured());
                            view(Event::Ready{model:config.chatgpt.model.clone().unwrap_or_default(),effort:config.chatgpt.reasoning_effort.clone().unwrap_or_default(),details,folders,calendar:google.calendar(),gemini_configured,gemini_saved});
                            if saved.is_err() {
                                view(Event::Error{message:"Cannot read the protected Gemini key. Save a replacement in Settings."});
                            }
                            view(Event::Busy{active:busy});
                            for (s,_) in manager.recent_tasks(16).into_iter().rev(){if let Some(t)=snapshot(&manager,s.id.as_str()){view(t)}}
                            if let Some((_,code))=dialog.0.take(){broker.decide(code,false);}
                        }
                        Some(Input::Guide(mut start))=>{
                            let blocked=if !google.inspection || !details {
                                Some("Live guidance needs --allow-system-details and --allow-ui-inspection at launch.")
                            }else if pairing.is_some(){
                                Some("Wait for Chrome pairing to finish, then reopen the guide.")
                            }else if busy || manager.has_active() || dialog.0.is_some(){
                                Some("Finish the active request before starting desktop guidance.")
                            }else if start.mode == guidance::Mode::Crop && !google.vision {
                                Some("Circle & explain needs --allow-window-vision at launch.")
                            }else if !broker.begin_guidance(start.mode == guidance::Mode::Crop){
                                Some("Guidance unavailable. Wait for the current session to settle, then try again.")
                            }else{None};
                            if let Some(reason)=blocked{
                                // The initial request is queued before the guide enters the runtime.
                                if let Ok(guidance::Request(_,reply))=start.input.try_recv(){
                                    let _=reply.send(Err(reason.into()));
                                }
                                continue;
                            }
                            let mode=start.mode;
                            if messages.try_send(Foreground::Guide(start)).is_err() {
                                broker.end_guidance(folders || google.google);
                                continue;
                            }
                            guiding=Some(mode);
                            busy=true;view(Event::Busy{active:true});
                        }
                        Some(Input::GuideDecision{id,allow})=>{
                            if guiding.is_some() && dialog.0.as_ref().is_some_and(|(_,code)|broker.guide_pending(*code))
                                && let Some(code)=dialog.take(&id){broker.decide(code,allow);}
                        }
                        Some(Input::Decide{..}) if guiding.is_some()=>{}
                        Some(Input::Decide{id,allow})=>{
                            let accepted=dialog.take(&id).is_some_and(|code|broker.decide(code,allow));
                            activity(&view,"permission",match (accepted,allow){(false,_)=>"Stale decision rejected",(true,true)=>"Access approved",(true,false)=>"Access denied"});
                        }
                        Some(Input::CancelGoogle {}) if connecting=>{stop.send_modify(|v|*v+=1);}
                        Some(Input::ConnectChrome { remember })=>{
                            if pairing.is_some() || broker.browser_enabled(){
                                chrome::Pairing::status(&pairing,broker,&view);
                            }else if busy || manager.has_active() || dialog.0.is_some(){
                                chrome::disconnected(&view,Some("Finish the current task before pairing."));
                            }else{
                                pairing=chrome::Pairing::begin(&view,remember);
                            }
                        }
                        Some(Input::DisconnectChrome {})=>{
                            let forgotten=chrome::forget();
                            pairing=None;
                            if let Some(pipe)=broker.chrome(){
                                pipe.revoke();
                                manager.cancel_all();
                                if busy {stop.send_modify(|v|*v+=1);}
                                if busy || manager.has_active() || !broker.detach_chrome(folders || google.google){
                                    view(Event::Chrome{status:"disconnecting",code:None,error:None});
                                    continue;
                                }
                            }
                            chrome::disconnected(&view,(!forgotten).then_some("Could not remove the reconnect key. Disconnect in the extension too."));
                        }
                        Some(Input::Cancel|Input::Revoke)=>{
                            if let Some((_,code))=dialog.0.take(){broker.decide(code,false);}
                            if !busy {let _=messages.try_send(Foreground::ClearReview);}
                            if guiding.is_some() {broker.cancel_ui_turn();}
                            let cancelled_pairing = pairing.take().is_some();
                            if (cancelled_pairing || matches!(command,Some(Input::Revoke)) && broker.browser_enabled())
                                && !chrome::forget() {
                                view(Event::Error{message:"Could not remove the reconnect key. Disconnect in the extension too."});
                            }
                            if cancelled_pairing {chrome::disconnected(&view,None);}
                            if matches!(command,Some(Input::Revoke)){
                                broker.revoke(None);activity(&view,"permission","Runtime access revoked");
                                view(Event::CalendarReads{session:false});
                            }
                            manager.cancel_all();
                            if busy && !speaking {stop.send_modify(|v|*v+=1);}
                            if speaking {let _=audio.try_send(crate::voice::Control::Stop);}
                        }
                        Some(Input::Talk|Input::Interrupt|Input::StopVoice) if speaking=>{
                            let _=audio.try_send(match command {Some(Input::Talk)=>crate::voice::Control::Talk,Some(Input::Interrupt)=>crate::voice::Control::Interrupt,_=>crate::voice::Control::Stop});
                        }
                        Some(Input::Checkpoint)=>{
                            let status=match worker::checkpoint::command("status"){
                                Ok(worker::checkpoint::Command::Show(text))=>serde_json::from_str::<serde_json::Value>(&text).ok()
                                    .and_then(|v|v["state"].as_str().map(str::to_owned)).unwrap_or("No saved checkpoint".into()),
                                _=>"Checkpoint unavailable or locked".into()
                            };
                            activity(&view,"checkpoint",status);
                        }
                        Some(Input::QuickAsk{..}) if pairing.is_some() || broker.chrome().is_some_and(|p| !p.active())=>view(Event::QuickRejected),
                        Some(_) if pairing.is_some() || broker.chrome().is_some_and(|p| !p.active())=>view(Event::Error{message:"Finish or cancel Chrome pairing in Settings."}),
                        Some(Input::Voice|Input::Folder{..}|Input::ConnectGoogle{}|Input::CalendarReads{..}|Input::Timetable{request:timetable::Request::Calendar{..}}) if broker.browser_enabled()=>view(Event::Error{message:"Disconnect Chrome in Settings to resume voice, folders and Google."}),
                        Some(Input::QuickAsk{ref text}) if busy || text.trim().is_empty() || text.len()>16384 || manager.has_active()=>view(Event::QuickRejected),
                        Some(_) if busy=>view(Event::Error{message:"Finish or cancel the current turn first."}),
                        Some(Input::CalendarReads{session}) if google.google_writes && !manager.has_active()=>{
                            busy=messages.try_send(Foreground::CalendarReads(session)).is_ok();
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::Timetable{request}) if !manager.has_active()=>{
                            busy=messages.try_send(Foreground::Timetable(request)).is_ok();
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::Skills{request}) if !manager.has_active()=>{
                            busy=messages.try_send(Foreground::Skills(request)).is_ok();
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::Toolbox{request}) if !manager.has_active() || request.read_only()=>{
                            if let controls::Command::Select{number}=request {
                                busy=messages.try_send(Foreground::SelectProfile(number)).is_ok();
                                view(Event::Busy{active:busy});
                            } else if let controls::Command::Login{new}=request {
                                busy=messages.try_send(Foreground::ChatGptLogin{new}).is_ok();
                                view(Event::Busy{active:busy});
                            } else {
                                view(toolbox.handle(&config,&actions,request));
                            }
                        }
                        Some(Input::SetGeminiKey{key,remember})=>{
                            if !key.valid(){
                                view(Event::Error{message:"Enter only the Gemini API key from Google AI Studio, without internal spaces."});
                            } else if remember && key.save().is_err() {
                                view(Event::Error{message:"Could not save the Gemini key. Check the Windows credential store and try again."});
                            } else {
                                gemini_key=(!remember).then(||Arc::new(key));
                                view(Event::GeminiConfigured{configured:true,saved:remember});
                            }
                        }
                        Some(Input::ForgetGeminiKey {})=>{
                            if crate::voice::GeminiKey::forget().is_ok(){
                                gemini_key=None;
                                view(Event::GeminiConfigured{configured:crate::voice::GeminiKey::configured(),saved:false});
                            }else{
                                view(Event::Error{message:"Could not remove the saved Gemini key. Close other sessions and try again."});
                            }
                        }
                        Some(Input::ConnectGoogle {}) if google.google && !manager.has_active()=>{
                            let calendar=google.calendar();
                            if calendar.action.is_some() && messages.try_send(Foreground::ConnectGoogle).is_ok(){
                                busy=true;
                                connecting=true;
                                view(Event::Calendar{calendar,connecting:true,error:None});
                                view(Event::Busy{active:true});
                            }else{
                                view(Event::Calendar{calendar,connecting:false,error:None});
                            }
                        }
                        Some(Input::ConnectGoogle {}) if google.google=>view(Event::Error{message:"Finish the current task before signing in."}),
                        #[cfg(debug_assertions)]
                        Some(Input::Sample) if shell::profiling()=>{
                            let _=actions.submit_workflow(&mut actions.begin_turn(),worker::demo());
                        }
                        Some(Input::Ask{ref text,ref images}) if (text.trim().is_empty()&&images.is_empty())||text.len()>16384=>view(Event::Error{message:"Enter a message up to 16 KiB or attach an image."}),
                        Some(Input::Ask{..}|Input::QuickAsk{..}|Input::Voice)=>{
                            let mut quick=None;
                            let message=match command{
                                Some(Input::Ask{text,images})=>Foreground::Prompt(text,images),
                                Some(Input::QuickAsk{text})=>{
                                    quick=Some(text.clone());
                                    Foreground::Prompt(text,Vec::new())
                                }
                                _=>Foreground::Voice(gemini_key.clone())
                            };
                            speaking=matches!(message,Foreground::Voice(_));
                            busy=messages.try_send(message).is_ok();
                            if let Some(text)=quick {
                                if busy {
                                    quick_prior=Some(latest());
                                    view(Event::QuickSent{text});
                                } else {view(Event::QuickRejected);}
                            }
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::System|Input::Folder{..}) if details=>{
                            let plan=match command{
                                Some(Input::System)=>Ok(worker::system_demo()),
                                Some(Input::Folder{path}) if folders && path.len()<=1024=>worker::folder_plan(&path,true),
                                _=>Err("Folder access unavailable")
                            };
                            if plan.ok().and_then(|plan|actions.submit_workflow(&mut actions.begin_turn(),plan).ok()).is_none(){
                                view(Event::Error{message:"Check the folder path and finish any running task first."});
                            }
                        }
                        _=>view(Event::Error{message:"This capability is not enabled."}),
                    }
                }
            }
            manager.shutdown();
            if busy {
                stop.send_modify(|v| *v += 1);
                drop(audio);
                // Let any in-flight credential rotation finish before dropping the session.
                let _ = done.recv().await;
            }
        };
        tokio::select! {_=controls=>{},_=foreground=>manager.shutdown()}
    };
    tokio::join!(frontend, worker.run(executors));
}
