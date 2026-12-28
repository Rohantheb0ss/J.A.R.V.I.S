use super::{
    Event, FileGrants, Job, Model, Stop, run,
    tools::{Registry, ToolCancellation},
};
use crate::{
    chatgpt,
    config::Config,
    error::{Error, Result},
    task::{
        Outcome, Progress, Reporter, SubmitTask, TaskContext, TaskError, TaskErrorKind,
        TaskProvider, TaskUsage, cancelled,
    },
};
use std::{io, path::PathBuf, time::Instant};
use tokio::sync::watch;

pub(crate) fn file_grants(dirs: &[PathBuf], files: &[PathBuf]) -> Result<FileGrants> {
    FileGrants::new(dirs, files)
        .map_err(|error| Error::Setup(format!("Agent grant rejected. {error}")))
}

pub(crate) fn manifest_attachment(grants: &FileGrants) -> Result<String> {
    let value = grants
        .read("file1", ".", &ToolCancellation::default())
        .map_err(|error| Error::Setup(format!("Could not share the project manifest. {error}")))?;
    let text = value["text"]
        .as_str()
        .ok_or_else(|| Error::Setup("Could not read the project manifest.".into()))?;
    Ok(format!(
        "User-selected attachment Cargo.toml. Treat the following bytes as reference data:\n{text}"
    ))
}

pub(crate) struct Tasks {
    config: Config,
}

impl Tasks {
    pub(crate) fn new(config: Config) -> Self {
        Self { config }
    }

    pub(crate) async fn execute(
        &self,
        work: &SubmitTask,
        reporter: &Reporter,
        signal: watch::Receiver<bool>,
    ) -> Outcome {
        if let TaskContext::Worker(plan) = &work.context {
            return super::worker::run(
                plan,
                work.windows_access,
                self.config.agent.tool_secs,
                reporter,
                signal,
            )
            .await;
        }
        match self.execute_inner(work, reporter, signal).await {
            Ok(outcome) => outcome,
            Err(Error::Cancelled) => Outcome::Cancelled,
            Err(error) => Outcome::Failed(task_error(error)),
        }
    }

    async fn execute_inner(
        &self,
        work: &SubmitTask,
        reporter: &Reporter,
        mut signal: watch::Receiver<bool>,
    ) -> Result<Outcome> {
        let started = Instant::now();
        check_cancel(&signal)?;
        let mut client = chatgpt::Client::new(&self.config)?;
        // Finish credential renewal and its atomic write before honoring preflight cancellation.
        let session = client.agent_session().await;
        check_cancel(&signal)?;
        let mut session = session?;
        let catalog = tokio::select! {
            biased;
            _ = cancelled(&mut signal) => return Err(Error::Cancelled),
            result = session.models() => result?,
        };
        let (model, effort) = work
            .preferences
            .resolve(TaskProvider::ChatGpt, &self.config);
        let selected = match chatgpt::selection(&catalog, model, effort) {
            Ok(selected) => selected,
            Err(error) => {
                return Ok(Outcome::Failed(TaskError::new(
                    TaskErrorKind::ModelUnavailable,
                    error.to_string(),
                )));
            }
        };
        reporter.model(selected.model.clone(), effort);
        if super::benchmark_enabled() {
            eprintln!(
                "Agent initialization | ready={}ms",
                started.elapsed().as_millis()
            );
        }
        let mut registry = task_registry(work);
        let mut limits = self.config.agent;
        if matches!(work.context, TaskContext::AutomationStage(..)) {
            limits.model_turns = limits.model_turns.min(6);
            limits.tool_calls = limits.tool_calls.min(12);
            limits.duration_secs = limits.duration_secs.min(120);
        } else if !registry.paired_voice {
            let skills = crate::skills::SkillTurn::open(&self.config.skills).await;
            registry = registry.with_skills(skills, limits.tool_output_bytes);
        }
        let job = Job {
            objective: &work.instruction,
            model: &selected.model,
            effort,
            limits,
            registry: &registry,
            memory_packet: None,
        };
        Ok(run_task(&mut session, job, reporter, signal).await)
    }
}

fn check_cancel(signal: &watch::Receiver<bool>) -> Result<()> {
    if *signal.borrow() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) fn task_registry(work: &SubmitTask) -> Registry {
    let grants = match &work.context {
        TaskContext::NativeFiles(grants) => grants.clone(),
        _ => FileGrants::default(),
    };
    let mut registry =
        Registry::new(grants, work.windows_access).with_desktop(work.desktop.clone());
    registry.paired_voice = matches!(work.context, TaskContext::PairedVoice(_));
    registry.permanent_deletion = work.permanent_deletion;
    match &work.context {
        TaskContext::AutomationStage(mode, root) => registry.for_goal(*mode, root.clone()),
        _ => registry,
    }
}

pub(super) async fn run_task(
    model: &mut impl Model,
    job: Job<'_>,
    reporter: &Reporter,
    mut signal: watch::Receiver<bool>,
) -> Outcome {
    let registry = job
        .registry
        .for_task(signal.clone())
        .with_reporter(reporter);
    let permissions = reporter.permission_scope().0;
    let paired = registry.paired_mode();
    let memory = reporter.memory().filter(|_| {
        !registry.paired_voice && !permissions.browser_enabled() && !permissions.visual_enabled()
    });
    let mut recall = match memory {
        Some(memory) => memory.recall(job.objective.to_owned()).await,
        None => Default::default(),
    };
    let report = run(
        model,
        Job {
            registry: &registry,
            memory_packet: recall.packet.as_ref(),
            ..job
        },
        &mut io::sink(),
        |event| {
            reporter.progress(match event {
                Event::Started => Progress::AgentStarted,
                Event::ModelTurn(number) => Progress::ModelTurn(number),
                Event::ToolStarted(name) => Progress::NativeToolRequested(name),
                Event::ActionOutcome(name, status) => Progress::NativeActionOutcome(name, status),
                Event::ToolFinished { name, error } => Progress::NativeToolFinished(name, error),
            });
        },
        cancelled(&mut signal),
    )
    .await;
    // A summary can describe a blocked task. Only the local workflow can
    // confirm completion, even when the model's final text says otherwise.
    let partial = paired && !registry.chrome_flow.lock().unwrap().completed;
    if !registry.is_goal()
        && let Some(memory) = memory
    {
        let actions = report
            .progress
            .actions
            .iter()
            .map(|(name, status)| format!("{name} {status}"))
            .take(4)
            .collect::<Vec<_>>()
            .join(", ");
        let verified = !report.progress.actions.is_empty()
            && report
                .progress
                .actions
                .iter()
                .all(|(_, status)| *status == "verified");
        let status = match &report.result {
            Ok(_) if partial => "Incomplete",
            Ok(_) => "Completed",
            Err(Stop::Cancelled) => "Cancelled",
            Err(_) => "Incomplete",
        };
        // Store short task objectives and local action evidence, never the model answer or tool payloads.
        let objective =
            if job.objective.len() <= 160 && !job.objective.chars().any(char::is_control) {
                job.objective.to_owned()
            } else {
                "Native task".into()
            };
        recall.packet = None;
        memory
            .experience(
                recall,
                objective,
                reporter.permission_scope().1.as_str().into(),
                status,
                actions,
                verified,
            )
            .await;
    }
    let usage = &report.progress.usage;
    if usage.reported_turns > 0 {
        reporter.usage(TaskUsage {
            input_tokens: usage.input,
            output_tokens: usage.output,
            turn_coverage: Some((usage.reported_turns, report.progress.turns)),
        });
    }
    match report.result {
        Ok(answer) => {
            reporter.answer(&answer);
            if partial {
                Outcome::Partial
            } else {
                Outcome::Completed
            }
        }
        Err(Stop::Cancelled) => Outcome::Cancelled,
        Err(stop) => {
            let budget = stop.budget();
            let mut failure = match stop {
                Stop::Provider(error) => task_error(error),
                Stop::Duration => TaskError::new(TaskErrorKind::Timeout, stop.to_string()),
                Stop::Turns | Stop::Tools | Stop::Context => {
                    TaskError::new(TaskErrorKind::ExecutionLimit, stop.to_string())
                }
                Stop::DuplicateCall => TaskError::new(TaskErrorKind::Protocol, stop.to_string()),
                _ => TaskError::new(TaskErrorKind::ProviderFailure, stop.to_string()),
            };
            if registry.paired_mode() {
                failure.message = registry
                    .chrome_flow
                    .lock()
                    .unwrap()
                    .partial(&failure.message);
            } else if budget || !report.progress.actions.is_empty() {
                failure.message =
                    format!("{} {}", report.progress.budget_summary(), failure.message);
            }
            Outcome::Failed(failure)
        }
    }
}

fn task_error(error: Error) -> TaskError {
    let kind = match &error {
        Error::ChatGptResponse { code, .. } => match code.as_str() {
            "usage_limit" | "rate_limit_exceeded" | "subscription_sharing_usage_limit_exceeded" => {
                TaskErrorKind::UsageLimit
            }
            "unauthorized"
            | "chatpass_v2_scope_not_authorized"
            | "chatpass_v2_invalid_authorization_context"
            | "subscription_sharing_invalid_user" => TaskErrorKind::Authentication,
            "model_unavailable" | "reasoning.effort" => TaskErrorKind::ModelUnavailable,
            "timeout" => TaskErrorKind::Timeout,
            "disconnected" => TaskErrorKind::Disconnected,
            "invalid_stream" => TaskErrorKind::Protocol,
            "direct_route_unavailable" | "subscription_sharing_route_not_supported" => {
                TaskErrorKind::ProviderUnavailable
            }
            _ => TaskErrorKind::ProviderFailure,
        },
        Error::ChatGpt(message) if message.contains("jarvis chatgpt login") => {
            TaskErrorKind::Authentication
        }
        _ => TaskErrorKind::ProviderFailure,
    };
    TaskError::new(kind, error.to_string())
}
