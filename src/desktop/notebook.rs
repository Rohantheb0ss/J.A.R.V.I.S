//! The main desktop window alone can open a notebook or choose a local save.
//! Rebuild summaries from approved worker types, never the model or webview text.
use super::*;
use crate::memory::Memory;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Open {},
    Search {
        session: u64,
        query: String,
        page: u16,
    },
    Save {
        session: u64,
        note: String,
    },
    Summary {
        session: u64,
        task: String,
    },
    Forget {
        session: u64,
        id: i64,
        epoch: i64,
    },
    Recall {
        session: u64,
        enabled: bool,
    },
    Close {},
}

pub(super) struct Notebook {
    session: u64,
    profile: u32,
    key: [u8; 32],
    memory: Memory,
    recall: bool,
}

pub(super) fn verified_summary(manager: &TaskManager, id: &str) -> Option<String> {
    let status = manager.get_task_status(Some(id)).ok()?;
    let report = status.worker?;
    if status.state != TaskState::Completed
        || report.steps.is_empty()
        || report
            .steps
            .iter()
            .any(|s| !matches!(s.outcome, StepState::Completed { .. }) || s.outcome.is_partial())
    {
        return None;
    }
    let labels = report
        .steps
        .iter()
        .map(|s| s.description)
        .collect::<Vec<_>>()
        .join(". ");
    let when = status
        .finished_at?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let recovered = if report.steps.iter().any(|s| s.historical) {
        " Includes recovered evidence."
    } else {
        ""
    };
    // Use a date and time, not a persistent task identifier.
    let stamp = crate::permissions::timestamp(when).replace('-', ".");
    Some(format!("Verified task ({stamp}). {labels}.{recovered}"))
}

impl Notebook {
    fn run(
        slot: &mut Option<Self>,
        cfg: &Config,
        summary: Option<String>,
        command: Command,
    ) -> Result<Value, &'static str> {
        let expired = "Notebook closed or profile changed. Open it again.";
        let (profile, key) = crate::chatgpt::Client::new(cfg)
            .and_then(|c| c.notebook_profile())
            .map_err(|_| "Connect ChatGPT in Tools to choose a local profile.")?;
        if slot.as_ref().is_some_and(|b| b.key != key) {
            return Err(expired);
        }
        if matches!(command, Command::Open {}) && slot.is_none() {
            *slot = Some(Self {
                session: crate::permissions::next_id(),
                profile,
                key,
                memory: Memory::notebook(&cfg.memory, key)
                    .map_err(|_| "Notebook storage unavailable.")?,
                recall: false,
            });
        }
        let book = slot.as_mut().ok_or(expired)?;
        let mut query = String::new();
        let mut page = 0;
        let message = match command {
            Command::Open {} => "",
            Command::Search {
                session,
                query: q,
                page: p,
            } if session == book.session => {
                query = q;
                page = p;
                ""
            }
            Command::Save { session, note } if session == book.session => {
                book.memory.save_entry(&note,false).map_err(|_|"Could not save. Use a short non-sensitive fact without links, secrets or paths.")?;
                "Note saved locally."
            }
            Command::Summary { session, .. } if session == book.session => {
                let fact = summary.ok_or(
                    "Only fully verified worker tasks still in this session can be saved.",
                )?;
                book.memory
                    .save_entry(&fact, true)
                    .map_err(|_| "Could not save this summary.")?;
                "Verified summary saved locally."
            }
            Command::Forget { session, id, epoch } if session == book.session => {
                book.memory
                    .remove_entry(id, epoch)
                    .map_err(|_| "That record changed. Open the notebook again.")?;
                "Entry removed."
            }
            Command::Recall { session, enabled } if session == book.session => {
                book.recall = enabled;
                if enabled {
                    "Recall enabled for this profile until you close the notebook, change connections, enable Public web or revoke access."
                } else {
                    "Recall off."
                }
            }
            _ => return Err(expired),
        };
        let mut data = book
            .memory
            .entries(&query, page)
            .map_err(|_| "Cannot read this notebook. Check storage and search length.")?;
        data["profile"] = json!(book.profile);
        data["session"] = json!(book.session);
        data["recall"] = json!(book.recall);
        data["message"] = json!(message);
        data["page"] = json!(page);
        data["filtered"] = json!(!query.trim().is_empty());
        Ok(data)
    }
}

pub(super) fn close(slot: &mut Option<Notebook>, chat: &mut conversation::Session) {
    if slot.take().is_some_and(|b| b.recall) {
        chat.set_notebook(None);
    }
}

pub(super) async fn handle(
    slot: &mut Option<Notebook>,
    chat: &mut conversation::Session,
    config: &Config,
    manager: &TaskManager,
    command: Command,
) -> Event {
    if matches!(command, Command::Close {}) {
        close(slot, chat);
        return Event::Notebook { data: Value::Null };
    }
    let rebind = matches!(command, Command::Recall { .. } | Command::Forget { .. });
    let cfg = config.clone();
    let summary = match &command {
        Command::Summary { task, .. } => verified_summary(manager, task),
        _ => None,
    };
    let mut local = slot.take();
    let shared = local.as_ref().is_some_and(|b| b.recall);
    let work = tokio::task::spawn_blocking(move || {
        let response = Notebook::run(&mut local, &cfg, summary, command);
        (local, response)
    })
    .await;
    let data = match work {
        Ok((Some(book), Ok(data))) => {
            if rebind && (shared || book.recall) {
                chat.set_notebook(book.recall.then(|| (book.key, book.memory.clone())));
            }
            *slot = Some(book);
            data
        }
        other => {
            if shared {
                chat.set_notebook(None);
            }
            let error = match other {
                Ok((_, Err(e))) => e,
                _ => "Notebook unavailable.",
            };
            json!({"error":error})
        }
    };
    Event::Notebook { data }
}
