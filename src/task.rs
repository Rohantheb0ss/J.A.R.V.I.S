use std::{
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, mpsc, watch};

use crate::{codex, config::Config};

const HISTORY_LIMIT: usize = 16;
const ACTIVITY_LIMIT: usize = 16;
const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TaskId(String);

impl TaskId {
    #[cfg(windows)]
    pub(crate) fn local_access() -> Self {
        Self("local access".into())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskState {
    Queued,
    Running,
    AwaitingApproval,
    Cancelling,
    Cancelled,
    Completed,
    Partial,
    Failed,
}

impl TaskState {
    pub(crate) fn terminal(self) -> bool {
        self.has_result() || matches!(self, Self::Cancelled | Self::Failed)
    }

    pub(crate) fn has_result(self) -> bool {
        matches!(self, Self::Completed | Self::Partial)
    }

    fn allows(self, next: Self) -> bool {
        use TaskState::*;
        matches!(
            (self, next),
            (Queued, Running | Cancelled)
                | (
                    Running,
                    AwaitingApproval | Cancelling | Completed | Partial | Failed | Cancelled
                )
                | (
                    AwaitingApproval,
                    Running | Cancelling | Completed | Partial | Failed | Cancelled
                )
                | (Cancelling, Completed | Partial | Failed | Cancelled)
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum TaskProvider {
    #[default]
    #[value(name = "chatgpt")]
    ChatGpt,
    Codex,
}

impl TaskProvider {
    #[cfg(windows)]
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::ChatGpt => "chatgpt",
            Self::Codex => "codex",
        }
    }
}

impl fmt::Display for TaskProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChatGpt => f.write_str("Native ChatGPT"),
            Self::Codex => f.write_str("Codex"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskPermissions {
    ReadOnly,
    #[cfg(windows)]
    DesktopControl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApprovalKind {
    Command,
    FileChange,
    Permissions,
    ExternalInput,
}

impl fmt::Display for ApprovalKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Command => "command execution",
            Self::FileChange => "file changes",
            Self::Permissions => "additional permissions",
            Self::ExternalInput => "external input",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    Preparing,
    TurnStarted,
    AgentStarted,
    ModelTurn(usize),
    NativeToolRequested(&'static str),
    #[cfg(windows)]
    UserAttention,
    #[cfg(windows)]
    Chrome {
        operation: &'static str,
        tab: Option<u32>,
        state: &'static str,
        bytes: Option<u64>,
    },
    NativeActionOutcome(&'static str, &'static str),
    NativeToolFinished(&'static str, Option<&'static str>),
    #[cfg(windows)]
    GoalStep(usize, usize),
    #[cfg(windows)]
    WorkerStep(usize, usize),
    #[cfg(windows)]
    FilesystemScan {
        files: u32,
        directories: u32,
        bytes: u64,
        skipped: u32,
    },
    ToolStarted(ApprovalKind),
    ToolFinished(ApprovalKind),
    ApprovalRequested(ApprovalKind),
    ApprovalDeclined(ApprovalKind),
}

impl fmt::Display for Progress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preparing => f.write_str("Checking provider and model."),
            Self::TurnStarted => f.write_str("Provider accepted the turn."),
            Self::AgentStarted => f.write_str("Agent started."),
            Self::ModelTurn(number) => write!(f, "Model turn {number} started."),
            Self::NativeToolRequested(name) => write!(f, "Tool requested: {name}."),
            #[cfg(windows)]
            Self::UserAttention => f.write_str("Task needs your input. Check the terminal."),
            #[cfg(windows)]
            Self::Chrome {
                operation,
                tab,
                state,
                bytes,
            } => {
                write!(f, "Chrome {operation}")?;
                if let Some(id) = tab {
                    write!(f, " t{id}")?;
                }
                write!(f, " {state}")?;
                if let Some(n) = bytes {
                    write!(f, " ({n} bytes)")?;
                }
                Ok(())
            }
            Self::NativeActionOutcome(name, status) => {
                write!(f, "Windows action outcome: {name} ({status}).")
            }
            Self::NativeToolFinished(name, None) => write!(f, "Tool completed: {name}."),
            Self::NativeToolFinished(name, Some(code)) => {
                write!(f, "Tool rejected or failed: {name} ({code}).")
            }
            #[cfg(windows)]
            Self::GoalStep(step, total) => write!(f, "Approved goal step {step} of {total}."),
            #[cfg(windows)]
            Self::WorkerStep(step, total) => write!(f, "Local worker step {step} of {total}."),
            #[cfg(windows)]
            Self::FilesystemScan {
                files,
                directories,
                bytes,
                skipped,
            } => write!(
                f,
                "Filesystem scan: {files} files, {directories} directories, {bytes} logical bytes, {skipped} skipped."
            ),
            Self::ToolStarted(kind) => write!(f, "Provider started an item for {kind}."),
            Self::ToolFinished(kind) => write!(f, "Provider closed an item for {kind}."),
            Self::ApprovalRequested(kind) => write!(f, "Provider requested approval for {kind}."),
            Self::ApprovalDeclined(kind) => write!(
                f,
                "Declined approval for {kind} under the read-only policy."
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskErrorKind {
    ProviderUnavailable,
    Authentication,
    ModelUnavailable,
    UsageLimit,
    Timeout,
    #[cfg(windows)]
    ExecutionLimit,
    #[cfg(windows)]
    Checkpoint,
    Disconnected,
    Protocol,
    ApprovalDenied,
    ProviderFailure,
}

#[derive(Clone, Debug)]
pub(crate) struct TaskError {
    pub(crate) kind: TaskErrorKind,
    pub(crate) message: String,
}

impl TaskError {
    pub(crate) fn new(kind: TaskErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct SubmitTask {
    pub(crate) instruction: String,
    pub(crate) provider: TaskProvider,
    pub(crate) preferences: ModelPreferences,
    pub(crate) context: TaskContext,
    #[cfg(windows)]
    pub(crate) windows_access: crate::agent::WindowsAccess,
    #[cfg(windows)]
    pub(crate) desktop: crate::agent::DesktopGrant,
    #[cfg(windows)]
    pub(crate) permanent_deletion: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ModelPreferences {
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
}

impl ModelPreferences {
    pub(crate) fn resolve<'a>(
        &'a self,
        provider: TaskProvider,
        config: &'a Config,
    ) -> (Option<&'a str>, Option<&'a str>) {
        let (model, effort) = match provider {
            TaskProvider::ChatGpt => (&config.chatgpt.model, &config.chatgpt.reasoning_effort),
            TaskProvider::Codex => (&config.model, &config.reasoning_effort),
        };
        (
            self.model
                .as_deref()
                .or(model.as_deref())
                .filter(|m| *m != "default"),
            self.effort
                .as_deref()
                .or(effort.as_deref())
                .filter(|e| *e != "default"),
        )
    }
}

#[derive(Clone, Default)]
pub(crate) enum TaskContext {
    #[default]
    None,
    CodexAttachment(String),
    #[cfg(windows)]
    NativeFiles(crate::agent::FileGrants),
    #[cfg(windows)]
    Automation(crate::automation::Run),
    #[cfg(windows)]
    AutomationStage(crate::automation::Mode, Option<crate::automation::Root>),
    #[cfg(windows)]
    Worker(crate::agent::worker::Plan),
    #[cfg(windows)]
    PairedVoice(u64),
    #[cfg(all(windows, feature = "desktop"))]
    PilotPointer(std::sync::Weak<crate::desktop::takeover::Control>),
}

impl TaskContext {
    fn description(&self) -> String {
        match self {
            Self::None => "No additional file context".into(),
            Self::CodexAttachment(_) => "User-selected reference attachment".into(),
            #[cfg(windows)]
            Self::NativeFiles(grants) => grants.describe(),
            #[cfg(windows)]
            Self::Automation(_) | Self::AutomationStage(..) => "Reviewed local goal".into(),
            #[cfg(windows)]
            Self::Worker(_) => "Explicit local worker plan".into(),
            #[cfg(windows)]
            Self::PairedVoice(_) => "Isolated read-only voice task".into(),
            #[cfg(all(windows, feature = "desktop"))]
            Self::PilotPointer(_) => "One reviewed physical click in paired Chrome".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TaskUsage {
    pub(crate) input_tokens: u64,
    pub(crate) output_tokens: u64,
    pub(crate) turn_coverage: Option<(usize, usize)>,
}

impl fmt::Display for TaskUsage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} input tokens, {} output tokens",
            self.input_tokens, self.output_tokens
        )?;
        if let Some((reported, total)) = self.turn_coverage {
            write!(f, " across {reported} of {total} model turns")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TaskStatus {
    #[cfg(windows)]
    pub(crate) voice_session: Option<u64>,
    pub(crate) id: TaskId,
    pub(crate) provider: TaskProvider,
    pub(crate) permissions: TaskPermissions,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) context: String,
    #[cfg(windows)]
    pub(crate) windows_access: crate::agent::WindowsAccess,
    pub(crate) created_at: SystemTime,
    pub(crate) started_at: Option<SystemTime>,
    pub(crate) finished_at: Option<SystemTime>,
    pub(crate) state: TaskState,
    pub(crate) progress: Option<Progress>,
    pub(crate) tool_activity: VecDeque<Progress>,
    pub(crate) usage: Option<TaskUsage>,
    pub(crate) error: Option<TaskError>,
    #[cfg(windows)]
    pub(crate) worker: Option<crate::agent::worker::PlanReport>,
}

#[derive(Clone, Debug)]
pub(crate) struct TaskResult {
    pub(crate) text: String,
    pub(crate) truncated: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum TaskEventKind {
    State(TaskState),
    Progress(Progress),
    Output(String),
}

#[derive(Clone, Debug)]
pub(crate) struct TaskEvent {
    pub(crate) id: TaskId,
    #[cfg(windows)]
    pub(crate) provider: TaskProvider,
    pub(crate) kind: TaskEventKind,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RequestError {
    #[error("Enter a non-empty task instruction.")]
    EmptyInstruction,
    #[error(
        "Task input is too large. Instructions are limited to 16 KiB for ChatGPT or 64 KiB for Codex. Codex attachments are limited to 64 KiB."
    )]
    InputTooLarge,
    #[error("This file context is unavailable for the selected task provider.")]
    InvalidContext,
    #[error("A task is active. Use /status or /cancel.")]
    Busy,
    #[error("The task manager is shutting down.")]
    Closed,
    #[error("No task with that ID is available in this session.")]
    UnknownTask,
}

struct Record {
    status: TaskStatus,
    work: Arc<SubmitTask>,
    cancel: watch::Sender<bool>,
    output: TaskResult,
    answer: Option<TaskResult>,
    approval_declined: bool,
    #[cfg(windows)]
    stage_actions: [bool; 3],
    #[cfg(windows)]
    sources: Vec<crate::automation::ResearchSource>,
}

impl Record {
    fn transition(&mut self, next: TaskState) -> bool {
        if !self.status.state.allows(next) {
            return false;
        }
        self.status.state = next;
        if next == TaskState::Running && self.status.started_at.is_none() {
            self.status.started_at = Some(SystemTime::now());
        }
        if next.terminal() {
            self.status.finished_at = Some(SystemTime::now());
        }
        true
    }
}

struct State {
    tasks: VecDeque<Record>,
    next: usize,
    closed: bool,
}

#[derive(Clone)]
struct Shared {
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<TaskEvent>,
    #[cfg(windows)]
    permissions: crate::permissions::Permissions,
    #[cfg(windows)]
    memory: Arc<std::sync::OnceLock<crate::memory::Memory>>,
}

impl Shared {
    fn emit(&self, record: &Record, kind: TaskEventKind) {
        let _ = self.events.send(TaskEvent {
            id: record.status.id.clone(),
            #[cfg(windows)]
            provider: record.status.provider,
            kind,
        });
    }

    fn transition(&self, record: &mut Record, next: TaskState) -> bool {
        if !record.transition(next) {
            return false;
        }
        self.emit(record, TaskEventKind::State(next));
        true
    }

    fn update(&self, id: &TaskId, f: impl FnOnce(&mut Record)) {
        let mut state = self.state.lock().unwrap();
        if let Some(record) = state.tasks.iter_mut().find(|r| &r.status.id == id)
            && !record.status.state.terminal()
        {
            f(record);
        }
    }
}

pub(crate) struct TaskManager {
    shared: Shared,
    jobs: mpsc::Sender<()>,
    namespace: String,
}

pub(crate) struct TaskWorker {
    shared: Shared,
    jobs: mpsc::Receiver<()>,
}

#[cfg(windows)]
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TaskTarget {
    Current,
    Latest,
    Previous,
    LatestCompleted,
}

impl TaskManager {
    pub(crate) fn new() -> (Self, TaskWorker) {
        let (jobs, receive) = mpsc::channel(1);
        let (events, _) = broadcast::channel(64);
        let shared = Shared {
            state: Arc::new(Mutex::new(State {
                tasks: VecDeque::new(),
                next: 0,
                closed: false,
            })),
            events,
            #[cfg(windows)]
            permissions: Default::default(),
            #[cfg(windows)]
            memory: Default::default(),
        };
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static MANAGERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let manager = MANAGERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let namespace = format!("{:x}-{time:x}-{manager:x}", std::process::id());
        (
            Self {
                shared: shared.clone(),
                jobs,
                namespace,
            },
            TaskWorker {
                shared,
                jobs: receive,
            },
        )
    }

    pub(crate) fn submit_task(&self, work: SubmitTask) -> Result<TaskId, RequestError> {
        self.queue(work, None)
    }

    #[cfg(windows)]
    pub(crate) fn configure_memory(&self, settings: &crate::config::MemoryConfig) {
        if let Some(memory) = crate::memory::Memory::new(settings, false) {
            let _ = self.shared.memory.set(memory);
        }
    }

    #[cfg(windows)]
    pub(crate) fn memory(&self) -> Option<&crate::memory::Memory> {
        self.shared.memory.get()
    }

    #[cfg(windows)]
    pub(crate) fn replace_task(
        &self,
        id: &TaskId,
        instruction: String,
    ) -> Result<TaskId, RequestError> {
        let mut work = {
            let state = self.shared.state.lock().unwrap();
            find(&state, Some(id.as_str()))?.work.as_ref().clone()
        };
        if matches!(
            work.context,
            TaskContext::Automation(_) | TaskContext::Worker(_)
        ) {
            return Err(RequestError::InvalidContext);
        }
        #[cfg(feature = "desktop")]
        if matches!(work.context, TaskContext::PilotPointer(_)) {
            return Err(RequestError::InvalidContext);
        }
        work.instruction = instruction;
        #[cfg(windows)]
        {
            // A replacement needs its own explicit local permanent-deletion request.
            work.permanent_deletion = false;
        }
        self.queue(work, Some(id))
    }

    fn queue(&self, work: SubmitTask, replaces: Option<&TaskId>) -> Result<TaskId, RequestError> {
        if work.instruction.trim().is_empty() {
            return Err(RequestError::EmptyInstruction);
        }
        let instruction_limit = match work.provider {
            TaskProvider::ChatGpt => 16 * 1024,
            TaskProvider::Codex => MAX_INPUT_BYTES,
        };
        if work.instruction.len() > instruction_limit
            || matches!(&work.context, TaskContext::CodexAttachment(text) if text.len() > MAX_INPUT_BYTES)
        {
            return Err(RequestError::InputTooLarge);
        }
        match (&work.context, work.provider) {
            (TaskContext::None, _) | (TaskContext::CodexAttachment(_), TaskProvider::Codex) => {}
            #[cfg(windows)]
            (TaskContext::NativeFiles(_), TaskProvider::ChatGpt) => {}
            #[cfg(windows)]
            (TaskContext::Automation(_), TaskProvider::ChatGpt) => {}
            #[cfg(windows)]
            #[cfg(feature = "desktop")]
            (TaskContext::PilotPointer(pointer), TaskProvider::ChatGpt)
                if replaces.is_none()
                    && !work.desktop.enabled()
                    && !work.permanent_deletion
                    && work.windows_access == crate::agent::WindowsAccess::Basic
                    && pointer.upgrade().is_some_and(|p| {
                        p.pointer()
                            && p.pilot().is_some_and(|(a, panel)| {
                                a.is_chrome() == Some(true) && a.active_for_pilot(*panel)
                            })
                    })
                    && self
                        .shared
                        .permissions
                        .chrome()
                        .is_some_and(|c| c.connected()) => {}
            #[cfg(windows)]
            (TaskContext::PairedVoice(_), TaskProvider::ChatGpt)
                if work.windows_access == crate::agent::WindowsAccess::Basic
                    && !work.desktop.enabled()
                    && !work.permanent_deletion
                    && !work.instruction.trim().is_empty()
                    && work.instruction.len() <= crate::interaction::MAX_INSTRUCTION_BYTES
                    && crate::terminal::safe_text(&work.instruction) == work.instruction
                    && self.shared.permissions.chrome().is_some_and(|c| c.active()) => {}
            #[cfg(windows)]
            (TaskContext::Worker(plan), TaskProvider::ChatGpt)
                if work.instruction == plan.objective()
                    && !work.desktop.enabled()
                    && !work.permanent_deletion
                    && work.windows_access != crate::agent::WindowsAccess::WindowTitles => {}
            _ => return Err(RequestError::InvalidContext),
        }
        #[cfg(windows)]
        if work.provider == TaskProvider::Codex
            && (work.windows_access.detailed() || work.desktop.enabled())
        {
            return Err(RequestError::InvalidContext);
        }
        let mut state = self.shared.state.lock().unwrap();
        if state.closed {
            return Err(RequestError::Closed);
        }
        if let Some(id) = replaces {
            find(&state, Some(id.as_str()))?;
        }
        if state
            .tasks
            .iter()
            .any(|record| !record.status.state.terminal() && Some(&record.status.id) != replaces)
        {
            return Err(RequestError::Busy);
        }
        let next = state.next + 1;
        let id = TaskId(format!("task-{}-{next:03}", self.namespace));
        // A pending wakeup can claim the latest queued task if the previous one was cancelled.
        if matches!(
            self.jobs.try_send(()),
            Err(mpsc::error::TrySendError::Closed(_))
        ) {
            return Err(RequestError::Closed);
        }
        if let Some(id) = replaces
            && let Some(record) = state.tasks.iter_mut().find(|r| &r.status.id == id)
        {
            self.cancel(record);
        }
        state.next = next;
        if state.tasks.len() == HISTORY_LIMIT {
            state.tasks.pop_front();
        }
        let record = Record {
            status: TaskStatus {
                #[cfg(windows)]
                voice_session: match work.context {
                    TaskContext::PairedVoice(session) => Some(session),
                    _ => None,
                },
                id: id.clone(),
                provider: work.provider,
                permissions: {
                    #[cfg(windows)]
                    if work.desktop.enabled() {
                        TaskPermissions::DesktopControl
                    } else {
                        TaskPermissions::ReadOnly
                    }
                    #[cfg(not(windows))]
                    TaskPermissions::ReadOnly
                },
                model: None,
                effort: None,
                context: work.context.description(),
                #[cfg(windows)]
                windows_access: work.windows_access,
                created_at: SystemTime::now(),
                started_at: None,
                finished_at: None,
                state: TaskState::Queued,
                progress: None,
                tool_activity: VecDeque::new(),
                usage: None,
                error: None,
                #[cfg(windows)]
                worker: match &work.context {
                    TaskContext::Worker(plan) => Some(plan.report()),
                    _ => None,
                },
            },
            work: Arc::new(work),
            cancel: watch::channel(false).0,
            output: TaskResult {
                text: String::new(),
                truncated: false,
            },
            answer: None,
            approval_declined: false,
            #[cfg(windows)]
            stage_actions: [false; 3],
            #[cfg(windows)]
            sources: Vec::new(),
        };
        self.shared
            .emit(&record, TaskEventKind::State(TaskState::Queued));
        state.tasks.push_back(record);
        Ok(id)
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<TaskEvent> {
        self.shared.events.subscribe()
    }

    #[cfg(windows)]
    pub(crate) fn permissions(&self) -> &crate::permissions::Permissions {
        &self.shared.permissions
    }

    pub(crate) fn get_task_status(&self, id: Option<&str>) -> Result<TaskStatus, RequestError> {
        let state = self.shared.state.lock().unwrap();
        Ok(find(&state, id)?.status.clone())
    }

    #[cfg(windows)]
    pub(crate) fn find_task(&self, target: TaskTarget) -> Option<TaskStatus> {
        let state = self.shared.state.lock().unwrap();
        let record = match target {
            TaskTarget::Current => state.tasks.iter().find(|r| !r.status.state.terminal()),
            TaskTarget::Latest => state.tasks.back(),
            TaskTarget::Previous => state.tasks.iter().rev().nth(1),
            TaskTarget::LatestCompleted => state
                .tasks
                .iter()
                .rev()
                .find(|r| r.status.state == TaskState::Completed),
        };
        record.map(|r| r.status.clone())
    }

    #[cfg(windows)]
    pub(crate) fn recent_tasks(&self, limit: usize) -> Vec<(TaskStatus, String)> {
        self.task_references(limit, |status, excerpt| {
            (status.clone(), excerpt.to_owned())
        })
        .1
    }

    // Snapshot the current ID and recent references under the same lock.
    // Keep projections small: full statuses can contain entire worker reports.
    #[cfg(windows)]
    pub(crate) fn task_references<T>(
        &self,
        limit: usize,
        project: impl Fn(&TaskStatus, &str) -> T,
    ) -> (Option<TaskId>, Vec<T>) {
        let state = self.shared.state.lock().unwrap();
        let current = state
            .tasks
            .iter()
            .find(|r| !r.status.state.terminal())
            .map(|r| r.status.id.clone());
        let recent = state
            .tasks
            .iter()
            .rev()
            .take(limit)
            .map(|r| {
                let instruction = &r.work.instruction;
                project(
                    &r.status,
                    &instruction[..instruction.floor_char_boundary(400)],
                )
            })
            .collect();
        (current, recent)
    }

    #[cfg(windows)]
    pub(crate) fn get_task_instruction(&self, id: Option<&str>) -> Result<String, RequestError> {
        let state = self.shared.state.lock().unwrap();
        Ok(find(&state, id)?.work.instruction.clone())
    }

    pub(crate) fn get_task_result(
        &self,
        id: Option<&str>,
    ) -> Result<Option<TaskResult>, RequestError> {
        let state = self.shared.state.lock().unwrap();
        let record = find(&state, id)?;
        Ok(record
            .status
            .state
            .has_result()
            .then(|| record.output.clone()))
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn forget_finished_tasks(&self) {
        self.shared
            .state
            .lock()
            .unwrap()
            .tasks
            .retain(|t| !t.status.state.terminal());
    }

    pub(crate) fn has_active(&self) -> bool {
        self.shared
            .state
            .lock()
            .unwrap()
            .tasks
            .iter()
            .any(|r| !r.status.state.terminal())
    }

    // Emergency cancellation covers queued replacements as well as the executing task.
    pub(crate) fn cancel_all(&self) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        let mut active = false;
        for record in &mut state.tasks {
            if !record.status.state.terminal() {
                self.cancel(record);
                active = true;
            }
        }
        active
    }

    pub(crate) fn cancel_task(&self, id: Option<&str>) -> Result<TaskState, RequestError> {
        let mut state = self.shared.state.lock().unwrap();
        let record = match id {
            Some(id) => state.tasks.iter_mut().find(|r| r.status.id.as_str() == id),
            None => {
                let current = state.tasks.iter().position(|r| !r.status.state.terminal());
                match current {
                    Some(index) => state.tasks.get_mut(index),
                    None => state.tasks.back_mut(),
                }
            }
        }
        .ok_or(RequestError::UnknownTask)?;
        self.cancel(record);
        Ok(record.status.state)
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.shared.state.lock().unwrap();
        state.closed = true;
        for record in &mut state.tasks {
            self.cancel(record);
        }
        #[cfg(windows)]
        self.shared.permissions.close();
    }

    fn cancel(&self, record: &mut Record) {
        if record.status.state == TaskState::Queued {
            self.shared.transition(record, TaskState::Cancelled);
        } else if record.status.state.allows(TaskState::Cancelling) {
            record.cancel.send_replace(true);
            #[cfg(windows)]
            self.shared.permissions.end_task(&record.status.id);
            self.shared.transition(record, TaskState::Cancelling);
        }
    }
}

fn find<'a>(state: &'a State, id: Option<&str>) -> Result<&'a Record, RequestError> {
    match id {
        Some(id) => state.tasks.iter().find(|r| r.status.id.as_str() == id),
        None => state.tasks.back(),
    }
    .ok_or(RequestError::UnknownTask)
}

pub(crate) enum Outcome {
    Completed,
    Partial,
    Cancelled,
    Failed(TaskError),
}

pub(crate) trait TaskExecutor {
    async fn execute(
        &mut self,
        provider: TaskProvider,
        permissions: TaskPermissions,
        work: &SubmitTask,
        reporter: &Reporter,
        cancel: watch::Receiver<bool>,
    ) -> Outcome;

    async fn close(self);
}

pub(crate) struct Executors {
    codex: codex::Tasks,
    #[cfg(windows)]
    native: crate::agent::Tasks,
}

impl Executors {
    pub(crate) fn new(config: Config) -> Self {
        Self {
            #[cfg(windows)]
            native: crate::agent::Tasks::new(config.clone()),
            codex: codex::Tasks::new(config),
        }
    }
}

impl TaskExecutor for Executors {
    async fn execute(
        &mut self,
        provider: TaskProvider,
        permissions: TaskPermissions,
        work: &SubmitTask,
        reporter: &Reporter,
        cancel: watch::Receiver<bool>,
    ) -> Outcome {
        match provider {
            TaskProvider::Codex => {
                self.codex
                    .execute(provider, permissions, work, reporter, cancel)
                    .await
            }
            #[cfg(windows)]
            TaskProvider::ChatGpt => self.native.execute(work, reporter, cancel).await,
            #[cfg(not(windows))]
            TaskProvider::ChatGpt => Outcome::Failed(TaskError::new(
                TaskErrorKind::ProviderUnavailable,
                "Native ChatGPT tasks require Windows.",
            )),
        }
    }

    async fn close(self) {
        self.codex.close().await;
    }
}

impl TaskWorker {
    pub(crate) async fn run(mut self, mut executor: impl TaskExecutor) {
        while self.jobs.recv().await.is_some() {
            let job = {
                let mut state = self.shared.state.lock().unwrap();
                state
                    .tasks
                    .iter_mut()
                    .find(|record| record.status.state == TaskState::Queued)
                    .and_then(|record| {
                        self.shared.transition(record, TaskState::Running).then(|| {
                            #[cfg(windows)]
                            if record.status.provider == TaskProvider::ChatGpt {
                                self.shared.permissions.start_work(
                                    &record.status.id,
                                    match record.work.context {
                                        TaskContext::Worker(_) => {
                                            crate::permissions::WorkScope::PairedWorker
                                        }
                                        TaskContext::PairedVoice(_) => {
                                            crate::permissions::WorkScope::PairedVoice
                                        }
                                        _ => crate::permissions::WorkScope::Standard,
                                    },
                                );
                            }
                            (
                                record.status.id.clone(),
                                record.status.provider,
                                record.status.permissions,
                                Arc::clone(&record.work),
                                record.cancel.subscribe(),
                            )
                        })
                    })
            };
            let Some((id, provider, permissions, work, cancel)) = job else {
                continue;
            };
            let reporter = Reporter {
                shared: self.shared.clone(),
                id,
            };
            #[cfg(windows)]
            let goal = match &work.context {
                TaskContext::PairedVoice(_) => {
                    use crate::permissions::Decision;
                    let _waiting = reporter.awaiting_permission();
                    let mut stop = cancel.clone();
                    let decision = tokio::select! {
                        biased;
                        _ = cancelled(&mut stop) => Decision::Cancelled,
                        result = self.shared.permissions.confirm_voice(&reporter.id, &work.instruction) => result,
                    };
                    match decision {
                        Decision::Approved if !*cancel.borrow() => None,
                        Decision::Denied | Decision::Expired => {
                            Some(Outcome::Failed(TaskError::new(
                                TaskErrorKind::ApprovalDenied,
                                "Voice task declined or expired. Nothing ran.",
                            )))
                        }
                        _ => Some(Outcome::Cancelled),
                    }
                }
                TaskContext::Automation(run) => Some(
                    crate::automation::drive(run, &mut executor, &reporter, cancel.clone()).await,
                ),
                _ => None,
            };
            #[cfg(not(windows))]
            let goal = None::<Outcome>;
            let result = match goal {
                Some(outcome) => outcome,
                None => {
                    #[cfg(windows)]
                    if !matches!(work.context, TaskContext::Worker(_)) {
                        reporter.progress(Progress::Preparing);
                    }
                    #[cfg(not(windows))]
                    reporter.progress(Progress::Preparing);
                    executor
                        .execute(provider, permissions, &work, &reporter, cancel)
                        .await
                }
            };
            reporter.finish(result);
        }
        #[cfg(windows)]
        {
            self.shared.permissions.close();
            crate::agent::browser::Session::retire(&self.shared.permissions.browser_session())
                .await;
        }
        executor.close().await;
    }
}

#[derive(Clone)]
pub(crate) struct Reporter {
    shared: Shared,
    id: TaskId,
}

impl Reporter {
    #[cfg(windows)]
    pub(crate) fn worker_step(
        &self,
        index: usize,
        outcome: crate::agent::worker::StepState,
        historical: bool,
    ) {
        use crate::agent::worker::StepState;
        let mut progress = None;
        self.shared.update(&self.id, |record| {
            let plan = record.status.worker.as_mut().expect("worker task report");
            if matches!(outcome, StepState::Running) {
                progress = Some(Progress::WorkerStep(index + 1, plan.steps.len()));
            }
            plan.steps[index].outcome = outcome;
            plan.steps[index].historical = historical;
        });
        if let Some(progress) = progress {
            self.progress(progress);
        }
    }

    #[cfg(windows)]
    pub(crate) fn memory(&self) -> Option<&crate::memory::Memory> {
        self.shared.memory.get()
    }

    #[cfg(windows)]
    #[cfg(feature = "desktop")]
    pub(crate) fn pilot_pointer(
        &self,
    ) -> Option<std::sync::Weak<crate::desktop::takeover::Control>> {
        let state = self.shared.state.lock().unwrap();
        match &find(&state, Some(self.id.as_str())).ok()?.work.context {
            TaskContext::PilotPointer(p) => Some(p.clone()),
            _ => None,
        }
    }

    #[cfg(windows)]
    pub(crate) fn permission_scope(&self) -> (&crate::permissions::Permissions, &TaskId) {
        (&self.shared.permissions, &self.id)
    }

    #[cfg(windows)]
    pub(crate) fn awaiting_permission(&self) -> impl Drop + '_ {
        self.shared.update(&self.id, |record| {
            self.shared.transition(record, TaskState::AwaitingApproval);
        });
        ApprovalWait(self)
    }

    pub(crate) fn model(&self, model: String, effort: Option<&str>) {
        self.shared.update(&self.id, |r| {
            r.status.model = Some(model);
            r.status.effort = effort.map(str::to_owned);
        });
    }

    pub(crate) fn usage(&self, usage: TaskUsage) {
        self.shared
            .update(&self.id, |r| r.status.usage = Some(usage));
    }

    pub(crate) fn progress(&self, progress: Progress) {
        self.shared.update(&self.id, |record| {
            #[cfg(windows)]
            if matches!(record.work.context, TaskContext::Automation(_))
                && let Progress::NativeActionOutcome(_, status) = progress
            {
                let index = match status {
                    "verified" => 0,
                    "unknown" | "partial" => 1,
                    _ => 2,
                };
                record.stage_actions[index] = true;
            }
            if record.status.state == TaskState::Cancelling
                && matches!(
                    progress,
                    Progress::Preparing
                        | Progress::AgentStarted
                        | Progress::ModelTurn(_)
                        | Progress::NativeToolRequested(_)
                        | Progress::NativeToolFinished(..)
                )
            {
                return;
            }
            match progress {
                Progress::ApprovalRequested(_) => {
                    self.shared.transition(record, TaskState::AwaitingApproval);
                }
                Progress::ApprovalDeclined(_) => record.approval_declined = true,
                Progress::ToolStarted(_)
                | Progress::ToolFinished(_)
                | Progress::NativeToolRequested(_)
                | Progress::NativeToolFinished(..)
                | Progress::NativeActionOutcome(..) => {
                    if record.status.tool_activity.len() == ACTIVITY_LIMIT {
                        record.status.tool_activity.pop_front();
                    }
                    record.status.tool_activity.push_back(progress);
                }
                _ => {}
            }
            record.status.progress = Some(progress);
            self.shared.emit(record, TaskEventKind::Progress(progress));
            if matches!(progress, Progress::ApprovalDeclined(_))
                && record.status.state == TaskState::AwaitingApproval
            {
                self.shared.transition(record, TaskState::Running);
            }
        });
    }

    pub(crate) fn output(&self, text: &str) {
        self.shared.update(&self.id, |record| {
            // Keep collecting a result if completion wins the cancellation race.
            let delta = append(&mut record.output, text);
            if record.status.state != TaskState::Cancelling && !delta.is_empty() {
                self.shared
                    .emit(record, TaskEventKind::Output(delta.to_owned()));
            }
        });
    }

    pub(crate) fn answer(&self, text: &str) {
        self.shared.update(&self.id, |record| {
            let mut answer = TaskResult {
                text: String::new(),
                truncated: false,
            };
            append(&mut answer, text);
            if !answer.text.trim().is_empty() {
                record.answer = Some(answer);
            }
        });
    }

    #[cfg(windows)]
    pub(crate) fn take_goal_stage(
        &self,
    ) -> (
        String,
        Vec<&'static str>,
        Option<TaskUsage>,
        Vec<crate::automation::ResearchSource>,
    ) {
        let mut result = (String::new(), Vec::new(), None, Vec::new());
        self.shared.update(&self.id, |record| {
            result.0 = record
                .answer
                .take()
                .map_or_else(String::new, |answer| answer.text);
            result.1 = ["verified", "unknown", "failed"]
                .into_iter()
                .zip(std::mem::take(&mut record.stage_actions))
                .filter_map(|(status, seen)| seen.then_some(status))
                .collect();
            result.2 = record.status.usage.take();
            result.3 = std::mem::take(&mut record.sources);
        });
        result
    }

    #[cfg(windows)]
    pub(crate) fn goal_run(&self) -> Option<crate::automation::Run> {
        let state = self.shared.state.lock().unwrap();
        let TaskContext::Automation(run) = &find(&state, Some(self.id.as_str())).ok()?.work.context
        else {
            return None;
        };
        Some(run.clone())
    }

    #[cfg(windows)]
    pub(crate) fn observe_research(&self, source: crate::automation::ResearchSource) {
        self.shared.update(&self.id, |record| {
            if record.sources.len() < 8 && !record.sources.iter().any(|row| row.url == source.url) {
                record.sources.push(source);
            }
        });
    }

    fn finish(&self, outcome: Outcome) {
        self.shared.update(&self.id, |record| {
            #[cfg(windows)]
            self.shared.permissions.end_task(&self.id);
            if let Some(answer) = record.answer.take() {
                record.output = answer;
            }
            let next = match outcome {
                Outcome::Completed if !record.output.text.trim().is_empty() => TaskState::Completed,
                Outcome::Partial if !record.output.text.trim().is_empty() => TaskState::Partial,
                Outcome::Cancelled => TaskState::Cancelled,
                Outcome::Completed | Outcome::Partial | Outcome::Failed(_) => {
                    let mut error = match outcome {
                        Outcome::Failed(error) => error,
                        _ => TaskError::new(TaskErrorKind::ProviderFailure, "The provider returned no task result."),
                    };
                    if record.approval_declined && error.kind == TaskErrorKind::ProviderFailure {
                        error = TaskError::new(TaskErrorKind::ApprovalDenied, "The task failed after an approval was declined under the read-only policy.");
                    }
                    record.status.error = Some(error);
                    TaskState::Failed
                }
            };
            if !next.has_result() {
                record.output.text = String::new();
            }
            self.shared.transition(record, next);
        });
    }
}

#[cfg(windows)]
struct ApprovalWait<'a>(&'a Reporter);

#[cfg(windows)]
impl Drop for ApprovalWait<'_> {
    fn drop(&mut self) {
        self.0.shared.update(&self.0.id, |record| {
            self.0.shared.transition(record, TaskState::Running);
        });
    }
}

fn append<'a>(result: &mut TaskResult, text: &'a str) -> &'a str {
    if result.truncated {
        return &text[..0];
    }
    let mut end = text
        .len()
        .min(MAX_OUTPUT_BYTES.saturating_sub(result.text.len()));
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let delta = &text[..end];
    result.text.push_str(delta);
    result.truncated |= end < text.len();
    delta
}

pub(crate) async fn cancelled(signal: &mut watch::Receiver<bool>) {
    let _ = signal.wait_for(|requested| *requested).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::time::{Duration, timeout};

    #[test]
    fn model_preferences_are_scoped_by_provider_and_support_per_task_overrides() {
        let config = Config {
            model: Some("codex-model".into()),
            reasoning_effort: Some("low".into()),
            chatgpt: crate::config::ChatGptConfig {
                model: Some("native-model".into()),
                reasoning_effort: Some("medium".into()),
                sol_defaults_applied: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let defaults = ModelPreferences::default();
        assert_eq!(
            defaults.resolve(TaskProvider::ChatGpt, &config),
            (Some("native-model"), Some("medium"))
        );
        assert_eq!(
            defaults.resolve(TaskProvider::Codex, &config),
            (Some("codex-model"), Some("low"))
        );
        let preferences = ModelPreferences {
            model: Some("native-override".into()),
            effort: Some("default".into()),
        };
        assert_eq!(
            preferences.resolve(TaskProvider::ChatGpt, &config),
            (Some("native-override"), None)
        );
    }

    fn request(instruction: &str) -> SubmitTask {
        SubmitTask {
            instruction: instruction.into(),
            provider: TaskProvider::Codex,
            ..Default::default()
        }
    }

    enum Step {
        Success,
        Approval,
        Failure,
        Cancel { finishes_first: bool },
    }

    struct Mock {
        script: VecDeque<Step>,
        closed: Arc<AtomicBool>,
    }

    impl Mock {
        fn new(script: impl IntoIterator<Item = Step>) -> Self {
            Self {
                script: script.into_iter().collect(),
                closed: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl TaskExecutor for Mock {
        async fn execute(
            &mut self,
            provider: TaskProvider,
            permissions: TaskPermissions,
            _: &SubmitTask,
            reporter: &Reporter,
            mut signal: watch::Receiver<bool>,
        ) -> Outcome {
            assert_eq!(provider, TaskProvider::Codex);
            assert_eq!(permissions, TaskPermissions::ReadOnly);
            reporter.model("fixture".into(), None);
            reporter.progress(Progress::TurnStarted);
            match self
                .script
                .pop_front()
                .expect("unexpected provider request")
            {
                Step::Success => {
                    reporter.output("Working on it.\n");
                    reporter.output("The answer.");
                    reporter.answer("The answer.");
                    Outcome::Completed
                }
                Step::Approval => {
                    reporter.progress(Progress::ApprovalRequested(ApprovalKind::FileChange));
                    reporter.progress(Progress::ApprovalDeclined(ApprovalKind::FileChange));
                    Outcome::Failed(TaskError::new(TaskErrorKind::ProviderFailure, "Denied"))
                }
                Step::Failure => Outcome::Failed(TaskError::new(
                    TaskErrorKind::UsageLimit,
                    "Check subscription usage",
                )),
                Step::Cancel { finishes_first } => {
                    reporter.output("Started\n");
                    cancelled(&mut signal).await;
                    reporter.output("Late answer");
                    if finishes_first {
                        Outcome::Completed
                    } else {
                        Outcome::Cancelled
                    }
                }
            }
        }

        async fn close(self) {
            assert!(self.script.is_empty());
            self.closed.store(true, Ordering::Relaxed);
        }
    }

    async fn wait_until(
        manager: &TaskManager,
        id: &TaskId,
        reached: impl Fn(TaskState) -> bool,
    ) -> TaskStatus {
        let mut events = manager.subscribe();
        timeout(Duration::from_secs(2), async {
            loop {
                let status = manager.get_task_status(Some(id.as_str())).unwrap();
                if reached(status.state) {
                    return status;
                }
                let _ = events.recv().await;
            }
        })
        .await
        .expect("task did not reach the expected state")
    }

    fn recorded(events: &mut broadcast::Receiver<TaskEvent>) -> Vec<TaskEventKind> {
        let mut seen = Vec::new();
        while let Ok(event) = events.try_recv() {
            seen.push(event.kind);
        }
        seen
    }

    #[test]
    fn creates_unique_queued_tasks_and_preserves_original_input() {
        let (manager, _worker) = TaskManager::new();
        let (other, _other_worker) = TaskManager::new();
        assert!(matches!(
            manager.submit_task(request(" ")),
            Err(RequestError::EmptyInstruction)
        ));
        let a = manager
            .submit_task(request(" Keep this verbatim. "))
            .unwrap();
        let b = other.submit_task(request("Another task")).unwrap();
        assert_ne!(a, b);
        let status = manager.get_task_status(Some(a.as_str())).unwrap();
        assert_eq!(status.state, TaskState::Queued);
        assert!(status.started_at.is_none() && status.finished_at.is_none());
        let state = manager.shared.state.lock().unwrap();
        assert_eq!(state.tasks[0].work.instruction, " Keep this verbatim. ");
    }

    #[test]
    fn terminal_states_cannot_be_reopened() {
        use TaskState::*;
        assert!(Queued.allows(Running));
        assert!(Queued.allows(Cancelled));
        assert!(!Queued.allows(Completed));
        assert!(Running.allows(AwaitingApproval));
        assert!(AwaitingApproval.allows(Running));
        assert!(AwaitingApproval.allows(Cancelling));
        assert!(Cancelling.allows(Completed));
        assert!(!Cancelling.allows(Running));
        for terminal in [Cancelled, Completed, Partial, Failed] {
            assert!(!terminal.allows(Queued));
            assert!(!terminal.allows(Running));
            assert!(!terminal.allows(Cancelling));
        }
    }

    #[tokio::test]
    async fn bounded_queue_stress_recovers_and_rejects_overlap() {
        timeout(Duration::from_secs(10), async {
            let (manager, worker) = TaskManager::new();
            let executor = Mock::new((0..128).map(|i| {
                if i % 4 == 0 {
                    Step::Failure
                } else {
                    Step::Success
                }
            }));
            let closed = executor.closed.clone();
            let client = async move {
                for i in 0..128 {
                    let id = manager.submit_task(request("fixture")).unwrap();
                    assert!(matches!(
                        manager.submit_task(request("overlap")),
                        Err(RequestError::Busy)
                    ));
                    let status = wait_until(&manager, &id, TaskState::terminal).await;
                    assert_eq!(
                        status.state,
                        if i % 4 == 0 {
                            TaskState::Failed
                        } else {
                            TaskState::Completed
                        }
                    );
                }
                assert_eq!(
                    manager.shared.state.lock().unwrap().tasks.len(),
                    HISTORY_LIMIT
                );
            };
            tokio::join!(client, worker.run(executor));
            assert!(closed.load(Ordering::Relaxed));
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn submits_streams_progress_and_keeps_the_final_answer() {
        let (manager, worker) = TaskManager::new();
        let mut events = manager.subscribe();
        let executor = Mock::new([Step::Success]);
        let closed = executor.closed.clone();
        let client = async move {
            let id = manager.submit_task(request("Work")).unwrap();
            assert!(matches!(
                manager.submit_task(request("Overlap")),
                Err(RequestError::Busy)
            ));
            let status = wait_until(&manager, &id, TaskState::terminal).await;
            assert_eq!(status.state, TaskState::Completed);
            assert_eq!(status.model.as_deref(), Some("fixture"));
            assert!(status.created_at <= status.started_at.unwrap());
            assert!(status.started_at <= status.finished_at);
            let result = manager.get_task_result(Some(id.as_str())).unwrap().unwrap();
            assert_eq!(result.text, "The answer.");
            let events = recorded(&mut events);
            assert!(
                events
                    .iter()
                    .any(|event| matches!(event, TaskEventKind::Progress(Progress::TurnStarted)))
            );
            assert!(events.iter().any(
                |event| matches!(event, TaskEventKind::Output(text) if text == "Working on it.\n")
            ));
        };
        tokio::join!(client, worker.run(executor));
        assert!(closed.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn fails_with_structured_usage_and_approval_errors() {
        let (manager, worker) = TaskManager::new();
        let mut events = manager.subscribe();
        let client =
            async move {
                for (instruction, kind) in [
                    ("Quota", TaskErrorKind::UsageLimit),
                    ("Approval", TaskErrorKind::ApprovalDenied),
                ] {
                    let id = manager.submit_task(request(instruction)).unwrap();
                    let status = wait_until(&manager, &id, TaskState::terminal).await;
                    assert_eq!(status.state, TaskState::Failed);
                    assert_eq!(status.error.unwrap().kind, kind);
                    assert!(
                        manager
                            .get_task_result(Some(id.as_str()))
                            .unwrap()
                            .is_none()
                    );
                }
                let events = recorded(&mut events);
                assert!(events.iter().any(|event| matches!(
                    event,
                    TaskEventKind::State(TaskState::AwaitingApproval)
                )));
                assert!(events.iter().any(|event| matches!(
                    event,
                    TaskEventKind::Progress(Progress::ApprovalDeclined(ApprovalKind::FileChange))
                )));
            };
        tokio::join!(
            client,
            worker.run(Mock::new([Step::Failure, Step::Approval]))
        );
    }

    #[tokio::test]
    async fn queued_cancellation_never_calls_the_provider() {
        let (manager, worker) = TaskManager::new();
        let id = manager.submit_task(request("Skip this")).unwrap();
        assert_eq!(
            manager.cancel_task(Some(id.as_str())).unwrap(),
            TaskState::Cancelled
        );
        assert!(manager.get_task_status(None).unwrap().started_at.is_none());
        let next = manager
            .submit_task(request("Execute this instead"))
            .unwrap();
        let client = async move {
            assert_eq!(
                wait_until(&manager, &next, TaskState::terminal).await.state,
                TaskState::Completed
            );
            assert_eq!(
                manager.get_task_status(Some(id.as_str())).unwrap().state,
                TaskState::Cancelled
            );
        };
        tokio::join!(client, worker.run(Mock::new([Step::Success])));
    }

    #[tokio::test]
    async fn cancels_running_tasks_ignores_stale_output_and_allows_new_work() {
        let (manager, worker) = TaskManager::new();
        let mut events = manager.subscribe();
        let client = async move {
            let id = manager.submit_task(request("Cancel me")).unwrap();
            wait_until(&manager, &id, |state| state == TaskState::Running).await;
            assert_eq!(
                manager.cancel_task(Some(id.as_str())).unwrap(),
                TaskState::Cancelling
            );
            assert!(matches!(
                manager.submit_task(request("Too early")),
                Err(RequestError::Busy)
            ));
            assert_eq!(
                wait_until(&manager, &id, TaskState::terminal).await.state,
                TaskState::Cancelled
            );
            assert!(
                manager
                    .get_task_result(Some(id.as_str()))
                    .unwrap()
                    .is_none()
            );
            assert!(!recorded(&mut events).iter().any(
                |event| matches!(event, TaskEventKind::Output(text) if text == "Late answer")
            ));

            let next = manager.submit_task(request("New work")).unwrap();
            assert_ne!(next, id);
            assert_eq!(
                wait_until(&manager, &next, TaskState::terminal).await.state,
                TaskState::Completed
            );
            assert_eq!(
                manager.get_task_status(Some(id.as_str())).unwrap().state,
                TaskState::Cancelled
            );
        };
        tokio::join!(
            client,
            worker.run(Mock::new([
                Step::Cancel {
                    finishes_first: false
                },
                Step::Success
            ]))
        );
    }

    #[tokio::test]
    async fn completion_wins_the_cancellation_race_when_provider_finishes() {
        let (manager, worker) = TaskManager::new();
        let client = async move {
            let id = manager.submit_task(request("Race")).unwrap();
            wait_until(&manager, &id, |state| state == TaskState::Running).await;
            assert_eq!(manager.cancel_task(None).unwrap(), TaskState::Cancelling);
            assert_eq!(
                wait_until(&manager, &id, TaskState::terminal).await.state,
                TaskState::Completed
            );
            assert_eq!(
                manager.get_task_result(None).unwrap().unwrap().text,
                "Started\nLate answer"
            );
        };
        tokio::join!(
            client,
            worker.run(Mock::new([Step::Cancel {
                finishes_first: true
            }]))
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn emergency_cancel_clears_an_active_task_and_its_queued_replacement() {
        let (manager, worker) = TaskManager::new();
        let client = async move {
            let active = manager.submit_task(request("Original objective")).unwrap();
            wait_until(&manager, &active, |state| state == TaskState::Running).await;
            let revised = manager
                .replace_task(&active, "Revised objective".into())
                .unwrap();
            assert_eq!(
                manager
                    .get_task_status(Some(revised.as_str()))
                    .unwrap()
                    .state,
                TaskState::Queued
            );
            assert!(manager.cancel_all());
            let status = manager.get_task_status(Some(revised.as_str())).unwrap();
            assert_eq!(status.state, TaskState::Cancelled);
            assert!(status.started_at.is_none());
            assert_eq!(
                wait_until(&manager, &active, TaskState::terminal)
                    .await
                    .state,
                TaskState::Cancelled
            );
            assert!(!manager.cancel_all());
            let next = manager.submit_task(request("New objective")).unwrap();
            assert_eq!(
                wait_until(&manager, &next, TaskState::terminal).await.state,
                TaskState::Completed
            );
        };
        tokio::join!(
            client,
            worker.run(Mock::new([
                Step::Cancel {
                    finishes_first: false
                },
                Step::Success
            ]))
        );
    }

    #[tokio::test]
    async fn shutdown_cancels_execution_rejects_new_work_and_closes_executor() {
        let (manager, worker) = TaskManager::new();
        let executor = Mock::new([Step::Cancel {
            finishes_first: false,
        }]);
        let closed = executor.closed.clone();
        let client = async move {
            let id = manager.submit_task(request("Shutdown")).unwrap();
            wait_until(&manager, &id, |state| state == TaskState::Running).await;
            manager.shutdown();
            assert!(matches!(
                manager.submit_task(request("Later")),
                Err(RequestError::Closed)
            ));
            assert_eq!(
                wait_until(&manager, &id, TaskState::terminal).await.state,
                TaskState::Cancelled
            );
        };
        tokio::join!(client, worker.run(executor));
        assert!(closed.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn evicts_old_results_and_keeps_output_bounded_at_utf8_boundaries() {
        let (manager, worker) = TaskManager::new();
        let client = async move {
            let mut first = None;
            for _ in 0..=HISTORY_LIMIT {
                let id = manager.submit_task(request("History")).unwrap();
                wait_until(&manager, &id, TaskState::terminal).await;
                first.get_or_insert(id);
            }
            assert!(matches!(
                manager.get_task_status(Some(first.unwrap().as_str())),
                Err(RequestError::UnknownTask)
            ));
        };
        tokio::join!(
            client,
            worker.run(Mock::new((0..=HISTORY_LIMIT).map(|_| Step::Success)))
        );
        let mut result = TaskResult {
            text: "a".repeat(MAX_OUTPUT_BYTES - 1),
            truncated: false,
        };
        assert!(append(&mut result, "é").is_empty());
        assert!(result.truncated);
    }
}
