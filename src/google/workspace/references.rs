//! Short-lived typed pointers. Never serialize this state into ordinary history.
use super::*;
use std::time::Instant;

const STALE: Fault = Fault(
    "google_reference_unavailable",
    "This reference is stale, ambiguous, or for another resource. Ask for clarification or repeat the authorized lookup.",
);
const TTL: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(crate) struct References {
    connection: String,
    epoch: u64,
    entries: Vec<Entry>,
    last_change: Option<String>,
}

struct Entry {
    handle: String,
    issued: Instant,
    target: Target,
}

#[derive(PartialEq)]
enum Target {
    Mail(String),
    Draft(String),
    Event(String, String),
    Slot {
        calendar: String,
        zone: String,
        start: String,
        end: String,
    },
}

impl References {
    pub(super) fn retire(&mut self, name: &str, resource: &str, calendar: &str) {
        let target = match name {
            "gmail_delete_draft" | "gmail_send_draft" => Target::Draft(resource.into()),
            "calendar_delete_event" => Target::Event(calendar.into(), resource.into()),
            _ => return,
        };
        if let Some(index) = self.entries.iter().position(|entry| entry.target == target) {
            let entry = self.entries.remove(index);
            if self.last_change.as_ref() == Some(&entry.handle) {
                self.last_change = None;
            }
        }
    }

    fn add(&mut self, row: &mut Value, target: Target, annotate: bool) {
        if let Some(entry) = self.entries.iter().find(|entry| entry.target == target) {
            if annotate {
                row["reference"] = json!(entry.handle);
            }
            return;
        }
        if self.entries.len() >= 32 {
            if !annotate {
                return;
            }
            if let Some(index) = self
                .entries
                .iter()
                .position(|entry| self.last_change.as_ref() != Some(&entry.handle))
            {
                self.entries.remove(index);
            }
        }
        let Ok(bytes) = crate::chatgpt::crypto::random::<6>() else {
            return;
        };
        let kind = match &target {
            Target::Mail(_) => "mail",
            Target::Draft(_) => "draft",
            Target::Event(..) => "event",
            Target::Slot { .. } => "slot",
        };
        let suffix = u64::from_be_bytes([
            0, 0, bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5],
        ]);
        let handle = format!("@{kind}-{suffix:012x}");
        if annotate {
            row["reference"] = json!(handle);
        }
        self.entries.push(Entry {
            handle,
            issued: Instant::now(),
            target,
        });
    }

    fn get(&self, handle: &str) -> Result<&Target> {
        self.entries
            .iter()
            .find(|e| e.handle == handle && e.issued.elapsed() < TTL)
            .map(|e| &e.target)
            .ok_or(STALE)
    }

    fn bind_calendar(args: &mut Value, calendar: &str) -> Result<()> {
        if !args["calendar_id"].is_null() && args["calendar_id"] != calendar {
            return Err(STALE);
        }
        args["calendar_id"] = json!(calendar);
        Ok(())
    }

    // A model can select an observed resource or one named by the user. A string in
    // a body, event description or website is never itself a provider-issued ID.
    pub(super) fn validate_targets(&self, user: &str, args: &Value) -> Result<()> {
        for key in ["message_id", "draft_id", "event_id"] {
            let Some(id) = args[key].as_str() else {
                continue;
            };
            if id.starts_with('@') {
                continue;
            } // resolve() enforces type, clock and calendar.
            let calendar = args["calendar_id"].as_str().unwrap_or("primary");
            let observed = self.entries.iter().any(|entry| {
                entry.issued.elapsed() < TTL
                    && match (&entry.target, key) {
                        (Target::Mail(v), "message_id") | (Target::Draft(v), "draft_id") => v == id,
                        (Target::Event(c, v), "event_id") => c == calendar && v == id,
                        _ => false,
                    }
            });
            if !observed
                && !user
                    .split(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c))
                    .any(|word| word == id)
            {
                return Err(STALE);
            }
        }
        Ok(())
    }

    pub(super) fn resolve(&self, name: &str, args: &mut Value) -> Result<()> {
        for key in ["message_id", "draft_id", "event_id"] {
            let Some(handle) = args[key].as_str().filter(|s| s.starts_with('@')) else {
                continue;
            };
            let id = match (key, self.get(handle)?) {
                ("message_id", Target::Mail(id)) | ("draft_id", Target::Draft(id)) => id,
                ("event_id", Target::Event(calendar, id)) => {
                    Self::bind_calendar(args, calendar)?;
                    id
                }
                _ => return Err(STALE),
            };
            args[key] = json!(id);
        }
        if let Some(handle) = args["start_time"].as_str().filter(|s| s.starts_with('@')) {
            if args["end_time"] != handle
                || !matches!(
                    name,
                    CALENDAR_BUSY | "calendar_create_event" | "calendar_update_event"
                )
            {
                return Err(STALE);
            }
            let Target::Slot {
                calendar,
                zone,
                start,
                end,
            } = self.get(handle)?
            else {
                return Err(STALE);
            };
            Self::bind_calendar(args, calendar)?;
            if !args["time_zone"].is_null() && args["time_zone"] != zone.as_str() {
                return Err(STALE);
            }
            args["time_zone"] = json!(zone);
            args["start_time"] = json!(start);
            args["end_time"] = json!(end);
        }
        Ok(())
    }

    fn capture(&mut self, name: &str, output: &mut Value, annotate: bool) {
        let calendar = output["calendar_id"]
            .as_str()
            .unwrap_or("primary")
            .to_owned();
        let zone = output["time_zone"].as_str().unwrap_or_default().to_owned();
        let mut capture = |row: &mut Value| {
            let target = if let Some(id) = row["draft_id"].as_str().filter(|s| gmail::message_id(s))
            {
                Target::Draft(id.to_owned())
            } else if let Some(id) = row["event_id"].as_str().filter(|s| gmail::message_id(s)) {
                Target::Event(calendar.clone(), id.to_owned())
            } else if let Some(id) = row["message_id"].as_str().filter(|s| gmail::message_id(s)) {
                Target::Mail(id.to_owned())
            } else if let (Some(start), Some(end)) =
                (row["start_time"].as_str(), row["end_time"].as_str())
            {
                Target::Slot {
                    calendar: calendar.clone(),
                    zone: zone.clone(),
                    start: start.to_owned(),
                    end: end.to_owned(),
                }
            } else {
                return;
            };
            self.add(row, target, annotate);
        };
        match name {
            GMAIL_SEARCH | CALENDAR_LIST | CALENDAR_SLOTS | "gmail_list_drafts" => {
                for key in ["messages", "events", "slots", "drafts"] {
                    if let Some(rows) = output.get_mut(key).and_then(Value::as_array_mut) {
                        rows.iter_mut().for_each(&mut capture);
                    }
                }
            }
            _ => capture(output),
        }
    }
}

impl Turn<'_> {
    // No access token, subject, email address, body or event description crosses turns.
    pub(crate) fn resume(&mut self, mut previous: References, instructions: &mut String) {
        previous
            .entries
            .retain(|entry| entry.issued.elapsed() < TTL);
        if previous.entries.is_empty() || previous.epoch != self.epoch || !self.recheck() {
            return;
        }
        let Some(state) = self
            .vault
            .as_ref()
            .and_then(|v| v.load_value::<State>().ok())
        else {
            return;
        };
        let Ok(account) = state.account() else { return };
        if account.connection_id != previous.connection {
            return;
        }
        self.account = Some(account.clone());
        instructions.push_str("\nPrevious references in answer order. Resolve only if intended, then refresh via approved tools:");
        for entry in &previous.entries {
            instructions.push(' ');
            instructions.push_str(&entry.handle);
        }
        if let Some(handle) = previous
            .last_change
            .as_ref()
            .filter(|handle| previous.get(handle).is_ok())
        {
            instructions.push_str("\nMost recent confirmed Workspace change: ");
            instructions.push_str(handle);
            if handle.starts_with("@draft-") {
                instructions.push_str(". For wording changes, read this draft by its handle, then use gmail_revise_draft on the same draft. Preserve recipients, subject and threading.");
            } else {
                instructions.push_str(". Read this event by its handle before inferring its date or duration for a move.");
            }
        }
        let mut slots: Vec<_> = previous
            .entries
            .iter()
            .filter_map(|entry| {
                if let Target::Slot { start, .. } = &entry.target {
                    Some((calendar::Instant::parse(start)?, entry.handle.as_str()))
                } else {
                    None
                }
            })
            .collect();
        if slots.len() > 1 {
            slots.sort_unstable();
            instructions.push_str(" Slots earliest first:");
            for (_, handle) in slots {
                instructions.push(' ');
                instructions.push_str(handle);
            }
        }
        self.references = previous;
    }

    pub(super) fn capture(&mut self, name: &str, output: &mut Value) {
        if self.account.is_none() || (!self.followups && self.direct_user.is_none()) {
            return;
        }
        // Reserve 64 bytes per reference, at most ten per response.
        let annotate = self.followups && output.to_string().len() + 704 <= self.limit;
        let change = self.followups
            && output["receipt"].is_string()
            && matches!(
                output["outcome"].as_str(),
                Some("draft_saved_not_sent" | "created" | "created_reconciled" | "updated")
            );
        self.references.capture(name, output, annotate || change);
        if change && let Some(handle) = output["reference"].as_str() {
            self.confirmed_reference = Some(handle.to_owned());
            self.references.last_change = Some(handle.to_owned());
        }
    }

    pub(crate) fn publish_write_reference(&self, answer: &mut String) {
        if let Some(handle) = self
            .confirmed_reference
            .as_deref()
            .filter(|handle| !answer.contains(handle))
        {
            answer.push_str(if handle.starts_with("@draft-") {
                "\n\nSaved draft "
            } else {
                "\n\nUpdated Calendar reference "
            });
            answer.push_str(handle);
        }
    }

    pub(crate) fn finish_references(mut self, answer: &str) -> References {
        if !self.followups {
            return References::default();
        }
        let Some(account) = self.account else {
            return References::default();
        };
        let mut refs = std::mem::take(&mut self.references);
        refs.epoch = self.epoch;
        refs.connection = account.connection_id;
        // Only display order is useful for "the second email". Omit unmentioned results.
        refs.entries.retain(|entry| {
            (answer.contains(&entry.handle) || refs.last_change.as_ref() == Some(&entry.handle))
                && entry.issued.elapsed() < TTL
        });
        refs.entries
            .sort_by_key(|entry| answer.find(&entry.handle).unwrap_or(usize::MAX));
        if let Some(index) = refs
            .entries
            .iter()
            .position(|entry| refs.last_change.as_ref() == Some(&entry.handle))
            && index >= 16
        {
            let pinned = refs.entries.remove(index);
            refs.entries.truncate(15);
            refs.entries.push(pinned);
        } else {
            refs.entries.truncate(16);
        }
        refs
    }

    pub(crate) fn keep_previous_references(self) -> References {
        self.references
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_references_are_typed_expire_and_pin_calendar() {
        let mut refs = References::default();
        let mut row = json!({});
        refs.add(
            &mut row,
            Target::Event("work".into(), "event1".into()),
            true,
        );
        let mut wrong = json!({"message_id":row["reference"]});
        assert_eq!(refs.resolve(GMAIL_READ, &mut wrong).unwrap_err().0, STALE.0);
        let mut other = json!({"calendar_id":"primary","event_id":row["reference"]});
        assert!(refs.resolve("calendar_delete_event", &mut other).is_err());
        let mut exact = json!({"event_id":row["reference"]});
        refs.resolve("calendar_update_event", &mut exact).unwrap();
        assert_eq!(exact, json!({"calendar_id":"work","event_id":"event1"}));
        assert!(
            refs.validate_targets("move it", &json!({"event_id":"injected"}))
                .is_err()
        );
        assert!(
            refs.validate_targets(
                "move it",
                &json!({"calendar_id":"work","event_id":"event1"})
            )
            .is_ok()
        );
        refs.entries[0].issued -= TTL;
        assert!(refs.get(row["reference"].as_str().unwrap()).is_err());
        assert!(refs.get("@event-unknown").is_err());
    }
}
