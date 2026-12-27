//! One DPAPI-protected checkpoint for an allowlisted read-only plan.
use super::{Evidence, Plan, StepState, now_ms, proposal::Inspection};
use crate::chatgpt::vault::protect_local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

#[cfg(test)]
pub(in crate::agent) mod crash;
#[cfg(test)]
mod folder_tests;

const VERSION: u32 = 1;
const FOLDER_VERSION: u32 = 2;
const PLANNED_VERSION: u32 = 3;
const MIXED_VERSION: u32 = 4;
const LIMIT: usize = 64 * 1024;
const PURPOSE: &[u8] = b"JARVIS worker checkpoint";
const CORRUPT: &str = "The worker checkpoint is corrupted or unreadable.";
const UNSUPPORTED: &str = "The worker checkpoint format is unsupported.";
const IO: &str = "The worker checkpoint store could not be accessed.";
const LOCKED: &str = "Another J.A.R.V.I.S. task or console is using the worker checkpoint.";
const PENDING: &str = "checkpoint.pending";

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Arithmetic,
    System,
    Folder,
    PlannedSystem(Vec<Inspection>),
    PlannedMixed(Vec<Inspection>),
}

impl Kind {
    fn version(&self) -> u32 {
        match self {
            Self::Arithmetic | Self::System => VERSION,
            Self::Folder => FOLDER_VERSION,
            Self::PlannedSystem(_) => PLANNED_VERSION,
            Self::PlannedMixed(_) => MIXED_VERSION,
        }
    }

    fn requires_folder(&self) -> bool {
        matches!(self, Self::Folder | Self::PlannedMixed(_))
    }

    fn plan(&self) -> Option<Plan> {
        match self {
            Self::Arithmetic => Some(super::demo()),
            Self::System => Some(super::system_demo()),
            Self::Folder => Some(super::folder_template()),
            Self::PlannedSystem(operations) | Self::PlannedMixed(operations) => {
                if operations.contains(&Inspection::Folder) != self.requires_folder()
                    || matches!(operations.as_slice(), [Inspection::Folder])
                {
                    return None;
                }
                super::proposal::ordered(operations)
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Request {
    root: PathBuf,
    kind: Kind,
    entry: Entry,
    folder_path: Option<PathBuf>,
}

#[derive(Clone)]
enum Entry {
    Start { pause_after_first: bool },
    Resume { id: String },
}

impl Request {
    pub(super) fn is_resume(&self) -> bool {
        matches!(self.entry, Entry::Resume { .. })
    }

    fn try_plan(self) -> Result<Plan> {
        let mut plan = self.kind.plan().ok_or(CORRUPT)?;
        if self.folder_path.is_some() != self.kind.requires_folder() {
            return Err("The worker checkpoint requires a matching folder scope.");
        }
        plan.folder_path = self.folder_path.clone();
        plan.checkpoint = Some(self);
        Ok(plan)
    }

    #[cfg(test)]
    fn plan(self) -> Plan {
        self.try_plan().expect("validated test plan")
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Ready,
    Running,
    Completed,
    Failed,
    Blocked,
    Cancelled,
    Uncertain,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    pub(super) result: Evidence,
    pub(super) observed_unix_ms: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    id: String,
    // The version and kind identify the complete immutable built-in definition.
    kind: Kind,
    phase: Phase,
    updated_unix_ms: u64,
    completed: Vec<Observation>,
    stopped_step: Option<usize>,
    issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder_scope: Option<super::folder::Binding>,
}

impl Record {
    fn new(kind: Kind) -> Result<Self> {
        let id = crate::permissions::random::<8>().ok_or(IO)?;
        Ok(Self {
            version: kind.version(),
            id: format!("{:016x}", u64::from_le_bytes(id)),
            kind,
            phase: Phase::Ready,
            updated_unix_ms: now_ms(),
            completed: Vec::new(),
            stopped_step: None,
            issue: None,
            folder_scope: None,
        })
    }

    fn valid(&self) -> bool {
        let Some(plan) = self.kind.plan() else {
            return false;
        };
        let count = self.completed.len();
        let step = count + 1;
        let status_valid = match self.phase {
            Phase::Completed => count == plan.steps.len() && self.stopped_step.is_none(),
            Phase::Cancelled => {
                self.stopped_step.is_none()
                    || (count < plan.steps.len() && self.stopped_step == Some(step))
            }
            Phase::Failed | Phase::Blocked | Phase::Uncertain => {
                count < plan.steps.len() && self.stopped_step == Some(step)
            }
            Phase::Ready | Phase::Running => {
                count < plan.steps.len() && self.stopped_step.is_none()
            }
        };
        let has_issue = matches!(
            self.phase,
            Phase::Failed | Phase::Blocked | Phase::Uncertain
        );
        self.version == self.kind.version()
            && self.folder_scope.is_some() == self.kind.requires_folder()
            && self.id.len() == 16
            && self.id.bytes().all(|b| b.is_ascii_hexdigit())
            && self.updated_unix_ms != 0
            && count <= plan.steps.len()
            && status_valid
            && self.issue.is_some() == has_issue
            && self.issue.as_ref().is_none_or(|issue| {
                !issue.is_empty()
                    && issue.len() <= 64
                    && issue.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
            && self.valid_prefix(&plan)
    }

    fn valid_prefix(&self, plan: &Plan) -> bool {
        let mut previous_time = 0;
        let mut numbers = [None; super::MAX_STEPS];
        let mut folder_scan = None;
        for (index, (entry, step)) in self.completed.iter().zip(&plan.steps).enumerate() {
            if entry.observed_unix_ms == 0
                || entry.observed_unix_ms < previous_time
                || entry.observed_unix_ms > self.updated_unix_ms
                || !entry.result.valid_for(step.action)
            {
                return false;
            }
            let number = entry.result.number();
            if let super::Action::Calculate {
                operation,
                left,
                right,
            } = step.action
            {
                let Ok(expected) = operation.evaluate(left.resolve(&numbers), right) else {
                    return false;
                };
                // JSON floating point parsing can round a fraction to an adjacent value.
                if !number.is_some_and(|value| {
                    (value - expected).abs() <= expected.abs() * (4.0 * f64::EPSILON)
                }) {
                    return false;
                }
            }
            match &entry.result {
                Evidence::Folder {
                    folder_scan: observed,
                } => {
                    if observed.largest_files.is_some() {
                        return false;
                    }
                    folder_scan = Some(observed);
                }
                Evidence::FolderSummary { folder_summary }
                    if folder_scan.is_none_or(|scan| &scan.summarize() != folder_summary) =>
                {
                    return false;
                }
                _ => (),
            }
            numbers[index] = number;
            previous_time = entry.observed_unix_ms;
        }
        true
    }

    fn can_resume(&self) -> bool {
        self.phase == Phase::Ready
    }

    fn check_resumable(&self) -> Result<()> {
        match self.phase {
            Phase::Ready => Ok(()),
            Phase::Running => Err("A worker step was interrupted. This checkpoint cannot resume."),
            _ => Err("The worker checkpoint is terminal. Use /worker-checkpoint status."),
        }
    }

    fn status(&self) -> Value {
        let state = match self.phase {
            Phase::Ready => "resumable",
            Phase::Running => "interrupted_running",
            Phase::Completed => "completed",
            Phase::Failed => "failed",
            Phase::Blocked => "blocked",
            Phase::Cancelled => "cancelled",
            Phase::Uncertain => "uncertain",
        };
        let next_step = self.completed.len() + 1;
        json!({
            "id": self.id, "plan": self.kind, "state": state,
            "requires_folder": self.kind.requires_folder(),
            "resumable": self.can_resume(), "verified_steps": self.completed.len(),
            "total_steps": self.kind.plan().expect("validated checkpoint plan").steps.len(),
            "next_step": (self.phase == Phase::Ready).then_some(next_step),
            "interrupted_step": (self.phase == Phase::Running).then_some(next_step),
            "stopped_step": self.stopped_step, "issue": self.issue,
            "updated_unix_ms": self.updated_unix_ms,
        })
    }
}

struct Store {
    path: PathBuf,
    _lock: File,
}

fn plain_directory(path: &Path, create: bool) -> Result<bool> {
    if create {
        match fs::create_dir(path) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err(IO),
        }
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
            Ok(true)
        }
        Err(error) if !create && error.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(IO),
    }
}

fn plain_file(file: &File) -> bool {
    file.metadata().is_ok_and(|meta| {
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    })
}

impl Store {
    fn open(root: &Path, create: bool) -> Result<Option<Self>> {
        if !plain_directory(root.parent().ok_or(IO)?, create)? || !plain_directory(root, create)? {
            return Ok(None);
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root.join("session.lock"))
            .map_err(|_| IO)?;
        if !plain_file(&lock) {
            return Err(IO);
        }
        lock.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => LOCKED,
            std::fs::TryLockError::Error(_) => IO,
        })?;
        Ok(Some(Self {
            path: root.join("checkpoint.dpapi"),
            _lock: lock,
        }))
    }

    fn load(&self) -> Result<Option<Record>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(IO),
        };
        if !plain_file(&file) {
            return Err(IO);
        }
        let mut protected = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut protected)
            .map_err(|_| IO)?;
        if protected.is_empty() || protected.len() > LIMIT {
            return Err(CORRUPT);
        }
        let clear = protect_local(&mut protected, false, Some(PURPOSE)).map_err(|_| CORRUPT)?;
        if clear.len() > LIMIT {
            return Err(CORRUPT);
        }
        #[derive(Deserialize)]
        struct Header {
            version: u64,
        }
        let header: Header = serde_json::from_slice(&clear).map_err(|_| CORRUPT)?;
        if ![VERSION, FOLDER_VERSION, PLANNED_VERSION, MIXED_VERSION]
            .iter()
            .any(|version| u64::from(*version) == header.version)
        {
            return Err(UNSUPPORTED);
        }
        let record: Record = serde_json::from_slice(&clear).map_err(|_| CORRUPT)?;
        record.valid().then_some(Some(record)).ok_or(CORRUPT)
    }

    fn save(&self, record: &Record) -> Result<()> {
        if !record.valid() {
            return Err(CORRUPT);
        }
        let mut clear = serde_json::to_vec(record).map_err(|_| IO)?;
        if clear.len() > LIMIT {
            return Err(IO);
        }
        let protected = protect_local(&mut clear, true, Some(PURPOSE));
        clear.fill(0);
        self.replace(&protected.map_err(|_| IO)?)
    }

    fn replace(&self, protected: &[u8]) -> Result<()> {
        if protected.len() > LIMIT {
            return Err(IO);
        }
        let root = self.path.parent().ok_or(IO)?;
        let mut stage = tempfile::Builder::new();
        stage.prefix(PENDING).rand_bytes(0);
        let mut temp = match stage.tempfile_in(root) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                remove_pending(&root.join(PENDING))?;
                stage.tempfile_in(root)
            }
            result => result,
        }
        .map_err(|_| IO)?;
        #[cfg(test)]
        crash::boundary("preparing");
        temp.write_all(protected).map_err(|_| IO)?;
        temp.as_file().sync_all().map_err(|_| IO)?;
        #[cfg(test)]
        crash::boundary("replace");
        temp.persist(&self.path).map_err(|_| IO)?;
        #[cfg(test)]
        crash::boundary("replaced");
        Ok(())
    }

    fn discard(&self, confirmation: &str) -> Result<()> {
        match self.load() {
            Ok(Some(record)) if record.id == confirmation => (),
            Err(error)
                if (error == CORRUPT || error == UNSUPPORTED) && confirmation == "damaged" => {}
            Err(error) => return Err(error),
            _ => {
                return Err(
                    "Checkpoint confirmation does not match. Use /worker-checkpoint status.",
                );
            }
        }
        remove_pending(&self.path.with_file_name(PENDING))?;
        #[cfg(test)]
        crash::boundary("before_discard");
        fs::remove_file(&self.path).map_err(|_| IO)?;
        #[cfg(test)]
        crash::boundary("discarded");
        Ok(())
    }
}

fn remove_pending(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(IO),
    }
}

pub(super) struct Session {
    store: Store,
    record: Record,
    pause_after_first: bool,
}

impl Session {
    #[cfg(test)]
    pub(super) fn open(request: &Request) -> Result<Self> {
        Self::open_bound(request, None)
    }

    pub(super) fn open_bound(
        request: &Request,
        folder_scope: Option<super::folder::Binding>,
    ) -> Result<Self> {
        if folder_scope.is_some() != request.kind.requires_folder() {
            return Err("Folder checkpoint access is unavailable.");
        }
        let starting = matches!(request.entry, Entry::Start { .. });
        let store =
            Store::open(&request.root, starting)?.ok_or("No worker checkpoint is saved.")?;
        let saved = store.load()?;
        let (record, pause_after_first) = match &request.entry {
            Entry::Start { pause_after_first } => {
                if saved.is_some() {
                    return Err("A checkpoint is already saved. Inspect or discard it first.");
                }
                let mut record = Record::new(request.kind.clone())?;
                record.folder_scope = folder_scope;
                store.save(&record)?;
                (record, *pause_after_first)
            }
            Entry::Resume { id } => {
                let record = saved
                    .filter(|record| record.id == *id && record.kind == request.kind)
                    .ok_or("The worker checkpoint no longer matches the requested plan.")?;
                if record.folder_scope != folder_scope {
                    return Err("The approved folder no longer matches the checkpoint scope.");
                }
                record.check_resumable()?;
                (record, false)
            }
        };
        Ok(Self {
            store,
            record,
            pause_after_first,
        })
    }

    pub(super) fn completed(&self) -> &[Observation] {
        &self.record.completed
    }

    pub(super) fn before_step(&mut self) -> Result<()> {
        self.record.phase = Phase::Running;
        self.save()
    }

    pub(super) fn cancel(&mut self) -> Result<()> {
        self.record.phase = Phase::Cancelled;
        self.record.issue = None;
        self.save()
    }

    pub(super) fn after_step(
        &mut self,
        state: &StepState,
        cancelled: bool,
        last: bool,
    ) -> Result<()> {
        let mut stopped = None;
        let mut phase = match state {
            StepState::Completed {
                result,
                observed_unix_ms,
            } => {
                self.record.completed.push(Observation {
                    result: result.checkpoint_copy(),
                    observed_unix_ms: *observed_unix_ms,
                });
                if last { Phase::Completed } else { Phase::Ready }
            }
            StepState::Failed { issue } => {
                stopped = Some(*issue);
                Phase::Failed
            }
            StepState::Blocked { issue } => {
                stopped = Some(*issue);
                Phase::Blocked
            }
            StepState::Uncertain { issue } => {
                stopped = Some(*issue);
                Phase::Uncertain
            }
            StepState::Cancelled => Phase::Cancelled,
            StepState::Pending | StepState::Running => {
                unreachable!("only terminal step results are saved")
            }
        };
        if cancelled && phase != Phase::Uncertain {
            phase = Phase::Cancelled;
            stopped = None;
        }
        self.record.stopped_step = (!matches!(state, StepState::Completed { .. }))
            .then_some(self.record.completed.len() + 1);
        self.record.phase = phase;
        self.record.issue = stopped.map(str::to_owned);
        self.save()
    }

    pub(super) fn should_pause(&self) -> bool {
        self.pause_after_first
            && self.record.phase == Phase::Ready
            && self.record.completed.len() == 1
    }

    fn save(&mut self) -> Result<()> {
        self.record.updated_unix_ms = self.record.updated_unix_ms.max(now_ms());
        self.store.save(&self.record)
    }
}

pub(crate) enum Command {
    Submit(Plan),
    Show(String),
}

pub(crate) fn command(input: &str) -> Result<Command> {
    command_at(directory()?, input)
}

fn directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or(IO)?
        .join("Jarvis")
        .join("worker"))
}

pub(super) fn start_folder(path: PathBuf, pause_after_first: bool) -> Result<Plan> {
    start_planned(vec![Inspection::Folder], Some(path), pause_after_first)
}

pub(super) fn start_planned(
    operations: Vec<Inspection>,
    folder_path: Option<PathBuf>,
    pause_after_first: bool,
) -> Result<Plan> {
    let kind = match operations.as_slice() {
        [Inspection::Folder] => Kind::Folder,
        ops if ops.contains(&Inspection::Folder) => Kind::PlannedMixed(operations),
        _ => Kind::PlannedSystem(operations),
    };
    Request {
        root: directory()?,
        kind,
        entry: Entry::Start { pause_after_first },
        folder_path,
    }
    .try_plan()
}

fn command_at(root: PathBuf, input: &str) -> Result<Command> {
    if let Some(("resume", rest)) = input.trim().split_once(char::is_whitespace) {
        let rest = rest.trim();
        let (id, supplied_path) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let record = Store::open(&root, false)?
            .ok_or("No worker checkpoint is saved.")?
            .load()?
            .filter(|record| record.id == id)
            .ok_or("The worker checkpoint ID does not match.")?;
        record.check_resumable()?;
        let folder_path = if let Some(scope) = record.folder_scope {
            if supplied_path.trim().is_empty() {
                return Err(
                    "Use /worker-checkpoint resume ID with the original quoted folder path.",
                );
            }
            let path = super::folder::path(supplied_path)?;
            if !scope.path_matches(&path) {
                return Err("Supply the original folder path for this checkpoint.");
            }
            Some(path)
        } else {
            if !supplied_path.is_empty() {
                return Err("Use /worker-checkpoint resume ID.");
            }
            None
        };
        return Ok(Command::Submit(
            Request {
                root,
                kind: record.kind,
                entry: Entry::Resume { id: record.id },
                folder_path,
            }
            .try_plan()?,
        ));
    }
    let parts: Vec<_> = input.split_ascii_whitespace().take(3).collect();
    let (kind, entry) = match parts.as_slice() {
        ["start", "arithmetic"] => (
            Kind::Arithmetic,
            Entry::Start {
                pause_after_first: false,
            },
        ),
        ["start", "system"] => (
            Kind::System,
            Entry::Start {
                pause_after_first: false,
            },
        ),
        ["demo"] => (
            Kind::Arithmetic,
            Entry::Start {
                pause_after_first: true,
            },
        ),
        ["status" | "list"] => {
            let saved = match Store::open(&root, false)? {
                Some(store) => store.load()?,
                None => None,
            };
            return Ok(Command::Show(saved.map_or_else(
                || "No worker checkpoint is saved.".into(),
                |record| record.status().to_string(),
            )));
        }
        ["discard", confirmation] => {
            Store::open(&root, false)?
                .ok_or("No worker checkpoint is saved.")?
                .discard(confirmation)?;
            return Ok(Command::Show("Worker checkpoint discarded.".into()));
        }
        _ => {
            return Err(
                "Use /worker-checkpoint start arithmetic|system, demo, status, resume ID [folder path], or discard ID. Use arm, arm-pause, or disarm for the next typed workflow. Use discard damaged only for a corrupted or unsupported record.",
            );
        }
    };
    Ok(Command::Submit(
        Request {
            root,
            kind,
            entry,
            folder_path: None,
        }
        .try_plan()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::worker::Action;
    use crate::{
        agent::WindowsAccess,
        config::Config,
        task::{
            Executors, Progress, SubmitTask, TaskContext, TaskEventKind, TaskManager, TaskState,
            TaskStatus,
        },
    };
    use std::time::Duration;

    pub(super) fn start(root: &Path, kind: Kind, pause_after_first: bool) -> Request {
        Request {
            root: root.into(),
            kind,
            entry: Entry::Start { pause_after_first },
            folder_path: None,
        }
    }

    pub(super) fn resume(root: &Path, record: &Record) -> Request {
        Request {
            root: root.into(),
            kind: record.kind.clone(),
            entry: Entry::Resume {
                id: record.id.clone(),
            },
            folder_path: None,
        }
    }

    pub(super) fn load(root: &Path) -> Record {
        Store::open(root, false)
            .unwrap()
            .unwrap()
            .load()
            .unwrap()
            .unwrap()
    }

    pub(super) async fn execute(plan: Plan, access: WindowsAccess) -> (TaskStatus, Vec<usize>) {
        execute_with_cancel(plan, access, None).await
    }

    #[tokio::test]
    async fn model_system_checkpoint_revalidates_gates_and_never_repeats_committed_steps() {
        use super::super::proposal;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worker");
        let model_plan = proposal::validate(
            r#"{"operations":["get_memory_usage","get_storage_usage"],"folder":null}"#,
            "Check memory and storage.",
            true,
            false,
        )
        .unwrap();
        let planned = start(
            &root,
            Kind::PlannedSystem(vec![Inspection::Memory, Inspection::Storage]),
            true,
        );
        assert_eq!(model_plan.objective(), planned.clone().plan().objective());
        let (first, order) = execute(planned.plan(), WindowsAccess::Detailed).await;
        assert_eq!(first.state, TaskState::Completed);
        assert_eq!(order, [1]);

        let saved = load(&root);
        assert_eq!(saved.version, PLANNED_VERSION);
        assert_eq!(saved.phase, Phase::Ready);
        let (blocked, starts) = execute(resume(&root, &saved).plan(), WindowsAccess::Basic).await;
        assert_eq!(blocked.state, TaskState::Failed);
        assert!(starts.is_empty());
        assert!(
            blocked
                .worker
                .unwrap()
                .steps
                .iter()
                .all(|step| matches!(step.outcome, StepState::Pending))
        );

        let Command::Submit(plan) =
            command_at(root.clone(), &format!("resume {}", saved.id)).unwrap()
        else {
            panic!("expected a resume plan")
        };
        let (finished, starts) = execute(plan, WindowsAccess::Detailed).await;
        assert_eq!(finished.state, TaskState::Completed);
        assert_eq!(starts, [2]);
        let report = serde_json::to_value(finished.worker.unwrap()).unwrap();
        assert_eq!(
            report["steps"][0]["observed_unix_ms"],
            saved.completed[0].observed_unix_ms
        );
        assert_eq!(report["steps"][0]["historical"], true);
        assert_eq!(report["steps"][1]["historical"], false);
        assert_eq!(load(&root).phase, Phase::Completed);

        let store = Store::open(&root, false).unwrap().unwrap();
        let mut corrupted = serde_json::to_value(&saved).unwrap();
        for ops in [
            json!(["get_memory_usage", "get_memory_usage"]),
            json!(["get_memory_usage", "apply_file_plan"]),
            json!(["get_cpu_usage", "get_storage_usage"]),
        ] {
            corrupted["kind"] = json!({"planned_system":ops});
            let bytes = protect_local(
                &mut serde_json::to_vec(&corrupted).unwrap(),
                true,
                Some(PURPOSE),
            )
            .unwrap();
            store.replace(&bytes).unwrap();
            assert_eq!(store.load().err(), Some(CORRUPT));
        }
    }

    pub(super) async fn execute_with_cancel(
        plan: Plan,
        access: WindowsAccess,
        cancel: Option<(&'static str, usize)>,
    ) -> (TaskStatus, Vec<usize>) {
        let (manager, worker) = TaskManager::new();
        let manager = std::sync::Arc::new(manager);
        assert!(!manager.has_active());
        let mut events = manager.subscribe();
        let id = manager
            .submit_task(SubmitTask {
                instruction: plan.objective().into(),
                context: TaskContext::Worker(plan),
                windows_access: access,
                ..Default::default()
            })
            .unwrap();
        if let Some((boundary, hit)) = cancel {
            crash::cancel_at(boundary, hit, manager.clone());
        }
        let mut starts = Vec::new();
        let owner = async {
            loop {
                let event = events.recv().await.unwrap();
                assert_eq!(event.id, id);
                match event.kind {
                    TaskEventKind::Progress(Progress::WorkerStep(step, _)) => starts.push(step),
                    TaskEventKind::State(state) if state.terminal() => return,
                    _ => (),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                () = owner => (),
                () = worker.run(Executors::new(Config::default())) => panic!("worker exited before the task retired"),
            }
        }).await.unwrap();
        let status = manager.get_task_status(Some(id.as_str())).unwrap();
        manager.shutdown();
        (status, starts)
    }

    #[test]
    fn mixed_checkpoint_requires_one_bound_folder_and_a_consistent_verified_prefix() {
        use Inspection::{Cpu, Folder, Memory};
        let kind = Kind::PlannedMixed(vec![Folder, Memory]);
        let mut record = Record::new(kind.clone()).unwrap();
        assert!(!record.valid());
        record.folder_scope = Some(
            serde_json::from_value(json!({
                "path_digest": vec![0;32], "windows_identity":[1,2,3]
            }))
            .unwrap(),
        );
        let scan = serde_json::from_value::<super::super::folder::Observation>(json!({
            "logical_bytes": 115, "categories":{"media":115},
            "coverage": {
                "entries":2,"files":1,"directories":1,"inaccessible_directories":0,
                "unreadable_entries":0,"excluded":1,"links_or_placeholders":0,
                "hardlink_names_skipped":0,"depth_skipped":0,"stop":null
            }
        }))
        .unwrap();
        let summary = scan.summarize();
        record.completed = vec![
            Observation {
                result: Evidence::Folder { folder_scan: scan },
                observed_unix_ms: record.updated_unix_ms - 1,
            },
            Observation {
                result: Evidence::FolderSummary {
                    folder_summary: summary,
                },
                observed_unix_ms: record.updated_unix_ms,
            },
        ];
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(temp.path(), true).unwrap().unwrap();
        store.save(&record).unwrap();
        let saved = store.load().unwrap().unwrap();
        assert_eq!(saved.status()["next_step"], 3);
        assert_eq!(saved.status()["requires_folder"], true);
        for invalid in [
            Kind::PlannedMixed(vec![Folder]),
            Kind::PlannedMixed(vec![Cpu, Memory]),
            Kind::PlannedMixed(vec![Folder, Folder, Cpu]),
            Kind::PlannedMixed(vec![Folder, Cpu, Cpu]),
            Kind::PlannedMixed(vec![Memory, Folder]),
            Kind::PlannedSystem(vec![Folder, Memory]),
        ] {
            record.version = invalid.version();
            record.kind = invalid;
            assert_eq!(store.save(&record), Err(CORRUPT));
        }
        record.kind = kind;
        assert_eq!(store.save(&record), Err(CORRUPT)); // Wrong version.
        record.version = MIXED_VERSION;
        let Evidence::FolderSummary { folder_summary } = &mut record.completed[1].result else {
            unreachable!()
        };
        folder_summary.partial = false;
        assert_eq!(store.save(&record), Err(CORRUPT));
    }

    #[test]
    fn checkpoint_round_trips_and_refuses_an_interrupted_step() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        let mut record = Record::new(Kind::Arithmetic).unwrap();
        store.save(&record).unwrap();
        assert!(store.load().unwrap().unwrap().can_resume());
        record.phase = Phase::Running;
        store.save(&record).unwrap();
        assert!(!store.load().unwrap().unwrap().can_resume());
    }

    #[test]
    fn checkpoint_atomic_slot_keeps_last_record_and_checks_discard_identity() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            Store::open(&dir.path().join("absent"), false)
                .unwrap()
                .is_none()
        );
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        assert!(store.load().unwrap().is_none());
        let record = Record::new(Kind::Arithmetic).unwrap();
        store.save(&record).unwrap();
        let before = fs::read(&store.path).unwrap();
        fs::write(dir.path().join(".interrupted-temp"), b"partial write").unwrap();
        assert_eq!(store.replace(&vec![0; LIMIT + 1]), Err(IO));
        assert_eq!(fs::read(&store.path).unwrap(), before);
        assert_eq!(store.load().unwrap().unwrap().id, record.id);
        assert_eq!(Store::open(dir.path(), false).err(), Some(LOCKED));
        assert!(store.discard("different").is_err());
        assert!(store.discard("damaged").is_err());
        store.discard(&record.id).unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn checkpoint_failed_replacement_preserves_last_commit() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        let mut record = Record::new(Kind::Arithmetic).unwrap();
        store.save(&record).unwrap();
        let before = fs::read(&store.path).unwrap();
        let pin = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&store.path)
            .unwrap();
        record.phase = Phase::Running;
        assert_eq!(store.save(&record), Err(IO));
        assert_eq!(fs::read(&store.path).unwrap(), before);
        assert!(!dir.path().join(PENDING).exists());
        drop(pin);
        fs::write(dir.path().join(PENDING), b"abandoned staging bytes").unwrap();
        assert_eq!(store.load().unwrap().unwrap().phase, Phase::Ready);
        store.save(&record).unwrap();
        assert_eq!(store.load().unwrap().unwrap().phase, Phase::Running);
        assert!(!dir.path().join(PENDING).exists());
    }

    #[test]
    fn checkpoint_rejects_corruption_unsupported_versions_and_oversize() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        fs::write(&store.path, [1, 2, 3]).unwrap();
        assert_eq!(store.load().err(), Some(CORRUPT));
        fs::write(&store.path, vec![0; LIMIT + 1]).unwrap();
        assert_eq!(store.load().err(), Some(CORRUPT));
        let encoded =
            protect_local(&mut br#"{"version":77}"#.to_vec(), true, Some(PURPOSE)).unwrap();
        store.replace(&encoded).unwrap();
        assert_eq!(store.load().err(), Some(UNSUPPORTED));
        store.discard("damaged").unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn checkpoint_rejects_inconsistent_records_before_resume() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        let mut record = Record::new(Kind::Arithmetic).unwrap();
        let timestamp = record.updated_unix_ms;
        record.completed = vec![
            Observation {
                result: Evidence::Number(8256.0),
                observed_unix_ms: timestamp - 1,
            },
            Observation {
                result: Evidence::Number(8300.0),
                observed_unix_ms: timestamp,
            },
        ];
        store.save(&record).unwrap();
        let valid = serde_json::to_value(record).unwrap();
        let mut invalid = vec![];
        for (field, value) in [
            ("kind", json!("unknown_tool")),
            ("kind", json!("system")),
            ("phase", json!("completed")),
            ("stopped_step", json!(4)),
            ("tool", json!("unexpected_tool")),
        ] {
            let mut candidate = valid.clone();
            candidate[field] = value;
            invalid.push((field, candidate.to_string()));
        }
        let mut candidate = valid.clone();
        candidate["completed"][0]["observed_unix_ms"] = json!(timestamp + 1);
        invalid.push(("future observation", candidate.to_string()));
        let mut candidate = valid.clone();
        candidate["completed"][0]["observed_unix_ms"] = json!(timestamp);
        candidate["completed"][1]["observed_unix_ms"] = json!(timestamp - 1);
        invalid.push(("reversed observations", candidate.to_string()));
        let mut candidate = valid.clone();
        candidate["completed"][0]["result"] = json!(8300.0);
        candidate["completed"][1]["result"] = json!(8256.0);
        invalid.push(("reordered arithmetic results", candidate.to_string()));
        invalid.push((
            "duplicate phase",
            format!("{{\"phase\":\"running\",{}", &valid.to_string()[1..]),
        ));
        invalid.push(("truncated JSON", "{\"version\":1,".into()));
        for (label, contents) in invalid {
            let protected = protect_local(&mut contents.into_bytes(), true, Some(PURPOSE)).unwrap();
            store.replace(&protected).unwrap();
            assert_eq!(store.load().err(), Some(CORRUPT), "{label}");
        }
    }

    #[test]
    fn checkpoint_fixture_commit_latency() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true).unwrap().unwrap();
        let record = Record::new(Kind::Arithmetic).unwrap();
        store.save(&record).unwrap();
        let mut samples = [0; 40];
        for sample in &mut samples {
            let start = std::time::Instant::now();
            store.save(&record).unwrap();
            *sample = start.elapsed().as_micros();
        }
        samples.sort_unstable();
        assert_eq!(store.load().unwrap().unwrap().id, record.id);
        eprintln!(
            "40 fixture commits: median {} us, p95 {} us",
            samples[20], samples[37]
        );
    }

    #[test]
    fn checkpoint_refuses_terminal_failed_blocked_cancelled_and_uncertain_plans() {
        for outcome in [
            StepState::Failed {
                issue: "tool_timeout",
            },
            StepState::Blocked {
                issue: "permission_expired",
            },
            StepState::Blocked {
                issue: "permission_revoked",
            },
            StepState::Cancelled,
            StepState::Uncertain {
                issue: "missing_verified_result",
            },
        ] {
            let dir = tempfile::tempdir().unwrap();
            {
                let mut session =
                    Session::open(&start(dir.path(), Kind::Arithmetic, false)).unwrap();
                session.before_step().unwrap();
                session.after_step(&outcome, false, false).unwrap();
            }
            let record = load(dir.path());
            assert!(!record.can_resume());
            assert_eq!(record.stopped_step, Some(1));
            assert!(Session::open(&resume(dir.path(), &record)).is_err());
        }
    }

    #[tokio::test]
    async fn checkpoint_restores_verified_evidence_and_resumes_only_remaining_steps() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worker");
        assert!(super::super::demo().checkpoint.is_none());
        let (plain, _) = execute(super::super::demo(), WindowsAccess::Basic).await;
        assert_eq!(plain.state, TaskState::Completed);
        assert!(!root.exists());
        let (first, started) = execute(
            start(&root, Kind::Arithmetic, true).plan(),
            WindowsAccess::Basic,
        )
        .await;
        assert_eq!(first.state, TaskState::Completed);
        assert_eq!(started, [1]);
        let saved = load(&root);
        assert_eq!(saved.phase, Phase::Ready);
        assert_eq!(saved.completed.len(), 1);
        let timestamp = saved.completed[0].observed_unix_ms;
        let (second, started) = execute(resume(&root, &saved).plan(), WindowsAccess::Basic).await;
        assert_eq!(second.state, TaskState::Completed);
        assert_eq!(started, [2, 3]);
        let report = serde_json::to_value(second.worker.unwrap()).unwrap();
        assert_eq!(report["steps"][0]["historical"], true);
        assert_eq!(report["steps"][0]["observed_unix_ms"], timestamp);
        assert_eq!(report["steps"][2]["result"], 83.0);
        let after = load(&root);
        assert_eq!(after.id, saved.id);
        assert_eq!(after.phase, Phase::Completed);
        assert!(Session::open(&resume(&root, &after)).is_err());
    }

    #[tokio::test]
    async fn checkpoint_rechecks_storage_launch_gate_before_restoring_history() {
        let dir = tempfile::tempdir().unwrap();
        let memory = super::super::step_result(
            Action::Memory,
            Ok(json!({
                "total_physical_bytes": 2000, "available_physical_bytes": 500,
                "used_physical_bytes": 1500, "used_percent":75.0,
                "unexpected": "private_fixture_payload"
            })),
        );
        {
            let mut session = Session::open(&start(dir.path(), Kind::System, false)).unwrap();
            session.before_step().unwrap();
            session.after_step(&memory, false, false).unwrap();
            let payload = serde_json::to_string(&session.record).unwrap();
            assert!(!payload.contains("private_fixture_payload"));
            assert!(!payload.contains("grant"));
        }
        let saved = load(dir.path());
        let (status, started) =
            execute(resume(dir.path(), &saved).plan(), WindowsAccess::Basic).await;
        assert_eq!(status.state, TaskState::Failed);
        assert!(started.is_empty());
        assert!(
            status
                .worker
                .unwrap()
                .steps
                .iter()
                .all(|step| step.outcome == StepState::Pending)
        );
        assert_eq!(load(dir.path()).phase, Phase::Ready);
    }
}
