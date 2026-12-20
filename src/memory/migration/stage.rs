use super::{Candidate, MAX_CANDIDATES, Memory, Mode, PAGE_SIZE, Selection, fail, storage};
use crate::error::Result;
use crate::memory::{Db, Error, MAX_ROWS, Number, Result as DbResult, Text, normalize, now};
use serde::{Deserialize, Serialize};

const CHECKPOINT_FORMAT: u8 = 1;
const RETENTION: i64 = 7 * 86_400;
type Usage = Option<u64>;

fn comparison<'a>(kind: &str, canonical: &'a str) -> &'a str {
    if kind == "preference" {
        return super::source::PREFERENCE_PREFIXES
            .iter()
            .find_map(|prefix| canonical.strip_prefix(prefix))
            .unwrap_or(canonical)
            .trim_end_matches('.');
    }
    canonical
}

#[derive(Serialize, Deserialize)]
pub(super) struct Checkpoint {
    format: u8,
    pub selection: Selection,
    pub remote: bool,
    pub cursor: usize,
    pub total: usize,
    pub candidates: Vec<Candidate>,
    pub excluded: usize,
    duplicates: usize,
    replaced: usize,
    capped: usize,
    pub requests: u64,
    pub input_tokens: Usage,
    pub output_tokens: Usage,
}

impl Checkpoint {
    pub(super) fn new(selection: Selection, remote: bool, total: usize) -> Self {
        Self {
            format: CHECKPOINT_FORMAT,
            selection,
            remote,
            cursor: 0,
            total,
            candidates: Vec::new(),
            excluded: 0,
            duplicates: 0,
            replaced: 0,
            capped: 0,
            requests: 0,
            input_tokens: Some(0),
            output_tokens: Some(0),
        }
    }
    pub(super) fn stage(&mut self, mut candidate: Candidate, limit: usize, mode: Mode) {
        if !candidate.valid(limit) {
            self.excluded += 1;
            return;
        }
        let kind = candidate.kind.name();
        let canonical = normalize(&candidate.fact);
        if self.candidates.iter().any(|existing| {
            existing.kind.name() == kind
                && existing.project == candidate.project
                && comparison(kind, &normalize(&existing.fact)) == comparison(kind, &canonical)
        }) {
            self.duplicates += 1;
            return;
        }
        if let Some(index) = self.candidates.iter().position(|existing| {
            existing.kind.name() == candidate.kind.name()
                && existing.project == candidate.project
                && existing.subject == candidate.subject
        }) {
            let existing = &mut self.candidates[index];
            if mode == Mode::History
                && !existing.ambiguous
                && candidate.date != existing.date
                && candidate.date > 0
                && existing.date > 0
                && (candidate.reference.split_once('/').map(|(id, _)| id)
                    == existing.reference.split_once('/').map(|(id, _)| id))
            {
                if candidate.date > existing.date {
                    *existing = candidate;
                }
                self.replaced += 1;
                return;
            }
            existing.ambiguous = true;
            candidate.ambiguous = true;
        }
        if self.candidates.len() >= MAX_CANDIDATES {
            self.capped += 1;
            return;
        }
        self.candidates.push(candidate);
    }
}

pub(super) struct Job {
    pub id: i64,
    epoch: i64,
    created: i64,
    pub hash: String,
    pub mode: Mode,
    pub state: String,
    version: i64,
    pub checkpoint: Checkpoint,
    accepted: i64,
}

fn db(memory: &Memory) -> DbResult<Db> {
    memory.open(true)?.ok_or(Error::Storage)
}

fn prune(db: &Db) -> DbResult<()> {
    db.change("UPDATE memory_imports SET state='expired',version=version+1,data='' WHERE created<?1 AND data<>''",
        &[Number(now() - RETENTION)])?;
    Ok(())
}

pub(super) fn create(
    memory: &Memory,
    mode: Mode,
    epoch: i64,
    hash: &str,
    checkpoint: Checkpoint,
    state: &str,
) -> DbResult<Job> {
    let db = db(memory)?;
    let data = serde_json::to_string(&checkpoint).map_err(|_| Error::Invalid)?;
    db.transaction(|| {
        prune(&db)?;
        if db.number("SELECT count(*) FROM memory_imports WHERE data<>''")? >= 20 {
            return Err(Error::Full);
        }
        db.exec("DELETE FROM memory_imports WHERE data='' AND id NOT IN (SELECT id FROM memory_imports WHERE data='' ORDER BY id DESC LIMIT 99)")?;
        if db.number("SELECT epoch FROM revision")? != epoch { return Err(Error::Stale); }
        let created = now();
        db.change("INSERT INTO memory_imports(epoch,created,source_hash,source_type,state,data) VALUES(?1,?2,?3,?4,?5,?6)",
            &[Number(epoch), Number(created), Text(hash), Text(mode.name()), Text(state), Text(&data)])?;
        Ok(Job { id: db.last_id(), epoch, created, hash: hash.into(), mode, state: state.into(),
            version: 0, checkpoint, accepted: 0 })
    })
}

pub(super) fn job(memory: &Memory, id: i64) -> Result<Job> {
    let Some(db) = memory.open(false).map_err(storage)? else {
        return Err(fail("No import checkpoint found."));
    };
    prune(&db).map_err(storage)?;
    db.query("SELECT epoch,created,source_hash,source_type,state,version,data,accepted FROM memory_imports WHERE id=?1",
        &[Number(id)], |r| {
            let mode = match r.text(3).as_str() {
                "summary" => Mode::Summary,
                "history" => Mode::History,
                _ => return Err(Error::Schema),
            };
            let data = r.text(6);
            let checkpoint = if data.is_empty() {
                Checkpoint::new(Selection::default(), false, 0)
            } else {
                let checkpoint: Checkpoint = serde_json::from_str(&data).map_err(|_| Error::Schema)?;
                if checkpoint.format != CHECKPOINT_FORMAT || checkpoint.cursor > checkpoint.total
                    || checkpoint.candidates.len() > MAX_CANDIDATES
                    || !(1..=500).contains(&checkpoint.selection.max_conversations) {
                    return Err(Error::Schema);
                }
                checkpoint
            };
            Ok(Job { id, epoch: r.number(0), created: r.number(1), hash: r.text(2), mode,
                state: r.text(4), version: r.number(5), checkpoint, accepted: r.number(7) })
        }).map_err(storage)?.pop().ok_or_else(|| fail("No import checkpoint found."))?.map_err(storage)
}

fn current(db: &Db, job: &Job) -> DbResult<bool> {
    if job.created < now() - RETENTION {
        return Ok(false);
    }
    let valid = db.query(
        "SELECT 1 FROM memory_imports WHERE id=?1 AND version=?2 AND epoch=?3
        AND epoch=(SELECT epoch FROM revision) AND data<>''",
        &[Number(job.id), Number(job.version), Number(job.epoch)],
        |r| r.number(0),
    )?;
    Ok(!valid.is_empty())
}

pub(super) fn verify(memory: &Memory, job: &Job) -> Result<()> {
    if current(&db(memory).map_err(storage)?, job).map_err(storage)? {
        Ok(())
    } else {
        Err(fail(
            "Import was cancelled, changed, expired or invalidated.",
        ))
    }
}

pub(super) fn save(memory: &Memory, job: &mut Job, state: &str) -> Result<()> {
    let db = db(memory).map_err(storage)?;
    let data = serde_json::to_string(&job.checkpoint)
        .map_err(|_| fail("Could not encode the import checkpoint."))?;
    db.transaction(|| {
        if !current(&db, job)? {
            return Err(Error::Stale);
        }
        db.change(
            "UPDATE memory_imports SET state=?1,version=version+1,data=?2 WHERE id=?3",
            &[Text(state), Text(&data), Number(job.id)],
        )?;
        Ok(())
    })
    .map_err(storage)?;
    job.version += 1;
    job.state = state.into();
    Ok(())
}

pub(super) fn change_state(memory: &Memory, id: i64, discard: bool) -> Result<()> {
    let db = db(memory).map_err(storage)?;
    prune(&db).map_err(storage)?;
    let changed = if discard {
        db.change("UPDATE memory_imports SET state='discarded',data='',version=version+1 WHERE id=?1 AND data<>''", &[Number(id)])
    } else {
        db.change("UPDATE memory_imports SET state='paused',version=version+1 WHERE id=?1 AND source_type='history' AND state IN ('paused','running')", &[Number(id)])
    }.map_err(storage)?;
    if changed == 0 {
        return Err(fail("No eligible import checkpoint to change."));
    }
    Ok(())
}

pub(super) fn list(memory: &Memory) -> DbResult<()> {
    let Some(db) = memory.open(false)? else {
        println!("No imports.");
        return Ok(());
    };
    prune(&db)?;
    let ids = db.query("SELECT id,source_type,state,created,accepted FROM memory_imports ORDER BY id DESC LIMIT 30", &[], |row|
        format!("Import {} | {} | {} | created {} UTC Unix seconds | accepted {}",
            row.number(0), row.text(1), row.text(2), row.number(3), row.number(4)))?;
    if ids.is_empty() {
        println!("No imports.");
    }
    for row in ids {
        println!("{row}");
    }
    Ok(())
}

pub(super) fn status(job: &Job) {
    let state = &job.checkpoint;
    println!(
        "Import {} | {} | {} | accepted {}",
        job.id,
        job.mode.name(),
        job.state,
        job.accepted
    );
    if matches!(job.state.as_str(), "paused" | "running" | "ready") {
        println!(
            "Batches {}/{} | staged {} | excluded {} | duplicates {} | superseded {} | over cap {}",
            state.cursor,
            state.total,
            state.candidates.len(),
            state.excluded,
            state.duplicates,
            state.replaced,
            state.capped
        );
        let tokens =
            |value: Usage| value.map_or("unavailable".to_owned(), |value| value.to_string());
        println!(
            "Extraction requests attempted {} | input tokens {} | output tokens {}",
            state.requests,
            tokens(state.input_tokens),
            tokens(state.output_tokens)
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    New,
    Duplicate,
    Conflict,
    Excluded,
}

fn verdict(db: &Db, candidate: &Candidate, limit: usize) -> DbResult<Verdict> {
    if !candidate.valid(limit) {
        return Ok(Verdict::Excluded);
    }
    if candidate.ambiguous {
        return Ok(Verdict::Conflict);
    }
    let canonical = normalize(&candidate.fact);
    // Phase 5 proposals can name the same project with or without its "project-" prefix.
    let alias = if candidate.project.is_empty() {
        String::new()
    } else if let Some(name) = candidate
        .project
        .strip_prefix("project-")
        .filter(|name| !name.is_empty())
    {
        name.into()
    } else {
        format!("project-{}", candidate.project)
    };
    let kind = candidate.kind.name();
    let alternate = match (kind, candidate.subject.as_str()) {
        ("project", "technology") => "language",
        ("project", "language") => "technology",
        (_, subject) => subject,
    };
    let rows = db.query(
        "SELECT canonical FROM records WHERE kind=?1 AND project IN (?2,?6)
        AND (subject IN (?3,?7) OR canonical=?4) AND (expires=0 OR expires>?5)",
        &[
            Text(kind),
            Text(&candidate.project),
            Text(&candidate.subject),
            Text(&canonical),
            Number(now()),
            Text(&alias),
            Text(alternate),
        ],
        |r| r.text(0),
    )?;
    if rows
        .iter()
        .any(|old| comparison(kind, old) == comparison(kind, &canonical))
    {
        Ok(Verdict::Duplicate)
    } else if rows.is_empty() {
        Ok(Verdict::New)
    } else {
        Ok(Verdict::Conflict)
    }
}

pub(super) fn preview(memory: &Memory, job: &Job, page: usize) -> Result<()> {
    let db = db(memory).map_err(storage)?;
    let rows = &job.checkpoint.candidates;
    let first = (page - 1) * PAGE_SIZE;
    let mut counts = [0; 4];
    for (i, candidate) in rows.iter().enumerate() {
        let result = verdict(&db, candidate, memory.settings.record_bytes).map_err(storage)?;
        counts[result as usize] += 1;
        if (first..first + PAGE_SIZE).contains(&i) && result != Verdict::Excluded {
            let label = match result {
                Verdict::New => "eligible",
                Verdict::Duplicate => "duplicate",
                Verdict::Conflict => "conflict",
                Verdict::Excluded => unreachable!(),
            };
            let project = if candidate.project.is_empty() {
                "global"
            } else {
                &candidate.project
            };
            let date = if candidate.date == 0 {
                "undated".into()
            } else {
                format!("{} UTC Unix seconds", candidate.date)
            };
            println!(
                "[{}] {label} | {} | {project} | {date} | {}",
                i + 1,
                candidate.kind.name(),
                candidate.fact
            );
        }
    }
    println!(
        "Page {page}/{} | {} eligible | {} duplicate | {} conflict | {} excluded",
        rows.len().div_ceil(PAGE_SIZE).max(1),
        counts[0],
        counts[1],
        counts[2],
        counts[3]
    );
    Ok(())
}

pub(super) fn review(
    memory: &Memory,
    job: &Job,
    exclude: &[usize],
    category: Option<&str>,
    partial: bool,
) -> Result<Vec<usize>> {
    if !(job.state == "ready" || (partial && job.state == "paused")) {
        return Err(fail(
            "Import is not ready. Resume it or use --partial for a paused checkpoint.",
        ));
    }
    if exclude
        .iter()
        .any(|id| !(1..=job.checkpoint.candidates.len()).contains(id))
    {
        return Err(fail(
            "An excluded candidate number is outside this preview.",
        ));
    }
    let db = db(memory).map_err(storage)?;
    let mut selection = Vec::new();
    for (index, candidate) in job.checkpoint.candidates.iter().enumerate() {
        if !exclude.contains(&(index + 1))
            && category.is_none_or(|kind| kind == candidate.kind.name())
            && verdict(&db, candidate, memory.settings.record_bytes).map_err(storage)?
                == Verdict::New
        {
            selection.push(index);
        }
    }
    Ok(selection)
}

pub(super) fn commit(memory: &Memory, job: &Job, selection: &[usize]) -> DbResult<usize> {
    let db = db(memory)?;
    db.transaction(|| {
        if !current(&db, job)? { return Err(Error::Stale); }
        if !matches!(job.state.as_str(), "ready" | "paused") || selection.is_empty() { return Err(Error::Invalid); }
        let when = now();
        db.change("DELETE FROM records WHERE id IN (SELECT id FROM records WHERE expires>0 AND expires<=?1 LIMIT 256)",
            &[Number(when)])?;
        if db.number("SELECT count(*) FROM records")? + selection.len() as i64 > MAX_ROWS { return Err(Error::Full); }
        for index in selection {
            let candidate = job.checkpoint.candidates.get(*index).ok_or(Error::Invalid)?;
            if verdict(&db, candidate, memory.settings.record_bytes)? != Verdict::New { return Err(Error::Stale); }
            let source = if job.mode == Mode::Summary { "imported_summary" } else { "imported_historical_user" };
            let canonical = normalize(&candidate.fact);
            let reference = format!("import-{}/{}", job.id, candidate.reference);
            db.change("INSERT INTO records(kind,project,subject,fact,canonical,source,source_ref,created,updated,expires,origin_time)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8,0,?9)",
                &[Text(candidate.kind.name()), Text(&candidate.project), Text(&candidate.subject),
                  Text(&candidate.fact), Text(&canonical), Text(source), Text(&reference), Number(when), Number(candidate.date)])?;
        }
        db.change("UPDATE memory_imports SET state='committed',data='',accepted=?1,version=version+1 WHERE id=?2",
            &[Number(selection.len() as i64), Number(job.id)])?;
        Ok(selection.len())
    })
}
