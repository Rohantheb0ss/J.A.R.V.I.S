use super::*;
use crate::permissions::{ApprovalGate, Decision, Ticket};
use std::io::Write;

#[derive(Default)]
pub(crate) struct Clear {
    gate: Arc<ApprovalGate>,
    pending: Option<Ticket>,
}

impl Clear {
    pub(crate) fn active(&mut self) -> bool {
        if self
            .pending
            .as_mut()
            .is_some_and(|ticket| ticket.try_decision().is_some())
        {
            self.pending = None;
        }
        self.pending.is_some()
    }

    pub(crate) fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }

    pub(crate) async fn decide(&mut self, memory: Option<&Memory>, code: u64, allow: bool) -> bool {
        if !self.gate.decide(code, allow) {
            return false;
        }
        if self
            .pending
            .take()
            .and_then(|mut ticket| ticket.try_decision())
            == Some(Decision::Approved)
        {
            if let Some(memory) = memory.cloned() {
                match tokio::task::spawn_blocking(move || memory.clear()).await {
                    Ok(Ok(())) => println!("Persistent memories cleared."),
                    Ok(Err(error)) => eprintln!("Memory clear failed. {error}."),
                    Err(_) => eprintln!("Memory clear could not finish."),
                }
            }
        } else {
            println!("Memory clear denied.");
        }
        true
    }

    pub(crate) async fn command(&mut self, memory: Option<&Memory>, arg: &str) {
        let Some(memory) = memory else {
            println!(
                "Persistent memory is disabled. Start with --memory or enable it in the configuration."
            );
            return;
        };
        if arg == "clear" {
            self.active();
            if self.pending.is_none() {
                self.pending = self.gate.begin(
                    "clear every record from persistent memory".into(),
                    None,
                    std::time::Duration::from_secs(crate::permissions::REQUEST_SECONDS),
                );
            }
            if let Some(ticket) = &self.pending {
                println!(
                    "Clear all persistent memories? Use /approve {} or /deny {} within {} seconds.",
                    ticket.code,
                    ticket.code,
                    crate::permissions::REQUEST_SECONDS
                );
            }
            return;
        }
        let memory = memory.clone();
        let input = arg.to_owned();
        match tokio::task::spawn_blocking(move || memory.command(&input)).await {
            Ok(Ok(output)) => print!("{output}"),
            Ok(Err(error)) => eprintln!("Memory command failed. {error}."),
            Err(_) => eprintln!("Memory command could not finish."),
        }
    }
}

impl Memory {
    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_list(&self, page: u16, search: &str) -> Result<String> {
        if page > 999 || search.len() > 300 || search.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        if search.trim().is_empty() {
            self.command(&format!("list {page}"))
        } else {
            self.command(&format!("search {}", search.trim()))
        }
    }

    pub(super) fn command(&self, input: &str) -> Result<String> {
        let (verb, arg) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
        let arg = arg.trim();
        match (verb, arg) {
            ("pause" | "resume", "") => {
                self.paused.store(verb == "pause", Ordering::Release);
                return Ok(format!(
                    "Automatic memory {} for this session. Explicit memory remains available.\n",
                    if verb == "pause" {
                        "paused"
                    } else if self.settings.automatic {
                        "enabled"
                    } else {
                        "disabled by configuration"
                    }
                ));
            }
            ("forget", id) => {
                let id = id.parse().map_err(|_| Error::Invalid)?;
                return Ok(if self.forget(id, None)? {
                    "Memory forgotten.\n"
                } else {
                    "No matching memory.\n"
                }
                .into());
            }
            _ => {}
        }
        let db = self.open(false)?;
        let stats = || -> Result<String> {
            let counts = db.as_ref().map_or(Ok(Vec::new()), |db| {
                db.query(
                    "SELECT kind,count(*) FROM records WHERE expires=0 OR expires>?1 GROUP BY kind",
                    &[Number(now())],
                    |row| format!("{}={}", row.text(0), row.number(1)),
                )
            })?;
            let count = counts.join(", ");
            Ok(format!(
                "Persistent memory enabled | automatic={} | task experiences={}\n{}\n{}\n",
                self.automatic(),
                self.settings.task_experiences && !self.paused.load(Ordering::Acquire),
                self.path()?.display(),
                if count.is_empty() {
                    "No active records"
                } else {
                    &count
                }
            ))
        };
        let rows = match (verb,arg) {
            ("" | "stats", "") => return stats(),
            ("list", page) => {
                let page: i64 = if page.is_empty() { 0 } else { page.parse().map_err(|_| Error::Invalid)? };
                if !(0..=999).contains(&page) { return Err(Error::Invalid); }
                db.map_or(Ok(Vec::new()), |db| self.list(&db, "", 10, page * 10))?
            }
            ("search", query) => {
                let query = valid_text(query,300)?;
                db.map_or(Ok(Vec::new()), |db| self.search(&db,query,"",10,true))?
            }
            ("show", id) => {
                let id = id.parse().map_err(|_| Error::Invalid)?;
                let records = db.map_or(Ok(Vec::new()), |db| db.query(&format!(
                    "SELECT {RECORD} FROM records WHERE id=?1 AND (expires=0 OR expires>?2)"),
                    &[Number(id),Number(now())],read_record))?;
                return Ok(records.first().map_or_else(|| "No matching memory.\n".into(), |r|
                    format!("{}\nSource reference {} | created {} | updated {} | expires {} | original UTC Unix time {}\n", display(r), r.source_ref,r.created,r.updated,r.expires,r.origin_time)));
            }
            ("export", path) => {
                let path = Path::new(path.trim_matches('"'));
                if !path.is_absolute() { return Err(Error::Invalid); }
                let data = db.map_or(Ok(Vec::new()), |db| self.list(&db,"",MAX_ROWS,0))?;
                let data: Vec<_> = data.into_iter().filter(|record| valid_text(&record.fact,self.settings.record_bytes).is_ok()).collect();
                let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(path).map_err(|_| Error::Storage)?;
                serde_json::to_writer_pretty(&mut file, &data).map_err(|_| Error::Storage)?;
                file.flush().map_err(|_| Error::Storage)?;
                return Ok("Memory exported as readable JSON. The file may contain personal information.\n".into());
            }
            _ => return Ok("Use /memory [stats|list [PAGE]|search QUERY|show ID|forget ID|clear|pause|resume|export ABSOLUTE_PATH].\n".into()),
        };
        if rows.is_empty() {
            return Ok("No matching memories.\n".into());
        }
        Ok(rows.iter().map(display).collect::<Vec<_>>().join("\n") + "\n")
    }

    pub(crate) fn diagnostic(settings: &MemoryConfig) -> String {
        let Some(memory) = Self::new(settings, false) else {
            return "Memory: disabled".into();
        };
        // Doctor reports metadata only. Listing and record bodies require an explicit command.
        match memory.open(false) {
            Ok(Some(db)) => match db.number("SELECT count(*) FROM records") {
                Ok(count) => format!(
                    "Memory: schema {VERSION}, {count} stored records, context limit {} bytes.",
                    settings.context_bytes
                ),
                Err(error) => format!("Memory: unavailable. {error}."),
            },
            Ok(None) => "Memory: enabled. Database will be created on the first save.".into(),
            Err(error) => format!("Memory: unavailable. {error}."),
        }
    }
}

fn display(record: &Record) -> String {
    let fact: String = record.fact.chars().filter(|ch| !ch.is_control()).collect();
    format!(
        "[{}] {} {} | {}\n  {fact}",
        record.id, record.kind, record.project, record.source
    )
}
