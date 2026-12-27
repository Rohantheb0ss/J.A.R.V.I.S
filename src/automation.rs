//! User-approved objectives, workflow definitions and local automation.
mod cli;
#[cfg(feature = "desktop")]
pub(crate) mod desktop;
mod goal;
pub(crate) mod productivity;
pub(crate) mod schedule;
mod store;
#[cfg(test)]
mod tests;

pub(crate) use cli::approve as confirm_local;
#[cfg(feature = "desktop")]
pub(crate) use cli::desktop_ack;
pub(crate) use cli::{Command, inbox, run, stop};
pub(crate) use goal::{Run, drive};

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_STEPS: usize = 5;

#[cfg(feature = "desktop")]
pub(crate) fn desktop_status(
    config: &crate::config::Config,
    panel: &mut desktop::Panel,
) -> Result<serde_json::Value> {
    let state = store::Store::new(config)?.snapshot()?;
    let inbox: Vec<_> = state.inbox.iter().filter(|notice| !notice.acknowledged)
        .map(|n| serde_json::json!({"id":n.id,"label":crate::terminal::safe_text(&n.label),"detail":crate::terminal::safe_text(&n.detail)})).collect();
    Ok(serde_json::json!({
        "editor":panel.status(&state),"stopped":state.stop,"goals":state.goals.len(),"schedules":state.schedules.len(),
        "workflows":state.workflows.len(),"inbox":inbox,
        "goal_list":state.goals.iter().rev().map(|g|format!("{} · {:?} · {}",g.id,g.state,crate::terminal::safe_text(&g.plan.objective))).collect::<Vec<_>>(),
        "workflow_list":state.workflows.iter().map(|w|format!("{} · revision {}",w.name,w.revision)).collect::<Vec<_>>(),
        "schedule_list":state.schedules.iter().map(|s|format!("{} · {:?} · next {}",s.id,s.target,s.next.map_or_else(||"none".into(),schedule::utc))).collect::<Vec<_>>()
    }))
}
const MAX_GOALS: usize = 32;
const MAX_WORKFLOWS: usize = 24;
const MAX_SCHEDULES: usize = 32;
const MAX_INBOX: usize = 64;
const MAX_TEXT: usize = 768;

fn fail(message: impl Into<String>) -> Error {
    Error::Setup(message.into())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// Use the existing credential-pattern filter before persisting user or model text.
fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        && !crate::agent::looks_sensitive(value)
}

fn evidence(value: &str) -> String {
    let flat: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if crate::agent::looks_sensitive(&flat) {
        return "Result withheld by the local credential filter.".into();
    }
    let bounded = flat[..flat.floor_char_boundary(MAX_TEXT)].trim();
    if text(bounded, MAX_TEXT) {
        bounded.into()
    } else {
        "No safe local result was available.".into()
    }
}

fn name(value: &str) -> bool {
    (1..=48).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    Local,
    Files,
    Changes,
    Research,
}

impl Mode {
    pub(crate) fn permits(self, permissions: &crate::permissions::Permissions) -> bool {
        match self {
            Self::Local => true,
            Self::Files => {
                permissions.enabled()
                    && !permissions.browser_enabled()
                    && !permissions.visual_enabled()
            }
            Self::Changes => {
                permissions.mutations()
                    && !permissions.browser_enabled()
                    && !permissions.visual_enabled()
            }
            Self::Research => permissions.browser_enabled() && permissions.chrome().is_none(),
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Local => {
                "Basic local readings and analysis. No file, browser or desktop authority."
            }
            Self::Files => {
                "Read-only scoped local files with current broker grants. Authorized excerpts may reach native ChatGPT."
            }
            Self::Changes => {
                "Scoped inspection and execution of supported filesystem changes after live broker authorization in the experimental typed session. The exact action confirmation policy applies. Authorized excerpts may reach native ChatGPT."
            }
            Self::Research => {
                "Isolated experimental Chrome, public HTTPS GET and current origin approvals. Queries reach the selected sites and authorized observations reach native ChatGPT."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Battery,
    Memory,
    Cpu,
    Uptime,
    Agent,
}

impl Action {
    fn fixed(self) -> bool {
        self != Self::Agent
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    action: Action,
    description: String,
    #[serde(default)]
    requires: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    writes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inspects_sources: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Plan {
    objective: String,
    mode: Mode,
    root: Option<Root>,
    steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Root {
    pub(crate) path: PathBuf,
    pub(crate) identity: (u32, u64, u64),
}

impl Root {
    fn capture(path: PathBuf) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let identity = crate::agent::FileGrants::daily(path.clone(), true)
            .and_then(|grants| grants.daily_identity())
            .ok_or_else(|| {
                fail("Goal root must be an existing eligible directory on a fixed local drive.")
            })?;
        Ok(Self { path, identity })
    }

    fn revalidate(&self) -> Result<()> {
        if Self::capture(self.path.clone())?.identity != self.identity {
            return Err(fail(
                "The approved goal folder changed identity. Create a new goal.",
            ));
        }
        Ok(())
    }
}

impl Plan {
    fn valid(&self) -> bool {
        text(&self.objective, MAX_TEXT)
            && (1..=MAX_STEPS).contains(&self.steps.len())
            && self.root.is_some() == matches!(self.mode, Mode::Files | Mode::Changes)
            && self.steps.iter().enumerate().all(|(index, step)| {
                text(&step.description, MAX_TEXT)
                    && (step.writes != Some(true)
                        || self.mode == Mode::Changes && step.action == Action::Agent)
                    && (step.inspects_sources.is_none()
                        || self.mode == Mode::Research && step.action == Action::Agent)
                    && step.requires.len() <= index
                    && step.requires.iter().enumerate().all(|(i, dependency)| {
                        *dependency > 0
                            && *dependency <= index
                            && !step.requires[..i].contains(dependency)
                    })
            })
            && self
                .steps
                .iter()
                .filter(|step| step.action == Action::Agent)
                .count()
                <= 3
    }

    fn fixed(&self) -> bool {
        self.mode == Mode::Local && self.steps.iter().all(|step| step.action.fixed())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum StepState {
    Pending,
    Running,
    Verified,
    Reported,
    Failed,
    Uncertain,
}

impl StepState {
    fn done(self) -> bool {
        matches!(self, Self::Verified | Self::Reported)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Receipt {
    state: StepState,
    note: String,
    attempts: u8,
    // Older checkpoints have no record of when the file worker started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_effect: Option<bool>,
    #[serde(default)]
    sources: Vec<ResearchSource>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ResearchSource {
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) retrieved: u64,
    pub(crate) kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum GoalState {
    Draft,
    Ready,
    Running,
    Paused,
    Complete,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Goal {
    id: u64,
    version: u64,
    plan: Plan,
    state: GoalState,
    pause: bool,
    replans: u8,
    receipts: Vec<Receipt>,
    workflow: Option<(String, u64)>,
}

impl Goal {
    fn new(id: u64, plan: Plan, state: GoalState, workflow: Option<(String, u64)>) -> Self {
        let receipts = vec![
            Receipt {
                state: StepState::Pending,
                note: String::new(),
                attempts: 0,
                file_effect: Some(false),
                sources: Vec::new()
            };
            plan.steps.len()
        ];
        Self {
            id,
            version: 1,
            plan,
            state,
            pause: false,
            replans: 0,
            receipts,
            workflow,
        }
    }

    fn recover(&mut self) {
        if self.state != GoalState::Running {
            return;
        }
        for receipt in &mut self.receipts {
            if receipt.state == StepState::Running {
                (receipt.state, receipt.note) =
                    if self.plan.mode == Mode::Changes && receipt.file_effect != Some(false) {
                        (
                            StepState::Uncertain,
                            "Review the current files before starting a new objective.".into(),
                        )
                    } else {
                        (
                            StepState::Pending,
                            "Interrupted before any file change was recorded. The step can resume."
                                .into(),
                        )
                    };
            }
        }
        self.state = GoalState::Paused;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Workflow {
    name: String,
    revision: u64,
    plan: Plan,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Notice {
    id: u64,
    created: u64,
    label: String,
    detail: String,
    acknowledged: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    stop: bool,
    stop_epoch: u64,
    id: u64,
    goals: Vec<Goal>,
    workflows: Vec<Workflow>,
    schedules: Vec<schedule::Schedule>,
    inbox: Vec<Notice>,
}

impl State {
    fn id(&mut self) -> Result<u64> {
        self.id = self
            .id
            .checked_add(1)
            .ok_or_else(|| fail("Automation ID limit reached."))?;
        Ok(self.id)
    }

    fn goal(&mut self, id: u64) -> Result<&mut Goal> {
        self.goals
            .iter_mut()
            .find(|goal| goal.id == id)
            .ok_or_else(|| fail("Unknown goal ID."))
    }

    fn notify(&mut self, created: u64, label: String, detail: String) -> Result<u64> {
        let id = self.id()?;
        if self.inbox.len() == MAX_INBOX {
            self.inbox.remove(0);
        }
        self.inbox.push(Notice {
            id,
            created,
            label,
            detail,
            acknowledged: false,
        });
        Ok(id)
    }

    fn push_goal(&mut self, goal: Goal) -> Result<()> {
        if self.goals.len() >= MAX_GOALS {
            let removable = self
                .goals
                .iter()
                .position(|g| matches!(g.state, GoalState::Complete | GoalState::Cancelled));
            self.goals.remove(removable.ok_or_else(|| {
                fail("Goal storage is full. Discard a finished or unfinished goal first.")
            })?);
        }
        self.goals.push(goal);
        Ok(())
    }
}

pub(crate) fn enqueue(
    config: &crate::config::Config,
    manager: &crate::task::TaskManager,
    id: u64,
) -> Result<crate::task::TaskId> {
    let store = store::Store::new(config)?;
    let run = Run::new(store, id, manager.permissions())?;
    manager
        .submit_task(crate::task::SubmitTask {
            instruction: run.objective.clone(),
            context: crate::task::TaskContext::Automation(run),
            ..Default::default()
        })
        .map_err(|error| fail(error.to_string()))
}
