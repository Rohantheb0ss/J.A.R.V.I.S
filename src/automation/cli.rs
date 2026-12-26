use super::{
    Action, Goal, GoalState, MAX_SCHEDULES, MAX_STEPS, MAX_TEXT, MAX_WORKFLOWS, Mode, Plan, Root,
    Run, Step, Workflow, fail, goal, name, now,
    schedule::{self, Schedule, Target, Trigger, Zone},
    store::Store,
    text,
};
use crate::{
    config::Config,
    error::{Error, Result},
    permissions::{ApprovalGate, Decision},
    task::{Executors, SubmitTask, TaskContext, TaskManager},
};
use clap::{Args, Subcommand, ValueEnum};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Plan, review, run, pause or resume an objective
    Goal {
        #[command(subcommand)]
        command: GoalCommand,
    },
    /// Save and run a reviewed native workflow
    Workflow {
        #[command(subcommand)]
        command: WorkflowCommand,
    },
    /// Manage reminders and fixed read-only workflow schedules
    Schedule {
        #[command(subcommand)]
        command: ScheduleCommand,
    },
    /// Start the local scheduler in the foreground
    Serve {
        /// Check for one due action, then exit
        #[arg(long)]
        once: bool,
    },
    /// Inspect local completion and reminder notifications
    Inbox {
        /// Include acknowledged notifications
        #[arg(long)]
        all: bool,
    },
    /// Acknowledge a notification
    Ack { id: u64 },
    /// Show whether execution has been stopped
    Status,
    /// Pause active goals and prevent new goals and schedules from running
    Stop,
    /// Release the durable emergency stop
    Enable,
}

#[derive(Subcommand)]
pub(crate) enum GoalCommand {
    /// Use native ChatGPT to draft a bounded plan for a natural-language objective
    Plan {
        objective: String,
        #[arg(long, value_enum, default_value = "local")]
        mode: Mode,
        /// Existing fixed-drive folder required for file or change objectives
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Stage a fixed native plan without a provider request
    Create(Fixed),
    /// List saved goals
    List,
    /// Inspect a goal and its step receipts
    Show { id: u64 },
    /// Confirm a reviewed draft in a local terminal
    Approve { id: u64 },
    /// Run or resume an approved local goal
    Run { id: u64 },
    /// Pause an active goal at the next safe boundary
    Pause { id: u64 },
    /// Cancel a paused or ready goal permanently
    Cancel { id: u64 },
    /// Use native ChatGPT to propose a replacement for unfinished safe steps
    Replan { id: u64 },
    /// Remove a goal from the local task history
    Discard { id: u64 },
}

#[derive(Args)]
pub(crate) struct Fixed {
    objective: String,
    /// Ordered, comma-separated native actions. Choose battery, memory, cpu or uptime.
    #[arg(long, value_enum, value_delimiter = ',', required = true)]
    steps: Vec<Action>,
}

impl Fixed {
    fn plan(self) -> Result<Plan> {
        let plan = Plan {
            objective: self.objective,
            mode: Mode::Local,
            root: None,
            steps: self
                .steps
                .into_iter()
                .map(|action| Step {
                    action,
                    description: format!("Read Windows {action:?}"),
                    requires: Vec::new(),
                    writes: None,
                    inspects_sources: None,
                })
                .collect(),
        };
        if !plan.fixed() || !plan.valid() {
            return Err(fail(format!(
                "Choose one to {MAX_STEPS} fixed native readings and a concise objective."
            )));
        }
        Ok(plan)
    }
}

#[derive(Subcommand)]
pub(crate) enum WorkflowCommand {
    List,
    Show {
        name: String,
    },
    /// Create a workflow after explicit local review
    Create {
        name: String,
        #[command(flatten)]
        fixed: Fixed,
    },
    /// Replace a workflow and invalidate its earlier schedule approvals
    Edit {
        name: String,
        #[command(flatten)]
        fixed: Fixed,
    },
    /// Reuse a reviewed goal as a workflow
    SaveGoal {
        name: String,
        id: u64,
        #[arg(long)]
        replace: bool,
    },
    Run {
        name: String,
        /// Add a specific topic to the approved scope and review the new objective
        #[arg(long)]
        topic: Option<String>,
    },
    Delete {
        name: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum ScheduleCommand {
    List,
    Show {
        id: u64,
    },
    /// Save a disabled schedule for review
    Add(Timing),
    /// Replace a schedule and clear its unattended approval
    Edit {
        id: u64,
        #[command(flatten)]
        timing: Timing,
    },
    /// Authorize a specific schedule in a local terminal
    Enable {
        id: u64,
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u32).range(1..=30))]
        days: u32,
    },
    Disable {
        id: u64,
    },
    Delete {
        id: u64,
    },
}

#[derive(Args)]
#[command(
    group(clap::ArgGroup::new("delivery").required(true).args(["message","workflow"])),
    group(clap::ArgGroup::new("time").required(true).args(["at_utc","in_seconds","every_minutes","local_time"]))
)]
pub(crate) struct Timing {
    #[arg(long)]
    message: Option<String>,
    #[arg(long)]
    workflow: Option<String>,
    /// One UTC time in YYYY-MM-DDTHH:MM:SSZ form
    #[arg(long)]
    at_utc: Option<String>,
    /// One run after a short delay
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=2_592_000))]
    in_seconds: Option<u64>,
    /// Repeat at a fixed interval of 1 minute through 7 days
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=10080))]
    every_minutes: Option<u64>,
    /// Repeat at a local wall time HH:MM
    #[arg(long)]
    local_time: Option<String>,
    /// Restrict the local wall time to one weekday
    #[arg(long, value_enum, requires = "local_time")]
    weekday: Option<Day>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Day {
    Sun,
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
}

pub(crate) async fn run(command: Command, config: &Config) -> Result<()> {
    let store = Store::new(config)?;
    match command {
        Command::Goal { command } => goals(command, store, config).await,
        Command::Workflow { command } => workflows(command, store, config).await,
        Command::Schedule { command } => schedules(command, store).await,
        Command::Serve { once } => {
            local()?;
            schedule::serve(store, once).await
        }
        Command::Ack { id } => {
            local()?;
            acknowledge(&store, id)
        }
        Command::Inbox { all } => inbox(config, all),
        Command::Status => {
            let state = store.snapshot()?;
            let now = now();
            println!(
                "Automation {} | {} workflows | {} live schedule approvals | {} unread notifications.",
                if state.stop { "stopped" } else { "available" },
                state.workflows.len(),
                state
                    .schedules
                    .iter()
                    .filter(|s| s.authorized_until.is_some_and(|until| until > now))
                    .count(),
                state.inbox.iter().filter(|item| !item.acknowledged).count()
            );
            Ok(())
        }
        Command::Stop => stop(config),
        Command::Enable => {
            local()?;
            store.edit(|state| {
                state.stop = false;
                Ok(())
            })?;
            println!("Automation enabled. Individual approvals still apply.");
            Ok(())
        }
    }
}

fn acknowledge(store: &Store, id: u64) -> Result<()> {
    store.edit(|state| {
        state
            .inbox
            .iter_mut()
            .find(|notice| notice.id == id)
            .ok_or_else(|| fail("Unknown notification."))?
            .acknowledged = true;
        Ok(())
    })
}

#[cfg(feature = "desktop")]
pub(crate) fn desktop_ack(config: &Config, id: u64) -> Result<()> {
    acknowledge(&Store::new(config)?, id)
}

pub(crate) fn stop(config: &Config) -> Result<()> {
    Store::new(config)?.edit(|state| {
        state.stop = true;
        state.stop_epoch = state
            .stop_epoch
            .checked_add(1)
            .ok_or_else(|| fail("Stop counter reached its limit."))?;
        for goal in &mut state.goals {
            if goal.state == GoalState::Running {
                goal.pause = true;
            }
        }
        Ok(())
    })?;
    println!(
        "Automation stopped. In-flight work will pause at its next safe boundary. Completed actions remain recorded."
    );
    Ok(())
}

pub(crate) fn inbox(config: &Config, all: bool) -> Result<()> {
    let state = Store::new(config)?.snapshot()?;
    for notice in state
        .inbox
        .iter()
        .filter(|notice| all || !notice.acknowledged)
    {
        println!(
            "[{}] {} | {} | {}",
            notice.id,
            schedule::utc(notice.created),
            crate::terminal::safe_text(&notice.label),
            crate::terminal::safe_text(&notice.detail)
        );
    }
    Ok(())
}

async fn goals(command: GoalCommand, store: Store, config: &Config) -> Result<()> {
    match command {
        GoalCommand::Plan {
            objective,
            mode,
            root,
        } => {
            local()?;
            let root = root.map(Root::capture).transpose()?;
            if root.is_some() != matches!(mode, Mode::Files | Mode::Changes) {
                return Err(fail(
                    "Select exactly one reviewed folder for --mode files or changes.",
                ));
            }
            let plan = goal::propose(config, objective, mode, root, None).await?;
            create_goal(&store, plan, None, false)?;
        }
        GoalCommand::Create(fixed) => {
            local()?;
            create_goal(&store, fixed.plan()?, None, false)?;
        }
        GoalCommand::List => {
            for goal in store.snapshot()?.goals.into_iter().rev() {
                println!(
                    "{} | {:?} | {:?} | {}",
                    goal.id, goal.state, goal.plan.mode, goal.plan.objective
                );
            }
        }
        GoalCommand::Show { id } => goal::show(store.snapshot()?.goal(id)?),
        GoalCommand::Approve { id } => {
            let version = {
                let mut state = store.snapshot()?;
                let goal = state.goal(id)?;
                if goal.state != GoalState::Draft {
                    return Err(fail("Only draft goals can be approved."));
                }
                goal::show(goal);
                goal.version
            };
            if approve(format!("Goal {id} plan version {version}")).await? {
                store.edit(|state| {
                    let goal = state.goal(id)?;
                    if goal.state != GoalState::Draft || goal.version != version {
                        return Err(fail("The goal changed during review."));
                    }
                    goal.state = GoalState::Ready;
                    Ok(())
                })?;
                println!(
                    "Goal {id} approved. Current operation permissions are checked at execution."
                );
            }
        }
        GoalCommand::Run { id } => return run_goal(store, config, id).await,
        GoalCommand::Pause { id } => {
            store.edit(|state| {
                let goal = state.goal(id)?;
                if goal.state != GoalState::Running {
                    return Err(fail("Only running goals can be paused."));
                }
                goal.pause = true;
                Ok(())
            })?;
            println!("Pause requested for goal {id}. Inspect its checkpoint before resuming.");
        }
        GoalCommand::Cancel { id } | GoalCommand::Discard { id } => {
            local()?;
            let _lock = store.lock("execution")?;
            let discard = matches!(command, GoalCommand::Discard { .. });
            store.edit(|state| {
                let goal = state.goal(id)?;
                goal.recover();
                if discard {
                    state.goals.retain(|goal| goal.id != id);
                } else if matches!(goal.state, GoalState::Complete | GoalState::Cancelled) {
                    return Err(fail("That goal is already finished."));
                } else {
                    goal.state = GoalState::Cancelled;
                }
                Ok(())
            })?;
            println!(
                "Goal {id} {}",
                if discard { "discarded." } else { "cancelled." }
            );
        }
        GoalCommand::Replan { id } => {
            local()?;
            let _lock = store.lock("execution")?;
            let old = {
                let mut state = store.snapshot()?;
                let goal = state.goal(id)?;
                goal.recover();
                if goal.state != GoalState::Paused
                    || goal.replans >= 2
                    || goal
                        .receipts
                        .iter()
                        .any(|r| r.state == super::StepState::Uncertain)
                {
                    return Err(fail("This goal cannot safely be replanned."));
                }
                goal.clone()
            };
            let plan = goal::propose(
                config,
                old.plan.objective.clone(),
                old.plan.mode,
                old.plan.root.clone(),
                Some(&old),
            )
            .await?;
            store.edit(|state| {
                let goal = state.goal(id)?;
                if goal.version != old.version {
                    return Err(fail("The goal changed during replanning."));
                }
                goal.recover();
                goal::replace_remaining(goal, plan)
            })?;
            goal::show(store.snapshot()?.goal(id)?);
            println!("The new plan is awaiting local approval.");
        }
    }
    Ok(())
}

fn create_goal(
    store: &Store,
    plan: Plan,
    workflow: Option<(String, u64)>,
    reviewed: bool,
) -> Result<u64> {
    let goal = store.edit(|state| {
        let status = if reviewed {
            GoalState::Ready
        } else {
            GoalState::Draft
        };
        let goal = Goal::new(state.id()?, plan, status, workflow);
        state.push_goal(goal.clone())?;
        Ok(goal)
    })?;
    goal::show(&goal);
    Ok(goal.id)
}

async fn run_goal(store: Store, config: &Config, id: u64) -> Result<()> {
    local()?;
    let (manager, worker) = TaskManager::new();
    manager.configure_memory(&config.memory);
    let run = Run::new(store, id, manager.permissions())?;
    let executors = Executors::new(config.clone());
    let request = SubmitTask {
        instruction: run.objective.clone(),
        context: TaskContext::Automation(run),
        ..Default::default()
    };
    let frontend = async move {
        let result = crate::task_cli::one_task(&manager, request).await;
        manager.shutdown();
        result
    };
    tokio::join!(frontend, worker.run(executors)).0
}

async fn workflows(command: WorkflowCommand, store: Store, config: &Config) -> Result<()> {
    match command {
        WorkflowCommand::List => {
            for workflow in store.snapshot()?.workflows {
                println!(
                    "{} | revision {} | {}",
                    workflow.name, workflow.revision, workflow.plan.objective
                );
            }
        }
        WorkflowCommand::Show { name } => {
            let workflow = find_workflow(&store, &name)?;
            show_workflow(&workflow);
        }
        WorkflowCommand::Create { name, fixed } => {
            save_workflow(&store, name, fixed.plan()?, None).await?
        }
        WorkflowCommand::Edit { name, fixed } => {
            let old = find_workflow(&store, &name)?;
            save_workflow(&store, name, fixed.plan()?, Some(old.revision)).await?;
        }
        WorkflowCommand::SaveGoal { name, id, replace } => {
            let mut saved = store.snapshot()?;
            let goal = saved.goal(id)?;
            if !matches!(
                goal.state,
                GoalState::Ready | GoalState::Paused | GoalState::Complete
            ) || goal
                .receipts
                .iter()
                .any(|receipt| receipt.state == super::StepState::Uncertain)
            {
                return Err(fail("Select an approved goal with no uncertain change."));
            }
            let expected = if replace {
                Some(find_workflow(&store, &name)?.revision)
            } else {
                None
            };
            save_workflow(&store, name, goal.plan.clone(), expected).await?;
        }
        WorkflowCommand::Run { name, topic } => {
            local()?;
            let workflow = find_workflow(&store, &name)?;
            let needs_review = topic.is_some();
            let mut plan = workflow.plan;
            if let Some(topic) = topic {
                parameterize(&mut plan, &topic)?;
            }
            let scope = plan.mode;
            let id = create_goal(
                &store,
                plan,
                Some((workflow.name, workflow.revision)),
                !needs_review,
            )?;
            if needs_review {
                println!("Review the parameterized goal using automation goal approve {id}.");
                return Ok(());
            }
            if scope != Mode::Local {
                println!("Use /goal-run {id} in the matching interactive assistant session.");
                return Ok(());
            }
            return run_goal(store, config, id).await;
        }
        WorkflowCommand::Delete { name } => {
            local()?;
            store.edit(|state| {
                if !state.workflows.iter().any(|w| w.name == name) {
                    return Err(fail("Unknown workflow."));
                }
                state.workflows.retain(|item| item.name != name);
                invalidate_schedules(state, &name);
                Ok(())
            })?;
        }
    }
    Ok(())
}

fn show_workflow(workflow: &Workflow) {
    println!(
        "Workflow {} | revision {} | {}",
        workflow.name, workflow.revision, workflow.plan.objective
    );
    for (index, step) in workflow.plan.steps.iter().enumerate() {
        println!("{}. {}", index + 1, step.description);
    }
    println!("{}", workflow.plan.mode.description());
    if let Some(root) = &workflow.plan.root {
        println!("Reviewed folder {}", root.path.display());
    }
    if workflow.plan.fixed() {
        println!(
            "Eligible for separate unattended approval. This workflow uses zero inference requests."
        );
    } else {
        println!("Interactive use only. Current authorization is checked at each operation.");
    }
}

pub(super) fn parameterize(plan: &mut Plan, topic: &str) -> Result<()> {
    if !text(topic, 160) || plan.fixed() {
        return Err(fail("Use a short topic for a model-assisted workflow."));
    }
    let objective = format!("{} | User-selected topic {}", plan.objective, topic);
    if !text(&objective, MAX_TEXT) {
        return Err(fail("The new objective is too long."));
    }
    plan.objective = objective;
    Ok(())
}

fn find_workflow(store: &Store, name: &str) -> Result<Workflow> {
    store
        .snapshot()?
        .workflows
        .into_iter()
        .find(|item| item.name == name)
        .ok_or_else(|| fail("Unknown workflow."))
}

pub(super) fn invalidate_schedules(state: &mut super::State, workflow: &str) {
    for entry in &mut state.schedules {
        if matches!(&entry.target, Target::Workflow { name, .. } if name == workflow) {
            entry.version += 1;
            entry.authorized_until = None;
            entry.next = None;
            entry.last_result =
                "Workflow changed. Edit the schedule and approve the current revision.".into();
        }
    }
}

async fn save_workflow(store: &Store, id: String, plan: Plan, expected: Option<u64>) -> Result<()> {
    if !name(&id) {
        return Err(fail(
            "Use a lower-case workflow name with letters, digits and hyphens.",
        ));
    }
    let preview = Workflow {
        name: id.clone(),
        revision: expected.unwrap_or_default(),
        plan,
    };
    show_workflow(&preview);
    if !approve(format!("Save the reviewed workflow {id}")).await? {
        return Ok(());
    }
    store.edit(|state| {
        let index = state.workflows.iter().position(|w| w.name == id);
        if index.map(|index| state.workflows[index].revision) != expected {
            return Err(fail(
                "The workflow already exists or changed during review.",
            ));
        }
        let mut preview = preview;
        // Every revision has a unique value even after deletion and recreation.
        preview.revision = state.id()?;
        if let Some(index) = index {
            state.workflows[index] = preview;
            invalidate_schedules(state, &id);
        } else {
            if state.workflows.len() >= MAX_WORKFLOWS {
                return Err(fail("Workflow storage is full."));
            }
            state.workflows.push(preview);
        }
        Ok(())
    })?;
    println!("Workflow {id} saved.");
    Ok(())
}

async fn schedules(command: ScheduleCommand, store: Store) -> Result<()> {
    match command {
        ScheduleCommand::List => {
            for entry in &store.snapshot()?.schedules {
                schedule::show(entry);
            }
        }
        ScheduleCommand::Show { id } => schedule::show(&get_schedule(&store, id)?),
        ScheduleCommand::Add(timing) => edit_schedule(&store, None, timing)?,
        ScheduleCommand::Edit { id, timing } => edit_schedule(&store, Some(id), timing)?,
        ScheduleCommand::Enable { id, days } => {
            let mut reviewed = get_schedule(&store, id)?;
            let cursor = reviewed.approval_cursor();
            let version = reviewed.version;
            reviewed.enable(now(), days, &Zone::current()?)?;
            schedule::show(&reviewed);
            if let Target::Workflow { name, revision } = &reviewed.target {
                let workflow = find_workflow(&store, name)?;
                if workflow.revision != *revision || !workflow.plan.fixed() {
                    return Err(fail(
                        "Edit the schedule to select the current workflow revision.",
                    ));
                }
                show_workflow(&workflow);
            }
            println!(
                "This consent applies only when a local scheduler is explicitly launched. Missed runs older than five minutes are skipped."
            );
            if !approve(format!(
                "Enable unattended schedule {id}, version {version}"
            ))
            .await?
            {
                return Ok(());
            }
            store.edit(|state| {
                let current = state
                    .schedules
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or_else(|| fail("The schedule changed during approval."))?;
                current.commit_enable(reviewed, cursor, now())
            })?;
            println!("Schedule {id} enabled.");
        }
        ScheduleCommand::Disable { id } | ScheduleCommand::Delete { id } => {
            local()?;
            let delete = matches!(command, ScheduleCommand::Delete { .. });
            store.edit(|state| {
                let entry = state
                    .schedules
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or_else(|| fail("Unknown schedule ID."))?;
                entry.version += 1;
                entry.authorized_until = None;
                entry.next = None;
                if delete {
                    state.schedules.retain(|s| s.id != id);
                }
                Ok(())
            })?;
            println!("Schedule {id} disabled.");
        }
    }
    Ok(())
}

fn get_schedule(store: &Store, id: u64) -> Result<Schedule> {
    store
        .snapshot()?
        .schedules
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| fail("Unknown schedule ID."))
}

impl super::State {
    pub(super) fn save_schedule(
        &mut self,
        id: Option<u64>,
        target: Target,
        trigger: Trigger,
    ) -> Result<Schedule> {
        let mut entry = Schedule {
            id: 0,
            version: 1,
            target,
            trigger,
            authorized_until: None,
            next: None,
            last: None,
            last_result: String::new(),
        };
        if let Some(id) = id {
            let old = self
                .schedules
                .iter_mut()
                .find(|old| old.id == id)
                .ok_or_else(|| fail("Unknown schedule ID."))?;
            entry.id = id;
            entry.version = old.version + 1;
            *old = entry.clone();
        } else {
            if self.schedules.len() >= MAX_SCHEDULES {
                return Err(fail("Schedule storage is full."));
            }
            entry.id = self.id()?;
            self.schedules.push(entry.clone());
        }
        Ok(entry)
    }
}

fn edit_schedule(store: &Store, id: Option<u64>, timing: Timing) -> Result<()> {
    local()?;
    let when = now();
    let trigger = if let Some(value) = timing.at_utc {
        Trigger::Once(schedule::parse_utc(&value)?)
    } else if let Some(seconds) = timing.in_seconds {
        Trigger::Once(when.saturating_add(seconds))
    } else if let Some(minutes) = timing.every_minutes {
        Trigger::Interval(minutes * 60)
    } else {
        Zone::current()?.wall(
            timing.local_time.as_deref().expect("required trigger"),
            timing.weekday.map(|d| d as u16),
        )?
    };
    if matches!(trigger, Trigger::Once(time) if time <= when) {
        return Err(fail("Choose a future UTC time."));
    }
    let schedule = store.edit(|state| {
        let target = match timing.message {
            Some(message) if text(&message, MAX_TEXT) => Target::Reminder(message),
            Some(_) => {
                return Err(fail(
                    "Enter a concise reminder without credential material.",
                ));
            }
            None => {
                let workflow = state
                    .workflows
                    .iter()
                    .find(|w| Some(&w.name) == timing.workflow.as_ref())
                    .ok_or_else(|| fail("Unknown workflow."))?;
                if !workflow.plan.fixed() {
                    return Err(fail("Only fixed native workflows can be scheduled."));
                }
                Target::Workflow {
                    name: workflow.name.clone(),
                    revision: workflow.revision,
                }
            }
        };
        state.save_schedule(id, target, trigger)
    })?;
    schedule::show(&schedule);
    println!(
        "Run automation schedule enable {} to review and authorize the first execution.",
        schedule.id
    );
    Ok(())
}

fn local() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(fail(
            "This automation operation requires an interactive local terminal.",
        ));
    }
    Ok(())
}

pub(crate) async fn approve(summary: String) -> Result<bool> {
    local()?;
    let gate = Arc::new(ApprovalGate::default());
    let expiry = Duration::from_secs(crate::permissions::REQUEST_SECONDS);
    let mut ticket = gate
        .begin(summary, None, expiry)
        .ok_or_else(|| fail("Could not issue local approval."))?;
    println!(
        "Enter /approve {} or /deny {} within {} seconds.",
        ticket.code,
        ticket.code,
        expiry.as_secs()
    );
    io::stdout().flush()?;
    let (send, read) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_ok() {
            let _ = send.send(line);
        }
    });
    let mut interrupted = crate::interrupts();
    let line = tokio::select! {
        biased;
        _ = interrupted.changed() => return Err(Error::Cancelled),
        _ = tokio::time::sleep(expiry) => return Ok(false),
        received = read => received.unwrap_or_default(),
    };
    let mut parts = line.split_whitespace();
    let command = parts.next();
    if let Some(code) = parts.next().and_then(|value| value.parse().ok())
        && parts.next().is_none()
        && matches!(command, Some("/approve" | "/deny"))
    {
        gate.decide(code, command == Some("/approve"));
    }
    let approved = ticket.try_decision() == Some(Decision::Approved);
    if !approved {
        println!("No approval recorded.");
    }
    Ok(approved)
}
