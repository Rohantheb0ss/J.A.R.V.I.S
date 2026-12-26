//! One foreground mutation per model turn. The desktop timetable has a separate exact batch.
//! No path from a model call to a write
//! without a live connection, local opt-in and an exact single-use ticket.
mod events;
mod mail;
mod preview;
#[cfg(feature = "desktop")]
pub(crate) mod timetable;
pub(super) use mail::DraftList;

use super::*;
use crate::chatgpt::crypto;
use crate::google::{
    Method, Reply,
    oauth::{Receipt, Writes},
};

const UNCERTAIN: Fault = Fault(
    "google_uncertain",
    "Operation may have completed. Do not retry. Check Google and the local receipt with google status before another write.",
);
pub(super) const SCOPE: Fault = Fault(
    "google_write_disabled",
    "This operation requires the selected Google scope and a local --allow-google --allow-google-writes session.",
);
const CHANGED: Fault = Fault(
    "google_changed",
    "The resource changed. Inspect it again before requesting a fresh approval.",
);
const TOOLS: &[(&str, &str, &[&str])] = &[
    (
        "gmail_list_drafts",
        "List draft IDs and their message IDs. Use null for the default limit or first page.",
        &["max_results", "page_token"],
    ),
    ("gmail_read_draft", "Read one draft as text.", &["draft_id"]),
    (
        "gmail_create_draft",
        "Save a plain text draft. Does not send.",
        &["to", "cc", "bcc", "subject", "body"],
    ),
    (
        "gmail_revise_draft",
        "Replace only the body of a selected plain-text draft. Preserve all recipients, subject and threading. Requires a new confirmation.",
        &["draft_id", "body"],
    ),
    (
        "gmail_update_draft",
        "Replace the selected plain text draft with the entire proposed message.",
        &["draft_id", "to", "cc", "bcc", "subject", "body"],
    ),
    (
        "gmail_delete_draft",
        "Permanently delete one selected plain text draft.",
        &["draft_id"],
    ),
    (
        "gmail_send_draft",
        "Send one selected plain text draft with no changes.",
        &["draft_id"],
    ),
    (
        "gmail_send",
        "Send a new plain text email. Use only explicitly requested recipients.",
        &["to", "cc", "bcc", "subject", "body"],
    ),
    (
        "gmail_reply",
        "Reply to a selected message. Rust derives recipients. Set reply_all only on explicit request. Set save_draft to save instead of sending.",
        &["message_id", "body", "reply_all", "save_draft"],
    ),
    (
        "gmail_forward",
        "Forward the selected text to explicit recipients without attachments. body is the introductory text. Set save_draft to save instead of sending.",
        &["message_id", "to", "cc", "bcc", "body", "save_draft"],
    ),
    (
        "calendar_get_event",
        "Read one event by exact ID.",
        &["calendar_id", "event_id"],
    ),
    (
        "calendar_create_event",
        "Create a private single event after checking availability. Invite only explicitly requested attendees.",
        &[
            "calendar_id",
            "title",
            "start_time",
            "end_time",
            "time_zone",
            "description",
            "location",
            "attendees",
        ],
    ),
    (
        "calendar_update_event",
        "Edit or reschedule a single event. Null preserves fields. For time changes supply both bounds and zone. Existing attendees remain.",
        &[
            "calendar_id",
            "event_id",
            "title",
            "start_time",
            "end_time",
            "time_zone",
            "description",
            "location",
        ],
    ),
    (
        "calendar_delete_event",
        "Delete one explicitly identified single event. Cancels meetings for guests.",
        &["calendar_id", "event_id"],
    ),
];

pub(super) fn known(name: &str) -> bool {
    TOOLS.iter().any(|t| t.0 == name)
}
fn permitted(name: &str, writes: Writes) -> bool {
    if name.starts_with("gmail_") {
        writes.gmail
    } else {
        writes.calendar
    }
}

pub(super) fn extend(tools: &mut Vec<Value>, writes: Writes) {
    for &(name, description, keys) in TOOLS {
        if !permitted(name, writes) {
            continue;
        }
        let mut props = json!({});
        for &key in keys {
            props[key] = match key {
                "to" | "cc" | "bcc" | "attendees" => {
                    json!({"type":"array","items":{"type":"string"},"description":"Bare email addresses. Empty array if none."})
                }
                "max_results" => json!({"type":["integer","null"],"minimum":1,"maximum":10}),
                "page_token" => {
                    json!({"type":["string","null"],"description":"Null or the next_page_token from the same draft listing and limit."})
                }
                "reply_all" | "save_draft" => json!({"type":"boolean"}),
                "calendar_id" => {
                    json!({"type":["string","null"],"description":"Null selects primary."})
                }
                "description" | "location" => json!({"type":["string","null"]}),
                "title" | "start_time" | "end_time" | "time_zone" => {
                    let ty = if name == "calendar_update_event" {
                        json!(["string", "null"])
                    } else {
                        json!("string")
                    };
                    let desc = match key {
                        "time_zone" => "Explicit IANA zone, e.g. Asia/Dubai.",
                        "title" => "Event title.",
                        _ => "Local RFC3339 with offset matching time_zone.",
                    };
                    json!({"type":ty,"description":desc})
                }
                _ => json!({"type":"string"}),
            }
        }
        tools.push(json!({"type":"function","name":name,"strict":true,"description":description,
            "parameters":{"type":"object","properties":props,"required":keys,"additionalProperties":false}}));
    }
}

enum Prepared {
    Read(Value),
    Write(Box<Plan>),
}

struct Plan {
    preview: Value,
    endpoint: Endpoint,
    body: Value,
    verify: Verify,
    draft_version: Option<(String, String)>,
}

enum Verify {
    Send,
    Draft(Option<String>),
    Delete,
    #[cfg(feature = "desktop")]
    Series {
        id: String,
        path: String,
    },
    Event {
        id: String,
        path: String,
        create: bool,
    },
}

fn unique() -> Result<String> {
    let bytes = crypto::random::<16>().map_err(|_| STORE)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn clean(value: &str, limit: usize, multiline: bool) -> Result<()> {
    let unsafe_char = |c: char| {
        let allowed_space = multiline && matches!(c, '\n' | '\t');
        (c.is_control() && !allowed_space)
            || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    if value.len() > limit || value.chars().any(unsafe_char) {
        return Err(INVALID);
    }
    if looks_sensitive(value) {
        return Err(PRIVATE);
    }
    Ok(())
}

fn safe(value: &Value, state: &State) -> Result<()> {
    match value {
        Value::String(v) if state.contains_credential(v) => Err(PRIVATE),
        Value::String(v) => clean(v, 16000, true),
        Value::Array(a) => a.iter().try_for_each(|v| safe(v, state)),
        Value::Object(o) => o.values().try_for_each(|v| safe(v, state)),
        _ => Ok(()),
    }
}

impl Turn<'_> {
    async fn authorized(&self, account: &Account, lease: &Lease, name: &str) -> Result<State> {
        self.check(account, lease)?;
        let lock = self
            .vault
            .as_ref()
            .ok_or(STORE)?
            .lock()
            .map_err(|_| STORE)?;
        let mut state: State = lock.load_value().map_err(|_| STORE)?;
        if !self.permissions.google_writes() || !permitted(name, state.writes()) {
            return Err(SCOPE);
        }
        self.transition
            .finish(state.access(&lock, &self.transport, account))
            .await?;
        self.check(account, lease)?;
        if !permitted(name, state.writes()) {
            return Err(SCOPE);
        }
        Ok(state)
    }

    pub(super) async fn action(&mut self, name: &str, args: Value) -> Result<Value> {
        if !self.permissions.google_writes() {
            return Err(SCOPE);
        }
        let keys = TOOLS.iter().find(|t| t.0 == name).ok_or(INVALID)?.2;
        let selected_calendar = args["calendar_id"].as_str().unwrap_or("primary").to_owned();
        let retired_resource = match name {
            "gmail_send_draft" | "gmail_delete_draft" => args["draft_id"].as_str(),
            "calendar_delete_event" => args["event_id"].as_str(),
            _ => None,
        }
        .map(str::to_owned);
        if !args
            .as_object()
            .is_some_and(|o| o.keys().all(|k| keys.contains(&k.as_str())))
        {
            return Err(INVALID);
        }
        let vault = self.vault.as_ref().ok_or(STORE)?;
        let current: State = vault.load_value().map_err(|_| STORE)?;
        if !permitted(name, current.writes()) {
            return Err(SCOPE);
        }
        let account = current.account()?.clone();
        self.check_binding(&account)?;
        let mutation = !matches!(
            name,
            "gmail_list_drafts" | "gmail_read_draft" | "calendar_get_event"
        );
        if mutation {
            if self.proposed {
                return Err(Fault(
                    "google_repeat",
                    "At most one write proposal per user turn. Do not retry.",
                ));
            }
            if current
                .receipt
                .as_ref()
                .is_some_and(|r| r.outcome.is_none())
            {
                return Err(UNCERTAIN);
            }
        }
        safe(&args, &current)?;
        for key in ["to", "cc", "bcc", "attendees"] {
            if let Some(values) = args[key].as_array() {
                for value in values {
                    let address = value.as_str().ok_or(INVALID)?;
                    if !address.eq_ignore_ascii_case(&account.email)
                        && !self
                            .addresses
                            .iter()
                            .any(|a| a.eq_ignore_ascii_case(address))
                    {
                        return Err(Fault(
                            "google_recipient",
                            "Ask the user to type every proposed external recipient or attendee address in their current request.",
                        ));
                    }
                }
            }
        }
        let cached = if name == "gmail_revise_draft" {
            mail::draft_arguments(name, &args)?;
            self.draft_snapshot
                .borrow_mut()
                .take_if(|(id, _)| args["draft_id"] == id.as_str())
                .map(|(_, message)| message)
        } else {
            None
        };
        let direct = matches!(name, "gmail_send" | "gmail_create_draft") || cached.is_some();
        let preview = if direct {
            mail::prepare(name, args, None, &account, cached).await?
        } else {
            let selection = if name.starts_with("calendar_") {
                events::selection(name, &args)?
            } else {
                mail::selection(name, &args)?
            };
            let notice = format!(
                "Google Workspace read for {}. Prepare {name}: {selection}. Selected information may be sent to authenticated ChatGPT. No write authorized.",
                account.email
            );
            let scope = if name.starts_with("calendar_") {
                WorkspaceScope::Calendar
            } else {
                WorkspaceScope::Gmail
            };
            let grant = self
                .authorize_access(Some(scope), &account, notice, false)
                .await?;
            let state = self.authorized(&account, &grant.lease, name).await?;
            let reader = Reader {
                turn: self,
                account: &account,
                grant: &grant.lease,
                access: state.access_token()?,
            };
            let prepared = if name.starts_with("calendar_") {
                events::prepare(name, args, &reader).await?
            } else {
                mail::prepare(name, args, Some(&reader), &account, None).await?
            };
            self.check(&account, &grant.lease)?;
            if let Prepared::Write(p) = &prepared {
                safe(&p.preview, &state)?;
            }
            match prepared {
                Prepared::Read(mut value) => {
                    redact(&mut value, &current, &state);
                    if value.to_string().len() + 64 > self.limit {
                        return Err(OUTPUT_LIMIT);
                    }
                    drop(grant);
                    self.account = Some(account);
                    return Ok(value);
                }
                other => other,
            }
        };
        let Prepared::Write(plan) = preview else {
            return Err(INVALID);
        };
        safe(&plan.preview, &current)?;
        self.account = Some(account.clone());
        self.proposed = true;
        let notice = preview::render(name, &account.email, &plan.preview);
        let routine = (matches!(&plan.verify, Verify::Draft(_)) && self.document_leases.is_empty())
            .then_some(WorkspaceScope::Drafts);
        let grant = self
            .authorize_access(routine, &account, notice, true)
            .await?;
        let state = self.authorized(&account, &grant.lease, name).await?;
        safe(&plan.preview, &state)?;
        let reader = Reader {
            turn: self,
            account: &account,
            grant: &grant.lease,
            access: state.access_token()?,
        };
        if let Some((draft, version)) = &plan.draft_version {
            let latest = mail::draft_version(&reader, draft).await?;
            if latest["id"] != *version {
                return Err(CHANGED);
            }
        }
        let mut output = self.commit_plan(name, *plan, &reader, &[]).await?;
        drop(grant);
        if let Some(resource) = retired_resource {
            self.references.retire(name, &resource, &selected_calendar);
        }
        if output.get("event_id").is_some() {
            output["calendar_id"] = json!(selected_calendar);
        }
        redact(&mut output, &current, &state);
        Ok(output)
    }

    async fn commit_plan(
        &self,
        name: &str,
        plan: Plan,
        reader: &Reader<'_, '_>,
        verified: &[String],
    ) -> Result<Value> {
        let account = reader.account;
        let lease = reader.grant;
        self.check(account, lease)?;
        if !self.permissions.google_writes() {
            return Err(SCOPE);
        }
        let vault = self.vault.as_ref().ok_or(STORE)?;
        let lock = vault.lock().map_err(|_| STORE)?;
        let mut durable: State = lock.load_value().map_err(|_| STORE)?;
        if durable.account()? != account || !permitted(name, durable.writes()) {
            return Err(DENIED);
        }
        if durable
            .receipt
            .as_ref()
            .is_some_and(|r| r.outcome.is_none())
        {
            return Err(UNCERTAIN);
        }
        let id = unique()?;
        durable.receipt = Some(Receipt {
            id: id.clone(),
            operation: name.into(),
            event_id: match &plan.verify {
                Verify::Event { id, .. } => Some(id.clone()),
                #[cfg(feature = "desktop")]
                Verify::Series { id, .. } => Some(id.clone()),
                _ => None,
            },
            outcome: None,
            verified: verified.to_vec(),
        });
        self.check(account, lease)?;
        lock.save_value(&durable).map_err(|_| STORE)?;
        // Leave the durable uncertain marker on crash, transport failure or failed commit.
        let result = if self.check(account, lease).is_err() {
            Err(DENIED)
        } else {
            self.transition.finish(plan.commit(reader)).await
        };
        let status = match &result {
            Ok(v) => v["outcome"].as_str().unwrap_or("accepted"),
            Err(f) if f.0 == UNCERTAIN.0 => "uncertain",
            Err(_) => "rejected",
        };
        if status != "uncertain" {
            durable.receipt.as_mut().ok_or(STORE)?.outcome = Some(status.into());
            if let Err(error) = lock.save_value(&durable) {
                eprintln!("[google] {name} receipt could not be finalized. {error}");
                return Err(UNCERTAIN);
            }
        }
        eprintln!("[google] {name} {status}. Check google status for the receipt.");
        #[cfg(feature = "desktop")]
        if name == timetable::OPERATION && self.check(account, lease).is_err() {
            return Err(UNCERTAIN);
        }
        self.check(account, lease)?;
        let mut output = result?;
        output["receipt"] = json!(id);
        Ok(output)
    }
}

impl Plan {
    async fn commit(self, reader: &Reader<'_, '_>) -> Result<Value> {
        let bytes = if self.body.is_null() {
            Vec::new()
        } else {
            self.body.to_string().into_bytes()
        };
        let reply = reader
            .turn
            .transport
            .send(self.endpoint, Some(reader.access), bytes)
            .await;
        if let Ok(r) = &reply
            && matches!(
                r.status,
                400 | 401 | 403 | 404 | 409 | 410 | 412 | 422 | 429
            )
        {
            return Err(r.workspace().err().unwrap_or(BAD_REPLY));
        }
        #[cfg(feature = "desktop")]
        if let Verify::Series { id, path } = &self.verify {
            if let Ok(response) = reply
                && let Ok(saved) = response.workspace()
                && saved["id"] == *id
                && let Ok(event) = reader.get(Endpoint::Events(path.clone())).await
                && timetable::matches_series(&event, &self.body)
            {
                return Ok(json!({"outcome":"created","event_id":id}));
            }
            return Err(UNCERTAIN);
        }
        if let Ok(response) = reply
            && let Some(verified) = self.verify.confirm(&response, &self.body)
        {
            return Ok(verified);
        }
        if let Verify::Event {
            id,
            path,
            create: true,
        } = self.verify
            && reader.turn.check(reader.account, reader.grant).is_ok()
            && let Ok(event) = reader.get(Endpoint::Events(path)).await
            && event["id"] == id
            && event["status"] == "confirmed"
            && events::matches_change(&event, &self.body)
        {
            return Ok(json!({"outcome":"created_reconciled","event_id":id}));
        }
        Err(UNCERTAIN)
    }
}

impl Verify {
    fn confirm(&self, r: &Reply, body: &Value) -> Option<Value> {
        if matches!(self, Self::Delete) {
            return (r.status == 204).then(|| json!({"outcome":"deleted"}));
        }
        let obj = r.workspace().ok()?;
        let id = obj["id"].as_str().filter(|id| gmail::message_id(id))?;
        match self {
            Self::Send => Some(
                json!({"outcome":"accepted_by_gmail_delivery_unconfirmed","message_id":id,"thread_id":obj["threadId"].as_str().filter(|s|gmail::message_id(s))}),
            ),
            Self::Draft(expected) if expected.as_ref().is_none_or(|v| v == id) => {
                let message = obj["message"]["id"]
                    .as_str()
                    .filter(|s| gmail::message_id(s))?;
                Some(json!({"outcome":"draft_saved_not_sent","draft_id":id,"message_id":message}))
            }
            Self::Event {
                id: expected,
                create,
                ..
            } if expected == id
                && obj["status"] == "confirmed"
                && events::matches_change(&obj, body) =>
            {
                Some(json!({"outcome":if *create{"created"}else{"updated"},"event_id":id}))
            }
            _ => None,
        }
    }
}
