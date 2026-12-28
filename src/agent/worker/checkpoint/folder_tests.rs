use super::*;
use crate::{
    agent::WindowsAccess,
    config::Config,
    permissions::{Capability, Lifetime},
    task::{
        Executors, Progress, SubmitTask, TaskContext, TaskEventKind, TaskManager, TaskState,
        TaskStatus,
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub(super) enum Decision {
    Approve,
    Deny,
    Revoke,
    CancelBeforeAdmission,
    CancelDuringScan,
    CancelAtApproval,
}

pub(super) struct Run {
    pub(super) status: TaskStatus,
    pub(super) started: Vec<usize>,
    scans: usize,
    approvals: usize,
    scan_ms: Option<u128>,
    answer: Option<String>,
}

pub(super) async fn run(plan: Plan, decision: Decision, access: WindowsAccess) -> Run {
    run_scoped(plan, decision, access, false).await
}

async fn run_scoped(plan: Plan, decision: Decision, access: WindowsAccess, _paired: bool) -> Run {
    let path = plan.folder_path.clone().unwrap();
    let (manager, worker) = TaskManager::new();
    let manager = Arc::new(manager);
    let broker = manager.permissions();
    broker.enable();
    #[cfg(feature = "desktop")]
    let _peer = _paired.then(|| {
        use crate::agent::browser::live::Connection;
        let (pipe, key) = Connection::new().unwrap();
        let peer = Connection::fixture_pipe(&key);
        broker.enable_gui_folders();
        assert!(broker.attach_chrome(pipe));
        peer
    });
    let mut approvals = broker.notices();
    let mut events = manager.subscribe();
    let task = manager
        .submit_task(SubmitTask {
            instruction: plan.objective().into(),
            context: TaskContext::Worker(plan),
            windows_access: access,
            ..Default::default()
        })
        .unwrap();
    if matches!(decision, Decision::CancelBeforeAdmission) {
        manager.cancel_task(Some(task.as_str())).unwrap();
    }
    if matches!(decision, Decision::CancelDuringScan) {
        crash::cancel_at("folder_entry", 1, manager.clone());
    }
    if matches!(decision, Decision::Revoke) {
        crash::revoke_at("admitted", manager.clone());
    }
    let mut started = Vec::new();
    let mut scan_started = None;
    let mut scan_ms = None;
    let mut scan_reports = 0;
    let mut prompt_count = 0;
    let owner = async {
        loop {
            tokio::select! {
                changed = approvals.changed() => {
                    changed.unwrap();
                    let notice = approvals.borrow_and_update().clone();
                    if let Some(notice) = notice {
                        prompt_count += 1;
                        let prompt = notice.permission.unwrap();
                        assert_eq!(prompt.path, path);
                        assert_eq!(prompt.capability, Capability::FilesystemMetadata);
                        assert_eq!(prompt.lifetime, Lifetime::Task);
                        assert!(prompt.directory && prompt.related.is_empty());
                        if matches!(decision, Decision::CancelAtApproval) {
                            manager.cancel_task(Some(task.as_str())).unwrap();
                            continue;
                        }
                        let decision_start = Instant::now();
                        assert!(broker.decide(notice.code, !matches!(decision, Decision::Deny)));
                        eprintln!("fixture broker decision {} us", decision_start.elapsed().as_micros());
                    }
                }
                event = events.recv() => {
                    let event = event.unwrap();
                    assert_eq!(event.id, task);
                    match event.kind {
                        TaskEventKind::State(state) if state.terminal() => break,
                        TaskEventKind::Progress(Progress::WorkerStep(step, _)) => {
                            started.push(step);
                            if step == 1 {
                                scan_started = Some(Instant::now());
                            }
                        }
                        TaskEventKind::Progress(Progress::FilesystemScan { .. }) => {
                            scan_reports += 1;
                            scan_ms = scan_started.map(|start| start.elapsed().as_millis());
                        }
                        TaskEventKind::Progress(Progress::TurnStarted) => panic!("folder worker attempted inference"),
                        _ => (),
                    }
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::select! {
            () = owner => (),
            () = worker.run(Executors::new(Config::default())) => panic!("worker retired before the owner saw a terminal event"),
        }
    }).await.unwrap();
    let status = manager.get_task_status(Some(task.as_str())).unwrap();
    if let Some(start) = status.started_at {
        eprintln!(
            "fixture queued {} us",
            start
                .duration_since(status.created_at)
                .unwrap_or_default()
                .as_micros()
        );
    }
    let answer = manager
        .get_task_result(Some(task.as_str()))
        .unwrap()
        .map(|result| result.text);
    manager.shutdown();
    Run {
        answer,
        status,
        started,
        scans: scan_reports,
        approvals: prompt_count,
        scan_ms,
    }
}

pub(super) fn start(root: &Path, folder: &Path, pause: bool) -> Plan {
    Request {
        root: root.into(),
        kind: Kind::Folder,
        entry: Entry::Start {
            pause_after_first: pause,
        },
        folder_path: Some(folder.into()),
    }
    .plan()
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let folder = root.path().join("Approved folder");
    fs::create_dir_all(folder.join("nested/empty")).unwrap();
    fs::write(folder.join("README.txt"), [3; 5]).unwrap();
    fs::write(folder.join("nested/録画.mp4"), [2; 80]).unwrap();
    fs::write(folder.join("archive.zip"), [1; 30]).unwrap();
    (root, folder)
}

fn memory_plan(path: &Path) -> Plan {
    super::super::folder_plan(path.to_str().unwrap(), false).unwrap()
}

fn report(run: &Run) -> Value {
    serde_json::to_value(run.status.worker.as_ref().unwrap()).unwrap()
}

fn resume_plan(store: &Path, id: &str, path: &Path) -> Plan {
    let Command::Submit(plan) =
        command_at(store.into(), &format!("resume {id} \"{}\"", path.display())).unwrap()
    else {
        panic!("expected a resume plan")
    };
    plan
}

#[tokio::test]
async fn model_folder_plan_requires_exact_broker_approval_and_reuses_checkpoint_evidence() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    let plan = || {
        super::super::proposal::validate(
            &json!({"operations":["analyze_storage"],"folder":folder}).to_string(),
            &format!("Summarize \"{}\"", folder.display()),
            true,
            true,
        )
        .unwrap()
    };
    let denied = run(plan(), Decision::Deny, WindowsAccess::Detailed).await;
    assert_eq!(denied.status.state, TaskState::Failed);
    assert_eq!((denied.approvals, denied.scans), (1, 0));

    let mut accepted = plan();
    accepted.checkpoint = start(&slot, &folder, true).checkpoint;
    let saved = run(accepted, Decision::Approve, WindowsAccess::Detailed).await;
    assert_eq!(saved.started, [1]);
    let record = super::tests::load(&slot);
    let reopened = run(
        resume_plan(&slot, &record.id, &folder),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(reopened.status.state, TaskState::Completed);
    assert_eq!(reopened.started, [2]);
    assert_eq!((reopened.approvals, reopened.scans), (1, 0));
    let report = report(&reopened);
    assert_eq!(report["steps"][0]["historical"], true);
    assert_eq!(
        report["steps"][1]["result"]["folder_summary"]["logical_bytes"],
        115
    );
}

#[cfg(feature = "desktop")]
#[tokio::test]
async fn paired_folder_checkpoint_reauthorizes_before_reusing_the_inventory() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    let saved = run_scoped(
        start(&slot, &folder, true),
        Decision::Approve,
        WindowsAccess::Detailed,
        true,
    )
    .await;
    assert_eq!(saved.started, [1]);
    assert_eq!((saved.approvals, saved.scans), (1, 1));
    let id = super::tests::load(&slot).id;
    let read = || resume_plan(&slot, &id, &folder);
    let denied = run_scoped(read(), Decision::Deny, WindowsAccess::Detailed, true).await;
    assert_eq!((denied.approvals, denied.scans), (1, 0));
    assert_ne!(denied.status.state, TaskState::Completed);
    let resumed = run_scoped(read(), Decision::Approve, WindowsAccess::Detailed, true).await;
    assert_eq!(resumed.started, [2]);
    assert_eq!((resumed.approvals, resumed.scans), (1, 0));
    assert_eq!(resumed.status.state, TaskState::Completed);
    let result = report(&resumed);
    assert_eq!(result["steps"][0]["historical"], true);
    assert_eq!(
        result["steps"][1]["result"]["folder_summary"]["logical_bytes"],
        115
    );
}

#[tokio::test]
async fn mixed_checkpoint_preserves_scan_order_and_requires_fresh_access() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    let plan = super::super::proposal::validate(
        &json!({"operations":["get_memory_usage","analyze_storage","get_cpu_usage"],"folder":folder}).to_string(),
        &format!("Read memory, inventory \"{}\", then CPU.", folder.display()),
        true,
        true,
    ).unwrap();
    let mut plan = super::super::proposal::checkpoint(plan, true).unwrap();
    plan.checkpoint.as_mut().unwrap().root = slot.clone();
    let paused = run(plan, Decision::Approve, WindowsAccess::Detailed).await;
    assert_eq!(paused.started, [1]);
    assert_eq!((paused.approvals, paused.scans), (1, 0));
    let saved = tests::load(&slot);
    assert_eq!(saved.version, 4);
    assert_eq!(saved.status()["requires_folder"], true);
    assert_eq!(saved.status()["total_steps"], 4);
    assert!(command_at(slot.clone(), &format!("resume {}", saved.id)).is_err());
    let resume = || resume_plan(&slot, &saved.id, &folder);
    let denied = run(resume(), Decision::Deny, WindowsAccess::Detailed).await;
    assert!(denied.started.is_empty());
    assert_eq!(report(&denied)["steps"][0]["state"], "pending");
    assert_eq!(tests::load(&slot).phase, Phase::Ready);

    let completed = run(resume(), Decision::Approve, WindowsAccess::Detailed).await;
    assert_eq!(completed.status.state, TaskState::Completed);
    assert_eq!(completed.started, [2, 3, 4]);
    assert_eq!((completed.approvals, completed.scans), (1, 1));
    let report = completed.status.worker.as_ref().unwrap();
    assert!(report.steps[0].historical);
    assert_eq!(report.folder_files().unwrap().len(), 3);
    let lines: Vec<_> = completed.answer.as_deref().unwrap().lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("Historical") && lines[0].contains("Memory"));
    assert!(lines[1].contains("115 logical bytes"));
    assert!(lines[2].starts_with("CPU"));
    assert!(!lines[1].contains("archive.zip"));
    let complete = tests::load(&slot);
    assert_eq!(complete.phase, Phase::Completed);
    assert!(
        !serde_json::to_string(&complete)
            .unwrap()
            .contains("archive.zip")
    );
    assert!(command_at(slot, &format!("resume {} {}", saved.id, folder.display())).is_err());
}

#[tokio::test]
async fn folder_fixture_reports_unicode_rank_totals_and_no_mutation() {
    let (_root, folder) = fixture();
    let media = folder.join("nested/録画.mp4");
    let before = fs::metadata(&media).unwrap().modified().unwrap();
    let result = run(
        memory_plan(&folder),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(result.status.state, TaskState::Completed);
    assert_eq!(result.started, [1, 2]);
    assert_eq!((result.approvals, result.scans), (1, 1));
    let report = report(&result);
    let scan = &report["steps"][0]["result"]["folder_scan"];
    let summary = &report["steps"][1]["result"]["folder_summary"];
    assert_eq!(report["folder_scope"], folder.to_str().unwrap());
    assert_eq!(summary["logical_bytes"], 115);
    assert_eq!(summary["files"], 3);
    assert_eq!(summary["read_only"], true);
    assert_eq!(summary["partial"], false);
    assert_eq!(scan["coverage"]["directories"], 3);
    assert_eq!(
        scan["categories"],
        json!({"archives":30,"media":80,"other":5})
    );
    assert_eq!(scan["largest_files"][0]["path"], r"nested\録画.mp4");
    assert_eq!(scan["largest_files"][0]["logical"], 80);
    assert_eq!(fs::read(&media).unwrap(), [2; 80]);
    assert_eq!(fs::metadata(&media).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read(folder.join("archive.zip")).unwrap(), [1; 30]);
    assert_eq!(fs::read(folder.join("README.txt")).unwrap(), [3; 5]);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
    assert_eq!(
        fs::read_dir(folder.join("nested/empty")).unwrap().count(),
        0
    );
    println!(
        "folder fixture: {} ms inventory, {} evidence bytes, 1 native scan, 0 model turns",
        result.scan_ms.unwrap(),
        report.to_string().len()
    );
}

#[tokio::test]
async fn folder_fixture_distinguishes_empty_and_excluded_coverage() {
    let (_root, folder) = fixture();
    let empty = folder.join("nested/empty");
    let result = run(
        memory_plan(&empty),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(result.status.state, TaskState::Completed);
    assert_eq!(
        report(&result)["steps"][1]["result"]["folder_summary"]["files"],
        0
    );
    assert_eq!(
        report(&result)["steps"][1]["result"]["folder_summary"]["partial"],
        false
    );
    fs::create_dir(folder.join(".ssh")).unwrap();
    fs::write(folder.join(".ssh/hidden.mp4"), [0; 100]).unwrap();
    let result = run(
        memory_plan(&folder),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(result.status.state, TaskState::Completed);
    assert!(
        result
            .status
            .worker
            .as_ref()
            .unwrap()
            .steps
            .iter()
            .all(|step| step.outcome.is_partial())
    );
    let report = report(&result);
    assert_eq!(
        report["steps"][0]["result"]["folder_scan"]["coverage"]["excluded"],
        1
    );
    assert_eq!(
        report["steps"][1]["result"]["folder_summary"]["partial"],
        true
    );
    assert_eq!(
        report["steps"][1]["result"]["folder_summary"]["logical_bytes"],
        115
    );
    assert!(!report.to_string().contains("hidden.mp4"));
}

#[tokio::test]
async fn folder_stops_when_denied_revoked_cancelled_or_missing() {
    let (_root, folder) = fixture();
    for (target, action, access, state, steps) in [
        (
            folder.clone(),
            Decision::Deny,
            WindowsAccess::Detailed,
            TaskState::Failed,
            vec![],
        ),
        (
            folder.clone(),
            Decision::Revoke,
            WindowsAccess::Detailed,
            TaskState::Failed,
            vec![],
        ),
        (
            folder.clone(),
            Decision::Approve,
            WindowsAccess::Basic,
            TaskState::Failed,
            vec![],
        ),
        (
            folder.clone(),
            Decision::CancelBeforeAdmission,
            WindowsAccess::Detailed,
            TaskState::Cancelled,
            vec![],
        ),
        (
            folder.clone(),
            Decision::CancelDuringScan,
            WindowsAccess::Detailed,
            TaskState::Cancelled,
            vec![1],
        ),
        (
            folder.join("missing"),
            Decision::Approve,
            WindowsAccess::Detailed,
            TaskState::Failed,
            vec![],
        ),
    ] {
        let result = run(memory_plan(&target), action, access).await;
        assert_eq!(result.status.state, state, "{:?}", result.status.error);
        assert_eq!(result.started, steps);
        let report = report(&result);
        assert!(report["steps"][0].get("result").is_none());
        assert_eq!(report["steps"][1]["state"], "pending");
    }
}

#[tokio::test]
async fn folder_checkpoint_restores_only_aggregates_after_live_reapproval() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    let first = run(
        start(&slot, &folder, true),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(first.status.state, TaskState::Completed);
    assert_eq!(first.started, [1]);
    let saved = super::tests::load(&slot);
    let saved_json = serde_json::to_string(&saved).unwrap();
    assert!(!saved_json.contains("Approved folder"));
    assert!(!saved_json.contains("archive.zip"));
    assert!(!saved_json.contains("largest_files"));
    assert_eq!(saved.version, FOLDER_VERSION);
    let Evidence::Folder { folder_scan } = &saved.completed[0].result else {
        panic!("expected inventory")
    };
    let timer = Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(folder_scan.summarize());
    }
    eprintln!("1000 summaries {} us", timer.elapsed().as_micros());
    let timer = Instant::now();
    for _ in 0..100 {
        std::hint::black_box(serde_json::to_vec(&saved).unwrap());
    }
    eprintln!("100 serializations {} us", timer.elapsed().as_micros());
    let scratch = Store::open(&root.path().join("scratch"), true)
        .unwrap()
        .unwrap();
    let timer = Instant::now();
    scratch.save(&saved).unwrap();
    eprintln!("protected save {} us", timer.elapsed().as_micros());
    assert_eq!(saved.phase, Phase::Ready);
    assert!(command_at(slot.clone(), &format!("resume {}", saved.id)).is_err());
    assert!(
        command_at(
            slot.clone(),
            &format!("resume\t{} \"{}\"", saved.id, folder.display())
        )
        .is_ok()
    );
    assert!(
        command_at(
            slot.clone(),
            &format!("resume {} \"{}\"", saved.id, root.path().display())
        )
        .is_err()
    );
    let denied = run(
        resume_plan(&slot, &saved.id, &folder),
        Decision::Revoke,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(denied.status.state, TaskState::Failed);
    assert!(denied.started.is_empty());
    assert_eq!(report(&denied)["steps"][0]["state"], "pending");
    assert_eq!(super::tests::load(&slot).phase, Phase::Ready);
    fs::write(folder.join("archive.zip"), [1; 300]).unwrap();
    let started = Instant::now();
    let recovered = run(
        resume_plan(&slot, &saved.id, &folder),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(recovered.status.state, TaskState::Completed);
    assert_eq!(recovered.started, [2]);
    assert_eq!((recovered.approvals, recovered.scans), (1, 0));
    assert!(recovered.answer.as_ref().unwrap().contains("Historical"));
    let report = report(&recovered);
    assert_eq!(report["steps"][0]["historical"], true);
    assert_eq!(
        report["steps"][0]["observed_unix_ms"],
        saved.completed[0].observed_unix_ms
    );
    assert!(
        report["steps"][0]["result"]["folder_scan"]
            .get("largest_files")
            .is_none()
    );
    assert_eq!(
        report["steps"][1]["result"]["folder_summary"]["logical_bytes"],
        115
    );
    assert_eq!(super::tests::load(&slot).phase, Phase::Completed);
    println!(
        "folder fixture: {} bytes saved aggregate JSON, {} bytes protected checkpoint, {} ms recovery",
        saved_json.len(),
        fs::metadata(slot.join("checkpoint.dpapi")).unwrap().len(),
        started.elapsed().as_millis()
    );
}

#[tokio::test]
async fn folder_checkpoint_denies_replaced_root_and_validates_commit() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    let first = run(
        start(&slot, &folder, true),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(first.status.state, TaskState::Completed);
    let saved = super::tests::load(&slot);
    let resumed = resume_plan(&slot, &saved.id, &folder);
    fs::rename(&folder, root.path().join("original")).unwrap();
    fs::create_dir(&folder).unwrap();
    let changed = run(resumed, Decision::Approve, WindowsAccess::Detailed).await;
    assert_eq!(changed.status.state, TaskState::Failed);
    assert!(changed.started.is_empty());
    let store = Store::open(&slot, false).unwrap().unwrap();
    let mut forged = serde_json::to_value(saved).unwrap();
    forged["completed"][0]["result"]["folder_scan"]["logical_bytes"] = json!(1000);
    let protected = protect_local(
        &mut serde_json::to_vec(&forged).unwrap(),
        true,
        Some(PURPOSE),
    )
    .unwrap();
    store.replace(&protected).unwrap();
    assert_eq!(store.load().err(), Some(CORRUPT));
}

#[tokio::test]
async fn checkpoint_cycles_reauthorize_and_never_repeat_committed_inventory() {
    let (root, folder) = fixture();
    let cancelled = run(
        memory_plan(&folder),
        Decision::CancelAtApproval,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(cancelled.status.state, TaskState::Cancelled);
    assert!(cancelled.started.is_empty());
    for i in 0..5 {
        let slot = root.path().join(format!("cycle-{i}"));
        let paused = run(
            start(&slot, &folder, true),
            Decision::Approve,
            WindowsAccess::Detailed,
        )
        .await;
        assert_eq!(paused.started, [1]);
        let saved = super::tests::load(&slot);
        let restored = run(
            resume_plan(&slot, &saved.id, &folder),
            Decision::Approve,
            WindowsAccess::Detailed,
        )
        .await;
        assert_eq!(restored.status.state, TaskState::Completed);
        assert_eq!((restored.approvals, restored.scans), (1, 0));
        assert_eq!(restored.started, [2]);
        assert_eq!(report(&restored)["steps"][0]["historical"], true);
    }
}

#[tokio::test]
async fn folder_checkpoint_failed_write_prevents_dispatch() {
    let (root, folder) = fixture();
    let slot = root.path().join("worker");
    fs::create_dir_all(slot.join(PENDING)).unwrap();
    let failed = run(
        start(&slot, &folder, false),
        Decision::Approve,
        WindowsAccess::Detailed,
    )
    .await;
    assert_eq!(failed.status.state, TaskState::Failed);
    assert_eq!(
        failed.status.error.unwrap().kind,
        crate::task::TaskErrorKind::Checkpoint
    );
    assert!(failed.started.is_empty());
    assert!(!slot.join("checkpoint.dpapi").exists());
}
