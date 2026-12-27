use super::{MAX_TEXT, Plan, State, evidence, fail, name, now, store::Store, text};
use crate::{
    error::Result,
    permissions::{calendar, local, ticks, wall_instant},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::watch;
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation},
};

const EPOCH: u64 = 11_644_473_600;
const TICKS: u64 = 10_000_000;
const DAY: u64 = 86_400;
const LATE: u64 = 300;
const MAX_DUE_PER_TICK: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Target {
    Reminder(String),
    Workflow { name: String, revision: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Trigger {
    Once(u64),
    Interval(u64),
    Wall {
        minute: u32,
        weekday: Option<u16>,
        zone: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Schedule {
    pub id: u64,
    pub version: u64,
    pub target: Target,
    pub trigger: Trigger,
    pub authorized_until: Option<u64>,
    pub next: Option<u64>,
    pub last: Option<u64>,
    pub last_result: String,
}

impl Schedule {
    pub(super) fn approval_cursor(&self) -> (u64, Option<u64>, Option<u64>) {
        (self.version, self.next, self.last)
    }

    pub(super) fn commit_enable(
        &mut self,
        reviewed: Self,
        cursor: (u64, Option<u64>, Option<u64>),
        time: u64,
    ) -> Result<()> {
        // Claiming a run advances the cursor without changing the schedule version.
        if self.approval_cursor() != cursor {
            return Err(fail(
                "The schedule or its occurrence changed during approval. Review it again.",
            ));
        }
        if reviewed
            .next
            .is_some_and(|next| next.saturating_add(LATE) < time)
        {
            return Err(fail(
                "The reviewed execution time passed. Edit the schedule or review a new time.",
            ));
        }
        *self = reviewed;
        Ok(())
    }

    pub(super) fn valid(&self) -> bool {
        let valid_target = match &self.target {
            Target::Reminder(value) => text(value, MAX_TEXT),
            Target::Workflow {
                name: value,
                revision,
            } => name(value) && *revision > 0,
        };
        let valid_trigger = match &self.trigger {
            Trigger::Once(time) => *time > 0 && *time < 253_402_300_799,
            Trigger::Interval(seconds) => (60..=7 * DAY).contains(seconds),
            Trigger::Wall {
                minute,
                weekday,
                zone,
            } => *minute < 1440 && weekday.is_none_or(|day| day <= 6) && text(zone, 160),
        };
        valid_target
            && valid_trigger
            && (self.last_result.is_empty() || text(&self.last_result, MAX_TEXT))
    }

    pub(super) fn enable(&mut self, time: u64, days: u32, zone: &Zone) -> Result<()> {
        if !(1..=30).contains(&days) {
            return Err(fail(
                "Use an unattended authorization duration of 1–30 days.",
            ));
        }
        let until = time.saturating_add(u64::from(days) * DAY);
        let next = self
            .trigger
            .next(time, zone)
            .ok_or_else(|| fail("There is no future run in the reviewed time zone."))?;
        if next >= until {
            return Err(fail("The next run is outside the authorization window."));
        }
        self.authorized_until = Some(until);
        self.next = Some(next);
        self.version += 1;
        Ok(())
    }
}

pub(super) struct Zone {
    id: String,
    rules: DYNAMIC_TIME_ZONE_INFORMATION,
}

impl Zone {
    pub(super) fn current() -> Result<Self> {
        let mut rules = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { GetDynamicTimeZoneInformation(&mut rules) } == u32::MAX {
            return Err(fail("Windows could not identify the current time zone."));
        }
        Ok(Self::new(rules))
    }

    pub(super) fn new(rules: DYNAMIC_TIME_ZONE_INFORMATION) -> Self {
        let name = String::from_utf16_lossy(&rules.TimeZoneKeyName)
            .trim_end_matches('\0')
            .to_owned();
        let id = if name.is_empty() {
            format!(
                "Windows custom zone {} {}",
                rules.Bias, rules.DynamicDaylightTimeDisabled
            )
        } else {
            format!(
                "{name} {}",
                if rules.DynamicDaylightTimeDisabled {
                    "(DST disabled)"
                } else {
                    ""
                }
            )
            .trim()
            .to_owned()
        };
        Self { id, rules }
    }

    pub(super) fn wall(&self, time: &str, weekday: Option<u16>) -> Result<Trigger> {
        let invalid = || fail("Use a local time in HH:MM form.");
        if time.len() != 5 || time.as_bytes()[2] != b':' {
            return Err(invalid());
        }
        let hour = time
            .get(..2)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| *n < 24)
            .ok_or_else(invalid)?;
        let min = time
            .get(3..)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| *n < 60)
            .ok_or_else(invalid)?;
        Ok(Trigger::Wall {
            minute: hour * 60 + min,
            weekday,
            zone: self.id.clone(),
        })
    }
}

impl Trigger {
    pub(super) fn zone_matches(&self, zone: &Zone) -> bool {
        !matches!(self, Self::Wall { zone: expected, .. } if *expected != zone.id)
    }

    fn next(&self, after: u64, zone: &Zone) -> Option<u64> {
        match self {
            Self::Once(time) => (*time > after).then_some(*time),
            Self::Interval(period) => after.checked_add(*period),
            Self::Wall {
                minute, weekday, ..
            } if self.zone_matches(zone) => {
                let date = local(
                    &zone.rules,
                    calendar(after.checked_add(EPOCH)?.checked_mul(TICKS)?)?,
                )?;
                let today = ticks(SYSTEMTIME {
                    wYear: date.wYear,
                    wMonth: date.wMonth,
                    wDay: date.wDay,
                    wHour: (minute / 60) as u16,
                    wMinute: (minute % 60) as u16,
                    ..Default::default()
                })?;
                (0..15).find_map(|offset| {
                    let next = calendar(today.checked_add(offset * DAY * TICKS)?)?;
                    if weekday.is_some_and(|day| day != next.wDayOfWeek) {
                        return None;
                    }
                    wall_instant(&zone.rules, next).filter(|time| *time > after)
                })
            }
            _ => None,
        }
    }

    fn after_due(&self, due: u64, time: u64, zone: &Zone) -> Option<u64> {
        match self {
            Self::Once(_) => None,
            Self::Interval(period) => {
                due.checked_add((time.saturating_sub(due) / period + 1).checked_mul(*period)?)
            }
            Self::Wall { .. } => self.next(time, zone),
        }
    }
}

pub(crate) fn parse_utc(input: &str) -> Result<u64> {
    let invalid = || fail("Use a valid UTC date-time in YYYY-MM-DDTHH:MM:SSZ form.");
    let bytes = input.as_bytes();
    if bytes.len() != 20
        || !bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => *b == b'T',
            13 | 16 => *b == b':',
            19 => *b == b'Z',
            _ => b.is_ascii_digit(),
        })
    {
        return Err(invalid());
    }
    let num = |span: std::ops::Range<usize>| input[span].parse::<u16>().map_err(|_| invalid());
    let time = SYSTEMTIME {
        wYear: num(0..4)?,
        wMonth: num(5..7)?,
        wDay: num(8..10)?,
        wHour: num(11..13)?,
        wMinute: num(14..16)?,
        wSecond: num(17..19)?,
        ..Default::default()
    };
    let native = ticks(time).ok_or_else(invalid)?;
    let actual = calendar(native).ok_or_else(invalid)?;
    if (
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
    ) != (
        actual.wYear,
        actual.wMonth,
        actual.wDay,
        actual.wHour,
        actual.wMinute,
        actual.wSecond,
    ) {
        return Err(invalid());
    }
    (native / TICKS).checked_sub(EPOCH).ok_or_else(invalid)
}

pub(crate) fn utc(value: u64) -> String {
    calendar(value.saturating_add(EPOCH).saturating_mul(TICKS)).map_or("unavailable".into(), |t| {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    })
}

pub(super) fn show(entry: &Schedule) {
    let timing = match &entry.trigger {
        Trigger::Once(at) => format!("once at {}", utc(*at)),
        Trigger::Interval(seconds) => format!("every {} minutes", seconds / 60),
        Trigger::Wall {
            minute,
            weekday,
            zone,
        } => {
            let day = weekday.map_or("daily", |day| {
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][usize::from(day)]
            });
            format!("{day} at {:02}:{:02} ({zone})", minute / 60, minute % 60)
        }
    };
    println!(
        "Schedule {} | {:?} | {timing} | {} | next {} | authorization ends {}",
        entry.id,
        entry.target,
        entry
            .authorized_until
            .map(|until| if until > now() { "enabled" } else { "expired" })
            .unwrap_or("disabled"),
        entry.next.map_or("none".into(), utc),
        entry.authorized_until.map_or("none".into(), utc)
    );
    if let Some(last) = entry.last {
        println!("Last {} | {}", utc(last), entry.last_result);
    }
}

struct Claim {
    id: u64,
    version: u64,
    stop_epoch: u64,
    time: u64,
    expires: u64,
    plan: Plan,
}

enum Due {
    Idle,
    Advanced,
    Workflow(Claim),
}

fn claim(state: &mut State, time: u64, zone: &Zone) -> Result<Due> {
    if state.stop {
        return Ok(Due::Idle);
    }
    for entry in &mut state.schedules {
        let Some(expires) = entry.authorized_until else {
            continue;
        };
        if time >= expires || !entry.trigger.zone_matches(zone) {
            entry.authorized_until = None;
            entry.next = None;
            entry.last_result = if time >= expires {
                "authorization expired"
            } else {
                "Windows time zone changed; review a new schedule"
            }
            .into();
        }
    }
    let Some(index) = state
        .schedules
        .iter()
        .enumerate()
        .filter(|(_, s)| s.authorized_until.is_some() && s.next.is_some_and(|due| due <= time))
        .min_by_key(|(_, s)| (s.next, s.id))
        .map(|(i, _)| i)
    else {
        return Ok(Due::Idle);
    };
    let entry = &mut state.schedules[index];
    let expires = entry.authorized_until.expect("authorized schedule");
    let due = entry.next.expect("due schedule");
    entry.next = entry.trigger.after_due(due, time, zone);
    if entry.next.is_none() {
        entry.authorized_until = None;
    }
    entry.last = Some(time);
    if time - due > LATE {
        entry.last_result = "Skipped missed run outside the five-minute window.".into();
        let id = entry.id;
        state.notify(
            time,
            format!("Schedule {id} missed"),
            "No backlog was executed.".into(),
        )?;
        return Ok(Due::Advanced);
    }
    match &entry.target {
        Target::Reminder(message) => {
            let (id, detail) = (entry.id, message.clone());
            entry.last_result = "Reminder saved to local inbox.".into();
            state.notify(time, format!("Reminder {id}"), detail)?;
            Ok(Due::Advanced)
        }
        Target::Workflow { name, revision } => {
            let Some(workflow) = state
                .workflows
                .iter()
                .find(|w| w.name == *name && w.revision == *revision && w.plan.fixed())
            else {
                entry.authorized_until = None;
                entry.next = None;
                entry.last_result =
                    "Workflow changed or was removed. Authorization withdrawn.".into();
                return Ok(Due::Advanced);
            };
            entry.last_result = "Started. An interrupted run is not replayed.".into();
            Ok(Due::Workflow(Claim {
                id: entry.id,
                version: entry.version,
                stop_epoch: state.stop_epoch,
                time,
                expires,
                plan: workflow.plan.clone(),
            }))
        }
    }
}

fn still_running(state: &State, claim: &Claim) -> bool {
    !state.stop
        && state.stop_epoch == claim.stop_epoch
        && now().max(claim.time) < claim.expires
        && state
            .schedules
            .iter()
            .any(|item| item.id == claim.id && item.version == claim.version)
}

pub(super) fn tick(
    store: &Store,
    time: u64,
    zone: &Zone,
    signal: &watch::Receiver<bool>,
) -> Result<State> {
    let snapshot = store.snapshot()?;
    if *signal.borrow()
        || snapshot.stop
        || !snapshot.schedules.iter().any(|item| {
            item.authorized_until.is_some()
                && (item.next.is_some_and(|due| due <= time)
                    || item.authorized_until.is_some_and(|until| until <= time)
                    || !item.trigger.zone_matches(zone))
        })
    {
        return Ok(snapshot);
    }
    // Reserve the same lane as interactive goals. A due reminder waits for that lane.
    let Ok(_lock) = store.lock("execution") else {
        return Ok(snapshot);
    };
    let mut remaining = MAX_DUE_PER_TICK;
    while remaining > 0 && !*signal.borrow() {
        // Consecutive local reminders advance with their inbox entries in one transaction.
        let workflow = store.edit(|state| {
            while remaining > 0 && !*signal.borrow() {
                match claim(state, time, zone)? {
                    Due::Idle => break,
                    Due::Advanced => remaining -= 1,
                    Due::Workflow(workflow) => {
                        remaining -= 1;
                        return Ok(Some(workflow));
                    }
                }
            }
            Ok(None)
        })?;
        let Some(workflow) = workflow else { break };
        run_claim(store, &workflow, signal)?;
    }
    store.snapshot()
}

fn run_claim(store: &Store, claim: &Claim, signal: &watch::Receiver<bool>) -> Result<()> {
    let mut reading = Vec::new();
    let mut success = true;
    for step in &claim.plan.steps {
        if *signal.borrow() || !still_running(&store.snapshot()?, claim) {
            return Ok(());
        }
        match crate::agent::automation_reading(step.action, signal.clone()) {
            Ok(value) => reading.push(format!("{:?} {}", step.action, value)),
            Err(code) => {
                success = false;
                reading.push(format!("{:?} unavailable ({code})", step.action));
            }
        }
    }
    store.edit(|state| {
        if *signal.borrow() || !still_running(state, claim) {
            return Ok(());
        }
        let status = if success {
            "Verified local readings"
        } else {
            "Partial local readings"
        };
        state
            .schedules
            .iter_mut()
            .find(|item| item.id == claim.id)
            .expect("current run")
            .last_result = status.into();
        state.notify(
            claim.time,
            format!("Schedule {} {status}", claim.id),
            evidence(&reading.join(" | ")),
        )?;
        Ok(())
    })
}

pub(super) async fn serve(store: Store, once: bool) -> Result<()> {
    let _lock = store.lock("scheduler")?;
    println!("J.A.R.V.I.S. scheduler active in this terminal. Ctrl+C stops this process.");
    let mut interrupted = crate::interrupts();
    let mut last_notice = None;
    loop {
        if interrupted.has_changed().unwrap_or(true) {
            return Ok(());
        }
        let instance = store.clone();
        let (stop, signal) = watch::channel(false);
        let mut work =
            tokio::task::spawn_blocking(move || tick(&instance, now(), &Zone::current()?, &signal));
        let state = tokio::select! {
            biased;
            _ = interrupted.changed() => {
                let _ = stop.send(true);
                let _ = work.await;
                return Ok(());
            }
            result = &mut work => result.map_err(|_| fail("Scheduler execution could not finish."))??,
        };
        for item in state
            .inbox
            .iter()
            .filter(|notice| !notice.acknowledged && last_notice.is_none_or(|id| notice.id > id))
        {
            println!(
                "[{}] {} | {}",
                item.id,
                crate::terminal::safe_text(&item.label),
                crate::terminal::safe_text(&item.detail)
            );
        }
        last_notice = state.inbox.last().map(|notice| notice.id).or(last_notice);
        if once || state.stop {
            return Ok(());
        }
        tokio::select! {
            _ = interrupted.changed() => return Ok(()),
            _ = tokio::time::sleep(Duration::from_secs(4)) => {}
        }
    }
}
