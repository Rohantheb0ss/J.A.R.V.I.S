use super::{
    Event, Job, Stop, WindowsAccess, file_grants, run,
    tools::{Registry, Tool},
};
use crate::{
    chatgpt,
    config::Config,
    error::{Error, Result},
    interrupts,
    provider::Provider,
};
use clap::{Args, Subcommand};
use std::{io, path::PathBuf};

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Run a bounded task with the selected native ChatGPT model
    Run(RunArgs),
    /// List local tools and their authorization requirements
    Tools,
}

#[derive(Args)]
pub(crate) struct RunArgs {
    /// Authorize one local directory for this run. Repeat for additional grants.
    #[arg(long)]
    allow_dir: Vec<PathBuf>,
    /// Authorize one local file for this run. Repeat for additional grants.
    #[arg(long)]
    allow_file: Vec<PathBuf>,
    #[command(flatten)]
    inspection: InspectionOptions,
    /// Choose an account model slug for this run
    #[arg(long)]
    model: Option<String>,
    /// Choose reasoning effort for this run. Use default for the provider default.
    #[arg(long)]
    reasoning_effort: Option<String>,
    objective: String,
}

#[derive(Args, Clone, Copy, Default)]
pub(crate) struct InspectionOptions {
    /// Share detailed read-only Windows data with the native agent
    #[arg(long)]
    allow_system_details: bool,
    /// Allow the agent to read window titles when specifically requested
    #[arg(long, requires = "allow_system_details")]
    allow_window_titles: bool,
}

impl InspectionOptions {
    pub(crate) fn access(self) -> WindowsAccess {
        if self.allow_window_titles {
            WindowsAccess::WindowTitles
        } else if self.allow_system_details {
            WindowsAccess::Detailed
        } else {
            WindowsAccess::Basic
        }
    }
}

pub(crate) async fn cli(command: Command, config: &Config) -> Result<()> {
    let Command::Run(args) = command else {
        for tool in Tool::ALL {
            println!("{} - {}", tool.name(), tool.permission_label());
        }
        return Ok(());
    };
    if args.objective.trim().is_empty() || args.objective.len() > 16 * 1024 {
        return Err(Error::Setup(Stop::InvalidObjective.to_string()));
    }
    let mut signal = interrupts();
    let grants = file_grants(&args.allow_dir, &args.allow_file)?;
    let skills = crate::skills::SkillTurn::open(&config.skills).await;
    let registry = Registry::new(grants, args.inspection.access())
        .with_skills(skills, config.agent.tool_output_bytes);

    let mut client = chatgpt::Client::new(config)?;
    // Let credential refresh finish its atomic write even if Ctrl+C arrives during preflight.
    let catalog = client.models().await;
    if signal.has_changed().unwrap_or(false) {
        return Err(Error::Cancelled);
    }
    let catalog = catalog?;
    let effort = args
        .reasoning_effort
        .as_deref()
        .or(config.chatgpt.reasoning_effort.as_deref())
        .filter(|effort| *effort != "default");
    let selected = chatgpt::selection(
        &catalog,
        args.model.as_deref().or(config.chatgpt.model.as_deref()),
        effort,
    )?;
    let session = client.agent_session().await;
    if signal.has_changed().unwrap_or(false) {
        return Err(Error::Cancelled);
    }
    let mut session = session?;
    eprintln!("Using ChatGPT plan with {}.", selected.model);
    let memory = if let Some(memory) = crate::memory::Memory::new(&config.memory, false) {
        memory.recall(args.objective.clone()).await
    } else {
        Default::default()
    };
    let job = Job {
        objective: &args.objective,
        model: &selected.model,
        effort,
        limits: config.agent,
        registry: &registry,
        memory_packet: memory.packet.as_ref(),
    };
    let report = run(&mut session, job, &mut io::stdout(), print_event, async {
        let _ = signal.changed().await;
    })
    .await;
    let stats = report.progress;
    let usage = &stats.usage;
    if usage.reported_turns > 0 {
        eprintln!(
            "ChatGPT usage for {} of {} model turns: {} input tokens, {} output tokens.",
            usage.reported_turns, stats.turns, usage.input, usage.output
        );
    }
    match report.result {
        Ok(_) => {
            eprintln!(
                "Agent completed. {} tools succeeded, {} failed.",
                stats.succeeded, stats.failed
            );
            Ok(())
        }
        Err(reason) => {
            eprintln!(
                "Agent stopped after {} model turns. {} tools succeeded, {} failed.",
                stats.turns, stats.succeeded, stats.failed
            );
            if let Some(result) = &stats.last_calculation {
                eprintln!("Partial result from calculate: {result}");
            }
            if reason.budget() {
                eprintln!("{}", stats.budget_summary());
            }
            match reason {
                Stop::Cancelled => Err(Error::Cancelled),
                Stop::Provider(error) => Err(error),
                other => Err(Error::ChatGpt(other.to_string())),
            }
        }
    }
}

fn print_event(event: Event) {
    match event {
        Event::Started => eprintln!("Agent started."),
        Event::ModelTurn(number) => eprintln!("Model turn {number}."),
        Event::ToolStarted(name) => eprintln!("Tool requested: {name}."),
        Event::ActionOutcome(name, status) => {
            eprintln!("Windows action outcome: {name} ({status}).")
        }
        Event::ToolFinished { name, error: None } => eprintln!("Tool completed: {name}."),
        Event::ToolFinished {
            name,
            error: Some(code),
        } => eprintln!("Tool rejected or failed: {name} ({code})."),
    }
}
