//! One DPAPI-protected checkpoint for an allowlisted read-only plan.
use super::{Evidence, Plan, StepState, now_ms};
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

const VERSION: u32 = 1;
const LIMIT: usize = 64 * 1024;
const PURPOSE: &[u8] = b"JARVIS worker checkpoint";
const CORRUPT: &str = "The worker checkpoint is corrupted or unreadable.";
const UNSUPPORTED: &str = "The worker checkpoint format is unsupported.";
const IO: &str = "The worker checkpoint store could not be accessed.";
const LOCKED: &str = "Another J.A.R.V.I.S. task or console is using the worker checkpoint.";
const PENDING: &str = "checkpoint.pending";

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Arithmetic,
    System,
}

impl Kind {
    fn plan(self) -> Plan {
        match self {
            Self::Arithmetic => super::demo(),
            Self::System => super::system_demo(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Request {
    root: PathBuf,
    kind: Kind,
    entry: Entry,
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

    fn plan(self) -> Plan {
        let mut plan = self.kind.plan();
        plan.checkpoint = Some(self);
        plan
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
}

impl Record {
    fn new(kind: Kind) -> Result<Self> {
        let id = crate::permissions::random::<8>().ok_or(IO)?;
        Ok(Self {
            version: VERSION,
            id: format!("{:016x}", u64::from_le_bytes(id)),
            kind,
            phase: Phase::Ready,
            updated_unix_ms: now_ms(),
            completed: Vec::new(),
            stopped_step: None,
            issue: None,
        })
    }

    fn valid(&self) -> bool {
        let plan = self.kind.plan();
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
        self.version == VERSION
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
            "resumable": self.can_resume(), "verified_steps": self.completed.len(),
            "total_steps": self.kind.plan().steps.len(),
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
        if header.version != u64::from(VERSION) {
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
    pub(super) fn open(request: &Request) -> Result<Self> {
        let starting = matches!(request.entry, Entry::Start { .. });
        let store =
            Store::open(&request.root, starting)?.ok_or("No worker checkpoint is saved.")?;
        let saved = store.load()?;
        let (record, pause_after_first) = match &request.entry {
            Entry::Start { pause_after_first } => {
                if saved.is_some() {
                    return Err("A checkpoint is already saved. Inspect or discard it first.");
                }
                let record = Record::new(request.kind)?;
                store.save(&record)?;
                (record, *pause_after_first)
            }
            Entry::Resume { id } => {
                let record = saved
                    .filter(|record| record.id == *id && record.kind == request.kind)
                    .ok_or("The worker checkpoint no longer matches the requested plan.")?;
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
                    result: result.clone(),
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
        self.pause_after_first && self.record.completed.len() == 1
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
    let root = dirs::data_local_dir()
        .ok_or(IO)?
        .join("Jarvis")
        .join("worker");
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
        ["resume", id] => {
            let record = Store::open(&root, false)?
                .ok_or("No worker checkpoint is saved.")?
                .load()?
                .filter(|record| record.id == *id)
                .ok_or("The worker checkpoint ID does not match.")?;
            record.check_resumable()?;
            (record.kind, Entry::Resume { id: record.id })
        }
        ["discard", confirmation] => {
            Store::open(&root, false)?
                .ok_or("No worker checkpoint is saved.")?
                .discard(confirmation)?;
            return Ok(Command::Show("Worker checkpoint discarded.".into()));
        }
        _ => {
            return Err(
                "Use /worker-checkpoint start arithmetic|system, demo, status, resume ID, or discard ID. Use discard damaged only for a corrupted or unsupported record.",
            );
        }
    };
    Ok(Command::Submit(Request { root, kind, entry }.plan()))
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
        }
    }

    pub(super) fn resume(root: &Path, record: &Record) -> Request {
        Request {
            root: root.into(),
            kind: record.kind,
            entry: Entry::Resume {
                id: record.id.clone(),
            },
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
