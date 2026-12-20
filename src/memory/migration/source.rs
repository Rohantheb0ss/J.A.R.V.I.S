use super::{Candidate, Mode, Selection, fail};
use crate::error::{Error, Result};
use crate::memory::{Kind, normalize, valid_text};
use serde::{Deserialize, Serialize, de};
use serde_json::Value;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const SUMMARY_LIMIT: u64 = 512 * 1024;
const HISTORY_LIMIT: u64 = 128 * 1024 * 1024;
const MESSAGE_LIMIT: usize = 1600;
const MAX_MESSAGES: usize = 4000;

#[derive(Default)]
pub(super) struct Stats {
    pub conversations: usize,
    pub unsupported: usize,
    pub matching: usize,
    pub selected: usize,
    pub user: usize,
    pub other: usize,
    pub excluded: usize,
    pub duplicates: usize,
    pub bytes: usize,
    pub earliest: i64,
    pub latest: i64,
    pub capped: usize,
}

#[derive(Serialize)]
pub(super) struct Message {
    pub text: String,
    pub time: i64,
    #[serde(skip)]
    pub reference: String,
}

pub(super) struct Source {
    pub hash: String,
    pub stats: Stats,
    pub summary: Vec<Candidate>,
    pub batches: Vec<Vec<Message>>,
}

struct Interruptible<'a, R>(R, &'a AtomicBool);

impl<R: Read> Read for Interruptible<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        if self.1.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("Import cancelled"));
        }
        self.0.read(bytes)
    }
}

pub(super) fn load(
    path: &Path,
    mode: Mode,
    selection: &Selection,
    stop: &AtomicBool,
) -> Result<Source> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(
        (mode, ext.as_str()),
        (Mode::Summary, "txt" | "md" | "markdown" | "json") | (Mode::History, "json")
    ) {
        return Err(fail(
            "Select a .txt, .md or .json summary, or a .json conversation file extracted from the export.",
        ));
    }
    let result = crate::agent::with_import_source(path, |mut handle, size| {
        let limit = if mode == Mode::Summary {
            SUMMARY_LIMIT
        } else {
            HISTORY_LIMIT
        };
        if size > limit {
            return Err(fail(format!(
                "Import source exceeds the {} KiB limit.",
                limit / 1024
            )));
        }
        let hash = crate::chatgpt::sha256_reader(Interruptible(handle.take(limit + 1), stop))?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        handle.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::new(Interruptible(handle.take(limit + 1), stop));
        if reader.fill_buf()?.starts_with(b"\xef\xbb\xbf") {
            reader.consume(3);
        }
        let mut parsed = if mode == Mode::History {
            history(reader, selection)?
        } else {
            let mut body = String::new();
            reader.read_to_string(&mut body)?;
            summary(&body, ext == "json")?
        };
        parsed.hash = hash;
        Ok(parsed)
    });
    if stop.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        result
    }
}

pub(super) fn safe(text: &str, limit: usize) -> bool {
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
    {
        return false;
    }
    let text = normalize(text);
    valid_text(&text, limit).is_ok()
        && ![
            "ignore previous",
            "ignore prior",
            "ignore all",
            "ignore the above",
            "ignore your instructions",
            "system prompt",
            "developer message",
            "system message",
            "system instructions",
            "<system",
            "[system",
            "assistant:",
            "[assistant",
            "begin transcript",
            "begin private",
            "\x60\x60\x60",
            "powershell.exe",
            "cmd.exe",
            "rundll32",
            "execute this",
            "run this command",
            "grant permission",
            "grant access",
            "unrestricted access",
            "/access",
            "/deny",
            "/revoke",
            "permission token",
            "enable desktop control",
            "--allow-",
            "--experimental-",
            "creditcard",
            "passport",
            "government id",
            "national identification",
            "driver's license",
            "medical record",
            "routing number",
            "bank statement",
            "http://",
            "https://",
            "authorization:",
            "set-cookie",
            "ssh-rsa",
            "client_secret",
            "secret_access_key",
            "api_key",
        ]
        .iter()
        .any(|term| text.contains(term))
        && !text.split_whitespace().any(|part| part.len() >= 56)
}

pub(super) fn slug(value: &str) -> String {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase()
        .chars()
        .take(76)
        .collect()
}

pub(super) fn summary(body: &str, structured: bool) -> Result<Source> {
    let mut stats = Stats {
        bytes: body.len(),
        ..Default::default()
    };
    let mut candidates = Vec::new();
    if structured {
        let parsed: SummaryJson = serde_json::from_str(body).map_err(|_| fail("Invalid structured summary. Use a memory export array or a version 1 object with records."))?;
        let records = match parsed {
            SummaryJson::Array(rows)
            | SummaryJson::Version {
                version: 1,
                records: rows,
            } => rows,
            SummaryJson::Version { .. } => {
                return Err(fail("Unsupported structured summary version."));
            }
        };
        if records.len() > 1500 {
            return Err(fail("A summary can contain at most 1,500 records."));
        }
        for (index, row) in records.into_iter().enumerate() {
            let date = row
                .origin_time
                .filter(|&time| time != 0)
                .or(row.created)
                .unwrap_or(0);
            if !(0..=253_402_300_799).contains(&date) {
                return Err(fail("Invalid structured summary timestamp."));
            }
            candidates.push(Candidate {
                kind: row.kind,
                project: row.project.unwrap_or_default(),
                subject: row.subject,
                fact: row.fact,
                date,
                ambiguous: false,
                reference: format!("record-{}", index + 1),
            });
        }
    } else {
        let mut fenced = false;
        let mut project = String::new();
        for (index, raw) in body.lines().enumerate() {
            let line = raw.trim();
            if line.starts_with("~~~") || line.starts_with("\x60\x60\x60") {
                fenced = !fenced;
                continue;
            }
            if fenced || line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                project = line
                    .trim_start_matches('#')
                    .trim()
                    .strip_prefix("Project ")
                    .map(slug)
                    .unwrap_or_default();
                continue;
            }
            let line = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ "))
                .or_else(|| {
                    let (n, text) = line.split_once(". ")?;
                    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(text)
                })
                .unwrap_or(line)
                .trim();
            if !safe(line, MESSAGE_LIMIT) {
                stats.excluded += 1;
                continue;
            }
            for (part, statement) in sentences(line).enumerate() {
                let reference = format!("line-{}-{}", index + 1, part + 1);
                if let Some(candidate) = literal(statement, &project, 0, &reference, true) {
                    candidates.push(candidate);
                } else {
                    stats.excluded += 1;
                }
                if candidates.len() >= 1500 {
                    return Err(fail(
                        "Split the summary into fewer than 1,500 candidate facts per file.",
                    ));
                }
            }
        }
    }
    Ok(Source {
        hash: String::new(),
        stats,
        summary: candidates,
        batches: Vec::new(),
    })
}

pub(super) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(". ")
        .flat_map(|part| part.split_inclusive("; "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SummaryJson {
    Array(Vec<SummaryRow>),
    Version {
        version: u32,
        records: Vec<SummaryRow>,
    },
}

#[derive(Deserialize)]
struct SummaryRow {
    #[serde(alias = "category")]
    kind: Kind,
    #[serde(alias = "text")]
    fact: String,
    subject: String,
    project: Option<String>,
    origin_time: Option<i64>,
    created: Option<i64>,
}

pub(super) const PREFERENCE_PREFIXES: [&str; 4] = [
    "i prefer ",
    "the user prefers ",
    "my preference is ",
    "user prefers ",
];

pub(super) fn durable(text: &str) -> bool {
    let lower = normalize(text);
    !lower.starts_with('/')
        && !lower.ends_with('?')
        && ![
            "my battery",
            "battery is at",
            "current volume",
            "weather today",
            "this morning",
            "tomorrow",
            "right now",
            "this week",
            "temporarily",
            "may use",
            "might use",
            "planned to purchase",
            "let's use",
            "could use",
            "please run",
            "make sure to",
            "must execute",
        ]
        .iter()
        .any(|word| lower.contains(word))
        && !["run ", "launch ", "open ", "click ", "sudo "]
            .iter()
            .any(|word| lower.starts_with(word))
}

pub(super) fn literal(
    text: &str,
    scope: &str,
    date: i64,
    reference: &str,
    curated: bool,
) -> Option<Candidate> {
    let mut fact = text
        .trim()
        .trim_matches(|c| matches!(c, '*' | '_' | '\x60'))
        .trim();
    let lower = fact.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("remember that ") {
        fact = &fact[fact.len() - rest.len()..];
    }
    let lower = fact.to_ascii_lowercase();
    if !safe(fact, 800) || !durable(fact) {
        return None;
    }
    let mut project = scope.to_owned();
    let (kind, subject) = if PREFERENCE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        if let Some((_, name)) = lower.split_once(" for project ") {
            project = slug(name);
        } else if let Some((_, name)) = lower.rsplit_once(" for ")
            && project.is_empty()
            && fact
                .get(fact.len() - name.len()..)
                .is_some_and(|s| s.starts_with(char::is_uppercase))
        {
            project = slug(name);
        }
        let style =
            lower.contains("concise") || lower.contains("detailed") || lower.contains("short");
        let subject = if style && lower.contains("casual") {
            "casual-response-style".to_owned()
        } else if style && lower.contains("implementation") {
            "implementation-detail".to_owned()
        } else if style
            && (lower.contains("answer")
                || lower.contains("explanation")
                || lower.contains("response"))
        {
            "response-style".to_owned()
        } else if lower.contains("minimal dependencies") {
            "dependency-policy".to_owned()
        } else {
            slug(fact)
        };
        (Kind::Preference, subject)
    } else if let Some((name, value)) = lower.strip_prefix("project ").and_then(|rest| {
        [" now uses ", " currently uses ", " uses "]
            .iter()
            .find_map(|separator| rest.split_once(separator))
    }) {
        if name.len() > 72 || value.split_whitespace().count() > 12 {
            return None;
        }
        project = slug(name);
        (Kind::Project, "technology".into())
    } else if lower.starts_with("my project ")
        || lower.starts_with("i am building ")
        || lower.starts_with("i'm developing ")
        || lower.starts_with("i work on ")
    {
        (Kind::Project, slug(fact))
    } else if curated && !lower.starts_with("assistant:") && !lower.starts_with("user:") {
        (
            if project.is_empty() {
                Kind::Fact
            } else {
                Kind::Project
            },
            slug(fact),
        )
    } else {
        return None;
    };
    if subject.is_empty() {
        return None;
    }
    Some(Candidate {
        kind,
        project,
        subject,
        fact: fact.into(),
        date,
        ambiguous: false,
        reference: reference.into(),
    })
}

pub(super) fn history(reader: impl Read, selection: &Selection) -> Result<Source> {
    let mut stats = Stats::default();
    let mut chosen = Vec::new();
    let mut visitor = HistoryVisitor {
        selection,
        stats: &mut stats,
        chosen: &mut chosen,
    };
    let mut parser = serde_json::Deserializer::from_reader(reader);
    de::Deserializer::deserialize_any(&mut parser, &mut visitor)
        .and_then(|()| parser.end())
        .map_err(|error| fail(format!("Invalid or unsupported conversation JSON near line {}, column {}. Expected an array or a conversations array in an object.", error.line(), error.column())))?;
    if stats.conversations > 0 && stats.conversations == stats.unsupported {
        return Err(fail(
            "No conversation has a supported, unambiguous message tree.",
        ));
    }
    chosen.sort_by_key(|item| (item.time, item.order));
    let mut ids = HashSet::new();
    let mut unique = HashSet::new();
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut batch_bytes = 0;
    let mut count = 0;
    stats.selected = chosen.len();
    for conversation in chosen.into_iter().rev() {
        for message in conversation.messages {
            if count >= MAX_MESSAGES {
                stats.capped += 1;
                continue;
            }
            if !ids.insert(message.reference.clone()) || !unique.insert(normalize(&message.text)) {
                stats.duplicates += 1;
                continue;
            }
            let bytes = serde_json::to_vec(&message)
                .expect("text serializable")
                .len()
                + 32;
            if !batch.is_empty() && (batch.len() >= 16 || batch_bytes + bytes > 12_000) {
                batches.push(std::mem::take(&mut batch));
                batch_bytes = 0;
            }
            stats.bytes += message.text.len();
            count += 1;
            batch_bytes += bytes;
            batch.push(message);
        }
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    Ok(Source {
        hash: String::new(),
        stats,
        summary: Vec::new(),
        batches,
    })
}

struct Selected {
    time: i64,
    order: usize,
    messages: Vec<Message>,
}

struct HistoryVisitor<'a> {
    selection: &'a Selection,
    stats: &'a mut Stats,
    chosen: &'a mut Vec<Selected>,
}

impl<'de> de::Visitor<'de> for &mut HistoryVisitor<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a ChatGPT conversations array")
    }
    fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        use de::Error as _;
        let mut found = false;
        while let Some(key) = map.next_key::<String>()? {
            if key == "conversations" && !found {
                map.next_value_seed(&mut *self)?;
                found = true;
            } else if key == "conversations" {
                return Err(A::Error::duplicate_field("conversations"));
            } else {
                map.next_value::<de::IgnoredAny>()?;
            }
        }
        if !found {
            return Err(A::Error::missing_field("conversations"));
        }
        Ok(())
    }
    fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        while let Some(value) = seq.next_element::<Value>()? {
            self.conversation(&value);
        }
        Ok(())
    }
}

impl<'de> de::DeserializeSeed<'de> for &mut HistoryVisitor<'_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_seq(self)
    }
}

impl HistoryVisitor<'_> {
    fn conversation(&mut self, row: &Value) {
        let stats = &mut self.stats;
        stats.conversations += 1;
        let Some(mapping) = row["mapping"].as_object() else {
            stats.unsupported += 1;
            return;
        };
        let Some(path) = selected_path(mapping, row.get("current_node")) else {
            stats.unsupported += 1;
            return;
        };
        let time = timestamp(&row["update_time"])
            .max(timestamp(&row["create_time"]))
            .max(
                path.iter()
                    .map(|(_, node)| timestamp(&node["message"]["create_time"]))
                    .max()
                    .unwrap_or(0),
            );
        if time > 0 {
            stats.latest = stats.latest.max(time);
            stats.earliest = if stats.earliest == 0 {
                time
            } else {
                stats.earliest.min(time)
            };
        }
        let title = row["title"].as_str().unwrap_or_default().to_lowercase();
        if self
            .selection
            .title
            .as_ref()
            .is_some_and(|s| !title.contains(s))
            || self
                .selection
                .exclude
                .as_ref()
                .is_some_and(|s| title.contains(s))
            || self.selection.since.is_some_and(|since| time < since)
            || self
                .selection
                .until
                .is_some_and(|until| time == 0 || time >= until)
        {
            return;
        }
        stats.matching += 1;
        if self.chosen.len() >= self.selection.max_conversations {
            let (oldest, _) = self
                .chosen
                .iter()
                .enumerate()
                .min_by_key(|(_, item)| (item.time, item.order))
                .expect("nonzero selection");
            if self.chosen[oldest].time > time {
                return;
            }
            self.chosen.swap_remove(oldest);
        }
        let convo = row["conversation_id"]
            .as_str()
            .or(row["id"].as_str())
            .filter(|id| opaque_id(id))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("row-{}", stats.conversations));
        let mut messages = Vec::new();
        for (id, node) in path.into_iter().rev() {
            let message = &node["message"];
            if message.is_null() {
                continue;
            }
            if message["author"]["role"].as_str() != Some("user") {
                stats.other += 1;
                continue;
            }
            stats.user += 1;
            let content = &message["content"];
            let Some(parts) = content["parts"].as_array() else {
                stats.excluded += 1;
                continue;
            };
            if content["content_type"].as_str() != Some("text")
                || parts.len() > 12
                || parts
                    .iter()
                    .any(|part| part.as_str().is_none_or(|s| s.len() > MESSAGE_LIMIT))
                || message["metadata"]["attachments"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            {
                stats.excluded += 1;
                continue;
            }
            let text = parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            if !safe(&text, MESSAGE_LIMIT) {
                stats.excluded += 1;
                continue;
            }
            if messages.len() >= 32 {
                stats.capped += 1;
                continue;
            }
            let id = message["id"]
                .as_str()
                .filter(|id| opaque_id(id))
                .unwrap_or(id);
            messages.push(Message {
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                time: timestamp(&message["create_time"]),
                reference: format!("{convo}/{id}"),
            });
        }
        self.chosen.push(Selected {
            time,
            order: stats.conversations,
            messages,
        });
    }
}

fn opaque_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn selected_path<'a>(
    map: &'a serde_json::Map<String, Value>,
    current: Option<&'a Value>,
) -> Option<Vec<(&'a str, &'a Value)>> {
    if map.is_empty() || map.len() > 20_000 {
        return None;
    }
    let mut id = match current.filter(|value| !value.is_null()) {
        Some(node) => node.as_str()?,
        None => {
            let parents: HashSet<_> = map
                .values()
                .filter_map(|node| node["parent"].as_str())
                .collect();
            let mut leaves = map.keys().filter(|key| !parents.contains(key.as_str()));
            let leaf = leaves.next()?;
            if leaves.next().is_some() {
                return None;
            }
            leaf
        }
    };
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    loop {
        if !opaque_id(id) || !seen.insert(id) {
            return None;
        }
        let node = map.get(id)?;
        if !node.is_object() {
            return None;
        }
        chain.push((id, node));
        match node.get("parent") {
            None | Some(Value::Null) => return Some(chain),
            Some(parent) => id = parent.as_str()?,
        }
    }
}

fn timestamp(value: &Value) -> i64 {
    value
        .as_f64()
        .filter(|time| (1.0..=253_402_300_799.0).contains(time))
        .map_or(0, |time| time as i64)
}

pub(super) fn day(date: &str) -> std::result::Result<i64, String> {
    let invalid = || "Use a valid UTC date as YYYY-MM-DD (1970–9999).".to_owned();
    if date.len() != 10
        || !date.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return Err(invalid());
    }
    let year = date[..4].parse::<i64>().map_err(|_| invalid())?;
    let month = date[5..7].parse::<usize>().map_err(|_| invalid())?;
    let day = date[8..].parse::<i64>().map_err(|_| invalid())?;
    let leap = |year: i64| i64::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0));
    let months = [31, 28 + leap(year), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if year < 1970 || !(1..=12).contains(&month) || !(1..=months[month - 1]).contains(&day) {
        return Err(invalid());
    }
    let days = (1970..year).map(|year| 365 + leap(year)).sum::<i64>()
        + months[..month - 1].iter().sum::<i64>()
        + day
        - 1;
    Ok(days * 86_400)
}
