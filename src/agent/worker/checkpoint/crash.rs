//! The parent kills only its test-binary child, after a pipe handshake.
use super::tests::{execute, execute_with_cancel, load, resume, start};
use super::*;
use crate::{
    agent::WindowsAccess,
    task::{TaskManager, TaskState},
};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader},
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TEST: &str = "agent::worker::checkpoint::crash::owned_process";
const BOUNDARY: &str = "JARVIS_TEST_CHECKPOINT_BOUNDARY";
const WAIT: Duration = Duration::from_secs(15);
const REACHED: &str = "checkpoint fixture boundary reached";

struct Cancellation {
    boundary: &'static str,
    remaining: usize,
    manager: Arc<TaskManager>,
    revoke: bool,
}

thread_local! {
    static CANCELLATION: RefCell<Option<Cancellation>> = const { RefCell::new(None) };
}

pub(super) fn cancel_at(boundary: &'static str, hit: usize, manager: Arc<TaskManager>) {
    stop_at(boundary, hit, manager, false);
}

pub(super) fn revoke_at(boundary: &'static str, manager: Arc<TaskManager>) {
    stop_at(boundary, 1, manager, true);
}

fn stop_at(boundary: &'static str, hit: usize, manager: Arc<TaskManager>, revoke: bool) {
    CANCELLATION.with(|entry| {
        *entry.borrow_mut() = Some(Cancellation {
            boundary,
            remaining: hit,
            manager,
            revoke,
        });
    });
}

pub(in crate::agent) fn transfer_stop(name: &str) -> impl FnOnce() + Send + 'static {
    let stop = CANCELLATION.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|stop| stop.boundary == name) {
            slot.take()
        } else {
            None
        }
    });
    move || CANCELLATION.with(|slot| *slot.borrow_mut() = stop)
}

pub(in crate::agent) fn boundary(name: &str) {
    CANCELLATION.with(|entry| {
        let mut entry = entry.borrow_mut();
        if let Some(cancel) = entry.as_mut().filter(|cancel| cancel.boundary == name) {
            cancel.remaining -= 1;
            if cancel.remaining == 0 {
                let stop = entry.take().unwrap();
                if stop.revoke {
                    assert_eq!(stop.manager.permissions().revoke(None).0, 1);
                } else {
                    stop.manager.cancel_task(None).unwrap();
                }
            }
        }
    });
    static HITS: AtomicUsize = AtomicUsize::new(0);
    if std::env::var(BOUNDARY).as_deref() != Ok(name) {
        return;
    }
    let hit: usize = std::env::var("JARVIS_TEST_CHECKPOINT_HIT")
        .unwrap()
        .parse()
        .unwrap();
    if HITS.fetch_add(1, Ordering::Relaxed) + 1 == hit {
        println!("\n{REACHED}");
        io::stdout().flush().unwrap();
        let mut reply = String::new();
        io::stdin().read_line(&mut reply).unwrap();
        assert_eq!(reply.trim(), "continue");
    }
}

#[tokio::test]
async fn owned_process() {
    let Some(root) = std::env::var_os("JARVIS_TEST_CHECKPOINT_ROOT").map(PathBuf::from) else {
        return;
    };
    let mode = std::env::var("JARVIS_TEST_CHECKPOINT_MODE").unwrap();
    if mode == "discard" {
        let record = load(&root);
        Store::open(&root, false)
            .unwrap()
            .unwrap()
            .discard(&record.id)
            .unwrap();
        return;
    }
    if mode == "folder" {
        let folder = root.parent().unwrap().join("approved-folder");
        let run = super::folder_tests::run(
            super::folder_tests::start(&root, &folder, false),
            super::folder_tests::Decision::Approve,
            WindowsAccess::Detailed,
        )
        .await;
        assert_eq!(run.status.state, TaskState::Completed);
        return;
    }
    boundary("before_admission");
    let request = if mode == "resume" {
        resume(&root, &load(&root))
    } else {
        assert_eq!(mode, "start");
        start(&root, Kind::Arithmetic, false)
    };
    assert_eq!(
        execute(request.plan(), WindowsAccess::Detailed)
            .await
            .0
            .state,
        TaskState::Completed
    );
}

#[tokio::test]
async fn folder_process_crash_preserves_only_committed_inventory() {
    for (boundary, phase, count) in [
        ("folder_scanning", Phase::Running, 0),
        ("evidence_committed", Phase::Ready, 1),
    ] {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = dir.path().join("worker");
        let folder = dir.path().join("approved-folder");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("media.mp4"), [0; 28]).unwrap();
        OwnedProcess::at(&root, "folder", boundary, 1).terminate();
        let record = load(&root);
        assert_eq!(record.phase, phase);
        assert_eq!(record.completed.len(), count);
        let resume = command_at(
            root,
            &format!("resume {} \"{}\"", record.id, folder.display()),
        );
        if phase == Phase::Ready {
            let Command::Submit(plan) = resume.unwrap() else {
                panic!("expected a folder resume plan")
            };
            let run = super::folder_tests::run(
                plan,
                super::folder_tests::Decision::Approve,
                WindowsAccess::Detailed,
            )
            .await;
            assert_eq!(run.status.state, TaskState::Completed);
            assert_eq!(run.started, [2]);
            let report = serde_json::to_value(run.status.worker.unwrap()).unwrap();
            assert_eq!(
                report["steps"][1]["result"]["folder_summary"]["logical_bytes"],
                28
            );
        } else {
            assert!(resume.is_err());
        }
    }
}

struct OwnedProcess {
    child: Child,
    lines: mpsc::Receiver<String>,
    reader: Option<JoinHandle<()>>,
}

impl OwnedProcess {
    fn at(root: &Path, mode: &str, name: &str, hit: usize) -> Self {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env("JARVIS_TEST_CHECKPOINT_ROOT", root)
            .env("JARVIS_TEST_CHECKPOINT_MODE", mode)
            .env("JARVIS_TEST_CHECKPOINT_HIT", hit.to_string())
            .env(BOUNDARY, name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        let (send, lines) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(output)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let process = Self {
            child,
            lines,
            reader: Some(reader),
        };
        let deadline = Instant::now() + WAIT;
        loop {
            let line = process
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("{mode} did not reach {name} #{hit}: {error}"));
            if line == REACHED {
                return process;
            }
        }
    }

    fn terminate(mut self) {
        self.child.kill().unwrap();
        assert!(!self.child.wait().unwrap().success());
    }

    fn finish(mut self) {
        writeln!(self.child.stdin.take().unwrap(), "continue").unwrap();
        let deadline = Instant::now() + WAIT;
        loop {
            match self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(_) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("owned worker did not exit: {error}"),
            }
        }
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.reader.take().unwrap().join().unwrap();
    }
}

#[tokio::test]
async fn process_termination_at_execution_and_commit_boundaries() {
    for (boundary, hit, phase, verified) in [
        ("before_admission", 1, None, 0),
        ("admitted", 1, Some(Phase::Ready), 0),
        ("dispatch_committed", 1, Some(Phase::Running), 0),
        ("in_calculation", 2, Some(Phase::Running), 1),
        ("tool_returned", 2, Some(Phase::Running), 1),
        ("preparing", 5, Some(Phase::Running), 1),
        ("replace", 5, Some(Phase::Running), 1),
        ("replaced", 5, Some(Phase::Ready), 2),
        ("evidence_committed", 1, Some(Phase::Ready), 1),
        ("completed", 1, Some(Phase::Completed), 3),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worker");
        OwnedProcess::at(&root, "start", boundary, hit).terminate();
        let Some(phase) = phase else {
            assert!(!root.exists());
            continue;
        };
        let saved = load(&root);
        assert_eq!(saved.phase, phase, "{boundary}");
        assert_eq!(saved.completed.len(), verified, "{boundary}");
        if verified > 0 {
            assert_eq!(saved.completed[0].result.number(), Some(8256.0));
        }
        let (report, started) = execute(resume(&root, &saved).plan(), WindowsAccess::Basic).await;
        if phase == Phase::Ready {
            assert_eq!(report.state, TaskState::Completed);
            assert_eq!(started, ((verified + 1)..=3).collect::<Vec<_>>());
            let report = serde_json::to_value(report.worker.unwrap()).unwrap();
            assert_eq!(report["steps"][2]["result"], 83.0);
            for (index, observation) in saved.completed.iter().enumerate() {
                assert_eq!(report["steps"][index]["historical"], true);
                assert_eq!(
                    report["steps"][index]["observed_unix_ms"],
                    observation.observed_unix_ms
                );
            }
        } else {
            assert_eq!(report.state, TaskState::Failed);
            assert!(started.is_empty());
            assert_eq!(load(&root).phase, phase);
        }
        if matches!(boundary, "preparing" | "replace") {
            let store = Store::open(&root, false).unwrap().unwrap();
            assert!(root.join(PENDING).is_file());
            store.discard(&saved.id).unwrap();
            assert!(!root.join(PENDING).exists());
        }
    }
}

#[tokio::test]
async fn competing_resume_releases_its_lock_after_kill_and_normal_exit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    execute(
        start(root, Kind::Arithmetic, true).plan(),
        WindowsAccess::Basic,
    )
    .await;
    let saved = load(root);
    let request = resume(root, &saved);
    let holder = OwnedProcess::at(root, "resume", "admitted", 1);
    assert_eq!(Session::open(&request).err(), Some(LOCKED));
    assert_eq!(Store::open(root, false).err(), Some(LOCKED));
    assert!(fs::remove_file(root.join("session.lock")).is_err());
    let (blocked, started) = execute(request.clone().plan(), WindowsAccess::Basic).await;
    assert_eq!(blocked.state, TaskState::Failed);
    assert!(started.is_empty());
    assert_eq!(blocked.error.unwrap().message, LOCKED);
    holder.terminate();
    assert_eq!(load(root).completed.len(), 1);
    let holder = OwnedProcess::at(root, "resume", "admitted", 1);
    assert_eq!(Session::open(&request).err(), Some(LOCKED));
    holder.finish();
    let completed = load(root);
    assert_eq!(completed.phase, Phase::Completed);
    assert_eq!(completed.completed[2].result.number(), Some(83.0));
    assert!(Session::open(&request).is_err());
}

#[test]
fn process_termination_at_discard_boundary_preserves_or_removes_slot() {
    for (name, present) in [("before_discard", true), ("discarded", false)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let original = Session::open(&start(root, Kind::Arithmetic, false))
            .unwrap()
            .record
            .id
            .clone();
        OwnedProcess::at(root, "discard", name, 1).terminate();
        let store = Store::open(root, false).unwrap().unwrap();
        assert_eq!(
            store.load().unwrap().map(|record| record.id),
            present.then_some(original)
        );
    }
}

#[tokio::test]
async fn cancellation_during_a_checkpoint_write_stops_next_dispatch() {
    for (hit, expected_started, verified) in
        [(2, vec![], 0), (3, vec![1], 1), (7, vec![1, 2, 3], 3)]
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (report, started) = execute_with_cancel(
            start(root, Kind::Arithmetic, hit == 3).plan(),
            WindowsAccess::Basic,
            Some(("replace", hit)),
        )
        .await;
        assert_eq!(started, expected_started);
        assert_eq!(report.state, TaskState::Cancelled);
        let saved = load(root);
        assert_eq!(saved.phase, Phase::Cancelled);
        assert_eq!(saved.completed.len(), verified);
        assert!(Session::open(&resume(root, &saved)).is_err());
    }
}

#[tokio::test]
async fn killed_system_worker_needs_a_fresh_launch_capability() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut session = Session::open(&start(root, Kind::System, false)).unwrap();
    session.before_step().unwrap();
    let memory = super::super::step_result(
        super::super::Action::Memory,
        Ok(json!({
            "total_physical_bytes": 100, "used_physical_bytes": 75,
            "available_physical_bytes": 25, "used_percent": 75
        })),
    );
    session.after_step(&memory, false, false).unwrap();
    drop(session);
    OwnedProcess::at(root, "resume", "admitted", 1).terminate();
    let saved = load(root);
    let (report, started) = execute(resume(root, &saved).plan(), WindowsAccess::Basic).await;
    assert_eq!(report.state, TaskState::Failed);
    assert!(started.is_empty());
    assert!(
        report
            .worker
            .unwrap()
            .steps
            .iter()
            .all(|step| step.outcome == StepState::Pending)
    );
    assert!(
        report
            .error
            .unwrap()
            .message
            .contains("--allow-system-details")
    );
    assert_eq!(load(root).completed.len(), 1);
}
