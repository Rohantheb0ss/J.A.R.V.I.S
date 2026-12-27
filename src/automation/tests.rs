use super::*;

#[cfg(feature = "desktop")]
mod desktop_schedules {
    use super::*;
    use serde_json::{Value, json};
    fn send(panel: &mut desktop::Panel, config: &Config, val: Value) -> Result<&'static str> {
        panel.dispatch(config, serde_json::from_value(val).unwrap())
    }
    fn draft() -> Value {
        json!({"operation":"save","what":{"kind":"reminder","message":"Test reminder"},"when":{"kind":"interval","minutes":2}})
    }
    fn preview(panel: &mut desktop::Panel, config: &Config, store: &store::Store) -> Value {
        send(
            panel,
            config,
            json!({"operation":"review","key":{"id":1,"version":1},"days":1}),
        )
        .unwrap();
        let review = panel.status(&store.snapshot().unwrap())["review"].clone();
        assert!(review["entry"]["next"].as_u64().unwrap() > now());
        assert!(
            store.snapshot().unwrap().schedules[0]
                .authorized_until
                .is_none()
        );
        json!({"operation":"approve","token":review["token"]})
    }
    #[tokio::test]
    async fn draft_review_pause_and_runner_reuse_existing_store() {
        let (_dir, c, s) = fixture();
        let mut p = desktop::Panel::default();
        send(&mut p, &c, draft()).unwrap();
        assert!(send(&mut p, &c, json!({"operation":"start"})).is_err());
        let enable = preview(&mut p, &c, &s);
        send(&mut p, &c, enable.clone()).unwrap();
        assert!(send(&mut p, &c, enable).is_err());
        assert!(p.wake().is_none());
        send(&mut p, &c, json!({"operation":"start"})).unwrap();
        assert!(s.lock("scheduler").is_err());
        s.edit(|state| {
            state.schedules[0].next = Some(now());
            Ok(())
        })
        .unwrap();
        let state = s.snapshot().unwrap();
        assert!(p.status(&state)["running"] == true);
        let lock = s.lock("execution").unwrap();
        assert!(!p.start_due(&c).unwrap().await.unwrap().unwrap());
        assert!(s.snapshot().unwrap().inbox.is_empty());
        p.status(&s.snapshot().unwrap());
        p.backoff();
        assert!(p.start_due(&c).is_none());
        drop(lock);
        p.status(&s.snapshot().unwrap());
        assert!(p.start_due(&c).unwrap().await.unwrap().unwrap());
        assert!(p.start_due(&c).is_none());
        assert_eq!(s.snapshot().unwrap().inbox.len(), 1);
        send(
            &mut p,
            &c,
            json!({"operation":"pause","key":{"id":1,"version":2}}),
        )
        .unwrap();
        let state = s.snapshot().unwrap();
        assert!(state.schedules[0].next.is_none());
        assert!(p.status(&state)["running"] == false);
        assert!(s.lock("scheduler").is_ok());
        assert!(state.schedules[0].last.is_some());
    }
    #[test]
    fn edits_revocation_and_stop_invalidate_exact_review() {
        let (_dir, c, s) = fixture();
        let mut p = desktop::Panel::default();
        send(&mut p, &c, draft()).unwrap();
        let enable = preview(&mut p, &c, &s);
        p.clear();
        assert!(send(&mut p, &c, enable).is_err());
        let enable = preview(&mut p, &c, &s);
        stop(&c).unwrap();
        s.edit(|state| {
            state.stop = false;
            Ok(())
        })
        .unwrap();
        assert!(send(&mut p, &c, enable).is_err());
        let enable = preview(&mut p, &c, &s);
        let mut edit = draft();
        edit["edit"] = json!({"id":1,"version":1});
        edit["what"]["message"] = json!("Different reminder");
        send(&mut desktop::Panel::default(), &c, edit.clone()).unwrap();
        assert!(send(&mut p, &c, enable).is_err());
        assert!(send(&mut p, &c, edit).is_err());
        assert!(
            s.snapshot().unwrap().schedules[0]
                .authorized_until
                .is_none()
        );
    }
    #[test]
    fn accepts_fixed_readings_and_rejects_untrusted_schedule_input() {
        let (_dir, c, s) = fixture();
        let mut p = desktop::Panel::default();
        let mut bad = draft();
        bad["when"]["minutes"] = json!(0);
        assert!(send(&mut p, &c, bad).is_err());
        let mut bad = draft();
        bad["when"] = json!({"kind":"wall","time":"10:30","weekday":7});
        assert!(send(&mut p, &c, bad).is_err());
        let mut bad = draft();
        bad["authorized_until"] = json!(now() + 100);
        assert!(serde_json::from_value::<desktop::Command>(bad).is_err());
        let mut v = draft();
        v["what"] = json!({"kind":"workflow","name":"status","revision":1});
        assert!(send(&mut p, &c, v.clone()).is_err());
        s.edit(|state| {
            state.workflows.push(Workflow {
                name: "status".into(),
                revision: 1,
                plan: plan(&[Action::Memory, Action::Cpu]),
            });
            Ok(())
        })
        .unwrap();
        send(&mut p, &c, v).unwrap();
        let enable = preview(&mut p, &c, &s);
        assert_eq!(
            p.status(&s.snapshot().unwrap())["review"]["actions"],
            json!(["memory", "cpu"])
        );
        s.edit(|state| {
            state.workflows[0].revision = 2;
            Ok(())
        })
        .unwrap();
        assert!(send(&mut p, &c, enable).is_err());
    }
}
use crate::{
    config::Config,
    permissions::Permissions,
    task::{
        self, Outcome, Reporter, SubmitTask, TaskContext, TaskExecutor, TaskManager,
        TaskPermissions, TaskProvider, TaskState,
    },
};
use schedule::{Schedule, Target, Trigger, Zone, parse_utc};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use windows_sys::Win32::{Foundation::SYSTEMTIME, System::Time::DYNAMIC_TIME_ZONE_INFORMATION};

fn fixture() -> (tempfile::TempDir, Config, store::Store) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    config.automation.directory = Some(dir.path().join("automation"));
    config.memory.directory = Some(dir.path().join("memory-never-opened"));
    let store = store::Store::new(&config).unwrap();
    (dir, config, store)
}

fn tick(store: &store::Store, time: u64, zone: &Zone) -> crate::error::Result<State> {
    schedule::tick(store, time, zone, &watch::channel(false).1)
}

fn plan(actions: &[Action]) -> Plan {
    Plan {
        objective: "Disposable Windows status check".into(),
        mode: Mode::Local,
        root: None,
        steps: actions
            .iter()
            .enumerate()
            .map(|(i, action)| Step {
                action: *action,
                description: format!("Inspect {action:?} ({i})"),
                requires: if i == 0 { Vec::new() } else { vec![i] },
                writes: None,
                inspects_sources: None,
            })
            .collect(),
    }
}

fn save_goal(store: &store::Store, state: GoalState, plan: Plan) -> u64 {
    store
        .edit(|saved| {
            let id = saved.id()?;
            saved.push_goal(Goal::new(id, plan, state, None))?;
            Ok(id)
        })
        .unwrap()
}

fn utc_zone() -> Zone {
    Zone::new(DYNAMIC_TIME_ZONE_INFORMATION::default())
}

fn once(id: u64, utc: u64, approved: bool) -> Schedule {
    Schedule {
        id,
        version: 1,
        target: Target::Reminder("Check the disposable fixture.".into()),
        trigger: Trigger::Once(utc),
        authorized_until: approved.then_some(utc + 600),
        next: approved.then_some(utc),
        last: None,
        last_result: String::new(),
    }
}

#[test]
fn plans_validate_dependencies_and_never_take_provider_authority() {
    let proposed = r#"[{"action":"battery","description":"Measure battery"},{"action":"agent","description":"Explain result","requires":[1]}]"#;
    let valid = goal::parse_plan("Read basic health".into(), Mode::Local, None, proposed).unwrap();
    assert_eq!(valid.steps.len(), 2);
    for invalid in [
        proposed.replace("[1]", "[2]"),
        proposed.replace("[1]", "[0]"),
        proposed.replace("[1]", "[1,1]"),
        proposed.replace("agent", "shell"),
        proposed.replace("\"requires\":[1]", "\"unattended\":true"),
        r#"[{"action":"agent","description":"authorization: bearer concealed"}]"#.into(),
    ] {
        assert!(goal::parse_plan("Read basic health".into(), Mode::Local, None, &invalid).is_err());
    }
    assert!(goal::parse_plan("Read files".into(), Mode::Files, None, proposed).is_err());
    assert!(
        goal::parse_plan(
            "Read basic health".into(),
            Mode::Local,
            None,
            &" ".repeat(9000)
        )
        .is_err()
    );
}

#[test]
fn saving_reviewed_goals_never_creates_a_permission_or_memory_store() {
    let (_dir, config, store) = fixture();
    let id = save_goal(&store, GoalState::Draft, plan(&[Action::Memory]));
    let permissions = Permissions::default();
    assert!(Run::new(store.clone(), id, &permissions).is_err());
    let mut reopened = store::Store::new(&config).unwrap().snapshot().unwrap();
    assert_eq!(reopened.goal(id).unwrap().state, GoalState::Draft);
    assert!(!permissions.enabled());
    assert!(!config.memory.directory.unwrap().exists());
}

#[test]
fn uncertain_changes_are_never_retried_and_stale_folder_is_rejected() {
    let scope_fixture = tempfile::tempdir_in("target").unwrap();
    let folder = scope_fixture.path().join("reviewed");
    std::fs::create_dir(&folder).unwrap();
    let root = Root::capture(folder.clone()).unwrap();
    let (_dir, _, store) = fixture();
    let mut plan = plan(&[Action::Agent]);
    plan.mode = Mode::Changes;
    plan.root = Some(root.clone());
    let permissions = Permissions::default();
    permissions.enable();
    permissions.enable_mutations();
    for (file_effect, expected) in [
        (None, StepState::Uncertain),
        (Some(false), StepState::Pending),
        (Some(true), StepState::Uncertain),
    ] {
        let id = save_goal(&store, GoalState::Running, plan.clone());
        store
            .edit(|state| {
                let receipt = &mut state.goal(id)?.receipts[0];
                receipt.state = StepState::Running;
                receipt.file_effect = file_effect;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            Run::new(store.clone(), id, &permissions).is_ok(),
            expected == StepState::Pending
        );
        assert_eq!(
            store.snapshot().unwrap().goal(id).unwrap().receipts[0].state,
            expected
        );
    }
    std::fs::rename(&folder, scope_fixture.path().join("old")).unwrap();
    std::fs::create_dir(&folder).unwrap();
    assert!(root.revalidate().is_err());
}

#[test]
fn planner_labels_execution_and_keeps_inspection_read_only() {
    let scope = tempfile::tempdir_in("target").unwrap();
    let root = Root::capture(scope.path().into()).unwrap();
    let changes = goal::planning_instructions(Mode::Changes);
    assert!(
        changes["content"]
            .as_str()
            .unwrap()
            .contains("plan actual execution")
    );
    assert!(
        changes["content"]
            .as_str()
            .unwrap()
            .contains("Missing grants at planning time are expected")
    );
    let read_only = goal::planning_instructions(Mode::Files);
    assert!(
        read_only["content"]
            .as_str()
            .unwrap()
            .contains("Filesystem work is read-only")
    );
    assert!(
        !read_only["content"]
            .as_str()
            .unwrap()
            .contains("writes=true")
    );
    let write = r#"[{"action":"agent","description":"Create a directory","writes":true}]"#;
    let ask = |mode, response| {
        goal::parse_plan("Fixture folder".into(), mode, Some(root.clone()), response)
    };
    assert!(ask(Mode::Changes, write).is_ok());
    assert!(ask(Mode::Files, write).is_err());
    assert!(
        ask(
            Mode::Changes,
            r#"[{"action":"agent","description":"Inspect folder"}]"#
        )
        .is_err()
    );
}

#[test]
fn replanning_keeps_completed_steps_and_requires_new_approval() {
    let mut base = Goal::new(
        1,
        plan(&[Action::Memory, Action::Agent]),
        GoalState::Paused,
        None,
    );
    base.receipts[0].state = StepState::Verified;
    base.receipts[0].note = "sample".into();
    goal::replace_remaining(&mut base, plan(&[Action::Uptime, Action::Agent])).unwrap();
    assert_eq!(base.receipts[0].note, "sample");
    assert_eq!(base.plan.steps[2].requires, vec![2]);
    assert_eq!(base.state, GoalState::Draft);
    assert_eq!(base.version, 2);
    base.state = GoalState::Paused;
    base.replans = 2;
    assert!(goal::replace_remaining(&mut base, plan(&[Action::Agent])).is_err());
}

#[test]
fn workflow_topic_cannot_change_the_reviewed_capability_or_folder() {
    let fixture = tempfile::tempdir_in("target").unwrap();
    let root = Root::capture(fixture.path().into()).unwrap();
    let mut dynamic = plan(&[Action::Agent]);
    dynamic.mode = Mode::Files;
    dynamic.root = Some(root.clone());
    cli::parameterize(&mut dynamic, "Look at ../../other files instead").unwrap();
    assert_eq!(dynamic.mode, Mode::Files);
    assert_eq!(dynamic.root.as_ref().unwrap().identity, root.identity);
    assert_eq!(dynamic.root.as_ref().unwrap().path, root.path);
    assert!(!dynamic.fixed());
    assert!(cli::parameterize(&mut dynamic, &"x".repeat(161)).is_err());
}

#[derive(Clone, Copy)]
enum Fake {
    Finish,
    Research(Option<&'static str>),
    Cancel,
    Fail,
}

struct Mock {
    operation: Fake,
    calls: std::rc::Rc<std::cell::Cell<u32>>,
}

impl TaskExecutor for Mock {
    async fn execute(
        &mut self,
        provider: TaskProvider,
        _: TaskPermissions,
        work: &SubmitTask,
        reporter: &Reporter,
        mut stop: watch::Receiver<bool>,
    ) -> Outcome {
        self.calls.set(self.calls.get() + 1);
        assert!(matches!(
            work.context,
            TaskContext::AutomationStage(Mode::Local | Mode::Changes | Mode::Research, _)
        ));
        assert_eq!(provider, TaskProvider::ChatGpt);
        assert!(work.instruction.contains("previous_observations"));
        match self.operation {
            Fake::Finish | Fake::Research(_) => {
                if let Fake::Research(Some(kind)) = self.operation {
                    reporter.observe_research(ResearchSource {
                        url: "https://example.org/".into(),
                        title: "Example".into(),
                        retrieved: 1,
                        kind: kind.into(),
                    });
                }
                reporter.answer(
                    r#"{"complete":true,"summary":"Synthetic model report.","unfinished":[]}"#,
                );
                Outcome::Completed
            }
            Fake::Fail => Outcome::Failed(task::TaskError::new(
                task::TaskErrorKind::Disconnected,
                "synthetic failure",
            )),
            Fake::Cancel => {
                task::cancelled(&mut stop).await;
                Outcome::Cancelled
            }
        }
    }

    async fn close(self) {}
}

async fn execute(config: &Config, id: u64, operation: Fake, cancel: bool) -> (TaskState, u32) {
    let (manager, worker) = TaskManager::new();
    manager.permissions().enable();
    if matches!(operation, Fake::Research(_)) {
        manager.permissions().enable_browser();
    } else {
        manager.permissions().enable_mutations();
    }
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let executor = Mock {
        operation,
        calls: calls.clone(),
    };
    let frontend_calls = calls.clone();
    let frontend = async move {
        let mut events = manager.subscribe();
        let task = enqueue(config, &manager, id).unwrap();
        loop {
            if cancel && frontend_calls.get() > 0 {
                manager.cancel_all();
            }
            let task = manager.get_task_status(Some(task.as_str())).unwrap();
            if task.state.terminal() {
                manager.shutdown();
                return task.state;
            }
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(10)) => {},
                _ = events.recv() => {},
            }
        }
    };
    let (state, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(frontend, worker.run(executor))
    })
    .await
    .unwrap();
    (state, calls.get())
}

#[tokio::test]
async fn write_stage_without_a_native_attempt_can_resume_after_cancellation_or_failure() {
    let (_dir, config, store) = fixture();
    let scope = tempfile::tempdir_in("target").unwrap();
    let mut plan = plan(&[Action::Agent]);
    plan.mode = Mode::Changes;
    plan.root = Some(Root::capture(scope.path().into()).unwrap());
    plan.steps[0].writes = Some(true);
    let id = save_goal(&store, GoalState::Ready, plan);
    for (outcome, cancel, task, step) in [
        (Fake::Cancel, true, TaskState::Cancelled, StepState::Pending),
        (Fake::Fail, false, TaskState::Failed, StepState::Failed),
        (Fake::Finish, false, TaskState::Failed, StepState::Failed),
    ] {
        assert_eq!(execute(&config, id, outcome, cancel).await, (task, 1));
        let checkpoint = store.snapshot().unwrap().goal(id).unwrap().clone();
        assert_eq!(checkpoint.state, GoalState::Paused);
        assert_eq!(checkpoint.receipts[0].state, step);
        assert_eq!(checkpoint.receipts[0].file_effect, Some(false));
    }
}

#[tokio::test]
async fn changes_goal_executes_through_live_grants_and_exact_plan_confirmation() {
    use crate::agent::ChangesGoalFixture;

    for first_apply in ["verified", "denied", "failed", "interrupted", "incomplete"] {
        let (_dir, config, store) = fixture();
        let scope = tempfile::tempdir_in("target").unwrap();
        let folder = scope.path().join("sorted");
        let original = scope.path().join("fixture.txt");
        std::fs::write(&original, "fixture content").unwrap();
        let mut plan = plan(&[Action::Agent]);
        plan.mode = Mode::Changes;
        plan.root = Some(Root::capture(scope.path().into()).unwrap());
        plan.steps[0].writes = Some(true);
        let id = save_goal(&store, GoalState::Ready, plan);
        let (manager, worker) = TaskManager::new();
        manager.permissions().enable();
        manager.permissions().enable_mutations();
        let client_folder = folder.clone();
        let frontend = async move {
            let mut notices = manager.permissions().notices();
            let mut events = manager.subscribe();
            let task = enqueue(&config, &manager, id).unwrap();
            let confirmations = if first_apply == "verified" { 3 } else { 2 };
            for step in 0..confirmations {
                let notice = loop {
                    notices.changed().await.unwrap();
                    if let Some(notice) = notices.borrow_and_update().clone() {
                        break notice;
                    }
                };
                assert_eq!(notice.permission.is_some(), step == 0);
                if step <= 1 {
                    assert!(!client_folder.exists());
                }
                if step == 1 && first_apply == "failed" {
                    std::fs::create_dir(&client_folder).unwrap();
                }
                let approve = step != 1 || first_apply != "denied";
                assert!(manager.permissions().decide(notice.code, approve));
            }
            loop {
                let state = manager.get_task_status(Some(task.as_str())).unwrap().state;
                if state.terminal() {
                    manager.shutdown();
                    return state;
                }
                let _ = events.recv().await;
            }
        };
        let (state, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(frontend, worker.run(ChangesGoalFixture { first_apply }))
        })
        .await
        .unwrap();
        let checkpoint = store.snapshot().unwrap().goal(id).unwrap().clone();
        if first_apply == "verified" {
            assert_eq!(state, TaskState::Completed);
            assert_eq!(checkpoint.receipts[0].state, StepState::Verified);
            assert_eq!(checkpoint.receipts[0].file_effect, Some(true));
            assert_eq!(
                std::fs::read_to_string(folder.join("fixture.txt")).unwrap(),
                "fixture content"
            );
            assert!(!original.exists());
        } else {
            assert_eq!(state, TaskState::Failed);
            assert_eq!(checkpoint.state, GoalState::Paused);
            let might_have_effects = matches!(first_apply, "interrupted" | "incomplete");
            assert_eq!(
                checkpoint.receipts[0].state,
                if might_have_effects {
                    StepState::Uncertain
                } else {
                    StepState::Failed
                }
            );
            assert_eq!(checkpoint.receipts[0].file_effect, Some(might_have_effects));
            if first_apply == "incomplete" {
                assert!(
                    checkpoint.receipts[0]
                        .note
                        .contains("Individual file operations were verified.")
                );
                assert!(checkpoint.receipts[0].note.contains("Move fixture.txt."));
                let permissions = Permissions::default();
                permissions.enable();
                permissions.enable_mutations();
                assert!(Run::new(store.clone(), id, &permissions).is_err());
            }
            assert!(original.is_file());
            assert_eq!(folder.exists(), first_apply != "denied");
            assert!(!folder.join("fixture.txt").exists());
            assert!(
                !checkpoint.receipts[0]
                    .note
                    .contains("The folder was created.")
            );
        }
    }
}

#[tokio::test]
async fn pause_resume_preserves_native_checkpoint_and_does_not_restart_successful_steps() {
    let (_dir, config, store) = fixture();
    let id = save_goal(
        &store,
        GoalState::Ready,
        plan(&[Action::Memory, Action::Agent, Action::Uptime]),
    );
    assert_eq!(
        execute(&config, id, Fake::Cancel, true).await,
        (TaskState::Cancelled, 1)
    );
    let before = store.snapshot().unwrap().goal(id).unwrap().clone();
    assert_eq!(before.state, GoalState::Paused);
    assert_eq!(before.receipts[0].state, StepState::Verified);
    assert_eq!(before.receipts[2].state, StepState::Pending);
    assert_eq!(
        execute(&config, id, Fake::Finish, false).await,
        (TaskState::Completed, 1)
    );
    let after = store.snapshot().unwrap().goal(id).unwrap().clone();
    assert_eq!(after.receipts[0].note, before.receipts[0].note);
    assert_eq!(after.receipts[0].attempts, 1);
    assert_eq!(after.receipts[1].state, StepState::Reported);
    assert_eq!(after.receipts[2].state, StepState::Verified);
    assert!(Run::new(store, id, &Permissions::default()).is_err());
}

#[tokio::test]
async fn research_inspection_requires_an_inspected_source_receipt() {
    let (_dir, config, store) = fixture();
    for kind in [None, Some("search_discovery"), Some("inspected_page")] {
        let plan = goal::parse_plan(
            "Inspect a public source".into(),
            Mode::Research,
            None,
            r#"[{"action":"agent","description":"Inspect a public source","inspects_sources":true}]"#,
        ).unwrap();
        let id = save_goal(&store, GoalState::Ready, plan);
        let inspected = kind == Some("inspected_page");
        assert_eq!(
            execute(&config, id, Fake::Research(kind), false).await,
            (
                if inspected {
                    TaskState::Completed
                } else {
                    TaskState::Failed
                },
                1,
            )
        );
        let mut saved = store.snapshot().unwrap();
        let goal = saved.goal(id).unwrap();
        assert_eq!(
            goal.state,
            if inspected {
                GoalState::Complete
            } else {
                GoalState::Paused
            }
        );
        if !inspected {
            assert!(goal.receipts[0].note.contains("No inspected public source"));
        }
    }
}

#[tokio::test]
async fn provider_failure_checkpoints_partial_work_and_enforces_retry_limit() {
    let (_dir, config, store) = fixture();
    let id = save_goal(
        &store,
        GoalState::Ready,
        plan(&[Action::Memory, Action::Agent]),
    );
    for _ in 0..3 {
        assert_eq!(
            execute(&config, id, Fake::Fail, false).await,
            (TaskState::Failed, 1)
        );
    }
    assert_eq!(
        execute(&config, id, Fake::Finish, false).await,
        (TaskState::Failed, 0)
    );
    let saved = store.snapshot().unwrap().goal(id).unwrap().clone();
    assert_eq!(saved.receipts[0].attempts, 1);
    assert_eq!(saved.receipts[1].attempts, 3);
    assert_eq!(saved.state, GoalState::Paused);
}

#[test]
fn recurrence_validates_wall_time_and_skips_dst_gap_without_repeating_fall_back() {
    let mut rules = DYNAMIC_TIME_ZONE_INFORMATION {
        Bias: 300,
        DaylightBias: -60,
        DaylightDate: SYSTEMTIME {
            wMonth: 3,
            wDay: 2,
            wHour: 2,
            wDayOfWeek: 0,
            ..Default::default()
        },
        StandardDate: SYSTEMTIME {
            wMonth: 11,
            wDay: 1,
            wHour: 2,
            wDayOfWeek: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    for (cell, unit) in rules
        .StandardName
        .iter_mut()
        .zip("Synthetic Standard".encode_utf16())
    {
        *cell = unit;
    }
    for (cell, unit) in rules
        .DaylightName
        .iter_mut()
        .zip("Synthetic Daylight".encode_utf16())
    {
        *cell = unit;
    }
    for (cell, unit) in rules
        .TimeZoneKeyName
        .iter_mut()
        .zip("Eastern Standard Time".encode_utf16())
    {
        *cell = unit;
    }
    let zone = Zone::new(rules);
    let start = parse_utc("2026-03-08T05:00:00Z").unwrap();
    let mut entry = once(1, start, false);
    entry.trigger = zone.wall("02:30", None).unwrap();
    entry.enable(start, 10, &zone).unwrap();
    assert_eq!(entry.next, Some(parse_utc("2026-03-09T06:30:00Z").unwrap()));
    let before = parse_utc("2026-11-01T04:00:00Z").unwrap();
    entry.trigger = zone.wall("01:30", Some(0)).unwrap();
    entry.enable(before, 10, &zone).unwrap();
    let first = parse_utc("2026-11-01T05:30:00Z").unwrap();
    assert_eq!(entry.next, Some(first));
    entry.enable(first, 10, &zone).unwrap();
    assert_eq!(entry.next, Some(parse_utc("2026-11-08T06:30:00Z").unwrap()));
    assert!(zone.wall("25:17", None).is_err());
    assert!(parse_utc("2026-02-30T08:00:00Z").is_err());
}

#[test]
fn reminder_requires_unattended_approval_and_is_delivered_once_after_restart() {
    let (_dir, config, store) = fixture();
    let when = 1_800_000_000;
    let zone = utc_zone();
    store
        .edit(|state| {
            state.schedules.push(once(1, when, false));
            Ok(())
        })
        .unwrap();
    tick(&store, when, &zone).unwrap();
    assert!(store.snapshot().unwrap().inbox.is_empty());
    store
        .edit(|state| state.schedules[0].enable(when - 10, 7, &zone))
        .unwrap();
    tick(&store, when, &zone).unwrap();
    let reopened = store::Store::new(&config).unwrap();
    tick(&reopened, when + 1, &zone).unwrap();
    let state = reopened.snapshot().unwrap();
    assert_eq!(state.inbox.len(), 1);
    assert_eq!(state.schedules[0].last, Some(when));
    assert_eq!(state.schedules[0].next, None);
}

#[test]
fn simultaneous_reminders_drain_in_order_without_replay_and_honor_cancellation() {
    let (_dir, config, store) = fixture();
    let when = 1_800_000_000;
    let zone = utc_zone();
    store
        .edit(|state| {
            state
                .schedules
                .extend((1..=10).rev().map(|id| once(id, when, true)));
            Ok(())
        })
        .unwrap();
    let (stop, signal) = watch::channel(true);
    assert!(
        schedule::tick(&store, when, &zone, &signal)
            .unwrap()
            .inbox
            .is_empty()
    );
    stop.send(false).unwrap();
    let batch = schedule::tick(&store, when, &zone, &signal).unwrap();
    assert_eq!(
        batch
            .inbox
            .iter()
            .map(|n| n.label.clone())
            .collect::<Vec<_>>(),
        (1..=8)
            .map(|id| format!("Reminder {id}"))
            .collect::<Vec<_>>()
    );
    let reopened = store::Store::new(&config).unwrap();
    assert_eq!(tick(&reopened, when + 1, &zone).unwrap().inbox.len(), 10);
    assert_eq!(tick(&reopened, when + 2, &zone).unwrap().inbox.len(), 10);
}

#[test]
fn reminder_claimed_during_enable_review_cannot_be_replayed() {
    let (_dir, config, store) = fixture();
    let when = 1_800_000_000;
    let zone = utc_zone();
    let mut reviewed = once(1, when, true);
    store
        .edit(|state| {
            state.schedules.push(reviewed.clone());
            Ok(())
        })
        .unwrap();
    let cursor = reviewed.approval_cursor();
    reviewed.enable(when - 10, 7, &zone).unwrap();
    tick(&store, when, &zone).unwrap();
    let result = store.edit(|state| {
        assert_eq!(state.schedules[0].version, cursor.0);
        state.schedules[0].commit_enable(reviewed, cursor, when + 1)
    });
    assert!(result.is_err());
    let reopened = store::Store::new(&config).unwrap();
    tick(&reopened, when + 1, &zone).unwrap();
    let state = reopened.snapshot().unwrap();
    assert_eq!(state.inbox.len(), 1);
    assert_eq!(state.schedules[0].last, Some(when));
    assert_eq!(state.schedules[0].next, None);
}

#[test]
fn missed_intervals_coalesce_and_stops_block_even_valid_schedules() {
    let (_dir, config, store) = fixture();
    let zone = utc_zone();
    let first = 1_800_000_000;
    store
        .edit(|state| {
            let mut schedule = once(1, first, true);
            schedule.trigger = Trigger::Interval(60);
            schedule.authorized_until = Some(first + 7200);
            state.schedules.push(schedule);
            Ok(())
        })
        .unwrap();
    tick(&store, first + 601, &zone).unwrap();
    let snapshot = store.snapshot().unwrap();
    assert_eq!(snapshot.inbox.len(), 1);
    assert!(snapshot.inbox[0].label.contains("missed"));
    assert_eq!(snapshot.schedules[0].next, Some(first + 660));
    stop(&config).unwrap();
    tick(&store, first + 660, &zone).unwrap();
    assert_eq!(store.snapshot().unwrap().inbox.len(), 1);
}

#[test]
fn edit_disables_old_revision_and_expired_schedules_do_not_run() {
    let (_dir, _, store) = fixture();
    let zone = utc_zone();
    let time = 1_800_000_000;
    store
        .edit(|state| {
            let mut schedule = once(1, time, true);
            schedule.target = Target::Workflow {
                name: "daily".into(),
                revision: 1,
            };
            state.schedules.push(schedule);
            let mut expired = once(2, time, true);
            expired.authorized_until = Some(time - 1);
            state.schedules.push(expired);
            cli::invalidate_schedules(state, "daily");
            Ok(())
        })
        .unwrap();
    tick(&store, time, &zone).unwrap();
    let saved = store.snapshot().unwrap();
    assert!(saved.inbox.is_empty());
    assert!(
        saved
            .schedules
            .iter()
            .all(|schedule| schedule.authorized_until.is_none())
    );
    assert!(saved.schedules[0].last_result.contains("Workflow changed"));
    assert!(saved.schedules[1].last_result.contains("expired"));
}

#[test]
fn scheduler_has_one_execution_lane_and_preserves_timezone_intent() {
    let (_dir, _, store) = fixture();
    let zone = utc_zone();
    let time = 1_800_000_000;
    let lock = store.lock("execution").unwrap();
    assert!(store.lock("execution").is_err());
    store
        .edit(|state| {
            state.schedules.push(once(1, time, true));
            let mut changed = once(2, time, true);
            changed.trigger = Trigger::Wall {
                minute: 480,
                weekday: None,
                zone: "different zone".into(),
            };
            state.schedules.push(changed);
            Ok(())
        })
        .unwrap();
    tick(&store, time, &zone).unwrap();
    assert!(store.snapshot().unwrap().inbox.is_empty());
    drop(lock);
    tick(&store, time, &zone).unwrap();
    let saved = store.snapshot().unwrap();
    assert_eq!(saved.inbox.len(), 1);
    assert!(saved.schedules[1].last_result.contains("zone changed"));
}

#[test]
fn store_rejects_an_existing_foreign_database_and_bounds_inbox() {
    let (_dir, config, store) = fixture();
    let folder = config.automation.directory.unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("jarvis-automation.sqlite3");
    let db = crate::memory::sqlite::Db::open(path.to_str().unwrap(), true).unwrap();
    db.exec("CREATE TABLE unrelated (id INTEGER)").unwrap();
    drop(db);
    assert!(store.edit(|_| Ok(())).is_err());
    let db = crate::memory::sqlite::Db::open(path.to_str().unwrap(), false).unwrap();
    assert_eq!(
        db.number("SELECT count(*) FROM sqlite_schema WHERE name='unrelated'")
            .unwrap(),
        1
    );
    let mut state = State::default();
    for n in 0..70 {
        state
            .notify(n, "Safe fixture".into(), "Note".into())
            .unwrap();
    }
    assert_eq!(state.inbox.len(), MAX_INBOX);
    assert_eq!(state.inbox.first().unwrap().created, 6);
}

#[test]
#[ignore = "synthetic Phase 6 persistence and native workflow benchmark"]
fn synthetic_phase6_benchmark() {
    let (_dir, config, store) = fixture();
    let start = Instant::now();
    for _ in 0..16 {
        save_goal(
            &store,
            GoalState::Paused,
            plan(&[Action::Memory, Action::Uptime]),
        );
    }
    let writes = start.elapsed();
    let start = Instant::now();
    for _ in 0..20 {
        assert_eq!(store.snapshot().unwrap().goals.len(), 16);
    }
    let reads = start.elapsed();
    let due = 1_800_000_000;
    let zone = utc_zone();
    store
        .edit(|state| {
            state.workflows.push(Workflow {
                name: "health".into(),
                revision: 1,
                plan: plan(&[Action::Memory, Action::Uptime]),
            });
            let mut schedule = once(1, due, true);
            schedule.target = Target::Workflow {
                name: "health".into(),
                revision: 1,
            };
            state.schedules.push(schedule);
            Ok(())
        })
        .unwrap();
    let start = Instant::now();
    tick(&store, due, &zone).unwrap();
    let runtime = start.elapsed();
    assert!(
        store.snapshot().unwrap().inbox[0]
            .label
            .contains("Verified")
    );
    let idle = Instant::now();
    for _ in 0..20 {
        tick(&store, due + 1, &zone).unwrap();
    }
    println!(
        "16 goal writes {writes:?}; 20 checkpoint reads {reads:?}; scheduled memory+uptime {runtime:?}; 20 idle ticks {:?}; database {} bytes; 0 inference requests",
        idle.elapsed(),
        std::fs::metadata(
            config
                .automation
                .directory
                .unwrap()
                .join("jarvis-automation.sqlite3")
        )
        .unwrap()
        .len()
    );
}
