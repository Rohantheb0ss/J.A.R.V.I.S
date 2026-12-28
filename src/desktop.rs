//! One local view over the same conversation, worker and permission broker.
pub(crate) mod attachments;
mod chrome;
mod controls;
pub(crate) mod diagram;
mod guidance;
mod notebook;
pub(crate) mod screen;
mod shell;
pub(crate) mod takeover;
#[cfg(test)]
mod tests;
mod timetable;
mod video;
use crate::{
    agent::{
        WindowsAccess, web,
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
    Video(video::Recording),
    #[serde(skip_deserializing)]
    Dictate(Box<shell::speech::Request>),
    #[serde(skip_deserializing)]
    Guide((guidance::Start, Option<watch::Sender<()>>)),
    #[serde(skip_deserializing)]
    GuideDecision {
        input: Option<u32>,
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
    Notebook {
        request: notebook::Command,
    },
    PublicWeb {
        enabled: bool,
    },
    Workflow {
        text: String,
        pause: bool,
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
    EnableGmail {},
    CalendarReads {
        session: bool,
    },
    CancelGoogle {},
    #[cfg(debug_assertions)]
    Sample,
    #[serde(skip_deserializing)]
    QuickAsk {
        text: String,
        previous: Option<crate::agent::application_ui::guidance::Anchor>,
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
    SetExaKey {
        key: web::Secret,
        remember: bool,
    },
    ForgetExaKey {},
    Voice,
    HoldStart {
        id: u32,
    },
    HoldFinish {
        id: u32,
    },
    HoldCancel {
        id: u32,
    },
    #[serde(skip_deserializing)]
    Hold(tokio::sync::oneshot::Receiver<()>),
    Talk,
    Interrupt,
    StopVoice,
}

// A key change can be queued just before a busy/pairing transition. Release
// only that provider's pending editor and leave its confirmed snapshot intact.
impl Input {
    fn rejected(&self, message: &'static str) -> Event {
        let provider = match self {
            Self::SetGeminiKey { .. } | Self::ForgetGeminiKey {} => "gemini",
            Self::SetExaKey { .. } | Self::ForgetExaKey {} => "exa",
            _ => return Event::Error { message },
        };
        Event::KeyError { provider, message }
    }
}

// Report only presence and the same precedence as voice::desktop_key.
// A locked or unreadable store must not imply an environment fallback.
#[derive(Clone, Serialize)]
struct GeminiStatus {
    source: &'static str,
    saved: bool,
    unreadable: bool,
}

impl GeminiStatus {
    fn read(session: bool) -> Self {
        use crate::voice::GeminiKey;
        let saved = GeminiKey::saved().map(|entry| entry.is_some()).ok();
        Self::resolve(session, saved, GeminiKey::configured)
    }

    fn resolve(session: bool, saved: Option<bool>, environment: impl FnOnce() -> bool) -> Self {
        let source = match (session, saved) {
            (true, _) => "session",
            (_, Some(true)) => "saved",
            (_, None) => "unavailable",
            (_, Some(false)) if environment() => "environment",
            _ => "missing",
        };
        Self {
            source,
            saved: saved == Some(true),
            unreadable: saved.is_none(),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Event {
    Skills {
        data: serde_json::Value,
    },
    ProfileChanged,
    Exa {
        status: web::exa::Status,
        message: Option<&'static str>,
    },
    ExaCheck {
        message: &'static str,
    },
    Notebook {
        data: serde_json::Value,
    },
    PublicWeb {
        enabled: bool,
    },
    VoiceApproval {
        id: String,
        preview: String,
        seconds: u64,
    },
    WebApproval {
        id: String,
        preview: String,
        seconds: u64,
    },
    CalendarReads {
        session: bool,
    },
    Timetable {
        data: serde_json::Value,
    },
    Toolbox {
        data: serde_json::Value,
    },
    DesktopStatus {
        state: &'static str,
        message: String,
    },
    DesktopApproval {
        id: String,
        preview: String,
        seconds: u64,
        action: bool,
    },
    #[serde(skip)]
    GuideOwner(usize),
    #[serde(skip)]
    PilotMark {
        ink: usize,
        rect: Option<[i32; 4]>,
    },
    GuideApproval {
        id: String,
        preview: String,
        action: bool,
    },
    GuideEnded,
    #[serde(skip)]
    OpenGuide(screen::Launch),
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
        inspection: bool,
        control: bool,
        vision: bool,
        web: bool,
        productivity: bool,
        calendar: crate::google::CalendarStatus,
        gemini: GeminiStatus,
    },
    GeminiConfigured {
        status: GeminiStatus,
    },
    KeyError {
        provider: &'static str,
        message: &'static str,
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
        #[serde(skip)]
        quick_candidate: bool,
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
    Decision {
        id: String,
        accepted: bool,
        allow: bool,
    },
    Dismiss,
    Voice {
        state: &'static str,
    },
    VoiceLevel {
        source: &'static str,
        level: f32,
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
    partial: bool,
    observed: Option<u64>,
}
type View = Arc<dyn Fn(Event) + Send + Sync>;
#[derive(Clone, Copy, Default)]
pub(crate) struct Access {
    pub details: bool,
    pub folders: bool,
    pub inspection: bool,
    pub control: bool,
    pub vision: bool,
    pub google: bool,
    pub google_writes: bool,
    pub web: bool,
    pub productivity: bool,
}
impl Access {
    fn desktop_status(self, view: &View, blocked: bool) {
        let (state, message) = if !self.control || !self.inspection || !self.details {
            (
                "disabled",
                "Launch with system details, UI inspection and UI control to request actions.",
            )
        } else if blocked {
            (
                "blocked",
                "Finish pairing or turn off Public web in Tools before requesting desktop control.",
            )
        } else {
            (
                "available",
                "Inspection and each action require your approval.",
            )
        };
        takeover::status(view, state, message);
    }
    fn calendar(self) -> crate::google::CalendarStatus {
        crate::google::calendar_setup(self.google, self.google_writes)
    }
    fn chat(self, config: &Config, exa: Option<Arc<web::exa::Keys>>) -> conversation::Session {
        self.configure(conversation::Session::new(config), exa)
    }

    fn configure(
        self,
        mut session: conversation::Session,
        exa: Option<Arc<web::exa::Keys>>,
    ) -> conversation::Session {
        session.set_exa(exa);
        if self.inspection && self.details {
            session.allow_gui_ui();
        }
        if self.productivity && self.google {
            session.allow_productivity();
        }
        session
    }

    fn enable(self, broker: &crate::permissions::Permissions) {
        if self.folders && self.details {
            broker.enable_gui_folders();
        }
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

pub(crate) fn exa_check(message: &'static str) {
    let _ = VIEW.try_with(|view| view(Event::ExaCheck { message }));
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
pub(crate) fn voice_level(source: &'static str, level: f32) {
    let _ = VIEW.try_with(|v| v(Event::VoiceLevel { source, level }));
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

fn snapshot(manager: &TaskManager, id: &str, quick_candidate: bool) -> Option<Event> {
    let status = manager.get_task_status(Some(id)).ok()?;
    let steps = status
        .worker
        .iter()
        .flat_map(|plan| &plan.steps)
        .map(|step| Step {
            label: step.description,
            tool: step.tool,
            historical: step.historical,
            partial: step.outcome.is_partial(),
            observed: match &step.outcome {
                StepState::Completed {
                    observed_unix_ms, ..
                } => Some(*observed_unix_ms),
                _ => None,
            },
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
    let result = if status.state.has_result() {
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
        quick_candidate,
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
    fn decide(
        &mut self,
        id: &str,
        allow: bool,
        broker: &crate::permissions::Permissions,
        view: &View,
    ) -> bool {
        let Some(code) = self.take(id) else {
            return false;
        };
        let (Some(action), Some(control)) = (broker.desktop_pending(code), broker.gui_control())
        else {
            return broker.decide(code, allow);
        };
        if allow && action && !control.arm() {
            broker.decide(code, false);
            return false;
        }
        let accepted = broker.decide(code, allow);
        if !accepted || !allow {
            control.denied();
            control.finish(view);
        } else if action {
            takeover::status(view, "executing", "Move the mouse to take control.");
        } else {
            takeover::status(
                view,
                if broker.ui_control_enabled() {
                    "available"
                } else {
                    "disabled"
                },
                "Approved this read only. This grants no control.",
            );
        }
        accepted
    }

    // Keep the selected Chrome window and Pilot panel together. Only exact
    // Chrome decisions arm takeover. A tab/session grant can never do that.
    fn present_mouse(
        &mut self,
        broker: &crate::permissions::Permissions,
        view: &View,
        notice: Option<ApprovalNotice>,
    ) {
        self.0 = None;
        view(Event::Dismiss);
        let Some(n) = notice else { return };
        if let Some((preview, session)) = chrome::preview(&n, broker)
            && let Some(random) = crate::permissions::random::<16>()
        {
            let id = format!("{:032x}", u128::from_le_bytes(random));
            self.0 = Some((id.clone(), n.code));
            view(Event::GuideApproval {
                id,
                preview,
                action: !session,
            });
        } else {
            broker.decide(n.code, false);
        }
    }

    fn decide_mouse(
        &mut self,
        id: &str,
        allow: bool,
        input: Option<u32>,
        broker: &crate::permissions::Permissions,
        control: &takeover::Control,
    ) -> bool {
        let Some(code) = self.take(id) else {
            return false;
        };
        let exact = broker.chrome_pending(code, true);
        if !exact && !broker.chrome_pending(code, false) {
            return false;
        }
        let allow = allow
            && (!exact || (control.waiting() && control.arm() && control.same_review_input(input)));
        let accepted = broker.decide(code, allow);
        if !allow || !accepted {
            control.cancel();
        }
        accepted && allow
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
        if let Some(action) = broker.desktop_pending(n.code) {
            if let Some(control) = broker.gui_control()
                && control.waiting()
                && let Some(random) = crate::permissions::random::<16>()
            {
                let id = format!("{:032x}", u128::from_le_bytes(random));
                let preview = match n.permission {
                    Some(permission) => format!(
                        "Inspect {} for this request? Visible accessibility data may be sent to ChatGPT. No screenshot or actions.",
                        crate::terminal::safe_text(&permission.path.to_string_lossy())
                    ),
                    None => crate::terminal::safe_text(&n.summary).into_owned(),
                };
                self.0 = Some((id.clone(), n.code));
                takeover::status(view, "awaiting", "Review the exact request below.");
                view(Event::DesktopApproval {
                    id,
                    preview,
                    seconds: n.valid_seconds,
                    action,
                });
            } else {
                broker.decide(n.code, false);
            }
            return;
        }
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
                view(Event::GuideApproval {
                    id,
                    preview,
                    action: broker.gui_control().is_some(),
                });
            } else {
                broker.decide(n.code, false);
            }
            return;
        }
        let google = n.permission.is_none()
            && broker.google_pending(n.code)
            && (!n.multiline || broker.google_writes());
        let web = n.permission.is_none() && broker.web_enabled() && broker.web_pending(n.code);
        let voice = n.permission.is_none() && broker.voice_pending(n.code);
        let chrome = chrome::preview(&n, broker);
        if (google || web || voice || chrome.is_some() || (folders && metadata_only(&n)))
            && let Some(random) = crate::permissions::random::<16>()
        {
            let id = format!("{:032x}", u128::from_le_bytes(random));
            self.0 = Some((id.clone(), n.code));
            if voice {
                activity(view, "permission", "Voice task approval requested");
                view(Event::VoiceApproval {
                    id,
                    preview: n.summary,
                    seconds: n.valid_seconds,
                });
                return;
            }
            if web {
                activity(view, "permission", "Public web approval requested");
                view(Event::WebApproval {
                    id,
                    preview: crate::terminal::safe_text(&n.summary).into_owned(),
                    seconds: n.valid_seconds,
                });
                return;
            }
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
    Video(video::Recording, Option<Arc<crate::voice::GeminiKey>>),
    Timetable(timetable::Request),
    ClearReview,
    Notebook(notebook::Command),
    Skills(crate::skills::desktop::Command),
    ChatGptLogin {
        new: bool,
    },
    SelectProfile(u32),
    Guide(guidance::Start),
    PilotChrome(guidance::Start),
    PilotRoute(guidance::Start),
    Prompt(
        String,
        Vec<String>,
        Option<crate::agent::application_ui::guidance::Anchor>,
        Option<bool>,
        bool,
    ),
    Voice(Option<Arc<crate::voice::GeminiKey>>),
    ConnectGoogle(crate::google::DesktopConsent),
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
        let exa = google.web.then(|| Arc::new(web::exa::Keys::new()));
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
        let mut session = google.chat(&config, exa.clone());
        let (forget, mut forgotten) = watch::channel(0u64);
        let interrupt = Arc::new(tokio::sync::Notify::new());
        let mut catalogue = crate::skills::desktop::Catalog::default();
        let mut toolbox = controls::Toolbox::new(config.notifications);
        let mut guide_ui = None;
        let (finished, mut done) = mpsc::channel(1);
        // Keep the large provider and guide futures out of the stack frames
        // copied by select/join on the Windows assistant thread.
        let foreground = Box::pin(async {
            let mut chrome_context: Option<(
                std::sync::Weak<crate::agent::browser::live::Connection>,
                conversation::Session,
            )> = None;
            let mut notebook = None;
            loop {
                let message = tokio::select! {
                    biased;
                    _=forgotten.changed()=>{
                        notebook::close(&mut notebook,&mut session);
                        if let Some((_, paired)) = &mut chrome_context {
                            paired.sync_notebook(&session);
                        }
                        view(Event::Notebook{data:serde_json::Value::Null});
                        continue;
                    }
                    message=prompts.recv()=>match message {Some(message)=>message,None=>break}
                };
                let mut launch = None;
                if matches!(message, Foreground::ClearReview) {
                    catalogue.clear();
                    continue;
                }
                if let Foreground::Notebook(command) = message {
                    let result =
                        notebook::handle(&mut notebook, &mut session, &config, &manager, command)
                            .await;
                    if let Some((_, paired)) = &mut chrome_context {
                        paired.sync_notebook(&session);
                    }
                    if !forgotten.has_changed().unwrap_or(true) {
                        view(result);
                    }
                } else if let Foreground::Timetable(request) = message {
                    let data =
                        timetable::run(request, &mut session, &config, &actions, &mut signal).await;
                    view(Event::Timetable { data });
                } else if let Foreground::CalendarReads(session) = message {
                    let input = if session {
                        "calendar session"
                    } else {
                        "calendar ask"
                    };
                    match crate::google::local_policy(&broker.for_workspace(), input, false).await {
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
                        notebook = None;
                        manager.forget_finished_tasks();
                        session = google.chat(&config, exa.clone());
                        chrome_context = None;
                        view(Event::ProfileChanged);
                        google.desktop_status(&view, broker.web_enabled());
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
                        notebook = None;
                        manager.forget_finished_tasks();
                        session = google.chat(&config, exa.clone());
                        chrome_context = None;
                        view(Event::ProfileChanged);
                        google.desktop_status(&view, broker.web_enabled());
                    } else {
                        view(Event::Error {
                            message: "ChatGPT sign-in cancelled or unsuccessful. Check your connection and try again.",
                        });
                    }
                    view(controls::profiles(&config));
                } else if let Foreground::ConnectGoogle(consent) = message {
                    let result =
                        crate::google::connect_desktop(google.google_writes, consent, &mut signal)
                            .await;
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
                } else if let Foreground::PilotRoute(start) = message {
                    guidance::run_route(start, &mut session, &config, &mut signal).await;
                } else if let Foreground::PilotChrome(start) = message {
                    guidance::run_chrome(start, &manager, &mut signal).await;
                } else if let Foreground::Guide(start) = message {
                    let ui = guide_ui
                        .get_or_insert_with(|| crate::agent::application_ui::Session::new(access));
                    guidance::run(
                        start,
                        guidance::Context {
                            ui,
                            control: google.control,
                            broker,
                            chat: &mut session,
                            config: &config,
                        },
                        &mut signal,
                    )
                    .await;
                    broker.end_guidance(folders || google.google);
                } else if let Foreground::Prompt(text, images, previous, checkpoint, main_chat) =
                    message
                {
                    let gui = main_chat
                        && checkpoint.is_none()
                        && images.is_empty()
                        && google.inspection
                        && details
                        && broker.begin_gui_ui(google.control, google.vision, interrupt.clone());
                    let active_control = broker.gui_control();
                    // Keep regular conversation history intact and isolate each paired profile.
                    let session = if let Some(connection) = broker.chrome() {
                        let current = Arc::downgrade(&connection);
                        if chrome_context
                            .as_ref()
                            .is_none_or(|(last, _)| !last.ptr_eq(&current))
                        {
                            let mut paired = google.configure(
                                conversation::Session::paired(&config, broker),
                                exa.clone(),
                            );
                            paired.sync_notebook(&session);
                            chrome_context = Some((current, paired));
                        }
                        &mut chrome_context.as_mut().unwrap().1
                    } else {
                        &mut session
                    };
                    session.arm_workflow_checkpoint(checkpoint);
                    let has_images = !images.is_empty();
                    let result = if !has_images
                        && google.inspection
                        && details
                        && checkpoint.is_none()
                        && !broker.web_enabled()
                    {
                        let (answer, open) = screen::route(
                            previous,
                            google.control && main_chat,
                            session.reply(&config, &actions, &text, true, &mut signal),
                        )
                        .await;
                        if answer.is_ok() && !signal.has_changed().unwrap_or(true) {
                            launch = open;
                        }
                        answer
                    } else if !has_images {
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
                    let interrupted = gui && {
                        let control = active_control.expect("admitted GUI turn");
                        control.finish(&view);
                        broker.end_guidance(folders || google.google);
                        if !google.control {
                            google.desktop_status(&view, false);
                        }
                        control.interrupted()
                    };
                    match result {
                        _ if interrupted => view(Event::Error {
                            message: "Desktop request stopped. Check the local receipt before continuing.",
                        }),
                        Ok(answer) => {
                            let usage = answer.usage.desktop_summary();
                            activity(&view, "model", usage.clone());
                            view(Event::Answer {
                                text: answer.text,
                                usage,
                            });
                        }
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
                } else if let Foreground::Video(recording, key) = message {
                    match video::analyze(recording, key.as_deref(), &mut signal).await {
                        Ok(text) => view(Event::Answer {
                            text,
                            usage: "Gemini 3.8 Flash · full video with available audio".into(),
                        }),
                        Err(message) => view(Event::Error { message }),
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
                if finished.send(launch).await.is_err() {
                    break;
                }
            }
        });
        let controls = async {
            let mut dictation: Option<std::pin::Pin<Box<dyn Future<Output = ()>>>> = None;
            let mut last_blocked = None;
            let mut speaking = false;
            let mut guiding = None;
            let mut pilot: Option<guidance::PilotTurn> = None;
            let mut retirement = None;
            let mut quick_prior: Option<Option<crate::task::TaskId>> = None;
            let mut scheduled: Option<tokio::task::JoinHandle<crate::error::Result<bool>>> = None;
            let latest = || {
                manager
                    .find_task(crate::task::TaskTarget::Latest)
                    .map(|t| t.id)
            };
            loop {
                let wake = toolbox.schedules.wake().filter(|_| {
                    !busy
                        && !manager.has_active()
                        && dictation.is_none()
                        && pairing.is_none()
                        && broker.chrome().is_none_or(|pipe| pipe.active())
                });
                let blocked = pairing.is_some() || broker.web_enabled();
                if last_blocked
                    .replace(blocked)
                    .is_some_and(|old| old != blocked)
                    && google.control
                {
                    google.desktop_status(&view, blocked);
                }
                tokio::select! {
                    biased;
                    _=quit.changed()=>break,
                    _=interrupt.notified()=>{
                        if let Some(control)=broker.gui_control() && control.interrupted() {
                            broker.cancel_ui_turn();
                            control.report(&view,true);
                            stop.send_modify(|v|*v+=1);
                        }
                    }
                    outcome=async{scheduled.as_mut().unwrap().await},if scheduled.is_some()=>{
                        scheduled=None;
                        busy=false;
                        view(Event::Busy{active:false});
                        match outcome {
                            Ok(Ok(true))=>{
                                toolbox.notify(crate::notifications::Attention::Schedule);
                                activity(&view,"done","Scheduled update in Tools → Automation");
                            }
                            Ok(Ok(false))=>{},
                            _=>{
                                toolbox.schedules.clear();
                                view(Event::Error{message:"Scheduler stopped. Refresh Tools to check the stored result."});
                            }
                        }
                        view(toolbox.schedule_status(&config));
                        toolbox.schedules.backoff();
                    }
                    _=async{tokio::time::sleep_until(wake.unwrap()).await}, if wake.is_some()=>{
                        scheduled=toolbox.schedules.start_due(&config);
                        if scheduled.is_some(){busy=true;view(Event::Busy{active:true});}
                    }
                    _=async {if let Some(capture)=&mut dictation{capture.await;}},if dictation.is_some()=>{dictation=None;}
                    completed=done.recv()=>{
                        // A short delegated task can finish before the event receiver runs.
                        if let Some(before) = quick_prior.take()
                            && let Some(id) = latest()
                            && before.as_ref()!=Some(&id)
                            && let Some(task)=snapshot(&manager,id.as_str(),true) {
                            view(task);
                        }
                        if guiding.is_some() || pilot.is_some(){
                            dictation=None;
                            pilot=None;
                            if guiding.is_some(){view(Event::GuideEnded);}else{view(Event::GuideOwner(0));}
                            drop(retirement.take());
                        }
                        busy=false;speaking=false;connecting=false;guiding=None;view(Event::Busy{active:false});
                        if let Some(Some(launch))=completed && !manager.has_active(){view(Event::OpenGuide(launch));}
                    }
                    _=chrome_tick.tick(), if pairing.is_some() || broker.browser_enabled()=>{
                        if pairing.is_some(){
                            chrome::Pairing::check(&mut pairing,broker,&view);
                        } else if let Some(pipe)=broker.chrome() && !pipe.connected(){
                            if pipe.active() {
                                if let Some(turn)=&pilot {turn.cancel();}
                                pipe.revoke();
                                manager.cancel_all();
                                if busy && scheduled.is_none(){stop.send_modify(|v|*v+=1);}
                            }
                            if !busy && !manager.has_active() && broker.detach_chrome(folders || google.google){
                                forget.send_modify(|v|*v+=1);
                                view(Event::PublicWeb{enabled:false});
                                chrome::forget();
                                chrome::disconnected(&view,Some("Chrome disconnected. Select Connect Chrome for a fresh code."));
                            }
                        }
                    }
                    Ok(())=notices.changed()=>{
                        let notice=notices.borrow_and_update().clone();
                        if notice.is_none() && dialog.0.is_some() && let Some(control) = broker.gui_control() {
                            control.denied();
                        }
                        if pilot.as_ref().is_some_and(|turn|turn.chrome_pointer.is_some()){
                            dialog.present_mouse(broker,&view,notice);
                        }else{
                            dialog.present(&manager,&view,notice,folders,guiding);
                        }
                        if let Some((_, code)) = dialog.0.as_ref() {
                            toolbox.notify(crate::notifications::Attention::Approval(*code));
                        }
                    }
                    event=events.recv()=>match event {
                        Ok(event)=>{
                            let id=event.id.as_str();
                            // Only a new task from this Quick Ask can join its private feed.
                            let current = || {
                                let candidate = quick_prior.as_ref().is_some_and(|before|
                                    before.as_ref()!=Some(&event.id) && latest().as_ref()==Some(&event.id));
                                snapshot(&manager,id,candidate)
                            };
                            match event.kind {
                                TaskEventKind::State(state)=>{
                                    if state == TaskState::Failed {
                                        toolbox.notify(crate::notifications::Attention::Failure);
                                    }
                                    let mut label=state_name(state);
                                    if let Some(task)=current(){
                                        if state==TaskState::Completed && let Event::Task{steps,..}=&task {
                                            if steps.iter().any(|s|s.state=="planned"){label="paused";}
                                            else if steps.iter().any(|s|s.partial){label="partial";}
                                        }
                                        if state.terminal()
                                            && let Event::Task{steps,..}=&task {
                                            for step in steps.iter().filter(|s|s.state!="planned" && !s.historical) {
                                                activity(&view,"tool",format!("{} · {}",step.tool,step.state));
                                            }
                                        }
                                        view(task)
                                    }
                                    let area=match state{TaskState::Completed=>"done",TaskState::Partial|TaskState::Failed=>"error",TaskState::Queued=>"plan",_=>"worker"};
                                    activity(&view,area,format!("Task {label}"));
                                }
                                TaskEventKind::Progress(p)=>{
                                    progress(&view,p);
                                    if matches!(p,Progress::WorkerStep(..)) && let Some(task)=current(){view(task)}
                                }
                                TaskEventKind::Output(_)=>{}
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                            for (s,_) in manager.recent_tasks(16){if let Some(t)=snapshot(&manager,s.id.as_str(),false){view(t)}}
                        }
                        Err(_)=>break
                    },
                    command=input.recv()=>match command {
                        None=>break,
                        Some(Input::Ready)=>{
                            chrome::Pairing::status(&pairing,broker,&view);
                            toolbox.schedules.clear();
                            // A reloaded webview must never silently inherit recall.
                            forget.send_modify(|v| *v+=1);
                            view(Event::PublicWeb{enabled:broker.web_enabled()});
                            if let Some(keys) = &exa {
                                view(Event::Exa{status:keys.status(config.web.search_provider),message:None});
                            }
                            if let Some(control) = broker.gui_control() && control.armed() {
                                takeover::status(&view,"executing","Move the mouse to take control.");
                            } else {
                                google.desktop_status(&view,blocked);
                            }
                            let gemini = GeminiStatus::read(gemini_key.is_some());
                            view(Event::Ready{model:config.chatgpt.model.clone().unwrap_or_default(),effort:config.chatgpt.reasoning_effort.clone().unwrap_or_default(),details,folders,inspection:google.inspection, control:google.control, vision:google.vision,web:google.web,productivity:google.productivity,calendar:google.calendar(),gemini});
                            view(Event::Busy{active:busy});
                            for (s,_) in manager.recent_tasks(16).into_iter().rev(){if let Some(t)=snapshot(&manager,s.id.as_str(),false){view(t)}}
                            if let Some((_,code))=dialog.0.take(){broker.decide(code,false);}
                        }
                        Some(Input::Dictate(request))=>{
                            if dictation.is_some() || speaking || manager.has_active() || pairing.is_some()
                                || dialog.0.is_some() || busy && guiding.is_none() || !request.allowed(guiding.is_some()){
                                request.reject();
                            }else{
                                dictation=Some(Box::pin(request.run(gemini_key.clone())));
                            }
                        }
                        Some(Input::Guide((mut start, done)))=>{
                            let chrome=start.chrome_act();
                            let routing=start.pilot.as_ref().is_some_and(|turn|turn.routing);
                            let guide=!chrome && !routing;
                            let blocked=if start.pilot.as_ref().is_some_and(|turn| !turn.compatible(start.mode) || dictation.is_some() || *start.stop.borrow()) {
                                Some("Finish dictation or reopen Pilot before inspecting.")
                            }else if !google.inspection || !details {
                                Some("Live guidance needs --allow-system-details and --allow-ui-inspection at launch.")
                            }else if broker.web_enabled(){
                                Some("Turn off public web in Tools before starting desktop guidance.")
                            }else if pairing.is_some(){
                                Some("Wait for Chrome pairing to finish, then reopen the guide.")
                            }else if busy || manager.has_active() || dialog.0.is_some(){
                                Some("Finish the active request before starting desktop guidance.")
                            }else if start.mode == guidance::Mode::Crop && !google.vision {
                                Some("Circle & explain needs --allow-window-vision at launch.")
                            }else if chrome && (!google.control || !broker.chrome().is_some_and(|c| c.connected())){
                                Some("Chrome needs desktop control and a paired extension. Connect Chrome in Settings first.")
                            }else if guide && !broker.begin_guidance(start.mode == guidance::Mode::Crop){
                                Some("Guidance unavailable. Wait for the current session to settle, then try again.")
                            }else{None};
                            if let Some(reason)=blocked{
                                // The initial request is queued before the guide enters the runtime.
                                if let Ok(guidance::Request(_,reply))=start.input.try_recv(){
                                    let _=reply.send(Err(reason.into()));
                                }
                                continue;
                            }
                            dictation=None;
                            let mode=start.mode;
                            let owner=start.ink;
                            let turn=start.pilot.clone();
                            let message=if routing {Foreground::PilotRoute(start)}else if chrome {Foreground::PilotChrome(start)}else{Foreground::Guide(start)};
                            if messages.try_send(message).is_err() {
                                if guide {broker.end_guidance(folders || google.google);}
                                continue;
                            }
                            pilot=turn;
                            retirement=done;
                            view(Event::GuideOwner(owner));
                            guiding=guide.then_some(mode);
                            busy=true;view(Event::Busy{active:true});
                        }
                        Some(Input::GuideDecision{id,allow,input})=>{
                            if let Some(turn)=&pilot && let Some(control)=&turn.chrome_pointer {
                                dialog.decide_mouse(&id,allow && !turn.stopped(),input,broker,control);
                            } else if guiding.is_some() && dialog.0.as_ref().is_some_and(|(_,code)|broker.guide_pending(*code))
                                && let Some(code)=dialog.take(&id){broker.decide_guide_at(code,allow,input);}
                        }
                        Some(Input::Decide{..}) if guiding.is_some() || pilot.as_ref().is_some_and(|turn|turn.chrome_pointer.is_some())=>{}
                        Some(Input::Decide{id,allow})=>{
                            let allow=allow && !pilot.as_ref().is_some_and(|turn|turn.stopped());
                            let accepted=dialog.decide(&id,allow,broker,&view);
                            view(Event::Decision { id, accepted, allow });
                            activity(&view,"permission",match (accepted,allow){(false,_)=>"Stale decision rejected",(true,true)=>"Access approved",(true,false)=>"Access denied"});
                        }
                        Some(Input::CancelGoogle {}) if connecting=>{stop.send_modify(|v|*v+=1);}
                        Some(Input::ConnectChrome { remember })=>{
                            if broker.web_enabled() {
                                view(Event::Error{message:"Turn off public web in Tools before pairing Chrome."});
                            }else if pairing.is_some() || broker.browser_enabled(){
                                chrome::Pairing::status(&pairing,broker,&view);
                            }else if busy || manager.has_active() || dialog.0.is_some(){
                                chrome::disconnected(&view,Some("Finish the current task before pairing."));
                            }else{
                                forget.send_modify(|v|*v+=1);
                                // Drop unconfirmed previews. Approved local runs never use Chrome.
                                if toolbox.schedules.dismiss_review(){
                                    view(toolbox.schedule_status(&config));
                                }
                                pairing=chrome::Pairing::begin(&view,remember);
                            }
                        }
                        Some(Input::DisconnectChrome {})=>{
                            let forgotten=chrome::forget();
                            pairing=None;
                            if let Some(pipe)=broker.chrome(){
                                if let Some(turn)=&pilot {turn.cancel();}
                                pipe.revoke();
                                manager.cancel_all();
                                if busy && scheduled.is_none(){stop.send_modify(|v|*v+=1);}
                                if busy || manager.has_active() || !broker.detach_chrome(folders || google.google){
                                    view(Event::Chrome{status:"disconnecting",code:None,error:None});
                                    continue;
                                }
                                forget.send_modify(|v|*v+=1);
                                view(Event::PublicWeb{enabled:false});
                            }
                            chrome::disconnected(&view,(!forgotten).then_some("Could not remove the reconnect key. Disconnect in the extension too."));
                        }
                        Some(Input::Toolbox{request:controls::Command::StopAutomation{}})=>{
                            view(toolbox.handle(&config,&actions,controls::Command::StopAutomation{}));
                        }
                        Some(Input::Cancel|Input::Revoke)=>{
                            if let Some(turn)=&pilot {turn.cancel();}
                            if toolbox.schedules.active(){
                                toolbox.schedules.clear();
                                view(toolbox.schedule_status(&config));
                            }
                            dictation=None;
                            if let Some((_,code))=dialog.0.take(){broker.decide(code,false);}
                            if !busy {let _=messages.try_send(Foreground::ClearReview);}
                            if let Some(control) = broker.gui_control() {control.cancel();}
                            if guiding.is_some() || broker.gui_ui_active() {broker.cancel_ui_turn();}
                            let cancelled_pairing = pairing.take().is_some();
                            if (cancelled_pairing || matches!(command,Some(Input::Revoke)))
                                && !chrome::forget() {
                                view(Event::Error{message:"Could not remove the reconnect key. Disconnect in the extension too."});
                            }
                            if cancelled_pairing {chrome::disconnected(&view,None);}
                            if matches!(command,Some(Input::Revoke)){
                                forget.send_modify(|v|*v+=1);
                                broker.revoke(None);
                                broker.desktop_web(false,folders || google.google);
                                view(Event::PublicWeb{enabled:false});activity(&view,"permission","Runtime access revoked");
                                view(Event::CalendarReads{session:false});
                            }
                            manager.cancel_all();
                            if busy && !speaking && scheduled.is_none(){stop.send_modify(|v|*v+=1);}
                            if speaking {let _=audio.try_send(crate::voice::Control::Stop);}
                        }
                        Some(Input::Hold(release)) if speaking && dialog.0.is_none() => {
                            if audio.try_send(crate::voice::Control::Hold(release)).is_err() {
                                view(Event::Error{message:"Voice is busy. Wait for Ready before holding the orb."});
                            }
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
                        Some(Input::QuickAsk{..}) if dictation.is_some()=>view(Event::QuickRejected),
                        Some(Input::Voice|Input::Video(_)|Input::Ask{..}|Input::Workflow{..}|Input::System|Input::Folder{..}) if dictation.is_some()=>view(Event::Error{message:"Finish or cancel dictation first."}),
                        Some(Input::QuickAsk{..}) if pairing.is_some() || broker.chrome().is_some_and(|p| !p.active())=>view(Event::QuickRejected),
                        Some(request) if pairing.is_some() || broker.chrome().is_some_and(|p| !p.active())=>view(request.rejected("Finish or cancel Chrome pairing in Settings.")),
                        Some(Input::Folder{..}) if !folders || !details=>view(Event::Error{message:"Folder review needs system details and folder metadata access at launch."}),
                        Some(Input::Voice|Input::Folder{..}) if broker.browser_enabled() && !broker.chrome().is_some_and(|c|c.connected())=>view(Event::Error{message:"Wait for Chrome to finish reconnecting."}),
                        Some(Input::QuickAsk{ref text,..}) if busy || text.trim().is_empty() || text.len()>16384 || manager.has_active()=>view(Event::QuickRejected),
                        Some(request) if busy=>view(request.rejected("Finish or cancel the current turn first.")),
                        Some(Input::Toolbox{request:controls::Command::Schedules{..}}) if !google.productivity=>
                            view(Event::Error{message:"Launch with productivity enabled to manage local schedules."}),
                        Some(Input::PublicWeb{enabled}) if google.web && !manager.has_active()=>{
                            if broker.desktop_web(enabled,folders || google.google) {
                                if enabled {forget.send_modify(|v|*v+=1);}
                                view(Event::PublicWeb{enabled});
                            }else{view(Event::Error{message:"Finish the current task, pairing or guide before enabling public web."});}
                        }
                        Some(Input::Notebook{..}) if broker.web_enabled()=>view(Event::Error{message:"Turn off public web in Tools before opening your notebook."}),
                        Some(Input::Notebook{request}) if !manager.has_active()=>{
                            busy=messages.try_send(Foreground::Notebook(request)).is_ok();
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::Workflow{text,pause}) if !manager.has_active() && !text.trim().is_empty() && text.len()<=16384=>{
                            busy=messages.try_send(Foreground::Prompt(text,Vec::new(),None,Some(pause),false)).is_ok();
                            view(Event::Busy{active:busy});
                        }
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
                        Some(action @ (Input::SetExaKey{..}|Input::ForgetExaKey{}))=>{
                            if let Some(keys)=&exa {
                                let message = match action {
                                    Input::SetExaKey{key,remember} => keys.set(key,remember),
                                    _ => keys.forget(),
                                };
                                match message {
                                    Ok(message) => view(Event::Exa{status:keys.status(config.web.search_provider),message:Some(message)}),
                                    Err(message) => view(Event::KeyError{provider:"exa",message}),
                                }
                            } else {
                                view(Event::Error{message:"Launch with --allow-web to set up Exa."});
                            }
                        }
                        Some(Input::SetGeminiKey{key,remember})=>{
                            if !key.valid(){
                                view(Event::KeyError{provider:"gemini",message:"Enter only the Gemini API key from Google AI Studio, without internal spaces."});
                            } else if remember && key.save().is_err() {
                                view(Event::KeyError{provider:"gemini",message:"Could not save the Gemini key. Check the Windows credential store and try again."});
                            } else {
                                gemini_key=(!remember).then(||Arc::new(key));
                                view(Event::GeminiConfigured{status:GeminiStatus::read(gemini_key.is_some())});
                            }
                        }
                        Some(Input::ForgetGeminiKey {})=>{
                            if crate::voice::GeminiKey::forget().is_ok(){
                                gemini_key=None;
                                view(Event::GeminiConfigured{status:GeminiStatus::read(false)});
                            }else{
                                view(Event::KeyError{provider:"gemini",message:"Could not remove the saved Gemini key. Close other sessions and try again."});
                            }
                        }
                        Some(input @ (Input::ConnectGoogle {} | Input::EnableGmail {})) if google.google && !manager.has_active()=>{
                            use crate::google::DesktopConsent;
                            let calendar=google.calendar();
                            let consent=match input {
                                Input::EnableGmail {} if calendar.can_enable_gmail => Some(DesktopConsent::GmailCompose),
                                Input::ConnectGoogle {} if calendar.action.is_some() => Some(DesktopConsent::Google),
                                _ => None,
                            };
                            if consent.is_some_and(|c| messages.try_send(Foreground::ConnectGoogle(c)).is_ok()){
                                busy=true;
                                connecting=true;
                                view(Event::Calendar{calendar,connecting:true,error:None});
                                view(Event::Busy{active:true});
                            }else{
                                view(Event::Calendar{calendar,connecting:false,error:None});
                            }
                        }
                        Some(Input::ConnectGoogle {} | Input::EnableGmail {}) if google.google=>view(Event::Error{message:"Finish the current task before signing in."}),
                        #[cfg(debug_assertions)]
                        Some(Input::Sample) if shell::profiling()=>{
                            let _=actions.submit_workflow(&mut actions.begin_turn(),worker::demo());
                        }
                        Some(Input::Ask{ref text,ref images}) if (text.trim().is_empty()&&images.is_empty())||text.len()>16384=>view(Event::Error{message:"Enter a message up to 16 KiB or attach an image."}),
                        Some(Input::Video(recording))=>{
                            if manager.has_active() || messages.try_send(Foreground::Video(recording,gemini_key.clone())).is_err(){
                                view(Event::Error{message:"Finish the current task before sharing a recording."});
                                view(Event::Busy{active:false});
                            }else{
                                busy=true;
                                view(Event::Busy{active:true});
                            }
                        }
                        Some(Input::Ask{..}|Input::QuickAsk{..}|Input::Voice)=>{
                            let mut quick=None;
                            let message=match command{
                                Some(Input::Ask{text,images})=>{google.desktop_status(&view,blocked);Foreground::Prompt(text,images,None,None,true)}
                                Some(Input::QuickAsk{text,previous})=>{
                                    quick=Some((text.clone(),latest()));
                                    Foreground::Prompt(text,Vec::new(),previous,None,false)
                                }
                                _=>Foreground::Voice(gemini_key.clone())
                            };
                            speaking=matches!(message,Foreground::Voice(_));
                            busy=messages.try_send(message).is_ok();
                            if let Some((text,before))=quick {
                                if busy {
                                    quick_prior=Some(before);
                                    view(Event::QuickSent{text});
                                } else {view(Event::QuickRejected);}
                            }
                            view(Event::Busy{active:busy});
                        }
                        Some(Input::System|Input::Folder{..}) if details=>{
                            let plan=match command{
                                Some(Input::System)=>Ok(worker::system_demo()),
                                Some(Input::Folder{path}) if path.len()<=1024=>worker::folder_plan(&path,true),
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
            if let Some(turn) = pilot {
                turn.cancel();
            }
            drop(dictation);
            if let Some(control) = broker.gui_control() {
                control.cancel();
                broker.cancel_ui_turn();
            }
            manager.shutdown();
            toolbox.schedules.clear();
            if let Some(task) = scheduled {
                let _ = task.await;
            } else if busy {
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
