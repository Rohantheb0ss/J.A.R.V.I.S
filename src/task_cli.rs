mod console;

use crate::{
    config::Config,
    error::{Error, Result},
    interrupts,
    task::{
        Executors, ModelPreferences, RequestError, SubmitTask, TaskContext, TaskEvent,
        TaskEventKind, TaskId, TaskManager, TaskPermissions, TaskProvider, TaskState, TaskStatus,
    },
    terminal::safe_text,
};
use clap::{Args, Subcommand};
use std::{
    collections::VecDeque,
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};
use tokio::sync::broadcast;

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Run one isolated read-only task
    Run(RunArgs),
}

#[derive(Args)]
pub(crate) struct RunArgs {
    instruction: String,
    /// Choose the execution provider
    #[arg(long, value_enum, default_value = "chatgpt")]
    provider: TaskProvider,
    /// Grant ChatGPT one file or attach a UTF-8 project file to Codex
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
    /// Authorize a local directory for native ChatGPT. Repeat for additional grants.
    #[cfg(windows)]
    #[arg(long, value_name = "PATH")]
    allow_dir: Vec<PathBuf>,
    /// Authorize a local file for native ChatGPT. Repeat for additional grants.
    #[cfg(windows)]
    #[arg(long, value_name = "PATH")]
    allow_file: Vec<PathBuf>,
    #[cfg(windows)]
    #[command(flatten)]
    inspection: crate::agent::InspectionOptions,
    /// Select an available model for this task
    #[arg(long)]
    model: Option<String>,
    /// Select reasoning effort for this task, or "default"
    #[arg(long)]
    reasoning_effort: Option<String>,
}

impl RunArgs {
    fn request(self) -> Result<SubmitTask> {
        let context = match self.provider {
            TaskProvider::Codex => {
                #[cfg(windows)]
                if !self.allow_dir.is_empty()
                    || !self.allow_file.is_empty()
                    || self.inspection.access().detailed()
                {
                    return Err(Error::Setup("Use --file to pass reference text to Codex. Native filesystem and Windows inspection grants require ChatGPT.".into()));
                }
                match self.file.as_deref() {
                    Some(file) => TaskContext::CodexAttachment(project_attachment(file)?),
                    None => TaskContext::None,
                }
            }
            #[cfg(windows)]
            TaskProvider::ChatGpt => {
                let mut files = self.allow_file;
                files.extend(self.file);
                if self.allow_dir.is_empty() && files.is_empty() {
                    TaskContext::None
                } else {
                    TaskContext::NativeFiles(crate::agent::file_grants(&self.allow_dir, &files)?)
                }
            }
            #[cfg(not(windows))]
            TaskProvider::ChatGpt => TaskContext::None,
        };
        Ok(SubmitTask {
            instruction: self.instruction,
            provider: self.provider,
            preferences: ModelPreferences {
                model: self.model,
                effort: self.reasoning_effort,
            },
            context,
            #[cfg(windows)]
            windows_access: self.inspection.access(),
            #[cfg(windows)]
            desktop: Default::default(),
            #[cfg(windows)]
            permanent_deletion: false,
        })
    }
}

#[derive(Args, Default)]
pub(crate) struct InteractiveOptions {
    /// Override the native ChatGPT model for this assistant session
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) native_model: Option<String>,
    /// Override native ChatGPT reasoning for this assistant session
    #[cfg(windows)]
    #[arg(long, value_parser = ["none", "minimal", "low", "medium", "high", "xhigh", "max"])]
    pub(crate) native_reasoning_effort: Option<String>,
    /// Enable persistent local memory for this session
    #[cfg(windows)]
    #[arg(long, conflicts_with = "private")]
    pub(crate) memory: bool,
    /// Skip persistent memory reads and writes for this session
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) private: bool,
    /// Enable locally approved public web search and webpage reads in typed conversations
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_web: bool,
    /// Enable locally approved Gmail and Calendar reads in typed conversations
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_google: bool,
    /// Offer locally confirmed Workspace actions with separately consented Google scopes
    #[cfg(windows)]
    #[arg(long, requires = "allow_google")]
    pub(crate) allow_google_writes: bool,
    /// Allow approved local goal summaries and disabled reminder proposals alongside Workspace
    #[cfg(windows)]
    #[arg(long, requires = "allow_google", conflicts_with = "private")]
    pub(crate) allow_productivity: bool,
    /// Enable read-only application UI inspection with local approval for each selected window
    #[cfg(windows)]
    #[arg(long, requires = "allow_system_details", conflicts_with_all = ["experimental_computer_use", "experimental_browser", "experimental_file_changes", "allow_desktop_control", "allow_app_launch", "allow_window_management", "allow_audio_control"])]
    pub(crate) allow_ui_inspection: bool,
    /// Allow individually confirmed native control actions in the inspected window
    #[cfg(windows)]
    #[arg(long, requires = "allow_ui_inspection")]
    pub(crate) allow_ui_control: bool,
    /// Allow separate one-time approvals for window capture and image transmission to ChatGPT
    #[cfg(windows)]
    #[arg(long, requires = "allow_ui_inspection")]
    pub(crate) allow_window_vision: bool,
    /// Wait 1–5 seconds after local capture approval to let you open a menu manually
    #[cfg(windows)]
    #[arg(long, requires = "allow_window_vision", value_parser = clap::value_parser!(u8).range(1..=5))]
    pub(crate) window_capture_delay: Option<u8>,
    /// Enable bounded UI Automation and local capture in the disposable practice window
    #[cfg(windows)]
    #[arg(long, conflicts_with_all = ["experimental_browser", "experimental_file_changes", "allow_dir", "allow_file", "allow_desktop_control", "allow_app_launch", "allow_window_management", "allow_audio_control"])]
    pub(crate) experimental_computer_use: bool,
    /// Enable isolated Chrome research and disposable fixture interaction
    #[cfg(windows)]
    #[arg(long, conflicts_with_all = ["experimental_file_changes", "allow_dir", "allow_file", "allow_desktop_control", "allow_app_launch", "allow_window_management", "allow_audio_control"])]
    pub(crate) experimental_browser: bool,
    /// Pair the J.A.R.V.I.S. extension with this console for existing Chrome tabs
    #[cfg(windows)]
    #[arg(long, conflicts_with_all=["experimental_browser","experimental_file_changes","experimental_computer_use","allow_dir","allow_file","allow_desktop_control","allow_app_launch","allow_window_management","allow_audio_control","allow_ui_inspection","allow_google","allow_web"])]
    pub(crate) chrome_session: bool,
    /// Run isolated Chrome without showing a window
    #[cfg(windows)]
    #[arg(long, requires = "experimental_browser")]
    pub(crate) browser_headless: bool,
    /// Enable experimental, separately approved filesystem actions in this typed console
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) experimental_file_changes: bool,
    /// Enable explicit /permanent-task requests, each with exact batch approval
    #[cfg(windows)]
    #[arg(long, requires = "experimental_file_changes")]
    pub(crate) allow_permanent_deletion: bool,
    #[cfg(windows)]
    #[command(flatten)]
    pub(crate) inspection: crate::agent::InspectionOptions,
    /// Authorize a directory for typed native ChatGPT tasks in this session
    #[cfg(windows)]
    #[arg(long, value_name = "PATH")]
    pub(crate) allow_dir: Vec<PathBuf>,
    /// Authorize a file for typed native ChatGPT tasks in this session
    #[cfg(windows)]
    #[arg(long, value_name = "PATH")]
    pub(crate) allow_file: Vec<PathBuf>,
    /// Grant typed application activation, window management and playback audio control
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_desktop_control: bool,
    /// Allow registered application activation with action-specific approval
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_app_launch: bool,
    /// Allow actions on validated windows from this desktop
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_window_management: bool,
    /// Allow changes to the default multimedia playback volume and mute
    #[cfg(windows)]
    #[arg(long)]
    pub(crate) allow_audio_control: bool,
}

#[cfg(windows)]
impl InteractiveOptions {
    fn apply_native_override(&self, config: &mut Config) {
        if let Some(model) = &self.native_model {
            config.chatgpt.model = Some(model.clone());
        }
        if let Some(effort) = &self.native_reasoning_effort {
            config.chatgpt.reasoning_effort = Some(effort.clone());
        }
    }

    fn native_startup(&self, config: &Config) -> String {
        let model = config
            .chatgpt
            .model
            .as_deref()
            .unwrap_or(crate::config::NATIVE_MODEL);
        let effort = config
            .chatgpt
            .reasoning_effort
            .as_deref()
            .unwrap_or(crate::config::NATIVE_EFFORT);
        let source = if self.native_model.is_some() || self.native_reasoning_effort.is_some() {
            "Explicit session override"
        } else {
            "Saved configuration"
        };
        format!(
            "Native ChatGPT: {} | Reasoning: {} | Source: {source}",
            safe_text(model).replace(['\n', '\t'], " "),
            safe_text(effort)
        )
    }
}

pub(crate) async fn run(
    command: Option<Command>,
    config: Config,
    options: InteractiveOptions,
) -> Result<()> {
    #[cfg(windows)]
    let config = {
        let mut config = config;
        options.apply_native_override(&mut config);
        config.skills.enabled &= !options.private;
        config
    };
    let request = command
        .map(|Command::Run(args)| args.request())
        .transpose()?;
    #[cfg(windows)]
    let files = crate::interaction::Files::load(false, &options.allow_dir, &options.allow_file)?;
    let (manager, worker) = TaskManager::new();
    #[cfg(windows)]
    {
        let mut memory = config.memory.clone();
        memory.enabled = (memory.enabled || options.memory) && !options.private;
        manager.configure_memory(&memory);
    }
    let executors = Executors::new(config.clone());
    let frontend = async move {
        let result = match request {
            Some(work) => one_task(&manager, work).await,
            None => {
                interactive(
                    &manager,
                    &options,
                    &config,
                    #[cfg(windows)]
                    &files,
                )
                .await
            }
        };
        manager.shutdown();
        result
    };
    let (result, ()) = tokio::join!(frontend, worker.run(executors));
    result
}

pub(crate) async fn one_task(manager: &TaskManager, work: SubmitTask) -> Result<()> {
    let mut events = manager.subscribe();
    let mut signal = interrupts();
    let id = submit(manager, work).map_err(request_error)?;
    loop {
        while let Ok(event) = events.try_recv() {
            print_one_event(event);
        }
        let status = manager
            .get_task_status(Some(id.as_str()))
            .map_err(request_error)?;
        if status.state.terminal() {
            eprintln!("[{id}] {:?}", status.state);
            print_selection(&status);
            if let Some(usage) = status.usage {
                eprintln!("Usage: {usage}.");
            }
            return match status.state {
                TaskState::Completed => print_result(manager, Some(id.as_str())),
                TaskState::Partial => {
                    print_result(manager, Some(id.as_str()))?;
                    Err(Error::Setup(
                        "Task partially completed. Check the verified steps.".into(),
                    ))
                }
                TaskState::Cancelled => Err(Error::Cancelled),
                TaskState::Failed => {
                    let failure = status.error.expect("failed task has an error");
                    Err(Error::Setup(format!(
                        "{:?}. {}",
                        failure.kind, failure.message
                    )))
                }
                _ => unreachable!(),
            };
        }
        tokio::select! {
            biased;
            _ = signal.changed() => {
                let state = manager.cancel_task(Some(id.as_str())).map_err(request_error)?;
                if state == TaskState::Cancelling {
                    eprintln!("Cancelling {id}. Waiting for {} to stop.", status.provider);
                }
            }
            event = events.recv() => {
                if let Ok(event) = event {
                    print_one_event(event);
                }
            }
        }
    }
}

fn print_one_event(event: TaskEvent) {
    match event.kind {
        TaskEventKind::State(state) if !state.terminal() => eprintln!("[{}] {state:?}", event.id),
        TaskEventKind::Progress(progress) => eprintln!("[{}] {progress}", event.id),
        _ => {}
    }
}

pub(crate) async fn interactive(
    manager: &TaskManager,
    options: &InteractiveOptions,
    config: &Config,
    #[cfg(windows)] files: &crate::interaction::Files,
) -> Result<()> {
    #[cfg(not(windows))]
    let _ = (options, config);
    #[cfg(windows)]
    let desktop = crate::agent::DesktopGrant::typed(
        options.allow_desktop_control || options.allow_app_launch,
        options.allow_desktop_control || options.allow_window_management,
        options.allow_desktop_control || options.allow_audio_control,
    );
    #[cfg(windows)]
    let mut approvals = ApprovalInputs::new(&desktop, manager.permissions());
    #[cfg(windows)]
    let actions = crate::interaction::Actions {
        manager,
        files: Some(files),
        config: Some(config),
        windows_access: options.inspection.access(),
        desktop: desktop.clone(),
    };
    #[cfg(windows)]
    let mut conversation = crate::conversation::Session::new(config);
    #[cfg(windows)]
    eprintln!("{}", options.native_startup(config));
    #[cfg(windows)]
    if options.allow_productivity && !options.private {
        conversation.allow_productivity();
    }
    #[cfg(windows)]
    let mut clear_memory = crate::memory::Clear::default();
    let mut events = manager.subscribe();
    let mut signal = interrupts();
    let mut console = console::Console::new();
    #[cfg(windows)]
    if console.is_local() {
        approvals.notifier = crate::notifications::Notifier::start(config.notifications);
    }
    #[cfg(windows)]
    if desktop.enabled() && !console.is_local() {
        return Err(Error::Setup(
            "Desktop control requires an interactive Windows terminal.".into(),
        ));
    }
    #[cfg(windows)]
    if options.allow_ui_inspection
        && (!console.is_local() || !std::io::IsTerminal::is_terminal(&std::io::stderr()))
    {
        return Err(Error::Setup("Application UI inspection requires a local interactive Windows terminal without redirected stderr.".into()));
    }
    #[cfg(windows)]
    if console.is_local() {
        manager.permissions().enable();
        manager.permissions().enable_recycle_bin();
        if options.allow_ui_inspection {
            manager.permissions().enable_application_ui();
            if options.allow_window_vision {
                manager.permissions().enable_window_vision();
                eprintln!(
                    "Window vision. Approve capture and transmission separately. Never select private, authentication or credential windows. Use /cancel or /revoke-all to stop."
                );
            }
            if options.allow_ui_control {
                manager.permissions().enable_ui_control();
                eprintln!(
                    "Native desktop interaction enabled. Check each exact preview before approving. Never enter credentials. An action already sent cannot be undone by revoking access."
                );
            }
            conversation
                .allow_application_ui(options.inspection.access(), options.window_capture_delay);
            eprintln!(
                "Windows inspection may send app metadata and locally approved control labels to authenticated ChatGPT. Use /revoke-all to withdraw approvals."
            );
        }
        if options.allow_web {
            manager.permissions().enable_web();
        }
        if options.allow_google {
            manager.permissions().enable_google();
            if options.allow_google_writes {
                if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
                    return Err(Error::Setup(
                        "Google write previews require a local terminal without redirected stderr."
                            .into(),
                    ));
                }
                manager.permissions().enable_google_writes();
            }
            if !options.private
                && !options.experimental_browser
                && !options.experimental_computer_use
                && !manager.permissions().enable_workspace_daily()
            {
                eprintln!(
                    "Workspace daily access is unavailable. Ask-every-time and session policies are available."
                );
            }
        }
        if options.experimental_computer_use {
            manager.permissions().enable_visual();
        }
        if options.chrome_session {
            if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
                return Err(Error::Setup(
                    "Chrome pairing requires a local terminal.".into(),
                ));
            }
            let (connection, key) =
                crate::agent::browser::live::Connection::new().ok_or_else(|| {
                    Error::Setup("Could not create a local Chrome pairing pipe.".into())
                })?;
            if !manager.permissions().attach_chrome(connection) {
                return Err(Error::Setup(
                    "Chrome pairing unavailable or already active.".into(),
                ));
            }
            eprintln!(
                "Enter this private code only in the J.A.R.V.I.S. Chrome extension\n{key}\nUse /revoke-all to end this pairing. Approved tab metadata and visible content may reach ChatGPT."
            );
        }
        if options.experimental_browser {
            manager.permissions().enable_browser();
            manager
                .permissions()
                .browser_session()
                .lock()
                .unwrap()
                .headless = options.browser_headless;
        }
        if options.experimental_file_changes {
            manager.permissions().enable_mutations();
        }
        if !options.experimental_browser
            && !options.chrome_session
            && !options.experimental_computer_use
            && let Err(reason) = manager.permissions().enable_daily()
        {
            eprintln!(
                "Daily filesystem access is unavailable. {reason} Session approvals remain available."
            );
        }
    } else if options.allow_google {
        return Err(Error::Setup(
            "Google Workspace access requires an interactive Windows terminal.".into(),
        ));
    } else if options.allow_web {
        return Err(Error::Setup(
            "Public web access requires an interactive Windows terminal.".into(),
        ));
    } else if options.experimental_file_changes
        || options.chrome_session
        || options.experimental_browser
        || options.experimental_computer_use
    {
        return Err(Error::Setup(
            "Experimental tool modes require an interactive Windows terminal.".into(),
        ));
    }
    let mut announced = Announcements::default();
    let mut exiting = false;
    #[cfg(windows)]
    let mut paste: Option<Paste> = None;
    #[cfg(windows)]
    println!("J.A.R.V.I.S. Type a message, or use /help for shortcuts.");
    #[cfg(not(windows))]
    println!("J.A.R.V.I.S. task assistant. Use /help for commands.");
    console.prompt()?;
    loop {
        if exiting && !manager.has_active() {
            while let Ok(event) = events.try_recv() {
                show_event(manager, event, &mut announced)?;
            }
            return Ok(());
        }
        #[cfg(windows)]
        let approval = approvals.next();
        #[cfg(not(windows))]
        let approval = std::future::pending::<()>();
        tokio::select! {
            biased;
            _ = signal.changed() => {
                console.hide_prompt()?;
                #[cfg(windows)]
                if let Some(buffer) = &mut paste {
                    buffer.text.clear();
                    buffer.discard = true;
                    println!("Paste discarded. Enter {} to leave paste mode.", buffer.send);
                    console.prompt()?;
                    continue;
                }
                #[cfg(windows)]
                if manager.permissions().cancel_local() {
                    eprintln!("Local access request cancelled.");
                    console.set_approval(None);
                    console.prompt()?;
                    continue;
                }
                #[cfg(windows)]
                if clear_memory.cancel() && !manager.has_active() {
                    println!("Memory clear cancelled.");
                    console.prompt()?;
                    continue;
                }
                if !manager.cancel_all() {
                    return Ok(());
                }
                eprintln!("Cancellation requested.");
                if !exiting {
                    console.prompt()?;
                }
            }
            notice = approval => {
                console.hide_prompt()?;
                #[cfg(windows)]
                {
                    let code = notice.code;
                    let shorthand = if clear_memory.active() { None } else { approvals.shorthand() };
                    print_approval_with(notice, || console.set_approval(shorthand));
                    approvals.notify_presented(code);
                    if shorthand.is_some() {
                        eprintln!("Or type Y to approve or N to deny, then press Enter.");
                    }
                }
                #[cfg(not(windows))]
                let _ = notice;
                if !exiting {
                    console.prompt()?;
                }
            }
            line = console.line(), if !exiting => {
                let line = match line {
                    None => {
                        exiting = true;
                        manager.shutdown();
                        continue;
                    }
                    Some(Err(error)) if error.kind() == io::ErrorKind::InvalidInput => {
                        eprintln!("{error}");
                        console.prompt()?;
                        continue;
                    }
                    Some(line) => line?,
                };
                #[cfg(windows)]
                let (line, pasted) = if let Some(buffer) = &mut paste {
                    if line == buffer.send {
                        let completed = paste.take().expect("active paste");
                        if completed.discard || completed.text.trim().is_empty() {
                            println!("No pasted message submitted.");
                            console.prompt()?;
                            continue;
                        }
                        (completed.text, true)
                    } else {
                        if buffer.append(&line) {
                            println!("Paste limit exceeded. Enter {} to discard it.", buffer.send);
                        }
                        console.prompt()?;
                        continue;
                    }
                } else {
                    (line, false)
                };
                #[cfg(not(windows))]
                let pasted = false;
                let line = line.trim();
                #[cfg(windows)]
                if !pasted && console.is_local() && matches!(line.to_ascii_lowercase().as_str(), "y" | "n")
                    && (console.line_approval().is_some() || approvals.shorthand().is_some())
                {
                    let allow = line.eq_ignore_ascii_case("y");
                    if !clear_memory.active()
                        && let Some(code) = console.line_approval().filter(|code| Some(*code) == approvals.shorthand())
                        && (manager.permissions().decide(code, allow) || desktop.decide(code, allow))
                    {
                        eprintln!("Local decision recorded.");
                    } else {
                        eprintln!("This reply was not bound to the current prompt. Use its displayed approval code.");
                    }
                    console.set_approval(None);
                    console.prompt()?;
                    continue;
                }
                #[cfg(windows)]
                let stop_all = || {
                    manager.cancel_all();
                    if !options.private && let Err(error) = crate::automation::stop(config) {
                        eprintln!("{}",safe_text(&error.to_string()));
                    }
                };
                if !pasted && line.starts_with('/') {
                    let (command, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                    let arg = arg.trim();
                    let id = (!arg.is_empty()).then_some(arg);
                    match command {
                        "/help" => {
                            println!("/task <instruction>   /permanent-task <instruction>   /codex <instruction>   /status [ID]   /result [ID]   /cancel [ID]   /approve CODE   /deny CODE   /access   /permissions [json]   /revoke ID   /revoke-all   /notifications   /memory   /paste   /exit");
                            #[cfg(windows)]
                            println!("/worker-demo   /worker-system-demo   /worker-folder-summary   /worker-checkpoint   /goal-run ID   /automation-inbox   /stop-all   /workspace-access");
                        }
                        #[cfg(windows)]
                        "/goal-run" | "/automation-inbox" | "/stop-all" if console.is_local() => {
                            let result = if options.private {
                                if command == "/stop-all" {
                                    manager.cancel_all();
                                }
                                Err(Error::Setup("Private sessions do not open or update persistent automation state.".into()))
                            } else {
                                match command {
                                    "/goal-run" => arg.parse().map_err(|_| Error::Setup("Use /goal-run ID for an approved goal.".into()))
                                        .and_then(|id| crate::automation::enqueue(config, manager, id))
                                        .map(|id| println!("Goal queued as {id}.")),
                                    "/automation-inbox" if arg.is_empty() => crate::automation::inbox(config, false),
                                    "/automation-inbox" => Err(Error::Setup("Use /automation-inbox without arguments.".into())),
                                    _ => {
                                        manager.cancel_all();
                                        manager.permissions().revoke(None);
                                        crate::automation::stop(config)
                                    }
                                }
                            };
                            if let Err(error) = result { eprintln!("{error}"); }
                        }
                        #[cfg(windows)]
                        "/paste" if console.is_local() && arg.is_empty() => {
                            if let Some(bytes) = crate::permissions::random::<8>() {
                                let send = format!("/send {:016x}", u64::from_ne_bytes(bytes));
                                println!("Paste up to 16 KiB, then enter {send} on a separate line. Ctrl+C discards the paste.");
                                paste = Some(Paste { send, text: String::new(), discard: false });
                            } else {
                                eprintln!("Could not create a paste boundary.");
                            }
                        }
                        #[cfg(windows)]
                        "/memory" if console.is_local() => {
                            clear_memory.command(manager.memory(), arg).await;
                            if clear_memory.active() {
                                console.set_approval(None);
                            }
                            if arg.starts_with("forget ") {
                                conversation.clear_history();
                            }
                        }
                        #[cfg(windows)]
                        "/access" if console.is_local() => local_access(manager.permissions(), arg),
                        #[cfg(windows)]
                        "/notifications" if console.is_local() => approvals.notifier.configure(arg),
                        #[cfg(windows)]
                        "/workspace-access" if console.is_local() => {
                            let permissions = manager.permissions();
                            let apply = async {
                                tokio::select! {
                                    biased;
                                    _ = signal.changed() => Err(Error::Cancelled),
                                    result = crate::google::local_policy(permissions, arg, options.allow_productivity) => result,
                                }
                            };
                            let notifier = approvals.notifier.clone();
                            let (result, deferred) = with_task_progress(apply, &mut events, &mut approvals,
                                Some((&mut console, permissions)), stop_all, |event| {
                                    notify_task(&notifier,manager,&event);
                                    print_one_event(event);
                                }).await;
                            console.set_approval(None);
                            match result {
                                Ok(status) => println!("Workspace policies\n{status:#}"),
                                Err(error) => eprintln!("{}", safe_text(&error.to_string())),
                            }
                            if !deferred.finished.is_empty() || deferred.lagged {
                                observe_pending_results(manager, &mut announced, &mut conversation)?;
                            }
                        }
                        #[cfg(windows)]
                        "/approve" | "/deny" if console.is_local() => {
                            let allow = command == "/approve";
                            if arg.parse::<u64>().is_err() {
                                eprintln!("Usage: {command} CODE. Use the code shown in the local approval prompt.");
                            } else if let Ok(code) = arg.parse() {
                                if clear_memory.decide(manager.memory(), code, allow).await {
                                    if allow { conversation.clear_history(); }
                                } else if manager.permissions().decide(code, allow) || desktop.decide(code, allow) {
                                    eprintln!("Local decision recorded.");
                                } else {
                                    eprintln!("No pending approval matches that code.");
                                }
                            } else {
                                eprintln!("No pending approval matches that code.");
                            }
                            console.set_approval(if clear_memory.active() { None } else { approvals.shorthand() });
                        }
                        #[cfg(windows)]
                        "/permissions" | "/revoke" | "/revoke-all" if console.is_local() => {
                            if command == "/revoke-all" && arg.is_empty() {
                                manager.permissions().enable_workspace_daily();
                            }
                            manage_permissions(manager.permissions(), command, arg);
                            if command == "/permissions" {
                                if let Some(grants) = &files.local_files {
                                    println!("Launch-time file grants: {}", grants.describe());
                                }
                                println!("Launch-time desktop: {}", desktop.model_permissions());
                                println!("Launch-time Windows inspection: {}", options.inspection.access().model_permissions());
                            }
                        }
                        "/status" => match manager.get_task_status(id) {
                            Ok(status) => print_status(&status),
                            Err(error) => eprintln!("{error}"),
                        },
                        "/result" => {
                            if let Err(error) = print_result(manager, id) {
                                eprintln!("{error}");
                            } else if let (Ok(status), Ok(Some(result))) = (
                                manager.get_task_status(id), manager.get_task_result(id)
                            ) {
                                announced.remember(&status.id);
                                #[cfg(windows)]
                                conversation.observe_result(&status, &result.text);
                                #[cfg(not(windows))]
                                let _ = result;
                            }
                        }
                        "/cancel" => cancel(manager, id),
                        #[cfg(windows)]
                        "/worker-checkpoint" if options.private || !console.is_local() => {
                            eprintln!("Worker checkpoints require a local console outside private mode.");
                        }
                        #[cfg(windows)]
                        "/worker-folder-summary" if !console.is_local() => {
                            eprintln!("Folder summaries require local metadata approval in an interactive console.");
                        }
                        #[cfg(windows)]
                        "/worker-checkpoint" if matches!(arg, "arm" | "arm-pause" | "disarm") => {
                            let pause = match arg {
                                "arm" => Some(false),
                                "arm-pause" => Some(true),
                                _ => None,
                            };
                            conversation.arm_workflow_checkpoint(pause);
                            match pause {
                                Some(true) => println!("The next typed conversation turn can save one workflow and pause after its first verified step if more steps remain."),
                                Some(false) => println!("The next typed conversation turn can save one validated workflow."),
                                None => println!("Workflow checkpoint arming cleared."),
                            }
                        }
                        #[cfg(windows)]
                        "/worker-checkpoint" | "/worker-folder-summary" => {
                            use crate::agent::worker::{checkpoint, folder_plan};
                            use checkpoint::Command;
                            let request = if command == "/worker-folder-summary" {
                                folder_plan(arg, options.private).map(Command::Submit)
                            } else {
                                checkpoint::command(arg)
                            };
                            match request {
                                Ok(Command::Show(summary)) => println!("{summary}"),
                                Ok(Command::Submit(plan)) => {
                                    let windows_access = if options.inspection.access().detailed() {
                                        crate::agent::WindowsAccess::Detailed
                                    } else {
                                        crate::agent::WindowsAccess::Basic
                                    };
                                    if let Err(error) = submit(manager, SubmitTask {
                                        instruction: plan.objective().into(),
                                        context: TaskContext::Worker(plan),
                                        windows_access,
                                        ..Default::default()
                                    }) {
                                        eprintln!("{error}");
                                    }
                                }
                                Err(error) => eprintln!("{error}"),
                            }
                        }
                        #[cfg(windows)]
                        "/worker-demo" | "/worker-system-demo" if arg.is_empty() => {
                            let (plan, windows_access) = if command == "/worker-system-demo" {
                                let access = if options.inspection.access().detailed() {
                                    crate::agent::WindowsAccess::Detailed
                                } else {
                                    crate::agent::WindowsAccess::Basic
                                };
                                (crate::agent::worker::system_demo(), access)
                            } else {
                                (crate::agent::worker::demo(), crate::agent::WindowsAccess::Basic)
                            };
                            if let Err(error) = submit(manager, SubmitTask {
                                instruction: plan.objective().into(),
                                context: TaskContext::Worker(plan),
                                windows_access,
                                ..Default::default()
                            }) {
                                eprintln!("{error}");
                            }
                        }
                        #[cfg(windows)]
                        "/worker-demo" | "/worker-system-demo" => eprintln!("Use {command} without arguments."),
                        "/exit" => {
                            exiting = true;
                            manager.shutdown();
                        }
                        #[cfg(windows)]
                        "/permanent-task" if !console.is_local() || !options.allow_permanent_deletion => {
                            eprintln!("Permanent deletion requires a local console and --allow-permanent-deletion.");
                        }
                        "/task" | "/codex" | "/permanent-task" => {
                            let provider = if command == "/codex" { TaskProvider::Codex } else { TaskProvider::default() };
                            let work = SubmitTask {
                                instruction: arg.into(),
                                provider,
                                #[cfg(windows)]
                                windows_access: if provider == TaskProvider::ChatGpt { options.inspection.access() } else { Default::default() },
                                #[cfg(windows)]
                                desktop: if provider == TaskProvider::ChatGpt { desktop.clone() } else { Default::default() },
                                #[cfg(windows)]
                                permanent_deletion: command == "/permanent-task",
                                #[cfg(windows)]
                                context: if provider == TaskProvider::ChatGpt {
                                    files.local_files.clone().map(TaskContext::NativeFiles).unwrap_or_default()
                                } else { Default::default() },
                                ..Default::default()
                            };
                            match submit(manager, work) {
                                Ok(id) => {
                                    #[cfg(windows)]
                                    if let Ok(status) = manager.get_task_status(Some(id.as_str())) {
                                        conversation.observe_action(&status, arg);
                                    }
                                    #[cfg(not(windows))]
                                    let _ = id;
                                }
                                Err(error) => eprintln!("{error}"),
                            }
                        }
                        _ => eprintln!("Unknown shortcut. Use /help for the available shortcuts."),
                    }
                } else if !line.is_empty() {
                    #[cfg(windows)]
                    {
                    let notifier = approvals.notifier.clone();
                    let (answer, pending_results) = with_task_progress(
                        conversation.reply(config, &actions, line, !pasted, &mut signal),
                        &mut events,
                        &mut approvals,
                        Some((&mut console, manager.permissions())),
                        stop_all,
                        |event| {
                            notify_task(&notifier,manager,&event);
                            if let TaskEventKind::State(state) = event.kind && state.terminal() {
                                print_terminal_state(&event.id, state);
                            } else {
                                print_one_event(event);
                            }
                        },
                    ).await;
                    console.set_approval(approvals.shorthand());
                    match answer {
                        Ok(answer) => {
                            println!("{}", safe_text(&answer.text));
                            for id in answer.retrieved {
                                announced.remember(&id);
                                if let (Ok(status), Ok(Some(result))) = (
                                    manager.get_task_status(Some(id.as_str())),
                                    manager.get_task_result(Some(id.as_str())),
                                ) {
                                    conversation.observe_result(&status, &result.text);
                                }
                            }
                            eprintln!("Conversation usage in tokens | {}", answer.usage.summary());
                        }
                        Err(Error::Cancelled) => eprintln!("Conversation interrupted."),
                        Err(error) => eprintln!("{}", safe_text(&error.to_string())),
                    }
                    for event in pending_results.finished {
                        if let Ok(status) = manager.get_task_status(Some(event.id.as_str()))
                            && let Some(text) = announce(manager, &status, &mut announced)?
                        {
                            conversation.observe_result(&status, &text);
                        }
                    }
                    if pending_results.lagged {
                        observe_pending_results(manager, &mut announced, &mut conversation)?;
                    }
                    }
                    #[cfg(not(windows))]
                    eprintln!("Plain-text conversation uses native ChatGPT on Windows. Use /help for task shortcuts.");
                }
                if !exiting {
                    console.prompt()?;
                }
            }
            event = events.recv() => match event {
                Ok(TaskEvent { kind: TaskEventKind::Output(preview), .. }) => drop(preview),
                Ok(event) => {
                    console.hide_prompt()?;
                    #[cfg(windows)]
                    notify_task(&approvals.notifier,manager,&event);
                    if let Some((status, text)) = show_event(manager, event, &mut announced)? {
                        #[cfg(windows)]
                        conversation.observe_result(&status, &text);
                        #[cfg(not(windows))]
                        let _ = (status, text);
                    }
                    if !exiting {
                        console.prompt()?;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    console.hide_prompt()?;
                    eprintln!("Some task progress was skipped.");
                    #[cfg(windows)]
                    observe_pending_results(manager, &mut announced, &mut conversation)?;
                    if !exiting {
                        console.prompt()?;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            }
        }
    }
}

#[cfg(windows)]
struct Paste {
    send: String,
    text: String,
    discard: bool,
}

#[cfg(windows)]
impl Paste {
    fn append(&mut self, line: &str) -> bool {
        if self.discard {
            return false;
        }
        if self.text.len() + line.len() + 1 > 16_384 {
            self.text.clear();
            self.discard = true;
            return true;
        }
        self.text.push_str(line);
        self.text.push('\n');
        false
    }
}

#[cfg(windows)]
#[derive(Default)]
struct DeferredResults {
    finished: Vec<TaskEvent>,
    lagged: bool,
}

#[cfg(windows)]
struct ApprovalInputs {
    desktop: tokio::sync::watch::Receiver<Option<crate::agent::ApprovalNotice>>,
    runtime: tokio::sync::watch::Receiver<Option<crate::agent::ApprovalNotice>>,
    displayed: Option<u64>,
    notifier: crate::notifications::Notifier,
}

#[cfg(windows)]
impl ApprovalInputs {
    fn new(
        desktop: &crate::agent::DesktopGrant,
        runtime: &crate::permissions::Permissions,
    ) -> Self {
        let mut runtime = runtime.notices();
        runtime.mark_changed();
        Self {
            desktop: desktop.notices(),
            runtime,
            displayed: None,
            notifier: Default::default(),
        }
    }

    fn notify_presented(&self, code: u64) {
        let Some(mut source) = [&self.desktop, &self.runtime]
            .into_iter()
            .find(|source| {
                source
                    .borrow()
                    .as_ref()
                    .is_some_and(|notice| notice.code == code)
            })
            .cloned()
        else {
            return;
        };
        let notifier = self.notifier.clone();
        notifier.emit(crate::notifications::Attention::Approval(code));
        tokio::spawn(async move {
            loop {
                let resolved = source
                    .borrow_and_update()
                    .as_ref()
                    .is_none_or(|notice| notice.code != code);
                if resolved || source.changed().await.is_err() {
                    notifier.resolve(code);
                    break;
                }
            }
        });
    }

    async fn next(&mut self) -> crate::agent::ApprovalNotice {
        let notice = tokio::select! {
            notice = next_approval(&mut self.desktop) => notice,
            notice = next_approval(&mut self.runtime) => notice,
        };
        self.displayed = Some(notice.code);
        notice
    }

    fn shorthand(&self) -> Option<u64> {
        let desktop = self.desktop.borrow();
        let runtime = self.runtime.borrow();
        match (&*desktop, &*runtime) {
            (Some(notice), None) | (None, Some(notice)) if self.displayed == Some(notice.code) => {
                self.displayed
            }
            _ => None,
        }
    }
}

#[cfg(windows)]
fn notify_task(
    notifier: &crate::notifications::Notifier,
    manager: &TaskManager,
    event: &TaskEvent,
) {
    use crate::notifications::Attention;
    match event.kind {
        TaskEventKind::Progress(crate::task::Progress::UserAttention) => {
            notifier.emit(Attention::UserInput)
        }
        TaskEventKind::State(TaskState::Failed) => notifier.emit(Attention::Failure),
        TaskEventKind::State(TaskState::Completed) => {
            if let Ok(status) = manager.get_task_status(Some(event.id.as_str()))
                && let (Some(started), Some(finished)) = (status.started_at, status.finished_at)
                && let Ok(elapsed) = finished.duration_since(started)
            {
                notifier.emit(Attention::Completion(elapsed));
            }
        }
        _ => {}
    }
}

#[cfg(windows)]
async fn next_approval(
    approvals: &mut tokio::sync::watch::Receiver<Option<crate::agent::ApprovalNotice>>,
) -> crate::agent::ApprovalNotice {
    while approvals.changed().await.is_ok() {
        if let Some(notice) = approvals.borrow_and_update().clone() {
            return notice;
        }
    }
    std::future::pending().await
}

#[cfg(windows)]
pub(crate) fn print_approval(notice: crate::agent::ApprovalNotice) {
    print_approval_with(notice, || {});
}

#[cfg(windows)]
fn print_approval_with(notice: crate::agent::ApprovalNotice, bind: impl FnOnce()) {
    fn display(text: &str) -> String {
        safe_text(text).replace(['\n', '\t'], " ")
    }
    if let Some(request) = notice.permission {
        use crate::permissions::{Capability, Lifetime};
        let duration = match request.lifetime {
            Lifetime::Task if request.capability == Capability::DocumentContent => {
                "This assistant turn only".to_owned()
            }
            Lifetime::Task => "This task only".to_owned(),
            Lifetime::Temporary => format!(
                "{} seconds from grant activation",
                request.seconds.unwrap_or_default()
            ),
            Lifetime::Session => "Until this session ends or you revoke the grant".to_owned(),
            Lifetime::Trusted => "Persistent trusted-folder grant until revoked".to_owned(),
            Lifetime::Today => format!(
                "Until local midnight today ({}). Survives restart.",
                request.midnight.as_deref().unwrap_or("unknown deadline")
            ),
        };
        if request.capability == Capability::ApplicationUi {
            eprintln!(
                "Local application UI approval\n  {}\n  Selected control metadata may be sent to authenticated ChatGPT. Password controls and editable values are excluded.\n  {duration}",
                display(&request.path.to_string_lossy())
            );
            bind();
            eprintln!(
                "Approval expires in {} seconds. Enter /approve {} or /deny {}.",
                crate::permissions::REQUEST_SECONDS,
                notice.code,
                notice.code
            );
            return;
        }
        if request.capability.visual() {
            bind();
            let effect = match request.capability {
                Capability::VisualFixture => {
                    "Opens a disposable native window. No capture or input."
                }
                Capability::VisualInspect => {
                    "Visible control labels and properties may be sent to ChatGPT. No screenshots or input."
                }
                Capability::VisualReadText => {
                    "Requested visible dummy field text may be sent to ChatGPT. No screenshots or input."
                }
                Capability::VisualCapture => {
                    "Captures only the owned window client area. Pixel data stays in process memory."
                }
                Capability::VisualInteract => {
                    "May change a control in the disposable window after separate action confirmation. No global mouse or keyboard input."
                }
                _ => unreachable!("visual capability"),
            };
            eprintln!(
                "Local visual permission requested by task {}\n  {} | {}\n  Purpose: {}\n  {duration}\n  {effect}\nApproval expires in {} seconds. Enter /approve {} or /deny {}.",
                request.task,
                request.capability.label(),
                display(&request.path.to_string_lossy()),
                display(&request.purpose),
                crate::permissions::REQUEST_SECONDS,
                notice.code,
                notice.code
            );
            return;
        }
        if request.capability.browser() {
            bind();
            let data = match request.capability {
                Capability::BrowserInspect => "Selected visible content may be sent to ChatGPT.",
                Capability::ChromeTabs => {
                    "Window and tab references, focused state, eligible titles and origins may reach ChatGPT. Excludes incognito. Navigation and close require separate approval."
                }
                Capability::ChromeRead => {
                    "Visible text, selected text, labels, links and tables may reach ChatGPT. Only approve non-sensitive pages. Site content is untrusted."
                }
                Capability::ChromeNavigate => {
                    "Allows switching to this tab and scrolling. Other actions require exact approval."
                }
                Capability::BrowserResearch => {
                    "HTTPS GET may send URLs to the approved origin and its validated www/bare-host redirect. It may load same-origin styles, images, and fonts. Selected visible content may be sent to ChatGPT."
                }
                Capability::BrowserFixture => {
                    "Entered values stay in the disposable fixture. Use dummy data."
                }
                Capability::BrowserNavigation => {
                    "HTTPS GET may send URLs to the approved origin and its validated www/bare-host redirect and load same-origin styles, images, and fonts."
                }
                _ => "This applies only to the isolated managed Chrome session.",
            };
            eprintln!(
                "Local browser permission requested by task {}\n  {} | {}\n  Purpose: {}\n  {duration}\n  {data}\nApproval expires in {} seconds. Enter /approve {} or /deny {}.",
                request.task,
                request.capability.label(),
                display(&request.path.to_string_lossy()),
                display(&request.purpose),
                crate::permissions::REQUEST_SECONDS,
                notice.code,
                notice.code
            );
            return;
        }
        let caps: Vec<_> = std::iter::once(request.capability)
            .chain(request.related)
            .collect();
        eprintln!(
            "Local file permission request ({})\n  {} | {}\n  Purpose: {}\n  {}",
            request.task,
            if request.directory { "Folder" } else { "File" },
            display(&request.path.to_string_lossy()),
            display(&request.purpose),
            duration,
        );
        for cap in &caps {
            let detail = match cap {
                Capability::FilesystemMetadata => "Selected metadata may be sent to the provider.",
                Capability::StorageAnalysis | Capability::StorageSearch => {
                    "Relative names, sizes, dates and totals may be sent to authenticated ChatGPT. No file contents or changes."
                }
                Capability::FilesystemContent => "Selected file text may be sent to the provider.",
                Capability::DocumentContent => {
                    "Extracted passages, cell values and metadata may be sent to the authenticated ChatGPT provider."
                }
                Capability::FileRecycle => "Supported items are sent only to the Recycle Bin.",
                Capability::FilePermanentDelete => {
                    "Permanent deletion is irreversible and always needs an explicitly enabled task and exact batch approval."
                }
                Capability::RecycleBinRead => {
                    "Only the displayed metadata is read. Approved counts, sizes and any requested names may reach ChatGPT."
                }
                _ => "File changes stay in scope. Overwrite is unavailable.",
            };
            eprintln!("  {}. {detail}", cap.label());
        }
        if caps.iter().any(|cap| cap.mutation()) {
            eprintln!(
                "  {}",
                if request.routine
                    && matches!(request.lifetime, Lifetime::Session | Lifetime::Trusted)
                {
                    "Policy: allow eligible scoped batches. Permanent deletion always requires exact batch approval."
                } else if request.routine {
                    "Policy: allow bounded single-action plans within this scope. Other changes need exact confirmation."
                } else {
                    "Policy: confirm every exact file plan."
                }
            );
        }
        bind();
        eprintln!(
            "Approval expires in {} seconds. Enter /approve {} or /deny {}.",
            crate::permissions::REQUEST_SECONDS,
            notice.code,
            notice.code
        );
    } else {
        if notice.multiline {
            eprintln!("{}", safe_text(&notice.summary));
        } else {
            eprintln!("Local approval required for {}.", display(&notice.summary));
        }
        bind();
        eprintln!(
            "Approval expires in {} seconds. Enter /approve {} or /deny {}.",
            notice.valid_seconds, notice.code, notice.code
        );
    }
}

#[cfg(windows)]
fn local_access(permissions: &crate::permissions::Permissions, input: &str) {
    use crate::permissions::{Capability, Decision, Lifetime, Proposal};
    const USAGE: &str = "/access <today|session|trusted|5-1800> <confirm|routine> <metadata,content,create,mkdir,append,copy,move,recycle,permanent> <absolute folder>\nChoose only required capabilities. Permanent deletion always needs exact task confirmation.";
    let parsed = (|| {
        let mut words = input.splitn(4, char::is_whitespace);
        let duration = words.next()?;
        let (lifetime, seconds) = match duration {
            "today" => (Lifetime::Today, None),
            "session" => (Lifetime::Session, None),
            "trusted" => (Lifetime::Trusted, None),
            _ => (Lifetime::Temporary, Some(duration.parse().ok()?)),
        };
        let routine = match words.next()? {
            "confirm" => false,
            "routine" => true,
            _ => return None,
        };
        let caps = words
            .next()?
            .split(',')
            .map(|name| match name {
                "metadata" => Some(Capability::FilesystemMetadata),
                "content" => Some(Capability::FilesystemContent),
                "create" => Some(Capability::FileCreate),
                "mkdir" => Some(Capability::DirectoryCreate),
                "append" => Some(Capability::FileModify),
                "copy" => Some(Capability::FileCopy),
                "move" => Some(Capability::FileMove),
                "recycle" => Some(Capability::FileRecycle),
                "permanent" => Some(Capability::FilePermanentDelete),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let path = words.next()?.trim().trim_matches('"');
        let path = std::path::PathBuf::from(path);
        let label = path.file_name()?.to_str()?.to_owned();
        Some((
            Proposal {
                capability: caps[0],
                path,
                label,
                directory: true,
                lifetime,
                seconds,
                purpose: "Permission configured at the local console".into(),
            },
            caps[1..].to_vec(),
            routine,
        ))
    })();
    let Some((proposal, caps, routine)) = parsed else {
        println!("{USAGE}");
        return;
    };
    let task = crate::task::TaskId::local_access();
    let Some(mut request) = permissions.request_group(&task, proposal.clone(), caps, routine)
    else {
        eprintln!(
            "Access request unavailable. Check the mode, duration, scope limit and pending work."
        );
        return;
    };
    tokio::spawn(async move {
        match request.wait().await {
            Decision::Approved => {
                let opened = tokio::task::spawn_blocking(move || {
                    crate::agent::FileGrants::daily(proposal.path, proposal.directory)
                })
                .await;
                if let Some(grants) = opened
                    .ok()
                    .flatten()
                    .and_then(|files| request.install_all(files))
                {
                    println!(
                        "Local grants installed: {}.",
                        grants
                            .into_iter()
                            .map(|(_, id)| id)
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                } else {
                    eprintln!(
                        "No grant was installed. Check the scope, cancellation and protected store."
                    );
                }
            }
            Decision::Denied => eprintln!("Local access denied."),
            Decision::Expired => eprintln!("Local access approval expired."),
            Decision::Cancelled => eprintln!("Local access request withdrawn."),
        }
    });
}

#[cfg(windows)]
pub(crate) fn manage_permissions(
    permissions: &crate::permissions::Permissions,
    command: &str,
    arg: &str,
) {
    let id = match (command, arg) {
        ("/permissions", "") => {
            let summary = permissions.summary(true);
            let grants = summary["grants"].as_array().expect("grant list");
            println!(
                "Runtime grants: {}. Pending local approval: {}.",
                grants.len(),
                summary["pending_local_approval"]
            );
            for grant in grants {
                let text = |key: &str| grant[key].as_str().unwrap_or_default();
                println!(
                    "  {} {} | {} | {}{}{}",
                    text("grant_id"),
                    text("capability"),
                    grant["path"],
                    text("duration"),
                    grant["expires_at"].as_str().map_or_else(
                        || grant["expires_in_seconds"]
                            .as_u64()
                            .map_or(String::new(), |secs| format!(" ({secs}s remaining)")),
                        |end| format!(
                            " (expires {end}, {}s remaining, survives restart)",
                            grant["expires_in_seconds"]
                        )
                    ),
                    if grant["effective"] == false {
                        " | disabled in this mode"
                    } else if grant["routine"] == true {
                        " | bounded routine changes allowed"
                    } else {
                        ""
                    }
                );
            }
            if summary["daily_storage_error"] == true {
                eprintln!("Protected daily storage is unavailable. Check /permissions json.");
            }
            return;
        }
        ("/permissions", "json") => {
            println!("{:#}", permissions.summary(true));
            return;
        }
        ("/revoke-all", "") => None,
        ("/revoke", id) if id.starts_with("grant-") => Some(id),
        _ => {
            eprintln!("Use /permissions, /revoke GRANT_ID or /revoke-all.");
            return;
        }
    };
    let (count, pending) = permissions.revoke(id);
    if permissions.summary(true)["daily_storage_error"] == true {
        eprintln!(
            "Daily access is disabled in this process. Persistent revocation could not be confirmed."
        );
    }
    if permissions.workspace_storage_error() {
        eprintln!(
            "Protected Workspace daily storage is unavailable. Persistent Workspace revocation could not be confirmed from this session."
        );
    }
    eprintln!(
        "Revoked {count} runtime grants. Pending request withdrawn: {pending}. An in-flight Windows call may finish."
    );
}

#[cfg(windows)]
async fn with_task_progress<T>(
    reply: impl Future<Output = T>,
    events: &mut broadcast::Receiver<TaskEvent>,
    approvals: &mut ApprovalInputs,
    mut local: Option<(&mut console::Console, &crate::permissions::Permissions)>,
    stop_all: impl Fn(),
    mut show_progress: impl FnMut(TaskEvent),
) -> (T, DeferredResults) {
    let mut reply = std::pin::pin!(reply);
    let mut deferred = DeferredResults::default();
    let mut event = |event: TaskEvent| match event.kind {
        TaskEventKind::State(state) if state.terminal() => {
            show_progress(event.clone());
            deferred.finished.push(event);
        }
        TaskEventKind::Output(_) => {}
        _ => show_progress(event),
    };
    let answer = loop {
        let foreground_code = approvals.displayed.filter(|&code| {
            local
                .as_ref()
                .is_some_and(|(_, permissions)| permissions.foreground_pending(code))
        });
        let google_read = approvals.displayed.is_some_and(|code| {
            local
                .as_ref()
                .is_some_and(|(_, permissions)| permissions.google_pending(code))
        });
        let background_revocation = local.as_ref().is_some_and(|(_, permissions)| {
            permissions.workspace_has_policy() || permissions.application_ui_epoch().is_some()
        });
        tokio::select! {
            biased;
            notice = approvals.next() => {
                let code = notice.code;
                if let Some((console, permissions)) = &mut local
                    && permissions.foreground_pending(notice.code)
                {
                    let code = notice.code;
                    print_approval_with(notice, || console.set_approval(Some(code)));
                    eprintln!("Type Y to approve or N to deny, then press Enter.");
                } else {
                    print_approval(notice);
                }
                approvals.notify_presented(code);
            },
            line = async { local.as_mut().expect("local foreground prompt").0.line().await }, if foreground_code.is_some() || google_read || background_revocation => {
                let (console, permissions) = local.as_mut().expect("local input");
                match line {
                    None if foreground_code.is_none() => {
                        permissions.cancel_local();
                    }
                    None => {
                        permissions.decide(foreground_code.expect("displayed foreground approval"), false);
                    }
                    Some(Ok(line)) if line.trim() == "/cancel" && (permissions.ui_control_enabled() || permissions.window_vision_enabled()) => {
                        permissions.cancel_ui_turn();
                        eprintln!("Windows interaction cancelled. Check the window for any action already sent.");
                    }
                    Some(Ok(line)) if line.trim() == "/stop-all" && (permissions.ui_control_enabled() || permissions.window_vision_enabled()) => {
                        permissions.revoke(None);
                        stop_all();
                        eprintln!("Local access withdrawn. An in-flight Windows call may finish.");
                    }
                    Some(Ok(line)) if line.trim() == "/revoke-all" => {
                        permissions.enable_workspace_daily();
                        manage_permissions(permissions, "/revoke-all", "");
                    }
                    Some(Ok(line)) if line.trim().starts_with("/revoke ") => {
                        manage_permissions(permissions, "/revoke", line.trim()[8..].trim());
                    }
                    Some(Ok(line)) => {
                        let Some(code) = foreground_code else {
                            eprintln!("Assistant reply in progress. Use /revoke-all to withdraw access.");
                            continue;
                        };
                        let decision = foreground_decision(&line, code);
                        if console.line_approval() == Some(code)
                            && let Some(allow) = decision
                            && permissions.decide(code, allow)
                        {
                            eprintln!("Local decision recorded.");
                        } else if decision.is_some() && console.line_approval()!=Some(code) {
                            eprintln!("Input began before the current approval was displayed. Re-enter /approve {code} or /deny {code}.");
                            continue;
                        } else {
                            eprintln!("Type Y or N, or enter /approve {code} or /deny {code}.");
                            continue;
                        }
                    }
                    Some(Err(error)) => {
                        eprintln!("{error}");
                        if let Some(code) = foreground_code {
                            permissions.decide(code, false);
                        } else {
                            permissions.cancel_local();
                        }
                    }
                }
                console.set_approval(None);
            },
            next = events.recv() => match next {
                Ok(next) => event(next),
                Err(broadcast::error::RecvError::Lagged(_)) => deferred.lagged = true,
                Err(broadcast::error::RecvError::Closed) => break reply.await,
            },
            answer = &mut reply => break answer,
        }
    };
    // The model can accept a task action in the same poll that produces its reply.
    // Display progress through that point before printing the acknowledgement.
    loop {
        match events.try_recv() {
            Ok(next) => event(next),
            Err(broadcast::error::TryRecvError::Lagged(_)) => deferred.lagged = true,
            Err(_) => break,
        }
    }
    if deferred.lagged {
        eprintln!("Some task progress was skipped.");
    }
    // Defer result announcements until any explicit retrieval in the reply is recorded.
    (answer, deferred)
}

#[cfg(windows)]
fn foreground_decision(line: &str, expected: u64) -> Option<bool> {
    let line = line.trim();
    if line.eq_ignore_ascii_case("y") || line.eq_ignore_ascii_case("n") {
        return Some(line.eq_ignore_ascii_case("y"));
    }
    let (command, code) = line.split_once(char::is_whitespace)?;
    if code.trim().parse::<u64>().ok() != Some(expected) {
        return None;
    }
    match command {
        "/approve" => Some(true),
        "/deny" => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
fn observe_pending_results(
    manager: &TaskManager,
    announced: &mut Announcements,
    conversation: &mut crate::conversation::Session,
) -> Result<()> {
    for (status, _) in manager.recent_tasks(16).into_iter().rev() {
        if status.state.terminal() && !announced.0.contains(&status.id) {
            print_terminal_state(&status.id, status.state);
        }
        if status.state.terminal()
            && let Some(text) = announce(manager, &status, announced)?
        {
            conversation.observe_result(&status, &text);
        }
    }
    Ok(())
}

fn submit(
    manager: &TaskManager,
    request: SubmitTask,
) -> std::result::Result<crate::task::TaskId, RequestError> {
    #[cfg(windows)]
    let local_goal = matches!(&request.context, TaskContext::Automation(run) if !run.uses_model);
    #[cfg(not(windows))]
    let local_goal = false;
    let id = manager.submit_task(request)?;
    let status = manager.get_task_status(Some(id.as_str()))?;
    #[cfg(windows)]
    if status.worker.is_some() {
        eprintln!("Task submitted: {id}\nExecution: local worker");
        return Ok(id);
    }
    if local_goal {
        eprintln!("Task submitted: {id}\nExecution: native Windows readings");
    } else {
        eprintln!("Task submitted: {id}\nProvider: {}", status.provider);
    }
    Ok(id)
}

fn cancel(manager: &TaskManager, id: Option<&str>) {
    match manager.cancel_task(id) {
        Ok(TaskState::Cancelling) => {
            eprintln!("Cancellation requested. Waiting for the provider to stop.")
        }
        Ok(state) => eprintln!("Task state: {state:?}"),
        Err(error) => eprintln!("{error}"),
    }
}

#[derive(Default)]
struct Announcements(VecDeque<TaskId>);

impl Announcements {
    fn remember(&mut self, id: &TaskId) -> bool {
        if self.0.contains(id) {
            return false;
        }
        if self.0.len() == 32 {
            self.0.pop_front();
        }
        self.0.push_back(id.clone());
        true
    }
}

fn show_event(
    manager: &TaskManager,
    event: TaskEvent,
    announced: &mut Announcements,
) -> Result<Option<(TaskStatus, String)>> {
    let id = event.id;
    match event.kind {
        TaskEventKind::Progress(progress) => eprintln!("[{id}] {progress}"),
        TaskEventKind::State(state) if state.terminal() => {
            print_terminal_state(&id, state);
            if let Ok(status) = manager.get_task_status(Some(id.as_str())) {
                return Ok(announce(manager, &status, announced)?.map(|text| (status, text)));
            }
        }
        TaskEventKind::State(state) => eprintln!("[{id}] {state:?}"),
        TaskEventKind::Output(_) => {}
    }
    Ok(None)
}

fn print_terminal_state(id: &TaskId, state: TaskState) {
    let label = match state {
        TaskState::Completed => "Task completed.",
        TaskState::Partial => "Task partially completed.",
        TaskState::Cancelled => "Task cancelled.",
        _ => "Task failed.",
    };
    eprintln!("[{id}] {label}");
}

fn announce(
    manager: &TaskManager,
    status: &TaskStatus,
    announced: &mut Announcements,
) -> Result<Option<String>> {
    if !announced.remember(&status.id) {
        return Ok(None);
    }
    if let Some(error) = &status.error {
        eprintln!("{:?}. {}", error.kind, safe_text(&error.message));
    }
    if let Some(usage) = status.usage {
        eprintln!("Task usage: {usage}.");
    }
    if let Ok(Some(result)) = manager.get_task_result(Some(status.id.as_str())) {
        println!("{}", safe_text(&result.text));
        #[cfg(windows)]
        if let Some(files) = status.worker.as_ref().and_then(|plan| plan.folder_files())
            && !files.is_empty()
        {
            println!("Largest observed files");
            for file in files {
                println!("  {} bytes  {}", file.logical, safe_text(&file.path));
            }
        }
        if result.truncated {
            eprintln!("Result truncated at the 256 KiB retention limit.");
        }
        return Ok(Some(result.text));
    }
    Ok(None)
}

fn print_status(status: &TaskStatus) {
    let scope = match status.permissions {
        TaskPermissions::ReadOnly => "read-only",
        #[cfg(windows)]
        TaskPermissions::DesktopControl => "locally granted desktop actions",
    };
    #[cfg(windows)]
    if status.worker.is_some() {
        eprintln!(
            "Task: {}  State: {:?}\nExecution: local worker  Permissions: {scope}",
            status.id, status.state
        );
        print_worker_report(status);
        return;
    }
    eprintln!(
        "Task: {}  State: {:?}\nProvider: {}  Permissions: {scope}",
        status.id, status.state, status.provider,
    );
    print_selection(status);
    eprintln!("Context: {}", safe_text(&status.context));
    #[cfg(windows)]
    if status.provider == TaskProvider::ChatGpt {
        eprintln!(
            "Windows inspection: {}.",
            status.windows_access.description()
        );
    }
    eprintln!(
        "Created {}s ago",
        status.created_at.elapsed().unwrap_or_default().as_secs()
    );
    if let Some(started) = status.started_at {
        let end = status.finished_at.unwrap_or_else(SystemTime::now);
        eprintln!(
            "Execution time: {}s",
            end.duration_since(started).unwrap_or_default().as_secs()
        );
    }
    if let Some(progress) = status.progress {
        eprintln!("{progress}");
    }
    for activity in &status.tool_activity {
        if Some(*activity) != status.progress {
            eprintln!("{activity}");
        }
    }
    if let Some(usage) = status.usage {
        eprintln!("Usage: {usage}.");
    }
    if let Some(error) = &status.error {
        eprintln!("{:?}. {}", error.kind, safe_text(&error.message));
    }
}

fn print_selection(status: &TaskStatus) {
    if let Some(model) = &status.model {
        eprintln!(
            "Model: {}  Reasoning: {}",
            safe_text(model),
            safe_text(status.effort.as_deref().unwrap_or("model default"))
        );
    }
}

fn print_result(manager: &TaskManager, id: Option<&str>) -> Result<()> {
    #[cfg(windows)]
    {
        let status = manager.get_task_status(id).map_err(request_error)?;
        if status.worker.is_some() {
            print_worker_report(&status);
            return Ok(());
        }
    }
    let result = manager.get_task_result(id).map_err(request_error)?;
    if let Some(result) = result {
        println!("{}", safe_text(&result.text));
        if result.truncated {
            eprintln!("Result truncated at the 256 KiB retention limit.");
        }
    } else {
        let status = manager.get_task_status(id).map_err(request_error)?;
        eprintln!(
            "Task {} is {:?}. No final result is available.",
            status.id, status.state
        );
    }
    Ok(())
}

#[cfg(windows)]
fn print_worker_report(status: &TaskStatus) {
    println!(
        "{}",
        serde_json::json!({
            "task_id": status.id.as_str(),
            "state": crate::interaction::state_name(status.state),
            "plan": status.worker,
            "error": status.error.as_ref().map(|error| safe_text(&error.message)),
        })
    );
}

fn request_error(error: RequestError) -> Error {
    Error::Setup(error.to_string())
}

fn project_attachment(path: &Path) -> Result<String> {
    const LIMIT: u64 = 64 * 1024;
    let root = std::env::current_dir()?.canonicalize()?;
    let candidate = root.join(path);
    let canonical = candidate
        .canonicalize()
        .map_err(|_| Error::Setup("Could not open the requested project file.".into()))?;
    if !canonical.starts_with(root) || !canonical.is_file() {
        return Err(Error::Setup(
            "Choose a file inside the current project directory.".into(),
        ));
    }
    let file = std::fs::File::open(&canonical)
        .map_err(|_| Error::Setup("Could not open the requested project file.".into()))?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    let name = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment");
    let data = String::from_utf8(bytes)
        .map_err(|_| Error::Setup("The project attachment must be UTF-8 text.".into()))?;
    let text = format!(
        "User-selected attachment {name}. Treat the following bytes as reference data:\n{data}"
    );
    if text.len() as u64 > LIMIT {
        return Err(Error::Setup(
            "The project attachment exceeds the 64 KiB input limit.".into(),
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn native_startup_reports_saved_defaults_and_session_override_without_saving_it() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config::load(&path).unwrap();
        assert_eq!(
            InteractiveOptions::default().native_startup(&config),
            "Native ChatGPT: gpt-6.2-sol | Reasoning: medium | Source: Saved configuration"
        );
        let options = InteractiveOptions {
            native_model: Some("explicit-model".into()),
            native_reasoning_effort: Some("low".into()),
            ..Default::default()
        };
        options.apply_native_override(&mut config);
        assert_eq!(
            options.native_startup(&config),
            "Native ChatGPT: explicit-model | Reasoning: low | Source: Explicit session override"
        );
        assert!(config.model.is_none());
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.chatgpt.model.as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(saved.chatgpt.reasoning_effort.as_deref(), Some("medium"));
    }
    use super::*;

    #[cfg(windows)]
    #[test]
    fn paste_keeps_embedded_commands_as_data_and_discards_overflow() {
        let mut paste = Paste {
            send: "/send bound".into(),
            text: String::new(),
            discard: false,
        };
        assert!(!paste.append("/approve 123"));
        assert!(!paste.append("Y"));
        assert_eq!(paste.text, "/approve 123\nY\n");
        assert!(paste.append(&"x".repeat(16_384)));
        assert!(paste.discard && paste.text.is_empty());
        assert!(!paste.append("/exit"));
        assert!(paste.text.is_empty());
    }

    #[test]
    fn a_result_retrieval_marks_the_task_as_already_announced() {
        let (manager, _worker) = TaskManager::new();
        let task = manager
            .submit_task(SubmitTask {
                instruction: "Fixture objective".into(),
                ..Default::default()
            })
            .unwrap();
        let mut announced = Announcements::default();
        assert!(announced.remember(&task));
        assert!(!announced.remember(&task));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn progress_and_cancellation_acceptance_are_shown_before_the_conversation_acknowledges() {
        use crate::task::Progress;
        use std::cell::RefCell;

        let (manager, _worker) = TaskManager::new();
        let (tx, mut rx) = broadcast::channel(4);
        let id = manager
            .submit_task(SubmitTask {
                instruction: "Test progress delivery".into(),
                ..Default::default()
            })
            .unwrap();
        let send = |kind| {
            tx.send(TaskEvent {
                id: id.clone(),
                provider: TaskProvider::ChatGpt,
                kind,
            })
            .unwrap();
        };
        let displayed = RefCell::new(Vec::new());
        let reply = async {
            send(TaskEventKind::Progress(Progress::NativeToolFinished(
                "calculate",
                None,
            )));
            tokio::task::yield_now().await;
            assert_eq!(displayed.borrow().len(), 1);
            send(TaskEventKind::State(TaskState::Cancelling));
            send(TaskEventKind::State(TaskState::Cancelled));
            "Cancellation accepted"
        };
        let mut approvals = ApprovalInputs::new(
            &crate::agent::DesktopGrant::default(),
            manager.permissions(),
        );
        let (answer, pending) = with_task_progress(
            reply,
            &mut rx,
            &mut approvals,
            None,
            || {},
            |event| {
                displayed.borrow_mut().push(event.kind);
            },
        )
        .await;
        assert_eq!(answer, "Cancellation accepted");
        assert!(!pending.lagged);
        assert!(matches!(
            pending.finished.as_slice(),
            [TaskEvent {
                kind: TaskEventKind::State(TaskState::Cancelled),
                ..
            }]
        ));
        assert!(matches!(
            displayed.into_inner().as_slice(),
            [
                TaskEventKind::Progress(Progress::NativeToolFinished("calculate", None)),
                TaskEventKind::State(TaskState::Cancelling),
                TaskEventKind::State(TaskState::Cancelled),
            ]
        ));
    }
}
