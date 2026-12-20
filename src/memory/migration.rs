//! User-selected imports use the existing records, FTS index and deletion epoch.
mod remote;
mod source;
mod stage;
#[cfg(test)]
mod tests;

use super::{Kind, Memory};
use crate::config::Config;
use crate::error::{Error, Result};
use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::watch;

const DEFAULT_BATCHES: usize = 12;
const MAX_CANDIDATES: usize = 1500;
const PAGE_SIZE: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Summary,
    History,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::History => "history",
        }
    }
}

#[derive(Args, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Selection {
    /// Include conversation titles containing this text
    #[arg(long, value_parser = filter)]
    title: Option<String>,
    /// Exclude conversation titles containing this text
    #[arg(long, value_parser = filter)]
    exclude: Option<String>,
    /// Include conversations on or after this UTC day (YYYY-MM-DD)
    #[arg(long, value_parser = source::day)]
    since: Option<i64>,
    /// Include conversations strictly before this UTC day (YYYY-MM-DD)
    #[arg(long, value_parser = source::day)]
    until: Option<i64>,
    /// Select up to this many of the most recent matching conversations (1–500)
    #[arg(long, default_value = "100", value_parser = count::<500>)]
    max_conversations: usize,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            title: None,
            exclude: None,
            since: None,
            until: None,
            max_conversations: 100,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Analyze one local source. Uses neither inference nor the memory store
    InspectImport {
        path: PathBuf,
        #[arg(long, value_enum)]
        mode: Mode,
        #[command(flatten)]
        selection: Selection,
    },
    /// Stage a local text, Markdown or structured JSON summary
    ImportSummary { path: PathBuf },
    /// Extract candidates from a local ChatGPT conversation JSON file
    ImportHistory {
        path: PathBuf,
        #[command(flatten)]
        selection: Selection,
        /// Maximum batches this run (1–50)
        #[arg(long, default_value_t = DEFAULT_BATCHES, value_parser = count::<50>)]
        max_batches: usize,
        /// Consent to send selected, locally filtered historical user messages to ChatGPT for extraction
        #[arg(long)]
        allow_remote: bool,
    },
    /// List recent import checkpoints
    Imports,
    /// Show checkpoint progress and counts
    ImportStatus { id: i64 },
    /// Show a page of staged candidates
    PreviewImport {
        id: i64,
        #[arg(long, default_value = "1", value_parser = count::<1000>)]
        page: usize,
    },
    /// Resume an interrupted or budget-limited import using the original source bytes
    ResumeImport {
        id: i64,
        path: PathBuf,
        #[arg(long, default_value_t = DEFAULT_BATCHES, value_parser = count::<50>)]
        max_batches: usize,
        /// Renew consent for a checkpoint created using remote extraction
        #[arg(long)]
        allow_remote: bool,
    },
    /// Approve locally after reviewing the preview
    ApproveImport {
        id: i64,
        /// Exclude these candidate numbers, separated by commas
        #[arg(long, value_delimiter = ',')]
        exclude: Vec<usize>,
        /// Keep only this category
        #[arg(long, value_parser = ["preference", "fact", "project", "episode", "task"])]
        category: Option<String>,
        /// Review and commit the completed portion of a paused import
        #[arg(long)]
        partial: bool,
    },
    /// Stop further extraction and preserve the completed checkpoint
    CancelImport { id: i64 },
    /// Remove a staged import without changing active memories
    DiscardImport { id: i64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Candidate {
    kind: Kind,
    project: String,
    subject: String,
    fact: String,
    date: i64,
    reference: String,
    #[serde(default)]
    ambiguous: bool,
}

impl Candidate {
    fn valid(&self, limit: usize) -> bool {
        super::key(&self.project, true).is_ok()
            && super::key(&self.subject, false).is_ok()
            && super::valid_text(&self.fact, limit).is_ok()
            && source::safe(&self.fact, limit)
            && source::durable(&self.fact)
            && source::safe(&self.subject, 80)
            && (self.project.is_empty() || source::safe(&self.project, 80))
            && (0..=253_402_300_799).contains(&self.date)
            && self.reference.len() <= 180
            && self
                .reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b))
    }
}

fn count<const MAX: usize>(value: &str) -> std::result::Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|count| (1..=MAX).contains(count))
        .ok_or_else(|| format!("Use a number from 1 to {MAX}."))
}

fn filter(value: &str) -> std::result::Result<String, String> {
    if value.is_empty() || value.len() > 100 || value.chars().any(char::is_control) {
        Err("Use a title filter of 1–100 bytes.".into())
    } else {
        Ok(value.to_lowercase())
    }
}

fn fail(message: impl Into<String>) -> Error {
    Error::Setup(message.into())
}
fn storage(error: super::Error) -> Error {
    fail(error.to_string())
}

async fn load_source(
    path: PathBuf,
    mode: Mode,
    selection: Selection,
    interrupted: &mut watch::Receiver<u64>,
) -> Result<source::Source> {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let mut work =
        tokio::task::spawn_blocking(move || source::load(&path, mode, &selection, &signal));
    tokio::select! {
        biased;
        _ = interrupted.changed() => {
            stop.store(true, Ordering::Relaxed);
            let _ = work.await;
            Err(Error::Cancelled)
        }
        result = &mut work => result.map_err(|_| fail("The local source analysis stopped."))?,
    }
}

fn describe(input: &source::Source, mode: Mode, selection: &Selection) {
    let stats = &input.stats;
    println!(
        "Source {} | {} eligible UTF-8 bytes | {} excluded items",
        mode.name(),
        stats.bytes,
        stats.excluded
    );
    if mode == Mode::History {
        println!(
            "{} conversation entries | {} unsupported | {} matched | {} selected of up to {}",
            stats.conversations,
            stats.unsupported,
            stats.matching,
            stats.selected,
            selection.max_conversations
        );
        println!(
            "Active paths visited | {} user messages | {} other messages | {} duplicates | {} items over caps",
            stats.user, stats.other, stats.duplicates, stats.capped
        );
        if stats.earliest > 0 {
            println!(
                "Conversation timestamps (UTC Unix seconds) {}–{}",
                stats.earliest, stats.latest
            );
        }
        println!(
            "Filters | title include {:?} | title exclude {:?} | since {:?} | before {:?}",
            selection.title, selection.exclude, selection.since, selection.until
        );
        println!(
            "{} eligible batches | local extraction available",
            input.batches.len()
        );
    } else {
        println!(
            "{} candidate records before validation | no inference required",
            input.summary.len()
        );
    }
}

fn same_source(job: &stage::Job, input: &source::Source) -> Result<()> {
    if job.hash != input.hash || job.checkpoint.total != input.batches.len() {
        return Err(fail(
            "Source bytes or batch layout changed. Start a new import or select the original file.",
        ));
    }
    Ok(())
}

pub(crate) async fn run(command: Command, cfg: &Config) -> Result<()> {
    let mut interrupted = crate::interrupts();
    if let Command::InspectImport {
        path,
        mode,
        selection,
    } = command
    {
        validate_dates(&selection)?;
        let input = load_source(path, mode, selection.clone(), &mut interrupted).await?;
        describe(&input, mode, &selection);
        return Ok(());
    }
    let memory = Memory::new(&cfg.memory, false).ok_or_else(|| {
        fail("Import staging requires [memory] enabled = true in the selected configuration.")
    })?;
    match command {
        Command::ImportSummary { path } => {
            let epoch = memory.epoch().map_err(storage)?;
            let selection = Selection::default();
            let input =
                load_source(path, Mode::Summary, selection.clone(), &mut interrupted).await?;
            describe(&input, Mode::Summary, &selection);
            let mut checkpoint = stage::Checkpoint::new(selection, false, 0);
            checkpoint.excluded = input.stats.excluded;
            for candidate in input.summary {
                checkpoint.stage(candidate, memory.settings.record_bytes, Mode::Summary);
            }
            let job = stage::create(
                &memory,
                Mode::Summary,
                epoch,
                &input.hash,
                checkpoint,
                "ready",
            )
            .map_err(storage)?;
            stage::status(&job);
            stage::preview(&memory, &job, 1)?;
        }
        Command::ImportHistory {
            path,
            selection,
            max_batches,
            allow_remote,
        } => {
            let epoch = memory.epoch().map_err(storage)?;
            validate_dates(&selection)?;
            let input =
                load_source(path, Mode::History, selection.clone(), &mut interrupted).await?;
            describe(&input, Mode::History, &selection);
            let checkpoint = stage::Checkpoint::new(selection, allow_remote, input.batches.len());
            let mut job = stage::create(
                &memory,
                Mode::History,
                epoch,
                &input.hash,
                checkpoint,
                "paused",
            )
            .map_err(storage)?;
            extract(&memory, &mut job, input, max_batches, cfg, &mut interrupted).await?;
        }
        Command::ResumeImport {
            id,
            path,
            max_batches,
            allow_remote,
        } => {
            let mut job = stage::job(&memory, id)?;
            if job.mode != Mode::History || job.state != "paused" {
                return Err(fail("Only paused history imports can resume."));
            }
            if job.checkpoint.remote != allow_remote {
                return Err(fail(
                    "Resume with the original extraction mode. Remote extraction requires --allow-remote on each run.",
                ));
            }
            let input = load_source(
                path,
                Mode::History,
                job.checkpoint.selection.clone(),
                &mut interrupted,
            )
            .await?;
            same_source(&job, &input)?;
            extract(&memory, &mut job, input, max_batches, cfg, &mut interrupted).await?;
        }
        Command::Imports => stage::list(&memory).map_err(storage)?,
        Command::ImportStatus { id } => stage::status(&stage::job(&memory, id)?),
        Command::PreviewImport { id, page } => {
            stage::preview(&memory, &stage::job(&memory, id)?, page)?
        }
        Command::ApproveImport {
            id,
            exclude,
            category,
            partial,
        } => {
            let job = stage::job(&memory, id)?;
            let selection = stage::review(&memory, &job, &exclude, category.as_deref(), partial)?;
            stage::preview(&memory, &job, 1)?;
            println!(
                "Import {id} | {} eligible selected records. Review every page with memory preview-import {id} --page N before approving.",
                selection.len()
            );
            if selection.is_empty() {
                return Err(fail(
                    "No eligible selected candidates. Use discard-import to remove the stage.",
                ));
            }
            if confirm(id, selection.len(), &mut interrupted).await? {
                let accepted = stage::commit(&memory, &job, &selection).map_err(storage)?;
                println!("Import {id} committed | {accepted} memories saved.");
            } else {
                println!("Import {id} was not approved. Its checkpoint remains staged.");
            }
        }
        Command::CancelImport { id } => {
            stage::change_state(&memory, id, false)?;
            println!("Import {id} paused. Completed batches remain staged.");
        }
        Command::DiscardImport { id } => {
            stage::change_state(&memory, id, true)?;
            println!("Import {id} discarded.");
        }
        Command::InspectImport { .. } => unreachable!(),
    }
    Ok(())
}

fn validate_dates(selection: &Selection) -> Result<()> {
    if matches!((selection.since, selection.until), (Some(a), Some(b)) if a >= b) {
        return Err(fail("--since must precede --until."));
    }
    Ok(())
}

async fn extract(
    memory: &Memory,
    job: &mut stage::Job,
    input: source::Source,
    budget: usize,
    cfg: &Config,
    interrupted: &mut watch::Receiver<u64>,
) -> Result<()> {
    stage::save(memory, job, "running")?;
    let result = extract_batches(memory, job, input, budget, cfg, interrupted).await;
    if job.state == "running" {
        let paused = stage::save(memory, job, "paused");
        result?;
        paused?;
    } else {
        result?;
    }
    stage::status(job);
    Ok(())
}

async fn extract_batches(
    memory: &Memory,
    job: &mut stage::Job,
    input: source::Source,
    budget: usize,
    cfg: &Config,
    interrupted: &mut watch::Receiver<u64>,
) -> Result<()> {
    println!(
        "Import {} | {} extraction | up to {budget} batches this run",
        job.id,
        if job.checkpoint.remote {
            "ChatGPT remote with consent"
        } else {
            "local"
        }
    );
    if job.checkpoint.remote {
        println!(
            "Selected historical user text may be sent to ChatGPT. Local filtering cannot detect all sensitive content."
        );
    }
    let mut provider = None;
    let start = job.checkpoint.cursor;
    for batch in input.batches.into_iter().skip(start).take(budget) {
        if interrupted.has_changed().unwrap_or(true) {
            return Err(Error::Cancelled);
        }
        stage::verify(memory, job)?;
        let mut candidates = Vec::new();
        for message in &batch {
            for line in source::sentences(&message.text) {
                if let Some(candidate) =
                    source::literal(line, "", message.time, &message.reference, false)
                {
                    candidates.push(candidate);
                }
            }
        }
        if job.checkpoint.remote {
            let result =
                remote::extract(memory, job, cfg, &mut provider, &batch, interrupted).await;
            match result {
                Ok(result) => candidates.extend(result),
                Err(error) => {
                    stage::status(job);
                    return Err(error);
                }
            }
        }
        if interrupted.has_changed().unwrap_or(true) {
            return Err(Error::Cancelled);
        }
        for candidate in candidates {
            job.checkpoint
                .stage(candidate, memory.settings.record_bytes, Mode::History);
        }
        job.checkpoint.cursor += 1;
        stage::save(memory, job, "running")?;
        println!(
            "Import {} | batch {}/{} | {} staged",
            job.id,
            job.checkpoint.cursor,
            job.checkpoint.total,
            job.checkpoint.candidates.len()
        );
    }
    if job.checkpoint.cursor == job.checkpoint.total {
        stage::save(memory, job, "ready")?;
    }
    Ok(())
}

async fn confirm(id: i64, count: usize, interrupted: &mut watch::Receiver<u64>) -> Result<bool> {
    use crate::permissions::{ApprovalGate, Decision};
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(fail(
            "Import approval requires an interactive local terminal.",
        ));
    }
    let gate = Arc::new(ApprovalGate::default());
    let mut ticket = gate
        .begin(
            format!("Import {id} with {count} reviewed records"),
            None,
            Duration::from_secs(120),
        )
        .ok_or_else(|| fail("Could not create a local approval."))?;
    println!(
        "Enter /approve {} to save, or /deny {} to leave staged. Valid for 120 seconds.",
        ticket.code, ticket.code
    );
    io::stdout().flush()?;
    let (send, mut line) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_ok() {
            let _ = send.send(line);
        }
    });
    let line = tokio::select! {
        biased;
        _ = interrupted.changed() => return Err(Error::Cancelled),
        _ = tokio::time::sleep(Duration::from_secs(120)) => return Ok(false),
        value = &mut line => value.unwrap_or_default(),
    };
    let mut parts = line.split_whitespace();
    let decision = parts.next();
    let code = parts.next().and_then(|code| code.parse().ok());
    if parts.next().is_none()
        && matches!(decision, Some("/approve" | "/deny"))
        && let Some(code) = code
    {
        gate.decide(code, decision == Some("/approve"));
    }
    Ok(ticket.try_decision() == Some(Decision::Approved))
}
