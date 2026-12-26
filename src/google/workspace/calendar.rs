use super::{
    BAD_REPLY, Batch, Endpoint, Fault, INVALID, Reader, Result, ascii_field, field, form,
    page_size, page_token, parameters, parse,
};
mod slots;
use crate::automation::schedule;
use serde::Deserialize;
use serde_json::{Value, json};
pub(super) use slots::{Slots, display};

const MAX_SPAN: u64 = 31 * 24 * 60 * 60;
const MAX_INTERVALS: usize = 100;
const EVENT_FIELDS: &str = "nextPageToken,timeZone,items(id,summary,start,end,location,status,recurringEventId,transparency)";

#[derive(Deserialize)]
struct Bounds {
    start_time: String,
    end_time: String,
    calendar_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    start_time: String,
    end_time: String,
    calendar_id: Option<String>,
    max_results: Option<usize>,
    page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BusyArgs {
    start_time: String,
    end_time: String,
    calendar_id: Option<String>,
    time_zone: Option<String>,
}

pub(super) struct List {
    pub(super) window: Window,
    pub(super) max: usize,
    pub(super) page: Option<String>,
}

impl List {
    pub(super) fn new(args: Value, zone: Option<&str>) -> Result<Self> {
        let args: ListArgs = parse(args)?;
        Ok(Self {
            window: Window::bounds(
                Bounds {
                    start_time: args.start_time,
                    end_time: args.end_time,
                    calendar_id: args.calendar_id,
                },
                zone,
            )?,
            max: page_size(args.max_results)?,
            page: page_token(args.page_token)?,
        })
    }

    pub(super) fn scope(&self) -> String {
        format!("calendar:{}:{}", self.max, self.window.label())
    }

    pub(super) async fn run(&self, reader: &Reader<'_, '_>, cursor: Option<&str>) -> Result<Batch> {
        let calendar = form(&[("", &self.window.calendar)]);
        let path = format!("/calendar/v3/calendars/{}/events", &calendar[1..]);
        let max = self.max.to_string();
        let mut fields = vec![
            ("timeMin", self.window.start_arg.as_str()),
            ("timeMax", &self.window.end_arg),
            ("maxResults", &max),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("showDeleted", "false"),
            ("fields", EVENT_FIELDS),
        ];
        if let Some(zone) = &self.window.zone {
            fields.push(("timeZone", zone));
        }
        if let Some(cursor) = cursor {
            fields.push(("pageToken", cursor));
        }
        let response = reader
            .get(Endpoint::Events(parameters(&path, &fields)))
            .await?;
        let events = match response.get("items") {
            Some(items) => items
                .as_array()
                .filter(|items| items.len() <= self.max)
                .ok_or(BAD_REPLY)?
                .iter()
                .map(event)
                .collect::<Result<Vec<_>>>()?,
            None if response.get("timeZone").and_then(Value::as_str).is_some() => Vec::new(),
            None => return Err(BAD_REPLY),
        };
        Batch::new(json!({
            "calendar_id":self.window.calendar, "time_zone":field(&response["timeZone"],100).or_else(|| self.window.zone.clone()),
            "events":events,
        })).page(self.scope(), &response["nextPageToken"])
    }
}

pub(super) struct Window {
    calendar: String,
    start_arg: String,
    end_arg: String,
    start: Instant,
    end: Instant,
    zone: Option<String>,
}

impl Window {
    pub(super) fn new(args: Value, zone: Option<&str>) -> Result<Self> {
        let args: BusyArgs = parse(args)?;
        Self::bounds(
            Bounds {
                start_time: args.start_time,
                end_time: args.end_time,
                calendar_id: args.calendar_id,
            },
            args.time_zone.as_deref().or(zone),
        )
    }

    fn bounds(mut args: Bounds, zone: Option<&str>) -> Result<Self> {
        if args.start_time.len() == 19 || args.end_time.len() == 19 {
            let rules = super::zone::rules(zone.ok_or(super::zone::ZONE)?)?;
            for text in [&mut args.start_time, &mut args.end_time] {
                if text.len() == 19 {
                    *text = super::zone::resolve(text, &rules)?;
                }
            }
        }
        let start = Instant::parse(&args.start_time).ok_or(INVALID)?;
        let end = Instant::parse(&args.end_time).ok_or(INVALID)?;
        let calendar = args.calendar_id.unwrap_or_else(|| "primary".into());
        if start >= end
            || end.seconds - start.seconds > MAX_SPAN
            || (end.seconds - start.seconds == MAX_SPAN && end.nanos > start.nanos)
            || start.nanos != 0
            || end.nanos != 0
            || !ascii_field(&calendar, 254)
            || !calendar
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".@-+_#".contains(&byte))
            || calendar.bytes().all(|byte| byte == b'.')
        {
            return Err(INVALID);
        }
        if zone.is_some_and(|zone| !valid_zone(zone)) {
            return Err(Fault(
                "google_timezone",
                "Set [google].time_zone to an IANA timezone such as America/Toronto, or omit it.",
            ));
        }
        Ok(Self {
            calendar,
            start_arg: args.start_time,
            end_arg: args.end_time,
            start,
            end,
            zone: zone.map(str::to_owned),
        })
    }

    pub(super) fn label(&self) -> String {
        format!(
            "calendar {} from {} to {}{}",
            self.calendar,
            self.start_arg,
            self.end_arg,
            self.zone
                .as_ref()
                .map_or_else(String::new, |zone| format!(" (display zone {zone})"))
        )
    }

    pub(super) fn busy_scope(&self) -> String {
        format!(
            "busy:{}:{}:{}:{:?}",
            self.calendar,
            self.start.utc(),
            self.end.utc(),
            self.zone
        )
    }

    pub(super) async fn checked_busy(
        &self,
        reader: &Reader<'_, '_>,
    ) -> Result<Vec<(Instant, Instant)>> {
        let mut body = json!({
            "timeMin":self.start_arg,"timeMax":self.end_arg,"items":[{"id":self.calendar}],
            "calendarExpansionMax":1
        });
        if let Some(zone) = &self.zone {
            body["timeZone"] = json!(zone);
        }
        let output = reader
            .request(Endpoint::FreeBusy, body.to_string().into_bytes())
            .await?;
        self.busy(&output, &reader.account.email)
    }

    fn busy(&self, response: &Value, account: &str) -> Result<Vec<(Instant, Instant)>> {
        let calendars = response["calendars"]
            .as_object()
            .filter(|items| items.len() == 1)
            .ok_or(BAD_REPLY)?;
        let calendar = calendars
            .get(&self.calendar)
            .or_else(|| {
                if self.calendar == "primary" {
                    calendars.get(account)
                } else {
                    None
                }
            })
            .ok_or(BAD_REPLY)?;
        if !calendar["errors"].is_null()
            && calendar["errors"]
                .as_array()
                .is_none_or(|errors| !errors.is_empty())
        {
            return Err(Fault(
                "google_calendar_access",
                "Google could not determine availability for the selected calendar.",
            ));
        }
        if instant(&response["timeMin"]).ok() != Some(self.start)
            || instant(&response["timeMax"]).ok() != Some(self.end)
        {
            return Err(Fault(
                "google_coverage_unknown",
                "Availability is unknown. Google did not confirm the full requested time window.",
            ));
        }
        let intervals = calendar["busy"].as_array().filter(|items| items.len() <= MAX_INTERVALS)
            .ok_or(Fault("google_availability_limit", "Google availability was incomplete or too large. Verify calendar access or request a narrower range."))?;
        let mut busy = Vec::<(Instant, Instant)>::new();
        for interval in intervals {
            let from = instant(&interval["start"])?;
            let to = instant(&interval["end"])?;
            if from >= to {
                return Err(BAD_REPLY);
            }
            let start = from.max(self.start);
            let end = to.min(self.end);
            if start < end {
                busy.push((start, end));
            }
        }
        busy.sort_unstable();
        let mut merged: Vec<(Instant, Instant)> = Vec::new();
        for (start, end) in busy {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        Ok(merged)
    }

    pub(super) async fn free_busy(&self, reader: &Reader<'_, '_>) -> Result<Batch> {
        let merged = self.checked_busy(reader).await?;
        let rules = self
            .zone
            .as_deref()
            .and_then(|name| super::zone::rules(name).ok());
        let show = |start: Instant, end: Instant| -> Result<Value> {
            match &rules {
                Some(rules) => {
                    Ok(json!({"start_time":start.in_zone(rules)?,"end_time":end.in_zone(rules)?}))
                }
                None => Ok(period(start, end)),
            }
        };
        let mut free = Vec::new();
        let mut next = self.start;
        for (start, end) in &merged {
            if *start > next {
                free.push(show(next, *start)?);
            }
            next = *end;
        }
        if next < self.end {
            free.push(show(next, self.end)?);
        }
        let busy = merged
            .into_iter()
            .map(|(start, end)| show(start, end))
            .collect::<Result<Vec<_>>>()?;
        Ok(Batch::new(json!({
            "calendar_id":self.calendar,"requested_start":self.start_arg,"requested_end":self.end_arg,
            "display_time_zone":self.zone,"interval_time_zone":if rules.is_some(){self.zone.as_deref().unwrap_or("UTC")}else{"UTC"},
            "busy":busy,
            "free":free
        })))
    }
}

pub(super) fn valid_zone(zone: &str) -> bool {
    zone.len() <= 96
        && zone.split('/').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
        })
}

pub(super) fn event(value: &Value) -> Result<Value> {
    let id = value["id"]
        .as_str()
        .filter(|id| ascii_field(id, 300))
        .ok_or(BAD_REPLY)?;
    Ok(json!({
        "event_id":id,"title":field(&value["summary"],200),"start":event_time(&value["start"])?,
        "end":event_time(&value["end"])?,"location":field(&value["location"],180),
        "status":field(&value["status"],30),"recurring_event_id":field(&value["recurringEventId"],300),
        "transparency":field(&value["transparency"],30)
    }))
}

fn event_time(value: &Value) -> Result<Value> {
    if let Some(date) = value["date"].as_str().filter(|value| value.len() == 10) {
        schedule::parse_utc(&format!("{date}T00:00:00Z")).map_err(|_| BAD_REPLY)?;
        return Ok(json!({"date":date,"time_zone":field(&value["timeZone"],96)}));
    }
    let time = value["dateTime"].as_str().ok_or(BAD_REPLY)?;
    let utc = Instant::parse(time).ok_or(BAD_REPLY)?.utc();
    Ok(json!({"date_time":time,"utc":utc,"time_zone":field(&value["timeZone"],96)}))
}

fn period(start: Instant, end: Instant) -> Value {
    json!({"start_time":start.utc(),"end_time":end.utc()})
}

pub(super) fn instant(value: &Value) -> Result<Instant> {
    value.as_str().and_then(Instant::parse).ok_or(BAD_REPLY)
}

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
pub(super) struct Instant {
    seconds: u64,
    nanos: u32,
}

impl Instant {
    #[cfg(feature = "desktop")]
    pub(super) fn before_minutes(self, minutes: u16) -> Result<Self> {
        Ok(Self {
            seconds: self
                .seconds
                .checked_sub(u64::from(minutes) * 60)
                .ok_or(INVALID)?,
            nanos: self.nanos,
        })
    }
    pub(super) fn parse(text: &str) -> Option<Self> {
        if !(20..=35).contains(&text.len()) || !text.is_ascii() {
            return None;
        }
        let (base, rest) = text.split_at(19);
        let (fraction, offset) = match rest.strip_prefix('.') {
            Some(rest) => {
                let end = rest.bytes().take_while(u8::is_ascii_digit).count();
                if !(1..=9).contains(&end) {
                    return None;
                }
                let (digits, offset) = rest.split_at(end);
                (
                    digits.parse::<u32>().ok()? * 10u32.pow(9 - end as u32),
                    offset,
                )
            }
            None => (0, rest),
        };
        let offset_seconds = if offset == "Z" {
            0
        } else {
            let bytes = offset.as_bytes();
            if bytes.len() != 6
                || bytes[3] != b':'
                || !matches!(bytes[0], b'+' | b'-')
                || ![bytes[1], bytes[2], bytes[4], bytes[5]]
                    .iter()
                    .all(u8::is_ascii_digit)
            {
                return None;
            }
            let h = offset[1..3].parse::<i64>().ok()?;
            let m = offset[4..6].parse::<i64>().ok()?;
            if h > 23 || m > 59 {
                return None;
            }
            (h * 3600 + m * 60) * if bytes[0] == b'+' { 1 } else { -1 }
        };
        let seconds = schedule::parse_utc(&format!("{base}Z"))
            .ok()?
            .checked_add_signed(-offset_seconds)?;
        Some(Self {
            seconds,
            nanos: fraction,
        })
    }

    pub(super) fn utc(self) -> String {
        let seconds = schedule::utc(self.seconds);
        if self.nanos == 0 {
            return seconds;
        }
        let fraction = format!("{:09}", self.nanos);
        format!("{}.{fraction}Z", seconds.trim_end_matches('Z'))
    }

    pub(super) fn in_zone(
        self,
        rules: &windows_sys::Win32::System::Time::DYNAMIC_TIME_ZONE_INFORMATION,
    ) -> Result<String> {
        let mut display = display(rules, self.seconds)?;
        if self.nanos > 0 {
            display.insert_str(display.len() - 6, &format!(".{:09}", self.nanos));
        }
        Ok(display)
    }
}
