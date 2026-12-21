//! Bounded sequential plans submitted through the ordinary task manager.
pub(crate) mod checkpoint;
mod evidence;

use super::{
    WindowsAccess,
    tools::{Operation, Registry, Tool, ToolError, ToolResult},
};
use crate::task::{Outcome, Reporter, TaskError, TaskErrorKind};
use evidence::Evidence;
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

const MAX_STEPS: usize = 8;
const MAX_LABEL_BYTES: usize = 256;

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub(super) description: &'static str,
    pub(super) action: Action,
}

#[derive(Clone, Copy)]
pub(super) enum Operand {
    Literal(f64),
    // Ordinal in the structured task report.
    Verified(usize),
}

impl Operand {
    fn resolve(self, verified: &[Option<f64>]) -> f64 {
        match self {
            Self::Literal(value) => value,
            Self::Verified(id) => verified[id - 1].expect("verified numeric source"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Calculate {
        operation: Operation,
        left: Operand,
        right: f64,
    },
    Memory,
    Cpu,
    Storage {
        drive_letter: Option<char>,
    },
}

impl Action {
    fn tool(self) -> Tool {
        match self {
            Self::Calculate { .. } => Tool::Calculate,
            Self::Memory => Tool::MemoryUsage,
            Self::Cpu => Tool::CpuUsage,
            Self::Storage { .. } => Tool::StorageUsage,
        }
    }

    fn valid_after(self, prior: &[Step]) -> bool {
        match self {
            Self::Calculate { left, right, .. } => {
                right.is_finite()
                    && match left {
                        Operand::Literal(value) => value.is_finite(),
                        Operand::Verified(id) => id
                            .checked_sub(1)
                            .and_then(|index| prior.get(index))
                            .is_some_and(|step| !matches!(step.action, Self::Storage { .. })),
                    }
            }
            Self::Storage { drive_letter } => {
                drive_letter.is_none_or(|value| value.is_ascii_alphabetic())
            }
            Self::Memory | Self::Cpu => true,
        }
    }

    fn arguments(self, verified: &[Option<f64>]) -> Value {
        match self {
            Self::Calculate {
                operation,
                left,
                right,
            } => {
                let value = left.resolve(verified);
                json!({ "operation": operation, "left": value, "right": right })
            }
            Self::Storage { drive_letter } => json!({ "drive_letter": drive_letter }),
            Self::Memory | Self::Cpu => json!({}),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Plan {
    objective: &'static str,
    steps: Vec<Step>,
    checkpoint: Option<checkpoint::Request>,
}

impl Plan {
    pub(super) fn new(objective: &'static str, steps: Vec<Step>) -> Option<Self> {
        let valid_label = |text: &str| {
            !text.trim().is_empty()
                && text.len() <= MAX_LABEL_BYTES
                && !text.chars().any(char::is_control)
        };
        if !valid_label(objective)
            || steps.is_empty()
            || steps.len() > MAX_STEPS
            || steps.iter().enumerate().any(|(index, step)| {
                !valid_label(step.description) || !step.action.valid_after(&steps[..index])
            })
        {
            return None;
        }
        Some(Self {
            objective,
            steps,
            checkpoint: None,
        })
    }

    pub(crate) fn objective(&self) -> &'static str {
        self.objective
    }

    pub(crate) fn report(&self) -> PlanReport {
        PlanReport {
            objective: self.objective,
            steps: self
                .steps
                .iter()
                .enumerate()
                .map(|(index, step)| StepReport {
                    id: index + 1,
                    description: step.description,
                    tool: step.action.tool().name(),
                    historical: false,
                    outcome: StepState::Pending,
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct PlanReport {
    objective: &'static str,
    pub(crate) steps: Vec<StepReport>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct StepReport {
    id: usize,
    description: &'static str,
    tool: &'static str,
    pub(crate) historical: bool,
    #[serde(flatten)]
    pub(crate) outcome: StepState,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum StepState {
    Pending,
    Running,
    Completed {
        result: Evidence,
        observed_unix_ms: u64,
    },
    Failed {
        issue: &'static str,
    },
    Blocked {
        issue: &'static str,
    },
    Cancelled,
    Uncertain {
        issue: &'static str,
    },
}

pub(crate) fn demo() -> Plan {
    Plan::new(
        "Calculate (172 × 48 + 44) ÷ 100.",
        vec![
            Step {
                description: "Multiply 172 by 48",
                action: Action::Calculate {
                    operation: Operation::Multiply,
                    left: Operand::Literal(172.0),
                    right: 48.0,
                },
            },
            Step {
                description: "Add 44 to the verified result",
                action: Action::Calculate {
                    operation: Operation::Add,
                    left: Operand::Verified(1),
                    right: 44.0,
                },
            },
            Step {
                description: "Divide the verified result by 100",
                action: Action::Calculate {
                    operation: Operation::Divide,
                    left: Operand::Verified(2),
                    right: 100.0,
                },
            },
        ],
    )
    .expect("valid built-in worker plan")
}

pub(crate) fn system_demo() -> Plan {
    Plan::new(
        "Read memory, CPU and storage usage, then calculate the memory use fraction.",
        vec![
            Step {
                description: "Read physical memory usage",
                action: Action::Memory,
            },
            Step {
                description: "Sample processor usage",
                action: Action::Cpu,
            },
            Step {
                description: "Read mounted drive capacity",
                action: Action::Storage { drive_letter: None },
            },
            Step {
                description: "Convert the verified memory percentage to a fraction",
                action: Action::Calculate {
                    operation: Operation::Divide,
                    left: Operand::Verified(1),
                    right: 100.0,
                },
            },
        ],
    )
    .expect("valid built-in system worker plan")
}

pub(super) async fn run(
    plan: &Plan,
    windows_access: WindowsAccess,
    tool_secs: u64,
    reporter: &Reporter,
    cancel: watch::Receiver<bool>,
) -> Outcome {
    let registry = Registry::new(Default::default(), windows_access)
        .for_task(cancel.clone())
        .with_reporter(reporter);
    let mut session = match plan
        .checkpoint
        .as_ref()
        .map(checkpoint::Session::open)
        .transpose()
    {
        Ok(session) => session,
        Err(message) => return checkpoint_failed(message),
    };
    if plan
        .checkpoint
        .as_ref()
        .is_some_and(checkpoint::Request::is_resume)
    {
        for step in &plan.steps {
            if let Err(error) = registry.check_permission(step.action.tool()) {
                return Outcome::Failed(TaskError::new(
                    TaskErrorKind::ApprovalDenied,
                    format!("Worker recovery blocked. {error}"),
                ));
            }
        }
    }
    #[cfg(test)]
    checkpoint::crash::boundary("admitted");
    let outcome = drive(
        plan,
        reporter,
        &cancel,
        session.as_mut(),
        async |tool: Tool, args: Value| {
            tokio::time::timeout(
                tool.budget(tool_secs),
                registry.execute(tool, args.to_string()),
            )
            .await
            .unwrap_or(Err(ToolError::Timeout))
        },
    )
    .await;
    registry.wait_for_idle().await;
    outcome
}

fn step_result(action: Action, response: ToolResult<Value>) -> StepState {
    match response {
        Ok(receipt) => match Evidence::from_receipt(action, receipt) {
            Some(result) => StepState::Completed {
                result,
                observed_unix_ms: now_ms(),
            },
            None => StepState::Uncertain {
                issue: "missing_verified_result",
            },
        },
        Err(ToolError::Cancelled) => StepState::Cancelled,
        Err(
            error @ (ToolError::Denied
            | ToolError::DeniedDetails
            | ToolError::Expired
            | ToolError::Revoked
            | ToolError::ConfirmationDenied
            | ToolError::ConfirmationExpired
            | ToolError::Confirmation),
        ) => StepState::Blocked {
            issue: error.code(),
        },
        Err(error) => StepState::Failed {
            issue: error.code(),
        },
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn checkpoint_failed(message: &'static str) -> Outcome {
    Outcome::Failed(TaskError::new(TaskErrorKind::ProviderFailure, message))
}

async fn drive(
    plan: &Plan,
    reporter: &Reporter,
    cancel: &watch::Receiver<bool>,
    mut checkpoint: Option<&mut checkpoint::Session>,
    mut execute: impl AsyncFnMut(Tool, Value) -> ToolResult<Value>,
) -> Outcome {
    let mut verified = [None; MAX_STEPS];
    let mut start = 0;
    if let Some(saved) = &checkpoint {
        start = saved.completed().len();
        for (index, observation) in saved.completed().iter().enumerate() {
            verified[index] = observation.result.number();
            reporter.worker_step(
                index,
                StepState::Completed {
                    result: observation.result.clone(),
                    observed_unix_ms: observation.observed_unix_ms,
                },
                true,
            );
        }
    }
    for (index, &step) in plan.steps.iter().enumerate().skip(start) {
        tokio::task::yield_now().await;
        if *cancel.borrow() {
            if let Some(saved) = &mut checkpoint
                && let Err(message) = saved.cancel()
            {
                return checkpoint_failed(message);
            }
            return Outcome::Cancelled;
        }
        if let Some(saved) = &mut checkpoint {
            if let Err(message) = saved.before_step() {
                return checkpoint_failed(message);
            }
            #[cfg(test)]
            checkpoint::crash::boundary("dispatch_committed");
            if *cancel.borrow() {
                return match saved.cancel() {
                    Ok(()) => Outcome::Cancelled,
                    Err(message) => checkpoint_failed(message),
                };
            }
        }
        reporter.worker_step(index, StepState::Running, false);
        let response = execute(step.action.tool(), step.action.arguments(&verified)).await;
        #[cfg(test)]
        checkpoint::crash::boundary("tool_returned");
        let state = step_result(step.action, response);
        if let StepState::Completed { result, .. } = &state {
            verified[index] = result.number();
        }
        let outcome = match &state {
            StepState::Completed { .. } => None,
            StepState::Failed { issue }
            | StepState::Blocked { issue }
            | StepState::Uncertain { issue } => {
                let kind = if matches!(state, StepState::Blocked { .. }) {
                    TaskErrorKind::ApprovalDenied
                } else {
                    TaskErrorKind::ProviderFailure
                };
                Some(Outcome::Failed(TaskError::new(
                    kind,
                    format!("Worker step {} stopped ({issue}).", index + 1),
                )))
            }
            StepState::Cancelled => Some(Outcome::Cancelled),
            StepState::Pending | StepState::Running => {
                unreachable!("step_result only emits terminal states")
            }
        };
        let cancelled = *cancel.borrow();
        let completed = matches!(state, StepState::Completed { .. });
        let uncertain = matches!(state, StepState::Uncertain { .. });
        let saved_result = checkpoint.as_mut().map_or(Ok(cancelled), |saved| {
            saved.after_step(&state, cancelled, index + 1 == plan.steps.len())?;
            #[cfg(test)]
            checkpoint::crash::boundary("evidence_committed");
            if !cancelled && completed && *cancel.borrow() {
                saved.cancel()?;
                return Ok(true);
            }
            Ok(cancelled && !uncertain)
        });
        reporter.worker_step(index, state, false);
        match saved_result {
            Ok(true) => return Outcome::Cancelled,
            Ok(false) => (),
            Err(message) => return checkpoint_failed(message),
        }
        if let Some(outcome) = outcome {
            return outcome;
        }
        if checkpoint
            .as_deref()
            .is_some_and(checkpoint::Session::should_pause)
        {
            reporter.answer(
                "Saved the first verified step. Use /worker-checkpoint status for the recovery ID.",
            );
            return Outcome::Completed;
        }
    }
    #[cfg(test)]
    checkpoint::crash::boundary("completed");
    let mut summary = format!("Verified {} worker steps.", plan.steps.len());
    if let Some(number) = verified[plan.steps.len() - 1] {
        use std::fmt::Write as _;
        let _ = write!(summary, " Final numeric result: {number}.");
    }
    reporter.answer(&summary);
    Outcome::Completed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        task::{
            Executors, Progress, SubmitTask, TaskContext, TaskEventKind, TaskExecutor, TaskManager,
            TaskPermissions, TaskProvider, TaskState, cancelled,
        },
    };
    use std::time::Duration;

    fn work(plan: Plan) -> SubmitTask {
        SubmitTask {
            instruction: plan.objective().into(),
            context: TaskContext::Worker(plan),
            ..Default::default()
        }
    }

    async fn exercise(
        manager: &TaskManager,
        worker: crate::task::TaskWorker,
        executor: impl TaskExecutor,
        plan: Plan,
        cancel: Option<TaskEventKind>,
        expected: TaskState,
    ) -> Vec<StepState> {
        let mut events = manager.subscribe();
        let id = manager.submit_task(work(plan)).unwrap();
        let mut starts = Vec::new();
        let mut before_start = false;
        if matches!(cancel, Some(TaskEventKind::State(TaskState::Queued))) {
            assert_eq!(
                manager.cancel_task(Some(id.as_str())).unwrap(),
                TaskState::Cancelled
            );
            before_start = true;
        }
        let owner = async {
            loop {
                let event = events.recv().await.unwrap();
                assert_eq!(event.id, id);
                match event.kind {
                    TaskEventKind::Progress(Progress::WorkerStep(step, _)) => {
                        starts.push(step);
                        if matches!(cancel, Some(TaskEventKind::Progress(Progress::WorkerStep(number, _))) if number == step)
                        {
                            manager.cancel_task(Some(id.as_str())).unwrap();
                        }
                    }
                    TaskEventKind::State(state) if state.terminal() => {
                        assert_eq!(state, expected);
                        manager.shutdown();
                        break;
                    }
                    _ => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            // The live sender is needed to read the final status after the worker retires the plan.
            tokio::select! {
                () = owner => {},
                () = worker.run(executor) => panic!("worker exited before the plan retired"),
            }
        })
        .await
        .unwrap();
        let status = manager.get_task_status(Some(id.as_str())).unwrap();
        assert_eq!(status.state, expected);
        assert!(status.model.is_none());
        let report = status.worker.unwrap();
        let states: Vec<_> = report.steps.into_iter().map(|step| step.outcome).collect();
        let attempted = states
            .iter()
            .filter(|state| **state != StepState::Pending)
            .count();
        assert_eq!(starts, (1..=attempted).collect::<Vec<_>>());
        assert_eq!(starts.is_empty(), before_start);
        assert_eq!(
            manager
                .get_task_result(Some(id.as_str()))
                .unwrap()
                .is_some(),
            expected == TaskState::Completed
        );
        states
    }

    #[test]
    fn worker_plan_rejects_invalid_inputs_and_bounds() {
        let step = demo().steps[0];
        assert!(Plan::new("", vec![step]).is_none());
        assert!(Plan::new("Objective", vec![]).is_none());
        assert!(Plan::new("Objective", vec![step; MAX_STEPS + 1]).is_none());
        let calculate = |left, right| Step {
            action: Action::Calculate {
                operation: Operation::Add,
                left,
                right,
            },
            ..step
        };
        assert!(Plan::new("Objective", vec![calculate(Operand::Verified(1), 1.0)]).is_none());
        assert!(
            Plan::new(
                "Objective",
                vec![calculate(Operand::Literal(1.0), f64::NAN)]
            )
            .is_none()
        );
        assert!(
            Plan::new(
                "Objective",
                vec![system_demo().steps[2], calculate(Operand::Verified(1), 1.0),]
            )
            .is_none()
        );
        assert_eq!(demo().steps.len(), 3);
    }

    fn assert_number(state: &StepState, expected: f64) {
        let StepState::Completed {
            result: Evidence::Number(value),
            observed_unix_ms,
        } = state
        else {
            panic!("expected verified numeric evidence");
        };
        assert_eq!(*value, expected);
        assert!(*observed_unix_ms > 0);
    }

    #[tokio::test]
    async fn worker_runs_three_dependent_native_tools_in_order() {
        let (manager, worker) = TaskManager::new();
        let states = exercise(
            &manager,
            worker,
            Executors::new(Config::default()),
            demo(),
            None,
            TaskState::Completed,
        )
        .await;
        assert_eq!(states.len(), 3);
        for (state, expected) in states.iter().zip([8256.0, 8300.0, 83.0]) {
            assert_number(state, expected);
        }
    }

    #[tokio::test]
    async fn worker_preserves_prior_result_and_stops_on_native_failure() {
        let (manager, worker) = TaskManager::new();
        let mut plan = demo();
        plan.steps[1].action = Action::Calculate {
            operation: Operation::Divide,
            left: Operand::Verified(1),
            right: 0.0,
        };
        let states = exercise(
            &manager,
            worker,
            Executors::new(Config::default()),
            plan,
            None,
            TaskState::Failed,
        )
        .await;
        assert_number(&states[0], 8256.0);
        assert_eq!(
            states[1..],
            [
                StepState::Failed {
                    issue: "invalid_arguments"
                },
                StepState::Pending
            ]
        );
    }

    enum Fixture<'a> {
        Stop(ToolResult<Value>),
        Revoked(crate::permissions::Lease),
        SystemReadings,
        CancelAfterVerified(&'a TaskManager),
        AwaitCancellation,
    }

    impl TaskExecutor for Fixture<'_> {
        async fn execute(
            &mut self,
            _: TaskProvider,
            _: TaskPermissions,
            work: &SubmitTask,
            reporter: &Reporter,
            cancel: watch::Receiver<bool>,
        ) -> Outcome {
            let TaskContext::Worker(plan) = &work.context else {
                panic!("expected worker plan")
            };
            let mut signal = cancel.clone();
            let mut attempts = 0;
            let registry =
                Registry::new(Default::default(), WindowsAccess::Basic).for_task(cancel.clone());
            drive(plan, reporter, &cancel, None, async |tool: Tool, args: Value| {
                attempts += 1;
                assert!(attempts == 1 || matches!(self, Self::SystemReadings), "attempted a retry or subsequent step");
                match self {
                    Self::Stop(outcome) => outcome.clone(),
                    Self::Revoked(lease) => registry.blocking(Some(lease.clone()), |_| panic!("revoked lease dispatched")).await,
                    Self::SystemReadings => match (attempts, tool) {
                        (1, Tool::MemoryUsage) => Ok(json!({
                            "total_physical_bytes": 2000, "available_physical_bytes": 500,
                            "used_physical_bytes": 1500, "used_percent": 75.0,
                        })),
                        (2, Tool::CpuUsage) => Ok(json!({
                            "cpu_percent": 42.0, "sample_ms": 250, "counter_scope": "system",
                            "processor_0_model": "unneeded metadata",
                        })),
                        (3, Tool::StorageUsage) => Ok(json!({
                            "drives": [{"drive_letter":"D","drive_type":"removable","capacity_status":"not_queried"}],
                            "requested_drive_mounted":null,"partial":true,
                        })),
                        (4, Tool::Calculate) => {
                            assert_eq!(args["left"], 75.0);
                            registry.execute(tool, args.to_string()).await
                        }
                        _ => panic!("unexpected tool order or repeated dispatch"),
                    },
                    Self::CancelAfterVerified(manager) => {
                        manager.cancel_task(None).unwrap();
                        Ok(json!({"result": 8256.0}))
                    }
                    Self::AwaitCancellation => {
                        cancelled(&mut signal).await;
                        Err(ToolError::Cancelled)
                    }
                }
            })
            .await
        }

        async fn close(self) {}
    }

    #[tokio::test]
    async fn worker_stops_without_retrying_blocked_or_uncertain_operations() {
        for (response, first) in [
            (
                Err(ToolError::Denied),
                StepState::Blocked {
                    issue: "permission_denied",
                },
            ),
            (
                Ok(json!({})),
                StepState::Uncertain {
                    issue: "missing_verified_result",
                },
            ),
        ] {
            let (manager, worker) = TaskManager::new();
            let states = exercise(
                &manager,
                worker,
                Fixture::Stop(response),
                demo(),
                None,
                TaskState::Failed,
            )
            .await;
            assert_eq!(states, [first, StepState::Pending, StepState::Pending]);
        }
    }

    #[tokio::test]
    async fn worker_retains_typed_observations_and_reuses_earlier_memory() {
        let (manager, worker) = TaskManager::new();
        let states = exercise(
            &manager,
            worker,
            Fixture::SystemReadings,
            system_demo(),
            None,
            TaskState::Completed,
        )
        .await;
        assert!(matches!(
            states[0],
            StepState::Completed {
                result: Evidence::Memory(_),
                ..
            }
        ));
        let cpu = serde_json::to_value(&states[1]).unwrap();
        assert_eq!(
            cpu["result"],
            json!({"cpu_percent": 42.0, "sample_ms": 250, "counter_scope": "system"})
        );
        let storage = serde_json::to_value(&states[2]).unwrap();
        assert_eq!(storage["result"]["partial"], true);
        assert_eq!(
            storage["result"]["drives"][0]["capacity_status"],
            "not_queried"
        );
        assert_number(&states[3], 0.75);
    }

    #[tokio::test]
    async fn worker_denies_storage_without_the_launch_capability() {
        let (manager, worker) = TaskManager::new();
        let steps = system_demo().steps;
        let plan = Plan::new("Read storage", vec![steps[2], demo().steps[0]]).unwrap();
        let states = exercise(
            &manager,
            worker,
            Executors::new(Config::default()),
            plan,
            None,
            TaskState::Failed,
        )
        .await;
        assert_eq!(
            states,
            [
                StepState::Blocked {
                    issue: "permission_denied"
                },
                StepState::Pending,
            ]
        );
    }

    #[tokio::test]
    async fn worker_stops_on_a_revoked_lease_returned_by_native_dispatch() {
        let (manager, worker) = TaskManager::new();
        let lease = crate::permissions::Lease::fixture();
        lease.revoke();
        let states = exercise(
            &manager,
            worker,
            Fixture::Revoked(lease),
            system_demo(),
            None,
            TaskState::Failed,
        )
        .await;
        assert_eq!(
            states,
            [
                StepState::Blocked {
                    issue: "permission_revoked"
                },
                StepState::Pending,
                StepState::Pending,
                StepState::Pending,
            ]
        );
    }

    #[tokio::test]
    async fn worker_cancellation_before_during_and_between_steps_stops_dispatch() {
        let (manager, worker) = TaskManager::new();
        let states = exercise(
            &manager,
            worker,
            Executors::new(Config::default()),
            demo(),
            Some(TaskEventKind::State(TaskState::Queued)),
            TaskState::Cancelled,
        )
        .await;
        assert_eq!(states, [const { StepState::Pending }; 3]);

        let (manager, worker) = TaskManager::new();
        let states = exercise(
            &manager,
            worker,
            Fixture::AwaitCancellation,
            demo(),
            Some(TaskEventKind::Progress(Progress::WorkerStep(1, 3))),
            TaskState::Cancelled,
        )
        .await;
        assert_eq!(
            states,
            [StepState::Cancelled, StepState::Pending, StepState::Pending]
        );

        let (manager, worker) = TaskManager::new();
        let states = exercise(
            &manager,
            worker,
            Fixture::CancelAfterVerified(&manager),
            demo(),
            None,
            TaskState::Cancelled,
        )
        .await;
        assert_number(&states[0], 8256.0);
        assert_eq!(states[1..], [StepState::Pending, StepState::Pending]);
    }
}
