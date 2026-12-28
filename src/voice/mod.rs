mod audio;
mod delegate;
#[cfg(feature = "desktop")]
mod dictation;
#[cfg(feature = "desktop")]
pub(crate) use dictation::dictate;
mod gemini;
mod session;
mod winhttp;

use crate::{
    config::Config,
    error::{Error, Result},
    permissions::ApprovalNotice,
    task::{Executors, TaskEvent, TaskEventKind, TaskManager},
    task_cli,
};
use audio::{Microphone, Speakers};
use delegate::{Bridge, Calls, Notice, VoiceFiles};
use gemini::{Event, Input, Update};
use session::{Conversation, Phase, Recovery, Trigger};
use std::{path::PathBuf, time::Duration};
use tokio::{
    sync::{broadcast, mpsc, watch},
    time::{Instant, MissedTickBehavior, interval, sleep},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    System::Console::{
        GetConsoleMode, GetNumberOfConsoleInputEvents, GetStdHandle, INPUT_RECORD, KEY_EVENT,
        ReadConsoleInputW, STD_INPUT_HANDLE,
    },
};
use winhttp::{Failure, FailureKind};

const DEFAULT_MODEL: &str = "gemini-4-live";
const RECORD_LIMIT: Duration = Duration::from_secs(30);
const REPLY_TIMEOUT: Duration = Duration::from_secs(90);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(6);
const CHECKPOINT_GRACE: Duration = Duration::from_millis(300);
const POLL_INTERVAL: Duration = Duration::from_millis(12);
const NARRATION_GRACE: Duration = Duration::from_millis(900);
const ACK_RETRY_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_NARRATION_SAMPLES: usize = audio::OUTPUT_RATE as usize / 3;

#[derive(clap::Args)]
pub(crate) struct Options {
    /// Enable shared persistent local memory for this voice session
    #[arg(long, conflicts_with_all = ["private", "no_delegation"])]
    memory: bool,
    /// Skip persistent memory reads and writes for this voice session
    #[arg(long)]
    private: bool,
    /// Gemini Live model ID. Defaults to GEMINI_LIVE_MODEL or gemini-4-live
    #[arg(long)]
    model: Option<String>,
    /// Verify that Windows can open the default audio devices
    #[arg(long)]
    check_audio: bool,
    /// Keep Gemini in conversation-only mode
    #[arg(long)]
    no_delegation: bool,
    /// Allow explicitly requested inspection of this project's Cargo.toml
    #[arg(long, conflicts_with = "no_delegation")]
    share_manifest: bool,
    /// Authorize a directory for requested native ChatGPT tasks. Repeat to add more.
    #[arg(long, conflicts_with = "no_delegation", value_name = "PATH")]
    allow_dir: Vec<PathBuf>,
    /// Authorize a file for requested native ChatGPT tasks. Repeat to add more.
    #[arg(long, conflicts_with = "no_delegation", value_name = "PATH")]
    allow_file: Vec<PathBuf>,
    /// Enable locally approved runtime file reads for the spoken acceptance test
    #[arg(long, conflicts_with = "no_delegation")]
    runtime_file_permissions: bool,
    #[command(flatten)]
    inspection: crate::agent::InspectionOptions,
}

pub(crate) async fn run(options: &Options, config_path: Option<PathBuf>) -> Result<()> {
    if options.check_audio {
        let _input = Microphone::open()?;
        let _output = Speakers::open()?;
        println!("Windows opened the default microphone at 16 kHz and speakers at 24 kHz.");
        return Ok(());
    }

    let key = std::env::var("GEMINI_API_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            Error::Setup("Set GEMINI_API_KEY in this terminal to run Gemini voice.".into())
        })?;
    let selected = std::env::var("GEMINI_LIVE_MODEL").ok();
    let model = options
        .model
        .as_deref()
        .or(selected.as_deref())
        .unwrap_or(DEFAULT_MODEL);
    let model = model.strip_prefix("models/").unwrap_or(model);
    if model.is_empty()
        || !model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(Error::Setup(
            "Provide a Gemini Live model ID with --model.".into(),
        ));
    }

    let access = options.inspection.access();
    let sharing = options.share_manifest
        || !options.allow_dir.is_empty()
        || !options.allow_file.is_empty()
        || access.detailed()
        || options.runtime_file_permissions
        || options.memory;
    if !gemini::supports_delegation(model) || options.no_delegation {
        if sharing {
            return Err(Error::Setup(
                "Voice file and Windows inspection grants require gemini-4-live delegation.".into(),
            ));
        }
        println!("Voice conversation mode. Task delegation is disabled.");
        return voice_session(key.trim(), model, None, None).await;
    }

    let mut config = match config_path
        .map_or_else(Config::path, Ok)
        .and_then(|path| Config::load(&path))
    {
        Ok(config) => config,
        Err(error) if !sharing => {
            eprintln!("Task delegation is unavailable. {error}");
            return voice_session(key.trim(), model, None, None).await;
        }
        Err(error) => return Err(error),
    };
    config.skills.enabled &= !options.private;
    let files = VoiceFiles::load(
        options.share_manifest,
        &options.allow_dir,
        &options.allow_file,
    )?;
    let (manager, worker) = TaskManager::new();
    let mut memory = config.memory.clone();
    memory.enabled = (memory.enabled || options.memory) && !options.private;
    manager.configure_memory(&memory);
    if options.runtime_file_permissions {
        manager.permissions().enable();
    }
    let executors = Executors::new(config.clone());
    let agent = async move {
        let bridge = Bridge::new(&manager, Some(&files))
            .with_config(&config)
            .with_windows_access(access);
        let result =
            voice_session(key.trim(), model, Some(bridge), Some(manager.subscribe())).await;
        let result = match result {
            Err(error) if manager.get_task_status(None).is_ok() => {
                eprintln!("Voice ended. {error}");
                println!("Use /status or /result to retrieve the task. /exit closes J.A.R.V.I.S.");
                let console = task_cli::InteractiveOptions {
                    inspection: options.inspection,
                    ..Default::default()
                };
                task_cli::interactive(&manager, &console, &config, &files).await
            }
            result => result,
        };
        manager.shutdown();
        result
    };
    let (result, ()) = tokio::join!(agent, worker.run(executors));
    result
}

async fn voice_session(
    key: &str,
    model: &str,
    bridge: Option<Bridge<'_>>,
    task_events: Option<broadcast::Receiver<TaskEvent>>,
) -> Result<()> {
    let permission_notices = bridge
        .as_ref()
        .filter(|bridge| bridge.permissions().enabled())
        .map(|bridge| bridge.permissions().notices());
    let mut terminal = Terminal {
        #[cfg(feature = "desktop")]
        graphical: None,
        console: console_input()?,
        keys: Keys::default(),
        input: Microphone::open()?,
        output: Speakers::open()?,
        conversation: Conversation::new(Phase::Connecting),
        recovery: Recovery::default(),
        bridge,
        task_events,
        permission_notices,
        permission_line: None,
    };
    println!("Connecting to Gemini Live. Ctrl+C exits.");
    let result = tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => signal.map_err(Error::from),
        result = terminal.run(key, model) => result,
    };
    terminal.conversation.phase = Phase::Exiting;
    drop(terminal);
    if result.is_ok() {
        println!("Voice session ended.");
    }
    result
}

struct Terminal<'a> {
    #[cfg(feature = "desktop")]
    graphical: Option<Graphical>,
    console: HANDLE,
    keys: Keys,
    input: Microphone,
    output: Speakers,
    conversation: Conversation,
    recovery: Recovery,
    bridge: Option<Bridge<'a>>,
    task_events: Option<broadcast::Receiver<TaskEvent>>,
    permission_notices: Option<watch::Receiver<Option<ApprovalNotice>>>,
    permission_line: Option<String>,
}

#[cfg(feature = "desktop")]
pub(crate) enum Control {
    Talk,
    Hold(tokio::sync::oneshot::Receiver<()>),
    Interrupt,
    Stop,
}

#[cfg(feature = "desktop")]
struct Graphical {
    command: std::rc::Rc<std::cell::Cell<Option<Control>>>,
    phase: Phase,
    hold: Option<tokio::sync::oneshot::Receiver<()>>,
    next_level: Instant,
}

#[cfg(feature = "desktop")]
impl Graphical {
    fn new() -> Self {
        Self {
            command: Default::default(),
            phase: Phase::Connecting,
            hold: None,
            next_level: Instant::now(),
        }
    }

    fn key(&mut self, phase: Phase) -> Option<Key> {
        use tokio::sync::oneshot::error::TryRecvError;
        let command = self.command.take();
        if matches!(command, Some(Control::Interrupt)) {
            self.hold = None;
            return Some(Key::Escape);
        }
        if phase == Phase::Listening(Trigger::Space) {
            // A closed release channel means the user withdrew the gesture.
            // Never turn it into a submitted voice request.
            let key = match self.hold.as_mut()?.try_recv() {
                Ok(()) => Key::SpaceReleased,
                Err(TryRecvError::Empty) if matches!(command, Some(Control::Talk)) => {
                    Key::SpaceReleased
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Closed) => Key::Escape,
            };
            self.hold = None;
            return Some(key);
        }
        self.hold = None;
        match command {
            Some(Control::Hold(mut rx)) if phase == Phase::Ready => {
                if rx.try_recv() != Err(TryRecvError::Empty) {
                    return None;
                }
                self.hold = Some(rx);
                Some(Key::Press(Trigger::Space))
            }
            Some(Control::Talk) => Some(Key::Press(Trigger::Enter)),
            _ => None,
        }
    }

    fn meter(&mut self, source: &'static str, level: impl FnOnce() -> f32) {
        let now = Instant::now();
        if now >= self.next_level {
            self.next_level = now + Duration::from_millis(80);
            crate::desktop::voice_level(source, level());
        }
    }
}

#[cfg(feature = "desktop")]
#[derive(serde::Deserialize, serde::Serialize)]
pub(crate) struct GeminiKey(String);

#[cfg(feature = "desktop")]
impl GeminiKey {
    pub(crate) fn saved() -> Result<Option<Self>> {
        Self::load_from(&crate::chatgpt::vault::Vault::open_gemini()?)
    }

    fn load_from(vault: &crate::chatgpt::vault::Vault) -> Result<Option<Self>> {
        let key: Option<Self> = vault.load_value()?;
        if key.as_ref().is_some_and(|key| !key.valid()) {
            return Err(Error::Setup(
                "The saved Gemini key is invalid. Save a replacement in Settings.".into(),
            ));
        }
        Ok(key)
    }

    pub(crate) fn save(&self) -> Result<()> {
        self.save_to(&crate::chatgpt::vault::Vault::open_gemini()?)
    }

    fn save_to(&self, vault: &crate::chatgpt::vault::Vault) -> Result<()> {
        if !self.valid() {
            return Err(Error::Turn("Enter a valid Gemini API key."));
        }
        vault.lock()?.save_value(self)
    }

    pub(crate) fn forget() -> Result<()> {
        crate::chatgpt::vault::Vault::open_gemini()?
            .lock()?
            .clear_value()
    }

    pub(crate) fn configured() -> bool {
        std::env::var("GEMINI_API_KEY").is_ok_and(|key| !key.trim().is_empty())
    }

    pub(crate) fn valid(&self) -> bool {
        let key = self.0.trim();
        !key.is_empty() && key.len() <= 512 && key.bytes().all(|byte| byte.is_ascii_graphic())
    }
}

#[cfg(feature = "desktop")]
impl Drop for GeminiKey {
    fn drop(&mut self) {
        std::mem::take(&mut self.0).into_bytes().fill(0);
    }
}

#[cfg(feature = "desktop")]
pub(crate) fn desktop_key<'a>(
    session_key: Option<&'a GeminiKey>,
    stored: &'a mut Option<GeminiKey>,
) -> Result<&'a str> {
    let key = match session_key {
        Some(key) => key,
        None => stored.insert(
            GeminiKey::saved()?
                .unwrap_or_else(|| GeminiKey(std::env::var("GEMINI_API_KEY").unwrap_or_default())),
        ),
    };
    if !key.valid() {
        return Err(Error::Turn(
            "Gemini Live needs an API key. Open Settings → Gemini Live to save one.",
        ));
    }
    Ok(key.0.trim())
}

#[cfg(feature = "desktop")]
fn desktop_credentials<'a>(
    session_key: Option<&'a GeminiKey>,
    stored: &'a mut Option<GeminiKey>,
) -> Result<(&'a str, String)> {
    let key = desktop_key(session_key, stored)?;
    let model = std::env::var("GEMINI_LIVE_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
    let model = model.strip_prefix("models/").unwrap_or(&model);
    if model.is_empty()
        || !model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(Error::Setup(
            "The GEMINI_LIVE_MODEL setting is invalid. Check the Gemini Live model ID.".into(),
        ));
    }
    Ok((key, model.to_owned()))
}

#[cfg(feature = "desktop")]
fn desktop_delegation(manager: &TaskManager, model: &str) -> bool {
    gemini::supports_delegation(model)
        && (!manager.permissions().browser_enabled()
            || manager
                .permissions()
                .chrome()
                .is_some_and(|pipe| pipe.active()))
}

#[cfg(feature = "desktop")]
pub(crate) async fn desktop(
    manager: &TaskManager,
    config: &Config,
    access: crate::agent::WindowsAccess,
    commands: &mut mpsc::Receiver<Control>,
    session_key: Option<&GeminiKey>,
) -> Result<()> {
    let mut stored = None;
    let (key, model) = desktop_credentials(session_key, &mut stored)?;
    // Paired voice receives its own correlated replies, never the shared task feed.
    let delegate = desktop_delegation(manager, &model);
    let graphical = Graphical::new();
    let controls = graphical.command.clone();
    let mut terminal = Terminal {
        graphical: Some(graphical),
        console: std::ptr::null_mut(),
        keys: Keys::default(),
        input: Microphone::open()?,
        output: Speakers::open()?,
        conversation: Conversation::new(Phase::Connecting),
        recovery: Recovery::default(),
        bridge: delegate.then(|| {
            Bridge::new(manager, None)
                .with_config(config)
                .with_windows_access(access)
        }),
        task_events: (delegate && !manager.permissions().browser_enabled())
            .then(|| manager.subscribe()),
        permission_notices: None,
        permission_line: None,
    };
    crate::desktop::voice("connecting");
    let run = terminal.run(key, &model);
    tokio::pin!(run);
    loop {
        tokio::select! {
            result=&mut run=>return result,
            command=commands.recv()=>match command{
                None | Some(Control::Stop)=>return Ok(()),
                Some(action)=>controls.set(Some(action)),
            }
        }
    }
}

#[derive(Default)]
struct Connection {
    deadline: Option<Instant>,
    go_away: Option<Instant>,
    sent_at: Option<Instant>,
    sent_audio: bool,
    connected_at: Option<Instant>,
    interrupted: bool,
    healthy: bool,
    calls: Calls,
    narration: Option<Narration>,
    parked: bool,
}

struct Narration {
    notice: Notice,
    audible_samples: usize,
    retry_at: Option<Instant>,
    retried: bool,
}

impl Narration {
    fn new(notice: Notice) -> Self {
        Self {
            notice,
            audible_samples: 0,
            retry_at: None,
            retried: false,
        }
    }

    fn record_audio(&mut self, pcm: &[u8]) {
        self.audible_samples = self.audible_samples.saturating_add(
            pcm.as_chunks::<2>()
                .0
                .iter()
                .filter(|sample| i16::from_le_bytes(**sample).unsigned_abs() > 64)
                .count(),
        );
    }

    fn incomplete(&self) -> bool {
        let minimum = if self.notice.result {
            MIN_NARRATION_SAMPLES
        } else {
            audio::OUTPUT_RATE as usize / 12
        };
        self.audible_samples < minimum
    }

    fn take_retry(&mut self, now: Instant) -> Option<Notice> {
        if self.retried || !self.notice.is_live() || self.retry_at.is_none_or(|at| now < at) {
            return None;
        }
        self.retry_at = None;
        self.retried = true;
        self.audible_samples = 0;
        Some(self.notice.clone())
    }
}

impl Connection {
    fn withdraw_retry(&mut self) {
        if let Some(narration) = self.narration.take() {
            narration.notice.withdraw_retry();
        }
    }

    fn can_park(&self) -> bool {
        self.calls.has_pending_result()
            && !self.interrupted
            && self
                .narration
                .as_ref()
                .is_some_and(|speech| !speech.notice.result)
    }

    fn utterance_finished(&mut self, voice: &mut Conversation, interaction_done: bool) {
        if interaction_done || (self.can_park() && voice.can_finish_generation()) {
            self.calls.end_turn();
            self.parked = !interaction_done;
            voice.turn_finished();
            if voice.phase == Phase::Draining {
                self.deadline = None;
            }
        } else {
            voice.continue_generation();
        }
    }
}

enum Attempt {
    Failed(Failure),
    Renew,
}

impl Terminal<'_> {
    fn next_key(&mut self) -> Result<Option<Key>> {
        #[cfg(feature = "desktop")]
        if let Some(gui) = &mut self.graphical {
            let phase = self.conversation.phase;
            if phase != gui.phase {
                gui.phase = phase;
                crate::desktop::voice(match phase {
                    Phase::Listening(_) => "listening",
                    Phase::Ready => "ready",
                    Phase::Speaking | Phase::Draining => "speaking",
                    Phase::Processing => "processing",
                    Phase::Reconnecting | Phase::Connecting => "connecting",
                    Phase::Interrupted => "interrupted",
                    Phase::Disconnected | Phase::Exiting => "disconnected",
                });
            }
            return Ok(gui.key(phase));
        }
        self.keys.next(self.console)
    }
    async fn run(&mut self, key: &str, model: &str) -> Result<()> {
        let mut previously_connected = false;
        loop {
            let handle = self.recovery.handle.clone();
            let (input, outbound) = mpsc::channel(32);
            let (events, incoming) = mpsc::channel(8);
            let mut connection = Connection::default();
            let outcome = {
                let delegation_options = self.bridge.as_ref().map(Bridge::delegation_options);
                let ui = self.drive(
                    &input,
                    incoming,
                    &mut connection,
                    handle.is_some(),
                    previously_connected,
                );
                let worker = gemini::worker(
                    key,
                    model,
                    handle.as_deref(),
                    delegation_options,
                    outbound,
                    events,
                );
                tokio::pin!(ui, worker);
                tokio::select! {
                    outcome = &mut ui => outcome,
                    () = &mut worker => ui.await,
                }
            }?;
            let connected = connection.connected_at.is_some();
            previously_connected |= connected;
            self.conversation.phase = Phase::Disconnected;
            self.input.discard()?;
            self.output.discard()?;
            if connection.calls.has_pending_result() || connection.narration.is_some() {
                eprintln!("Task records remain available. Ask for a result after reconnecting.");
            }

            match outcome {
                Attempt::Renew => println!("Gemini is rotating the connection."),
                Attempt::Failed(failure) => {
                    match failure.kind {
                        FailureKind::Fatal | FailureKind::Quota => {
                            eprintln!("Disconnected.");
                            return Err(failure.error);
                        }
                        FailureKind::Session if !connected && handle.is_none() => {
                            return Err(failure.error);
                        }
                        FailureKind::Session if handle.is_some() && !connection.healthy => {
                            self.recovery.fresh_session();
                            eprintln!("Gemini rejected the saved session checkpoint.");
                        }
                        _ => {}
                    }
                    eprintln!("Disconnected. {}", failure.error);
                }
            }
            let delay = self.recovery.next_retry().ok_or(Error::Turn(
                "Gemini Live recovery attempts exhausted. Launch voice mode again to reconnect.",
            ))?;
            self.conversation = Conversation::new(Phase::Reconnecting);
            println!("Reconnecting in {}s...", delay.as_secs());
            self.backoff(delay).await?;
        }
    }

    async fn backoff(&mut self, delay: Duration) -> Result<()> {
        let wait = sleep(delay);
        tokio::pin!(wait);
        let mut poll = interval(POLL_INTERVAL);
        poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = &mut wait => return Ok(()),
                _ = poll.tick() => {
                    self.print_task_progress();
                    for _ in 0..64 {
                        let Some(key) = self.next_key()? else { break };
                        self.permission_key(&key);
                    }
                },
            }
        }
    }

    async fn drive(
        &mut self,
        input: &mpsc::Sender<Input>,
        mut events: mpsc::Receiver<Event>,
        connection: &mut Connection,
        resuming: bool,
        previously_connected: bool,
    ) -> Result<Attempt> {
        let mut poll = interval(POLL_INTERVAL);
        poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut pending = None;
        loop {
            tokio::select! {
                biased;
                _ = poll.tick() => {
                    let memory = connection.calls.memory_responses();
                    if !memory.is_empty() && input.try_send(Input::ToolResponses(memory)).is_err() {
                        return Ok(retry("Could not queue the Gemini memory response."));
                    }
                    if let Some(outcome) = self.poll(input, connection, pending.is_some() || !events.is_empty())? {
                        return Ok(outcome);
                    }
                    if pending.as_ref().is_some_and(|update| self.can_play(update, connection))
                        && !self.update(pending.take().unwrap(), connection, input)?
                    {
                        return Ok(retry("Could not queue the Gemini function response."));
                    }
                }
                event = events.recv(), if pending.is_none() => match event {
                    Some(Event::Ready) => {
                        self.conversation.connected();
                        connection.connected_at = Some(Instant::now());
                        println!("Connected.");
                        if resuming {
                            if self.recovery.checkpoint_current {
                                println!("Resumed the Gemini conversation.");
                            } else {
                                println!("Resumed from Gemini's last checkpoint. Recent turns may be missing.");
                            }
                        } else if previously_connected {
                            if let Some(bridge) = &mut self.bridge {
                                bridge.fresh_session();
                            }
                            println!("Started a fresh conversation. Earlier context was lost.");
                        }
                        ready();
                    }
                    Some(Event::Update(update)) => {
                        if self.can_play(&update, connection) {
                            if !self.update(update, connection, input)? {
                                return Ok(retry("Could not queue the Gemini function response."));
                            }
                        } else {
                            // Let the speakers catch up while the bounded channel backpressures the socket.
                            pending = Some(update);
                        }
                    }
                    Some(Event::Failed(failure)) => return Ok(Attempt::Failed(failure)),
                    Some(Event::AnnouncementWithdrawn(id)) => {
                        if connection.narration.as_ref().is_some_and(|speech| speech.notice.call_id == id) {
                            connection.withdraw_retry();
                            connection.interrupted = true;
                            self.output.discard()?;
                            self.conversation.turn_finished();
                            connection.deadline = None;
                        }
                    }
                    None => return Ok(retry("The Gemini Live connection closed.")),
                },
            }
        }
    }

    fn can_play(&self, update: &Update, connection: &Connection) -> bool {
        !(self.conversation.accepts_audio() || self.can_resume(connection))
            || self
                .output
                .can_queue(update.audio.iter().map(Vec::len).sum())
    }

    fn can_resume(&self, connection: &Connection) -> bool {
        self.conversation.can_resume_generation()
            && !connection.interrupted
            && (connection.parked
                || connection.narration.as_ref().is_some_and(|speech| {
                    speech.notice.is_live() && (speech.retry_at.is_some() || !speech.notice.result)
                }))
    }

    fn poll(
        &mut self,
        input: &mpsc::Sender<Input>,
        connection: &mut Connection,
        updates_waiting: bool,
    ) -> Result<Option<Attempt>> {
        let now = Instant::now();
        self.print_task_progress();
        if connection
            .connected_at
            .is_some_and(|at| !connection.healthy && now - at >= Duration::from_secs(45))
        {
            self.recovery.healthy();
            connection.healthy = true;
        }

        match self.controls(input, connection)? {
            Some(outcome) => return Ok(Some(outcome)),
            None if self.conversation.phase == Phase::Ready
                && connection.go_away.is_some_and(|at| now >= at) =>
            {
                return Ok(Some(Attempt::Renew));
            }
            None => {}
        }

        if let Phase::Listening(_) = self.conversation.phase {
            // controls() can set the release deadline during this very poll.
            let finish = connection
                .deadline
                .is_some_and(|time| Instant::now() >= time);
            if !self.capture(input, connection, finish)? {
                return Ok(Some(retry(
                    "The connection fell behind microphone capture. Please repeat the last message.",
                )));
            }
        } else if connection.deadline.is_some_and(|time| now >= time) {
            if connection.can_park()
                && connection
                    .narration
                    .as_ref()
                    .is_some_and(|speech| speech.retried)
                && !self.conversation.heard_audio
            {
                // The async receipt can be ignored even after a retry. Release
                // the console and leave the original task result stream open.
                connection.utterance_finished(&mut self.conversation, false);
            } else {
                let message = if self.conversation.phase == Phase::Interrupted {
                    "Gemini did not finish the interrupted turn in time."
                } else if connection.narration.is_some() {
                    "Gemini did not finish narrating the task. The task record is retained."
                } else {
                    "Gemini did not complete the voice turn in time. Please repeat the last message."
                };
                return Ok(Some(retry(message)));
            }
        }

        #[cfg(feature = "desktop")]
        if let Some(gui) = &mut self.graphical
            && matches!(self.conversation.phase, Phase::Speaking | Phase::Draining)
        {
            gui.meter("speaking", || self.output.playing_level());
        }
        if matches!(self.conversation.phase, Phase::Speaking | Phase::Draining)
            && self.output.drained()?
            && self.conversation.playback_finished()
        {
            connection.deadline = None;
            if !connection.interrupted {
                if self.conversation.heard_audio {
                    connection.healthy = true;
                    self.recovery.healthy();
                } else {
                    println!("Gemini finished the turn without spoken audio.");
                }
            }
            if let Some(speech) = &mut connection.narration {
                if !speech.incomplete() || connection.interrupted || !speech.notice.is_live() {
                    connection.narration = None;
                } else if speech.retried {
                    eprintln!(
                        "Gemini did not finish narrating {} task {}. The task record is available.",
                        speech.notice.provider, speech.notice.task_id
                    );
                    connection.narration = None;
                } else {
                    speech.retry_at = Some(now + NARRATION_GRACE);
                }
            }
            if let Some(reconnect_at) = &mut connection.go_away {
                *reconnect_at = now + CHECKPOINT_GRACE;
            } else {
                ready();
            }
        }
        if let Some(speech) = &mut connection.narration
            && !updates_waiting
            && connection.go_away.is_none()
            && self.conversation.notification_ready()
            && speech.retry_at.is_some_and(|at| now >= at)
        {
            if !speech.notice.is_live() {
                connection.narration = None;
            } else if let Some(notice) = speech.take_retry(now) {
                let receipt = !notice.result;
                if input.try_send(Input::Narration(notice)).is_err() {
                    return Ok(Some(retry(
                        "Could not queue Gemini narration. The task record is retained.",
                    )));
                }
                self.start_narration(connection, now);
                if receipt {
                    connection.deadline = Some(now + ACK_RETRY_TIMEOUT);
                }
            }
        }
        if !updates_waiting
            && connection.narration.is_none()
            && let Some(response) = self.bridge.as_ref().and_then(|bridge| {
                bridge.next_notification(
                    &mut connection.calls,
                    &self.conversation,
                    connection.go_away.is_some(),
                    now,
                )
            })
        {
            let speaks = response.speaks();
            let notice = response.notice();
            let message = if speaks {
                Input::TaskAnnouncement(response)
            } else {
                Input::ToolResponses(vec![response])
            };
            if input.try_send(message).is_err() {
                return Ok(Some(retry(
                    "Could not queue the task result. The result is retained for retrieval.",
                )));
            }
            if speaks {
                if let Some(notice) = notice {
                    println!(
                        "Queued {} task {} result for Gemini narration.",
                        notice.provider, notice.task_id
                    );
                    connection.narration = Some(Narration::new(notice));
                }
                self.start_narration(connection, now);
            }
        }
        Ok(None)
    }

    fn start_narration(&mut self, connection: &mut Connection, now: Instant) {
        self.recovery.checkpoint_current = false;
        self.conversation.announce_task_result();
        connection.calls.recording_started();
        connection.parked = false;
        connection.interrupted = false;
        connection.sent_at = Some(now);
        connection.deadline = Some(now + REPLY_TIMEOUT);
    }

    fn print_task_progress(&mut self) {
        if let Some(notices) = &mut self.permission_notices
            && notices.has_changed().unwrap_or(false)
            && let Some(notice) = notices.borrow_and_update().clone()
        {
            task_cli::print_approval(notice);
            println!("Press F9 to enter a local permission command.");
        }
        let Some(events) = &mut self.task_events else {
            return;
        };
        for _ in 0..16 {
            match events.try_recv() {
                Ok(TaskEvent {
                    id,
                    provider,
                    kind: TaskEventKind::State(state),
                }) => {
                    println!("{provider} task {id} {state:?}.");
                    if state.terminal()
                        && let Some(status) = self
                            .bridge
                            .as_ref()
                            .and_then(|bridge| bridge.task_status(&id))
                    {
                        if let Some(usage) = status.usage {
                            println!("{provider} task {id} usage: {usage}.");
                        }
                        if let Some(error) = status.error {
                            eprintln!("{provider} task {id}: {:?}. {}", error.kind, error.message);
                        }
                    }
                }
                Ok(TaskEvent {
                    id,
                    provider,
                    kind: TaskEventKind::Progress(progress),
                }) => {
                    println!("{provider} task {id}. {progress}");
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => break,
            }
        }
    }

    fn controls(
        &mut self,
        input: &mpsc::Sender<Input>,
        connection: &mut Connection,
    ) -> Result<Option<Attempt>> {
        for _ in 0..64 {
            let Some(key) = self.next_key()? else {
                break;
            };
            if self.permission_key(&key) {
                continue;
            }
            match (key, self.conversation.phase) {
                (Key::Press(trigger), Phase::Ready) if connection.go_away.is_none() => {
                    self.input.start()?;
                    self.conversation.listen(trigger);
                    connection.calls.recording_started();
                    connection.withdraw_retry();
                    connection.parked = false;
                    connection.sent_audio = false;
                    connection.sent_at = None;
                    connection.interrupted = false;
                    connection.deadline = Some(Instant::now() + RECORD_LIMIT);
                    println!("Listening...");
                }
                (Key::SpaceReleased, Phase::Listening(Trigger::Space))
                | (Key::Press(Trigger::Enter), Phase::Listening(Trigger::Enter)) => {
                    connection.deadline = Some(Instant::now());
                    break;
                }
                (Key::Escape, Phase::Listening(_)) => {
                    self.input.discard()?;
                    if connection.sent_audio {
                        return Ok(Some(retry(
                            "Recording cancelled. Reopening the Gemini connection.",
                        )));
                    }
                    self.conversation.stop_listening(false);
                    connection.deadline = None;
                    ready();
                }
                (Key::Escape, Phase::Processing | Phase::Speaking | Phase::Draining) => {
                    connection.calls.end_turn();
                    connection.withdraw_retry();
                    connection.parked = false;
                    self.output.discard()?;
                    connection.interrupted = true;
                    println!("Interrupted.");
                    if self.conversation.interrupt() && input.try_send(Input::Start).is_err() {
                        return Ok(Some(retry("Could not signal the interruption to Gemini.")));
                    }
                    if self.conversation.phase == Phase::Interrupted {
                        connection.deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    fn permission_key(&mut self, key: &Key) -> bool {
        let Some(bridge) = self
            .bridge
            .as_ref()
            .filter(|bridge| bridge.permissions().enabled())
        else {
            return false;
        };
        let permissions = bridge.permissions();
        if matches!(key, Key::Permissions)
            && !matches!(self.conversation.phase, Phase::Listening(_))
        {
            self.permission_line = Some(String::new());
            println!(
                "Type /approve CODE, /deny CODE, /permissions, /revoke ID or /revoke-all, then press Enter. Esc leaves this local input."
            );
            return true;
        }
        let Some(line) = self.permission_line.as_mut() else {
            return false;
        };
        match key {
            Key::Escape => self.permission_line = None,
            Key::Backspace => {
                line.pop();
            }
            Key::Press(Trigger::Enter) => {
                let line = self.permission_line.take().unwrap();
                let (command, argument) = line
                    .trim()
                    .split_once(char::is_whitespace)
                    .unwrap_or((line.trim(), ""));
                let argument = argument.trim();
                if matches!(command, "/approve" | "/deny") {
                    if argument
                        .parse()
                        .is_ok_and(|code| permissions.decide(code, command == "/approve"))
                    {
                        println!("Local decision recorded.");
                    } else {
                        println!("No active permission request matches that code.");
                    }
                } else {
                    task_cli::manage_permissions(permissions, command, argument);
                }
            }
            Key::Press(Trigger::Space) if line.len() < 120 => line.push(' '),
            Key::Text(ch) if line.len() < 120 => line.push(*ch),
            _ => {}
        }
        true
    }

    fn capture(
        &mut self,
        input: &mpsc::Sender<Input>,
        connection: &mut Connection,
        finish: bool,
    ) -> Result<bool> {
        if finish {
            for chunk in self.input.finish()? {
                if !self.send_audio(input, connection, chunk) {
                    return Ok(false);
                }
            }
            self.conversation.stop_listening(connection.sent_audio);
            if !connection.sent_audio {
                println!("No audio captured. Hold Space while speaking.");
                connection.deadline = None;
                if connection.go_away.is_none() {
                    ready();
                }
                return Ok(true);
            }
            if input.try_send(Input::End).is_err() {
                return Ok(false);
            }
            if let Some(bridge) = &self.bridge {
                bridge.begin_turn(&mut connection.calls);
            }
            let now = Instant::now();
            connection.sent_at = Some(now);
            connection.deadline = Some(now + REPLY_TIMEOUT);
            println!("Processing...");
        } else {
            // A delayed tick can return several 40 ms buffers at once.
            for _ in 0..12 {
                let Some(chunk) = self.input.next_chunk()? else {
                    break;
                };
                #[cfg(feature = "desktop")]
                if let Some(gui) = &mut self.graphical {
                    gui.meter("listening", || audio::level(&chunk));
                }
                if !self.send_audio(input, connection, chunk) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn send_audio(
        &mut self,
        input: &mpsc::Sender<Input>,
        connection: &mut Connection,
        chunk: Vec<u8>,
    ) -> bool {
        if chunk.is_empty() {
            return true;
        }
        self.recovery.checkpoint_current = false;
        if self.conversation.begin_activity() && input.try_send(Input::Start).is_err() {
            return false;
        }
        connection.sent_audio = true;
        input.try_send(Input::Audio(chunk)).is_ok()
    }

    fn update(
        &mut self,
        update: Update,
        connection: &mut Connection,
        input: &mpsc::Sender<Input>,
    ) -> Result<bool> {
        if update.interrupted
            && matches!(
                self.conversation.phase,
                Phase::Processing | Phase::Speaking | Phase::Interrupted
            )
        {
            self.output.discard()?;
            connection.calls.end_turn();
            connection.withdraw_retry();
            connection.parked = false;
            self.conversation.provider_interrupted();
            if !connection.interrupted {
                println!("Gemini interrupted the reply.");
            }
            connection.interrupted = true;
            connection.deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
        }
        if let Some(bridge) = &mut self.bridge {
            if let Some(text) = update.input_text.as_deref() {
                connection.calls.record_transcript(text);
            }
            let notice_withdrawn = connection
                .narration
                .as_ref()
                .is_some_and(|speech| update.cancelled_calls.contains(&speech.notice.call_id));
            bridge.cancel_calls(&mut connection.calls, update.cancelled_calls);
            if notice_withdrawn {
                connection.withdraw_retry();
                connection.parked = false;
                if self.conversation.can_finish_generation() {
                    self.output.discard()?;
                    connection.interrupted = true;
                    self.conversation.provider_interrupted();
                    connection.deadline = Some(Instant::now() + INTERRUPT_TIMEOUT);
                }
            }
            let responses = bridge.handle(&mut connection.calls, update.tool_calls);
            if !responses.is_empty() {
                if let Some(notice) = responses
                    .iter()
                    .filter(|reply| reply.will_continue)
                    .find_map(|reply| reply.notice())
                {
                    println!("Accepted {} task {}.", notice.provider, notice.task_id);
                    connection.narration = Some(Narration::new(notice));
                }
                if input.try_send(Input::ToolResponses(responses)).is_err() {
                    return Ok(false);
                }
            }
        }
        if let Some(text) = update.input_text {
            println!("You: {text}");
        }
        if !update.audio.is_empty() && self.can_resume(connection) {
            self.conversation.resume_generation();
            if let Some(speech) = &mut connection.narration {
                speech.retry_at = None;
            }
        }
        if self.conversation.accepts_audio() {
            if let Some(text) = update.output_text {
                println!("Gemini: {text}");
            }
            if !update.audio.is_empty() {
                self.output.drained()?;
                for audio in update.audio {
                    if let Some(speech) = &mut connection.narration {
                        speech.record_audio(&audio);
                    }
                    self.output.queue(audio)?;
                }
                if !self.conversation.heard_audio {
                    if let Some(sent) = connection.sent_at {
                        println!(
                            "Speaking... ({:.2}s to first audio)",
                            sent.elapsed().as_secs_f64()
                        );
                    } else {
                        println!("Speaking...");
                    }
                }
                self.conversation.received_audio();
                connection.deadline = Some(Instant::now() + REPLY_TIMEOUT);
            }
        }
        if update.generation_done && self.conversation.accepts_audio() {
            self.conversation.generating_finished();
        }
        if update.utterance_done {
            connection.utterance_finished(&mut self.conversation, update.turn_done);
        }
        if let Some(total) = update.total_tokens {
            println!("Gemini reported {total} total tokens.");
        }
        if let Some(handle) = update.resume_handle {
            let turn_active = !matches!(self.conversation.phase, Phase::Ready | Phase::Draining);
            self.recovery.checkpoint(handle, turn_active);
        }
        if update.go_away {
            connection
                .go_away
                .get_or_insert(Instant::now() + CHECKPOINT_GRACE);
        }
        Ok(true)
    }
}

fn retry(message: &'static str) -> Attempt {
    Attempt::Failed(Failure::retry(message))
}

fn ready() {
    println!("Ready — hold Space to talk, or use Enter to start and stop.");
}

enum Key {
    Press(Trigger),
    SpaceReleased,
    Escape,
    Permissions,
    Backspace,
    Text(char),
    Other,
}

#[derive(Default)]
struct Keys {
    space: bool,
    enter: bool,
    escape: bool,
}

impl Keys {
    fn decode(&mut self, code: u16, down: bool) -> Key {
        match code {
            0x20 if std::mem::replace(&mut self.space, down) != down => {
                if down {
                    Key::Press(Trigger::Space)
                } else {
                    Key::SpaceReleased
                }
            }
            0x0d if !std::mem::replace(&mut self.enter, down) && down => Key::Press(Trigger::Enter),
            0x1b if !std::mem::replace(&mut self.escape, down) && down => Key::Escape,
            0x78 if down => Key::Permissions,
            0x08 if down => Key::Backspace,
            _ => Key::Other,
        }
    }
}

fn console_input() -> Result<HANDLE> {
    // Read key events from this console only.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut mode = 0;
    if handle.is_null()
        || handle == INVALID_HANDLE_VALUE
        || unsafe { GetConsoleMode(handle, &mut mode) } == 0
    {
        return Err(Error::Setup(
            "Run voice from an interactive Windows PowerShell or Windows Terminal window.".into(),
        ));
    }
    Ok(handle)
}

impl Keys {
    fn next(&mut self, console: HANDLE) -> Result<Option<Key>> {
        let mut count = 0;
        if unsafe { GetNumberOfConsoleInputEvents(console, &mut count) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if count == 0 {
            return Ok(None);
        }
        let mut record = INPUT_RECORD::default();
        // Voice is the sole console reader. ReadConsoleInputW returns immediately for pending events.
        if unsafe { ReadConsoleInputW(console, &mut record, 1, &mut count) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if count == 0 || record.EventType as u32 != KEY_EVENT {
            return Ok(Some(Key::Other));
        }
        let key = unsafe { record.Event.KeyEvent };
        let decoded = self.decode(key.wVirtualKeyCode, key.bKeyDown != 0);
        if matches!(decoded, Key::Other)
            && key.bKeyDown != 0
            && let Some(ch) = char::from_u32(u32::from(unsafe { key.uChar.UnicodeChar }))
            && ch.is_ascii_graphic()
        {
            return Ok(Some(Key::Text(ch)));
        }
        Ok(Some(decoded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(feature = "desktop")]
    #[test]
    fn paired_voice_delegation_requires_a_supported_model_and_live_pairing() {
        use crate::agent::browser::live::Connection;
        let (manager, _) = TaskManager::new();
        let enabled = || desktop_delegation(&manager, "gemini-4-live");
        assert!(enabled());
        let (pipe, key) = Connection::new().unwrap();
        let _peer = Connection::fixture_pipe(&key);
        assert!(manager.permissions().attach_chrome(pipe));
        assert!(enabled());
        assert!(!desktop_delegation(&manager, "conversation-only"));
        manager.permissions().revoke(None);
        assert!(!enabled());
        assert!(manager.permissions().detach_chrome(false));
        assert!(enabled());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn orb_release_is_not_a_toggle_and_cannot_start_recording_late() {
        let mut gui = Graphical::new();
        let (end, release) = tokio::sync::oneshot::channel();
        gui.command.set(Some(Control::Hold(release)));
        end.send(()).unwrap();
        assert!(gui.key(Phase::Ready).is_none());
        let (end, release) = tokio::sync::oneshot::channel();
        gui.command.set(Some(Control::Hold(release)));
        assert!(gui.key(Phase::Connecting).is_none());
        assert!(gui.key(Phase::Ready).is_none());
        assert!(end.is_closed());
        let (end, release) = tokio::sync::oneshot::channel();
        gui.command.set(Some(Control::Hold(release)));
        assert!(matches!(
            gui.key(Phase::Ready),
            Some(Key::Press(Trigger::Space))
        ));
        let listening = Phase::Listening(Trigger::Space);
        assert!(gui.key(listening).is_none());
        end.send(()).unwrap();
        assert!(matches!(gui.key(listening), Some(Key::SpaceReleased)));
        // A repeated poll before the phase changes must not turn Finish into Cancel.
        assert!(gui.key(listening).is_none());
        assert!(gui.key(Phase::Ready).is_none());
        let (end, release) = tokio::sync::oneshot::channel();
        gui.command.set(Some(Control::Hold(release)));
        assert!(matches!(
            gui.key(Phase::Ready),
            Some(Key::Press(Trigger::Space))
        ));
        drop(end);
        assert!(matches!(gui.key(listening), Some(Key::Escape)));
        assert!(gui.key(Phase::Ready).is_none());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn desktop_gemini_vault_encrypts_reloads_replaces_and_forgets() {
        use crate::chatgpt::vault::Vault;
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().into());
        assert!(GeminiKey::load_from(&vault).unwrap().is_none());
        let first = GeminiKey("fixture-first-key".into());
        first.save_to(&vault).unwrap();
        let path = dir.path().join("credentials.dpapi");
        let encrypted = std::fs::read(&path).unwrap();
        assert!(
            !encrypted
                .windows(first.0.len())
                .any(|chunk| chunk == first.0.as_bytes())
        );
        let reopened = Vault::at(dir.path().into());
        assert_eq!(GeminiKey::load_from(&reopened).unwrap().unwrap().0, first.0);
        let next = GeminiKey("fixture-replacement-key".into());
        let held = vault.lock().unwrap();
        assert!(next.save_to(&reopened).is_err());
        drop(held);
        assert!(GeminiKey("invalid key".into()).save_to(&vault).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), encrypted);
        next.save_to(&reopened).unwrap();
        assert_eq!(GeminiKey::load_from(&vault).unwrap().unwrap().0, next.0);
        vault.lock().unwrap().clear_value().unwrap();
        assert!(!path.exists());
        assert!(GeminiKey::load_from(&reopened).unwrap().is_none());
        std::fs::write(&path, b"invalid record").unwrap();
        assert!(GeminiKey::load_from(&vault).is_err());
    }

    fn accepted_notice(manager: &TaskManager, connection: &mut Connection) -> Notice {
        let mut bridge = Bridge::new(manager, None);
        bridge.begin_turn(&mut connection.calls);
        let calls = Update::parse(&json!({"toolCall": {"functionCalls":[
            {"id":"inspect","name":"submit_task","args":{"instruction":"Inspect processor load."}}
        ]}}))
        .unwrap()
        .tool_calls;
        bridge
            .handle(&mut connection.calls, calls)
            .remove(0)
            .notice()
            .unwrap()
    }

    #[test]
    fn result_audio_keeps_playing_across_in_progress_boundary() {
        let (manager, _worker) = TaskManager::new();
        let mut connection = Connection::default();
        let mut notice = accepted_notice(&manager, &mut connection);
        notice.result = true;
        connection.narration = Some(Narration::new(notice));
        let mut voice = Conversation::new(Phase::Ready);
        voice.announce_task_result();
        voice.received_audio();
        voice.generating_finished();
        let partial = Update::parse(&json!({"serverContent":{
            "turnComplete":true,"interactionStatus":"IN_PROGRESS"
        }}))
        .unwrap();
        connection.utterance_finished(&mut voice, partial.turn_done);
        assert!(voice.accepts_audio());
        assert!(!connection.parked);
        assert!(!voice.playback_finished());
        voice.received_audio();
        connection.utterance_finished(&mut voice, true);
        assert!(!voice.accepts_audio());
        assert!(voice.playback_finished());
    }

    #[test]
    fn silent_async_receipt_yields_while_work_runs_and_retries_only_once() {
        let (manager, _worker) = TaskManager::new();
        let mut connection = Connection::default();
        let notice = accepted_notice(&manager, &mut connection);
        connection.narration = Some(Narration::new(notice));
        let mut voice = Conversation::new(Phase::Processing);
        connection.utterance_finished(&mut voice, false);
        assert!(connection.parked && voice.playback_finished());
        assert!(voice.notification_ready());
        let speech = connection.narration.as_mut().unwrap();
        assert!(speech.incomplete());
        let now = Instant::now();
        speech.retry_at = Some(now + NARRATION_GRACE);
        assert!(speech.take_retry(now).is_none());
        assert!(speech.take_retry(now + NARRATION_GRACE).is_some());
        assert!(speech.take_retry(now + NARRATION_GRACE).is_none());
        assert_eq!(manager.recent_tasks(16).len(), 1);
    }

    #[test]
    fn silent_or_fragmentary_result_is_distinct_from_complete_pcm() {
        let (manager, _worker) = TaskManager::new();
        let mut notice = accepted_notice(&manager, &mut Connection::default());
        notice.result = true;
        let mut speech = Narration::new(notice);
        speech.record_audio(&vec![0; 48_000]);
        assert!(speech.incomplete());
        speech.record_audio(&[128, 0].repeat(2_400));
        assert!(speech.incomplete());
        speech.record_audio(&[128, 0].repeat(MIN_NARRATION_SAMPLES));
        assert!(!speech.incomplete());
        speech.notice.withdraw_retry();
        speech.retry_at = Some(Instant::now());
        assert!(speech.take_retry(Instant::now()).is_none());
    }

    #[test]
    fn held_keys_do_not_toggle_or_interrupt_repeatedly() {
        let mut keys = Keys::default();
        assert!(matches!(
            keys.decode(0x0d, true),
            Key::Press(Trigger::Enter)
        ));
        assert!(matches!(keys.decode(0x0d, true), Key::Other));
        assert!(matches!(keys.decode(0x0d, false), Key::Other));
        assert!(matches!(
            keys.decode(0x0d, true),
            Key::Press(Trigger::Enter)
        ));
        assert!(matches!(
            keys.decode(0x20, true),
            Key::Press(Trigger::Space)
        ));
        assert!(matches!(keys.decode(0x20, false), Key::SpaceReleased));
        assert!(matches!(keys.decode(0x1b, true), Key::Escape));
        assert!(matches!(keys.decode(0x1b, true), Key::Other));
    }
}
