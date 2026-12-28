//! A desktop-only, data-only timetable. No model tool can submit this operation.
use super::*;
use crate::automation::schedule::{parse_utc, utc};
use calendar::Instant;
use serde::Serialize;
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

const DAY: u64 = 86400;
const MAX_ROWS: usize = 20;
const INVALID_TERM: Fault = Fault(
    "term",
    "Choose an owned calendar, supported time zone, term dates up to 180 days apart, and a reminder from 0 to 1440 minutes.",
);
const INVALID_ROW: Fault = Fault(
    "class",
    "Check the highlighted classes. Each needs a subject, weekday, start and end time, and a confirmed week pattern.",
);
const OVERLAP: Fault = Fault(
    "overlap",
    "Two classes overlap. Correct their times or exclude a date before continuing.",
);

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Pattern {
    Weekly,
    Alternating,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Week {
    Every,
    A,
    B,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Class {
    subject: String,
    day: Option<u8>,
    start: String,
    end: String,
    room: Option<String>,
    week: Option<Week>,
    uncertain: bool,
    #[serde(default)]
    exclusions: Vec<String>,
    #[serde(default)]
    reminder: Option<u16>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Classes {
    classes: Vec<Class>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sheet {
    calendar: String,
    zone: String,
    start: String,
    end: String,
    pattern: Pattern,
    anchor: Option<String>,
    reminder: u16,
    classes: Vec<Class>,
}

pub(crate) fn extract(raw: &str) -> Result<Value> {
    if raw.len() > 16_384 {
        return Err(INVALID_ROW);
    }
    let mut data: Classes = serde_json::from_str(raw).map_err(|_| INVALID_ROW)?;
    if !(1..=MAX_ROWS).contains(&data.classes.len()) {
        return Err(INVALID_ROW);
    }
    for class in &mut data.classes {
        clean(&class.subject, 120, false)?;
        clean(class.room.as_deref().unwrap_or(""), 100, false)?;
        if !class.exclusions.is_empty()
            || class.reminder.is_some()
            || class.day.is_some_and(|d| !(1..=7).contains(&d))
        {
            return Err(INVALID_ROW);
        }
        for time in [&class.start, &class.end] {
            if !time.is_empty() {
                clock(time)?;
            }
        }
        class.uncertain |= class.subject.trim().is_empty()
            || class.day.is_none()
            || class.start.is_empty()
            || class.end.is_empty()
            || class.week.is_none()
            || class.end <= class.start;
    }
    Ok(json!(data.classes))
}

fn date(text: &str) -> Result<u64> {
    if text.len() != 10 || !text.is_ascii() {
        return Err(INVALID_TERM);
    }
    let seconds = parse_utc(&format!("{text}T00:00:00Z")).map_err(|_| INVALID_TERM)?;
    if !(2020..=2100).contains(&text[..4].parse::<u16>().unwrap_or(0)) {
        return Err(INVALID_TERM);
    }
    Ok(seconds)
}

fn clock(text: &str) -> Result<u64> {
    if text.len() != 5 || !text.is_ascii() {
        return Err(INVALID_ROW);
    }
    let seconds = parse_utc(&format!("2027-01-01T{text}:00Z")).map_err(|_| INVALID_ROW)?;
    Ok(seconds % DAY)
}

fn weekday(time: u64) -> u8 {
    ((time / DAY + 3) % 7 + 1) as u8
}

struct Occurrence {
    date: String,
    start: Instant,
    end: Instant,
}

struct Row {
    times: Vec<Occurrence>,
    reminder_at: String,
    body: Value,
}

struct Schedule {
    rows: Vec<Row>,
    start: u64,
    end: u64,
}

impl Sheet {
    fn plan(&self) -> Result<Schedule> {
        if !(1..=MAX_ROWS).contains(&self.classes.len())
            || self.reminder > 1440
            || self.calendar.is_empty()
        {
            return Err(INVALID_TERM);
        }
        events::target(&json!({"calendar_id":self.calendar})).map_err(|_| INVALID_TERM)?;
        let start = date(&self.start)?;
        let end = date(&self.end)?;
        if end < start || end - start > 180 * DAY {
            return Err(INVALID_TERM);
        }
        let anchor = if self.pattern == Pattern::Alternating {
            let value = date(self.anchor.as_deref().ok_or(INVALID_TERM)?)?;
            if weekday(value) != 1 || value.abs_diff(start) > 366 * DAY {
                return Err(Fault("anchor", "Choose the Monday that starts Week A."));
            }
            value
        } else {
            start
        };
        let zone = zone::rules(&self.zone)?;
        let mut rows: Vec<Row> = vec![];
        for class in &self.classes {
            let day = class
                .day
                .filter(|d| (1..=7).contains(d))
                .ok_or(INVALID_ROW)?;
            let week = class.week.ok_or(INVALID_ROW)?;
            if class.uncertain
                || class.subject.trim().is_empty()
                || clock(&class.start)? >= clock(&class.end)?
                || (self.pattern == Pattern::Weekly && week != Week::Every)
                || class.exclusions.len() > 26
            {
                return Err(INVALID_ROW);
            }
            clean(&class.subject, 120, false)?;
            clean(class.room.as_deref().unwrap_or(""), 100, false)?;
            let reminder = class.reminder.unwrap_or(self.reminder);
            if reminder > 1440 {
                return Err(INVALID_ROW);
            }
            let mut excluded: BTreeSet<_> = class
                .exclusions
                .iter()
                .map(|d| date(d))
                .collect::<Result<_>>()?;
            if excluded.len() != class.exclusions.len() {
                return Err(INVALID_ROW);
            }
            let interval = if week == Week::Every { 1 } else { 2 };
            let mut times: Vec<Occurrence> = vec![];
            let mut skipped = Vec::new();
            let mut count = 0;
            for tick in (start..=end).step_by(DAY as usize) {
                if weekday(tick) != day {
                    continue;
                }
                let a = (tick as i64 - anchor as i64)
                    .div_euclid(7 * DAY as i64)
                    .rem_euclid(2)
                    == 0;
                if (week == Week::A && !a) || (week == Week::B && a) {
                    continue;
                }
                let date = utc(tick)[..10].to_owned();
                if excluded.remove(&tick) {
                    if !times.is_empty() {
                        skipped.push(format!(
                            "{}T{}00",
                            date.replace('-', ""),
                            class.start.replace(':', "")
                        ));
                        count += 1;
                    }
                    continue;
                }
                count += 1;
                let time = |s: &str| {
                    zone::resolve(&format!("{date}T{s}:00"), &zone)
                        .and_then(|t| Instant::parse(&t).ok_or(INVALID_ROW))
                };
                let from = time(&class.start)?;
                let to = time(&class.end)?;
                if from >= to
                    || rows
                        .iter()
                        .flat_map(|r| &r.times)
                        .any(|other| from < other.end && other.start < to)
                {
                    return Err(OVERLAP);
                }
                times.push(Occurrence {
                    date,
                    start: from,
                    end: to,
                });
            }
            if !excluded.is_empty() {
                return Err(Fault(
                    "exclusion",
                    "Exclude only dates when this class meets during the term.",
                ));
            }
            let first = times.first().ok_or(Fault(
                "empty",
                "This class has no remaining meetings in the term.",
            ))?;
            let reminder_at = first.start.before_minutes(reminder)?.in_zone(&zone)?;
            let mut body = json!({
                "summary":class.subject.trim(),"visibility":"private",
                "start":{"dateTime":first.start.in_zone(&zone)?,"timeZone":self.zone},
                "end":{"dateTime":first.end.in_zone(&zone)?,"timeZone":self.zone},
                "reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":reminder}]},
                "extendedProperties":{"private":{"jarvisTimetable":"1"}}
            });
            if let Some(room) = class.room.as_deref().filter(|s| !s.trim().is_empty()) {
                body["location"] = json!(room.trim());
            }
            if times.len() > 1 {
                let mut rules = vec![format!(
                    "RRULE:FREQ=WEEKLY;INTERVAL={interval};COUNT={count}"
                )];
                if !skipped.is_empty() {
                    rules.push(format!("EXDATE;TZID={}:{}", self.zone, skipped.join(",")));
                }
                body["recurrence"] = json!(rules);
            }
            rows.push(Row {
                times,
                body,
                reminder_at: reminder_at[11..16].to_owned(),
            });
        }
        Ok(Schedule { rows, start, end })
    }

    pub(crate) fn preview(&self) -> Result<Value> {
        let plan = self.plan()?;
        let rows:Vec<_>=plan.rows.iter().map(|row|json!({
            "count":row.times.len(),"first":row.times[0].date,"last":row.times.last().unwrap().date,
            "reminder_at":row.reminder_at
        })).collect();
        Ok(json!({"rows":rows,"count":plan.rows.iter().map(|r|r.times.len()).sum::<usize>()}))
    }
}

pub(super) const OPERATION: &str = "calendar_create_timetable";
const COVERAGE: Fault = Fault(
    "calendar_coverage",
    "Calendar coverage is incomplete or this calendar is not owned by your account. Nothing was sent for creation.",
);

fn calendar_path(calendar: &str) -> String {
    let id = form(&[("", calendar)]);
    format!("/calendar/v3/calendars/{}/events", &id[1..])
}

fn endpoint_time(
    value: &Value,
    rules: &windows_sys::Win32::System::Time::DYNAMIC_TIME_ZONE_INFORMATION,
) -> Result<Instant> {
    if let Some(date) = value["date"].as_str() {
        let text = zone::resolve(&format!("{date}T00:00:00"), rules)?;
        return Instant::parse(&text).ok_or(BAD_REPLY);
    }
    calendar::instant(&value["dateTime"])
}

#[derive(Default, PartialEq)]
struct Checks {
    skipped: Vec<Option<String>>,
    revisions: BTreeSet<String>,
}

fn classify(schedule: &Schedule, items: &[Value], zone: &str) -> Result<Checks> {
    let rules = zone::rules(zone)?;
    let mut checks = Checks {
        skipped: vec![None; schedule.rows.len()],
        ..Default::default()
    };
    for item in items {
        if item["status"] == "cancelled" {
            continue;
        }
        if !matches!(item["status"].as_str(), Some("confirmed" | "tentative")) {
            return Err(COVERAGE);
        }
        let start = endpoint_time(&item["start"], &rules)?;
        let end = endpoint_time(&item["end"], &rules)?;
        if start >= end {
            return Err(COVERAGE);
        }
        let title = item["summary"].as_str().unwrap_or_default().trim();
        let tagged = item["extendedProperties"]["private"]["jarvisTimetable"] == "1";
        let mut exact = false;
        for (i, row) in schedule.rows.iter().enumerate() {
            let same = row.body["summary"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(title));
            let mut overlap = None;
            for t in &row.times {
                if start == t.start && end == t.end && same {
                    if item["location"].as_str().unwrap_or_default()
                        == row.body["location"].as_str().unwrap_or_default()
                        && item["reminders"] == row.body["reminders"]
                    {
                        exact = true;
                        overlap = Some(format!("Already exists on {}", t.date));
                    } else {
                        overlap = Some(format!("Different room or reminder on {}", t.date));
                    }
                    break;
                }
                if start < t.end && t.start < end && item["transparency"] != "transparent" {
                    overlap = Some(format!("Overlaps a calendar event on {}", t.date));
                    break;
                }
            }
            if let Some(reason) = overlap {
                let entry = checks.skipped[i].get_or_insert_with(String::new);
                if !entry.contains(&reason) {
                    if !entry.is_empty() {
                        entry.push_str("; ");
                    }
                    entry.push_str(&reason);
                }
            }
        }
        if tagged && !exact {
            let date = start.in_zone(&rules)?;
            let subject = clip(title, 120);
            if clean(&subject, 120, false).is_ok() {
                checks.revisions.insert(format!(
                    "Existing series differs from the proposed schedule: {subject} on {} at {}–{}",
                    &date[..10],
                    &date[11..16],
                    &end.in_zone(&rules)?[11..16]
                ));
            }
        }
    }
    Ok(checks)
}

impl Schedule {
    async fn check(&self, reader: &Reader<'_, '_>, sheet: &Sheet) -> Result<Checks> {
        let rules = zone::rules(&sheet.zone)?;
        let bound = |day: u64| zone::resolve(&utc(day)[..19], &rules);
        let start = bound(self.start)?;
        let end = bound(self.end + DAY)?;
        let path = calendar_path(&sheet.calendar);
        let mut items = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..8 {
            let mut fields = vec![
                ("timeMin", start.as_str()),
                ("timeMax", end.as_str()),
                ("timeZone", sheet.zone.as_str()),
                ("singleEvents", "true"),
                ("showDeleted", "false"),
                ("maxResults", "200"),
                (
                    "fields",
                    "accessRole,nextPageToken,items(id,status,summary,start,end,location,transparency,reminders,extendedProperties)",
                ),
            ];
            if let Some(cursor) = &next {
                fields.push(("pageToken", cursor));
            }
            let page = reader
                .get(Endpoint::Events(parameters(&path, &fields)))
                .await?;
            if page["accessRole"] != "owner" {
                return Err(COVERAGE);
            }
            let batch = page["items"]
                .as_array()
                .filter(|v| v.len() <= 200)
                .ok_or(COVERAGE)?;
            items.extend_from_slice(batch);
            if page["nextPageToken"].is_null() {
                return classify(self, &items, &sheet.zone);
            }
            let token = page["nextPageToken"]
                .as_str()
                .filter(|s| ascii_field(s, 2048))
                .ok_or(COVERAGE)?;
            next = Some(token.to_owned());
        }
        Err(COVERAGE)
    }
}

pub(super) fn matches_series(event: &Value, body: &Value) -> bool {
    event["status"] == "confirmed"
        && event["id"] == body["id"]
        && event["attendeesOmitted"] != true
        && (event["attendees"].is_null()
            || event["attendees"].as_array().is_some_and(Vec::is_empty))
        && event["start"]["timeZone"] == body["start"]["timeZone"]
        && event["end"]["timeZone"] == body["end"]["timeZone"]
        && event["location"].as_str().unwrap_or_default()
            == body["location"].as_str().unwrap_or_default()
        && events::matches_change(event, body)
}

impl Sheet {
    pub(crate) async fn run(&self, turn: &mut Turn<'_>, save: bool) -> Result<Value> {
        use std::fmt::Write;
        let mut schedule = self.plan()?;
        let vault = turn.vault.as_ref().ok_or(STORE)?;
        let state: State = vault.load_value().map_err(|_| STORE)?;
        let account = state.account()?.clone();
        turn.check_binding(&account)?;
        if save && (!turn.permissions.google_writes() || !state.writes().calendar) {
            return Err(SCOPE);
        }
        if save && state.receipt.as_ref().is_some_and(|r| r.outcome.is_none()) {
            return Err(UNCERTAIN);
        }
        for row in &schedule.rows {
            safe(&row.body, &state)?;
        }
        let notice = format!(
            "Check Google Calendar {} for {} from {} to {}. Read events locally for conflicts and duplicates. No event changes or transfer of Calendar entries to ChatGPT.",
            self.calendar, account.email, self.start, self.end
        );
        let grant = turn
            .authorize_access(Some(WorkspaceScope::Calendar), &account, notice, false)
            .await?;
        turn.check(&account, &grant.lease)?;
        let state = {
            let lock = vault.lock().map_err(|_| STORE)?;
            let mut current: State = lock.load_value().map_err(|_| STORE)?;
            turn.check(&account, &grant.lease)?;
            turn.transition
                .finish(current.access(&lock, &turn.transport, &account))
                .await?;
            current
        };
        let reader = Reader {
            turn,
            account: &account,
            grant: &grant.lease,
            access: state.access_token()?,
        };
        let checks = schedule.check(&reader, self).await?;
        turn.check(&account, &grant.lease)?;
        if checks
            .revisions
            .iter()
            .any(|change| state.contains_credential(change))
        {
            return Err(PRIVATE);
        }
        drop(grant);
        turn.account = Some(account.clone());
        let mut report = json!({"created":[],"skipped":[],"failed":[],"uncertain":[],"revisions":checks.revisions,"account":account.email});
        let mut proposed = Vec::new();
        let mut preview = format!(
            "Timetable · {}\nCalendar: {}\nTerm: {} to {} inclusive · {}\nPrivate events. No attendees or invitations. Existing events stay intact.\n",
            account.email, self.calendar, self.start, self.end, self.zone
        );
        if let Some(anchor) = self
            .anchor
            .as_ref()
            .filter(|_| self.pattern == Pattern::Alternating)
        {
            let _ = writeln!(preview, "Week A starts {anchor}");
        }
        for (index, row) in schedule.rows.iter_mut().enumerate() {
            let class = &self.classes[index];
            let label = format!(
                "{} · {} {}–{} · Room {} · {} · {} meetings · popup {} min before ({})",
                class.subject,
                ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][class.day.unwrap() as usize - 1],
                class.start,
                class.end,
                class.room.as_deref().unwrap_or("unspecified"),
                match class.week.unwrap() {
                    Week::Every => "weekly",
                    Week::A => "Week A",
                    Week::B => "Week B",
                },
                row.times.len(),
                class.reminder.unwrap_or(self.reminder),
                row.reminder_at
            );
            let _ = writeln!(
                preview,
                "\n{label}\nFirst: {} · Last: {} · Exclusions: {}",
                row.times[0].date,
                row.times.last().unwrap().date,
                if class.exclusions.is_empty() {
                    "none".into()
                } else {
                    class.exclusions.join(", ")
                }
            );
            if let Some(reason) = &checks.skipped[index] {
                let _ = writeln!(preview, "Skip: {reason}");
                report["skipped"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(format!("{label} — {reason}")));
            } else {
                let id = unique()?;
                row.body["id"] = json!(id);
                let _ = writeln!(preview, "Create");
                let _ = writeln!(preview, "Event ID: {id}");
                proposed.push((index, label, id));
            }
        }
        for change in &checks.revisions {
            let _ = writeln!(preview, "{change}");
        }
        let count: usize = proposed
            .iter()
            .map(|(i, _, _)| schedule.rows[*i].times.len())
            .sum();
        let _ = writeln!(
            preview,
            "\nCreate {} classes covering {count} occurrences. Approve this batch only.",
            proposed.len()
        );
        if preview.len() > 16_000 || state.contains_credential(&preview) {
            return Err(PRIVATE);
        }
        report["preview"] = json!(preview);
        // Preserve the checked row order. Subjects need not be unique.
        report["row_findings"] = json!(checks.skipped);
        report["planned"] = json!(proposed.len());
        report["occurrences"] = json!(count);
        if !save || proposed.is_empty() {
            return Ok(report);
        }
        let approval = turn.authorize_access(None, &account, preview, true).await?;
        let state = turn
            .authorized(&account, &approval.lease, OPERATION)
            .await?;
        let reader = Reader {
            turn,
            account: &account,
            grant: &approval.lease,
            access: state.access_token()?,
        };
        if schedule.check(&reader, self).await? != checks {
            return Err(CHANGED);
        }
        let base = calendar_path(&self.calendar);
        let mut verified = Vec::new();
        let mut halted = false;
        for (index, label, id) in proposed {
            if halted {
                report["skipped"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(format!("{label} — not attempted")));
                continue;
            }
            if !verified.is_empty() {
                let unchanged = schedule.check(&reader, self).await.is_ok_and(|fresh| {
                    fresh.revisions == checks.revisions && fresh.skipped[index].is_none()
                });
                if !unchanged {
                    halted = true;
                    report["skipped"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(format!(
                            "{label} — calendar or permission changed; not attempted"
                        )));
                    continue;
                }
            }
            let row = &schedule.rows[index];
            let plan = Plan {
                preview: Value::Null,
                endpoint: Endpoint::EventWrite(
                    Method::Post,
                    format!("{base}?sendUpdates=none"),
                    None,
                ),
                body: row.body.clone(),
                verify: Verify::Series {
                    path: format!("{base}/{id}"),
                    id: id.clone(),
                },
                draft_version: None,
            };
            let result = turn.commit_plan(OPERATION, plan, &reader, &verified).await;
            match result {
                Ok(_) => {
                    verified.push(id);
                    report["created"].as_array_mut().unwrap().push(json!(label));
                }
                Err(fault) => {
                    halted = true;
                    let outcome =
                        if fault.0 == UNCERTAIN.0 || (fault.0 == DENIED.0 && !turn.recheck()) {
                            "uncertain"
                        } else {
                            "failed"
                        };
                    report[outcome]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(format!("{label} — {}", fault.1)));
                }
            }
        }
        Ok(report)
    }
}
