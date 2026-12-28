#[cfg(windows)]
mod agent;
#[cfg(windows)]
mod automation;
#[cfg(windows)]
mod chatgpt;
mod codex;
mod config;
#[cfg(windows)]
mod conversation;
#[cfg(all(windows, feature = "desktop"))]
mod desktop;
mod error;
#[cfg(windows)]
mod google;
#[cfg(windows)]
mod interaction;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod notifications;
#[cfg(windows)]
mod permissions;
mod provider;
mod rpc;
#[cfg(windows)]
mod skills;
mod task;
mod task_cli;
mod terminal;
#[cfg(windows)]
mod voice;

use clap::{Parser, Subcommand};
use config::Config;
use error::{Error, Result};
use provider::{Model, Provider, select};
use std::{
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use tokio::sync::{mpsc, watch};

#[derive(Parser)]
#[command(version, about = "J.A.R.V.I.S. terminal assistant")]
struct Args {
    /// Path to an alternate Jarvis preferences file
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Open the local desktop workspace
    #[cfg(all(windows, feature = "desktop"))]
    Gui {
        #[arg(long)]
        allow_system_details: bool,
        #[arg(long)]
        allow_folder_metadata: bool,
        #[arg(long, requires = "allow_system_details")]
        allow_ui_inspection: bool,
        #[arg(long, requires = "allow_ui_inspection")]
        allow_window_vision: bool,
        /// Allow exact, locally confirmed native actions in main chat and the desktop overlay
        #[arg(long, requires = "allow_ui_inspection")]
        allow_ui_control: bool,
        #[arg(long)]
        allow_google: bool,
        #[arg(long, requires = "allow_google")]
        allow_google_writes: bool,
        /// Offer separately approved public research from Tools
        #[arg(long)]
        allow_web: bool,
        /// Allow approved goal reads and disabled reminder drafts
        #[arg(long, requires = "allow_google")]
        allow_productivity: bool,
    },
    /// Check each provider independently without sending prompts
    Doctor,
    /// Manage saved goals, workflows, reminders, and the foreground scheduler
    #[cfg(windows)]
    Automation {
        #[command(subcommand)]
        command: automation::Command,
    },
    /// Inspect, stage and approve memory imports from a local file
    #[cfg(windows)]
    Memory {
        #[command(subcommand)]
        command: memory::migration::Command,
    },
    /// Inspect and manage local data-only skill packages
    #[cfg(windows)]
    Skills {
        #[command(subcommand)]
        command: skills::Command,
    },
    /// Use native subscription-backed ChatGPT independently of Codex
    #[cfg(windows)]
    Chatgpt {
        #[command(subcommand)]
        command: chatgpt::Command,
    },
    /// Manage Google Workspace consent and local action receipts
    #[cfg(windows)]
    Google {
        #[command(subcommand)]
        command: google::Command,
    },
    /// Run the native ChatGPT agent with bounded read-only tools
    #[cfg(windows)]
    Agent {
        #[command(subcommand)]
        command: agent::Command,
    },
    /// Display account mode and local preferences
    Status,
    /// Use the official Codex browser sign-in
    Login,
    /// List model IDs and supported reasoning efforts
    Models,
    /// Save a model and optional reasoning effort. Use "default" for provider defaults
    Model { id: String, effort: Option<String> },
    /// Start an interactive conversation
    Chat,
    /// Stream one response
    Ask { prompt: String },
    /// Delegate an isolated read-only task to native ChatGPT or Codex
    Task {
        #[command(subcommand)]
        command: task_cli::Command,
    },
    /// Run an interactive task session
    Assistant(task_cli::InteractiveOptions),
    /// Speak to Gemini Live with push-to-talk
    #[cfg(windows)]
    Voice(voice::Options),
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if let Some(exit) = agent::application_ui::inspection_helper() {
        return exit;
    }
    #[cfg(windows)]
    if let Some(exit) = agent::browser::live::native_host() {
        return exit;
    }
    let args = Args::parse();
    #[cfg(all(windows, feature = "desktop"))]
    if let Some(Action::Gui {
        allow_system_details,
        allow_folder_metadata,
        allow_ui_inspection,
        allow_window_vision,
        allow_ui_control,
        allow_google,
        allow_google_writes,
        allow_web,
        allow_productivity,
    }) = &args.action
    {
        return desktop::launch(
            args.config,
            desktop::Access {
                details: *allow_system_details,
                inspection: *allow_ui_inspection,
                vision: *allow_window_vision,
                control: *allow_ui_control,
                folders: *allow_system_details && *allow_folder_metadata,
                google: *allow_google,
                google_writes: *allow_google_writes,
                web: *allow_web,
                productivity: *allow_productivity,
            },
        );
    }
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Error::from)
        .and_then(|runtime| runtime.block_on(run(args)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", terminal::safe_text(&e.to_string()));
            if matches!(e, Error::Cancelled) {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

async fn run(args: Args) -> Result<()> {
    #[cfg(windows)]
    if let Some(Action::Voice(options)) = args.action.as_ref() {
        return voice::run(options, args.config).await;
    }
    let path = match args.config {
        Some(p) => p,
        None => Config::path()?,
    };
    let mut cfg = Config::load(&path)?;
    let action = args.action.unwrap_or(Action::Chat);
    match action {
        Action::Task { command } => {
            return task_cli::run(Some(command), cfg, Default::default()).await;
        }
        Action::Assistant(options) => return task_cli::run(None, cfg, options).await,
        Action::Doctor => {
            doctor(&cfg, &path).await;
            return Ok(());
        }
        #[cfg(windows)]
        Action::Memory { command } => return memory::migration::run(command, &cfg).await,
        #[cfg(windows)]
        Action::Skills { command } => return skills::run(command, &cfg.skills).await,
        #[cfg(windows)]
        Action::Automation { command } => return automation::run(command, &cfg).await,
        #[cfg(windows)]
        Action::Chatgpt { command } => return native_chatgpt(command, &mut cfg, &path).await,
        #[cfg(windows)]
        Action::Google { command } => return google::run(command).await,
        #[cfg(windows)]
        Action::Agent { command } => return agent::cli(command, &cfg).await,
        _ => {}
    }
    if matches!(action, Action::Login) {
        codex::login(&cfg).await?;
    }
    let mut provider = codex::Codex::connect(&cfg).await?;
    let result = dispatch_codex(&mut provider.session, action, &mut cfg, &path).await;
    provider.close().await;
    result
}

#[derive(Clone, Copy)]
enum TextBackend {
    Codex,
    #[cfg(windows)]
    ChatGpt,
}

impl TextBackend {
    fn preferences(self, cfg: &Config) -> (&Option<String>, &Option<String>) {
        match self {
            Self::Codex => (&cfg.model, &cfg.reasoning_effort),
            #[cfg(windows)]
            Self::ChatGpt => (&cfg.chatgpt.model, &cfg.chatgpt.reasoning_effort),
        }
    }

    fn select<'a>(
        self,
        models: &'a [Model],
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<&'a Model> {
        match self {
            Self::Codex => select(models, model, effort),
            #[cfg(windows)]
            Self::ChatGpt => chatgpt::selection(models, model, effort),
        }
    }
}

async fn doctor(cfg: &Config, path: &Path) {
    println!("Preferences: {}", path.display());
    #[cfg(windows)]
    {
        let gemini = std::env::var("GEMINI_API_KEY").is_ok_and(|key| !key.trim().is_empty());
        println!(
            "Gemini Live: {}",
            if gemini {
                "Configured"
            } else {
                "GEMINI_API_KEY unavailable"
            }
        );
        println!("Native ChatGPT: {}", chatgpt::diagnostic());
        println!("{}", memory::Memory::diagnostic(&cfg.memory));
        println!(
            "Native ChatGPT model: {}. Reasoning: {}.",
            cfg.chatgpt
                .model
                .as_deref()
                .unwrap_or(crate::config::NATIVE_MODEL),
            cfg.chatgpt
                .reasoning_effort
                .as_deref()
                .unwrap_or(crate::config::NATIVE_EFFORT),
        );
    }
    #[cfg(not(windows))]
    println!("Gemini Live: Windows only\nNative ChatGPT: Windows only");
    println!("Default task provider: Native ChatGPT\nActive task provider: none in this process");
    println!("Codex executable: {}", codex::executable(cfg).display());
    match codex::Codex::connect(cfg).await {
        Ok(mut provider) => {
            let result: Result<String> = async {
                let account = provider.session.account().await?;
                account.require_chatgpt()?;
                let models = provider.session.models().await?;
                let selected = select(
                    &models,
                    cfg.model.as_deref(),
                    cfg.reasoning_effort.as_deref(),
                )?;
                Ok(format!(
                    "{}. {} models, selected {}.",
                    account.label(),
                    models.len(),
                    selected.model
                ))
            }
            .await;
            provider.close().await;
            println!(
                "Codex: {}",
                result.unwrap_or_else(|error| error.to_string())
            );
        }
        Err(error) => println!("Codex: {error}"),
    }
}

#[cfg(windows)]
async fn native_chatgpt(command: chatgpt::Command, cfg: &mut Config, path: &Path) -> Result<()> {
    use chatgpt::Command;
    let mut provider = chatgpt::Client::new(cfg)?;
    let backend = TextBackend::ChatGpt;
    match command {
        Command::Login {
            new,
            profile,
            consent,
        } => provider.login(profile, new, consent).await,
        Command::Status => provider.display_status(&cfg.chatgpt),
        Command::Profiles => provider.profiles(),
        Command::Select { profile } => provider.select_profile(profile),
        Command::Logout => provider.logout().await,
        inference => {
            // Register Ctrl+C before model discovery so a rotating token can be saved safely.
            let mut signal = interrupts();
            let models = provider.models().await;
            if signal.has_changed().unwrap_or(false) {
                return Err(Error::Cancelled);
            }
            let models = models?;
            match inference {
                Command::Models => print_models(&models),
                Command::Model { id, effort } => {
                    save_model(cfg, path, &models, &id, effort.as_deref(), backend)?
                }
                Command::Ask { prompt } => {
                    eprintln!("Using ChatGPT plan.");
                    let result =
                        ask(&mut provider, cfg, &models, &prompt, &mut signal, backend).await;
                    if result.is_err() {
                        println!();
                    }
                    result?;
                }
                Command::Chat => {
                    let (model, effort) = backend.preferences(cfg);
                    backend.select(&models, model.as_deref(), effort.as_deref())?;
                    eprintln!("Using ChatGPT plan.");
                    chat(&mut provider, cfg, path, &models, signal, backend).await?;
                }
                _ => unreachable!(),
            }
            Ok(())
        }
    }
}

async fn status(p: &mut impl Provider, cfg: &Config, backend: TextBackend) -> Result<()> {
    let (model, effort) = backend.preferences(cfg);
    println!(
        "Provider: {}\nAccount: {}\nModel: {}\nReasoning: {}",
        p.name(),
        p.account().await?.label(),
        model.as_deref().unwrap_or("provider default"),
        effort.as_deref().unwrap_or("provider default")
    );
    Ok(())
}

async fn dispatch_codex(
    p: &mut impl Provider,
    action: Action,
    cfg: &mut Config,
    path: &Path,
) -> Result<()> {
    let backend = TextBackend::Codex;
    match action {
        Action::Status => status(p, cfg, backend).await,
        Action::Login => {
            let account = p.account().await?;
            account.require_chatgpt()?;
            println!("{}", account.label());
            Ok(())
        }
        other => {
            p.account().await?.require_chatgpt()?;
            let models = p.models().await?;
            match other {
                Action::Models => {
                    print_models(&models);
                    Ok(())
                }
                Action::Model { id, effort } => {
                    save_model(cfg, path, &models, &id, effort.as_deref(), backend)
                }
                Action::Chat => chat(p, cfg, path, &models, interrupts(), backend).await,
                Action::Ask { prompt } => {
                    let mut signal = interrupts();
                    let result = ask(p, cfg, &models, &prompt, &mut signal, backend).await;
                    println!();
                    result
                }
                _ => unreachable!(),
            }
        }
    }
}

fn print_models(models: &[Model]) {
    for m in models {
        let efforts: Vec<_> = m
            .supported_reasoning_efforts
            .iter()
            .map(|e| e.reasoning_effort.as_str())
            .collect();
        let name = m
            .display_name
            .as_ref()
            .map_or_else(String::new, |name| format!("  {name}"));
        println!(
            "{}{}{}  {}",
            m.model,
            if m.is_default { " (default)" } else { "" },
            name,
            efforts.join(", ")
        );
    }
}

fn save_model(
    cfg: &mut Config,
    path: &Path,
    catalog: &[Model],
    id: &str,
    effort: Option<&str>,
    backend: TextBackend,
) -> Result<()> {
    let model = (id != "default").then_some(id);
    let effort = effort.filter(|e| *e != "default");
    #[cfg(windows)]
    let (model, effort) = match backend {
        TextBackend::ChatGpt => (
            model.or(Some(crate::config::NATIVE_MODEL)),
            effort.or(Some(crate::config::NATIVE_EFFORT)),
        ),
        TextBackend::Codex => (model, effort),
    };
    let selected = backend.select(catalog, model, effort)?;
    let mut updated = cfg.clone();
    let (model_pref, effort_pref) = match backend {
        TextBackend::Codex => (&mut updated.model, &mut updated.reasoning_effort),
        #[cfg(windows)]
        TextBackend::ChatGpt => (
            &mut updated.chatgpt.model,
            &mut updated.chatgpt.reasoning_effort,
        ),
    };
    *model_pref = model.map(str::to_owned);
    *effort_pref = effort.map(str::to_owned);
    updated.save(path)?;
    *cfg = updated;
    println!(
        "Saved {} ({})",
        selected.model,
        effort.unwrap_or("default reasoning")
    );
    Ok(())
}

fn interrupts() -> watch::Receiver<u64> {
    let (tx, rx) = watch::channel(0u64);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                signal = tokio::signal::ctrl_c() => {
                    if signal.is_err() {
                        break;
                    }
                    tx.send_modify(|n| *n = n.wrapping_add(1));
                }
            }
        }
    });
    rx
}

async fn ask(
    p: &mut impl Provider,
    cfg: &Config,
    models: &[Model],
    prompt: &str,
    signal: &mut watch::Receiver<u64>,
    backend: TextBackend,
) -> Result<()> {
    if prompt.trim().is_empty() {
        return Err(Error::Setup("Enter a non-empty message.".into()));
    }
    let (model, effort) = backend.preferences(cfg);
    let model = backend.select(models, model.as_deref(), effort.as_deref())?;
    signal.borrow_and_update();
    p.send(
        prompt,
        &model.model,
        effort.as_deref(),
        &mut io::stdout(),
        async {
            let _ = signal.changed().await;
        },
    )
    .await
}

async fn chat(
    p: &mut impl Provider,
    cfg: &mut Config,
    path: &Path,
    models: &[Model],
    mut signal: watch::Receiver<u64>,
    backend: TextBackend,
) -> Result<()> {
    let (tx, mut rx) = mpsc::channel(4);
    // Blocking console reads run off the runtime. The process can exit on Ctrl+C even at an empty prompt.
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    println!("J.A.R.V.I.S.  /help for commands. Ctrl+C cancels the current response.");
    loop {
        print!("> ");
        io::stdout().flush()?;
        let line = tokio::select! {
            _ = signal.changed() => { println!(); return Ok(()); }
            line = rx.recv() => match line { Some(s) => s?, None => return Ok(()) }
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('/') {
            let tokens: Vec<_> = line.split_whitespace().collect();
            match tokens.as_slice() {
                ["/help"] => {
                    println!("/status   /model [ID|default [EFFORT|default]]   /new   /exit")
                }
                ["/exit"] => return Ok(()),
                ["/status"] => status(p, cfg, backend).await?,
                ["/new"] => {
                    p.new_conversation().await?;
                    println!("New conversation.");
                }
                ["/model"] => {
                    print_models(models);
                    let (model, effort) = backend.preferences(cfg);
                    println!(
                        "Selected: {} ({})",
                        model.as_deref().unwrap_or("default"),
                        effort.as_deref().unwrap_or("default reasoning")
                    );
                }
                ["/model", id, rest @ ..] if rest.len() <= 1 => {
                    if let Err(e) =
                        save_model(cfg, path, models, id, rest.first().copied(), backend)
                    {
                        eprintln!("{e}");
                    }
                }
                _ => println!("Unknown command or arguments. Use /help."),
            }
            continue;
        }
        let result = ask(p, cfg, models, line, &mut signal, backend).await;
        if matches!(backend, TextBackend::Codex) || result.is_err() {
            println!();
        }
        match result {
            Err(e @ (Error::Cancelled | Error::Turn(_) | Error::Setup(_))) => eprintln!("{e}"),
            #[cfg(windows)]
            Err(e @ (Error::ChatGpt(_) | Error::ChatGptResponse { .. })) => eprintln!("{e}"),
            other => other?,
        }
    }
}
