//! Local desktop controls for the same schedule store and execution lane as the CLI.
use super::{
    schedule::{Schedule, Target, Trigger, Zone},
    store::Store,
    *,
};
use crate::config::Config;
use serde_json::{Value, json};
use std::{fs::File, sync::Arc, time::Instant};
use tokio::sync::watch;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Key {
    id: u64,
    version: u64,
}

impl Key {
    fn get<'a>(&self, state: &'a mut State) -> Result<&'a mut Schedule> {
        state
            .schedules
            .iter_mut()
            .find(|s| s.id == self.id && s.version == self.version)
            .ok_or_else(|| fail("Schedule changed. Refresh and review again."))
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum When {
    Once { utc: String },
    Interval { minutes: u32 },
    Wall { time: String, weekday: Option<u16> },
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum What {
    Reminder { message: String },
    Workflow { name: String, revision: u64 },
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    Save {
        edit: Option<Key>,
        what: What,
        when: When,
    },
    Review {
        key: Key,
        days: u32,
    },
    Approve {
        token: String,
    },
    Dismiss {},
    Pause {
        key: Key,
    },
    Start {},
    Stop {},
}

struct Review {
    created: Instant,
    token: String,
    original: Schedule,
    approved: Schedule,
    epoch: u64,
    actions: Vec<Action>,
}

fn actions(target: &Target, state: &State) -> Result<Vec<Action>> {
    match target {
        Target::Reminder(_) => Ok(vec![]),
        Target::Workflow { name, revision } => state
            .workflows
            .iter()
            .find(|w| {
                w.name == *name
                    && w.revision == *revision
                    && w.plan.fixed()
                    && !w.plan.steps.is_empty()
            })
            .map(|w| w.plan.steps.iter().map(|s| s.action).collect())
            .ok_or_else(|| fail("Select a current fixed read-only workflow.")),
    }
}

#[derive(Default)]
pub(crate) struct Panel {
    pending: Option<Review>,
    runner: Option<(Arc<File>, watch::Sender<bool>)>,
    next: Option<u64>,
}

impl Panel {
    pub(crate) fn active(&self) -> bool {
        self.pending.is_some() || self.runner.is_some()
    }

    pub(crate) fn dismiss_review(&mut self) -> bool {
        self.pending.take().is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.dismiss_review();
        self.next = None;
        if let Some((_, stop)) = self.runner.take() {
            stop.send_replace(true);
        }
    }
    pub(crate) fn wake(&self) -> Option<tokio::time::Instant> {
        self.next.map(|at| {
            tokio::time::Instant::now()
                + std::time::Duration::from_secs(at.saturating_sub(now()).min(60))
        })
    }
    pub(crate) fn dispatch(&mut self, config: &Config, command: Command) -> Result<&'static str> {
        let review = self.pending.take();
        if matches!(command, Command::Dismiss {}) {
            return Ok("");
        }
        if matches!(command, Command::Stop {}) {
            self.clear();
            return Ok("Desktop scheduler off. Schedule authorizations are unchanged.");
        }
        let store = Store::new(config)?;
        let time = now();
        match command {
            Command::Stop {} | Command::Dismiss {} => unreachable!(),
            Command::Save { edit, what, when } => {
                let target = match what {
                    What::Reminder { message } if text(&message, MAX_TEXT) => {
                        Target::Reminder(message)
                    }
                    What::Workflow { name, revision } => Target::Workflow { name, revision },
                    _ => {
                        return Err(fail(
                            "Use a short reminder without secrets or control characters.",
                        ));
                    }
                };
                let trigger = match when {
                    When::Once { utc } => Trigger::Once(schedule::parse_utc(&utc)?),
                    When::Interval { minutes } => Trigger::Interval(u64::from(minutes) * 60),
                    When::Wall { time, weekday } if weekday.is_none_or(|d| d <= 6) => {
                        Zone::current()?.wall(&time, weekday)?
                    }
                    _ => return Err(fail("Choose a valid weekday.")),
                };
                store.edit(|state| {
                    actions(&target, state)?;
                    if let Some(k) = &edit {
                        k.get(state)?;
                    }
                    let entry = state.save_schedule(edit.map(|k| k.id), target, trigger)?;
                    if !entry.valid() || matches!(entry.trigger,Trigger::Once(t) if t<=time) {
                        return Err(fail(
                            "Use a future date or an interval of 1 to 10080 minutes.",
                        ));
                    }
                    Ok(())
                })?;
                Ok("Saved disabled. Review the schedule before enabling it.")
            }
            Command::Review { key, days } => {
                let mut state = store.snapshot()?;
                if state.stop {
                    return Err(fail("Automation is stopped."));
                }
                let original = key.get(&mut state)?.clone();
                let mut approved = original.clone();
                approved.enable(time, days, &Zone::current()?)?;
                let token = u128::from_ne_bytes(
                    crate::permissions::random().ok_or_else(|| fail("Cannot start review."))?,
                )
                .to_string();
                self.pending = Some(Review {
                    created: Instant::now(),
                    epoch: state.stop_epoch,
                    token,
                    actions: actions(&original.target, &state)?,
                    original,
                    approved,
                });
                Ok("")
            }
            Command::Approve { token } => {
                let review = review
                    .filter(|r| r.token == token && r.created.elapsed().as_secs() < 120)
                    .ok_or_else(|| fail("Review expired. Request a new preview."))?;
                store.edit(|state| {
                    let reviewed = review.approved;
                    if state.stop
                        || state.stop_epoch != review.epoch
                        || reviewed.next.is_none_or(|at| at <= now())
                        || !reviewed.trigger.zone_matches(&Zone::current()?)
                        || actions(&reviewed.target, state)? != review.actions
                    {
                        return Err(fail("Schedule, time or workflow changed. Review again."));
                    }
                    let current = Key {
                        id: review.original.id,
                        version: review.original.version,
                    }
                    .get(state)?;
                    if current != &review.original {
                        return Err(fail("Schedule changed. Review again."));
                    }
                    current.commit_enable(reviewed, review.original.approval_cursor(), now())
                })?;
                Ok("Schedule approved. A running local scheduler is required.")
            }
            Command::Pause { key } => {
                store.edit(|state| {
                    let item = key.get(state)?;
                    item.version += 1;
                    item.next = None;
                    item.authorized_until = None;
                    Ok(())
                })?;
                Ok("Schedule paused. Enabling it requires a fresh review.")
            }
            Command::Start {} => {
                let lock = store.lock("scheduler")?;
                let state = store.snapshot()?;
                if state.stop
                    || !state
                        .schedules
                        .iter()
                        .any(|s| s.authorized_until.is_some_and(|t| t > time) && s.next.is_some())
                {
                    return Err(fail(
                        "Enable a schedule first and check the automation stop switch.",
                    ));
                }
                self.runner = Some((Arc::new(lock), watch::channel(false).0));
                self.next = Some(time);
                Ok("Desktop scheduler active until paused or closed.")
            }
        }
    }

    pub(super) fn status(&mut self, state: &State) -> Value {
        if state.stop {
            self.clear();
        }
        if self.runner.is_some() {
            self.next = state
                .schedules
                .iter()
                .filter_map(|s| Some(s.next?.min(s.authorized_until?)))
                .min();
            if self.next.is_none() {
                self.clear();
            }
        }
        let review = self
            .pending
            .as_ref()
            .filter(|r| r.created.elapsed().as_secs() < 120)
            .map(|r| json!({"token":r.token,"entry":r.approved,"actions":r.actions}));
        json!({"entries":state.schedules,"review":review,"running":self.runner.is_some(),
            "fixed":state.workflows.iter().filter(|w|w.plan.fixed()&&!w.plan.steps.is_empty())
              .map(|w|json!({"name":w.name,"revision":w.revision})).collect::<Vec<_>>()})
    }

    // A due occurrence can be waiting for the shared execution lock.
    pub(crate) fn backoff(&mut self) {
        if let Some(next) = &mut self.next {
            *next = (*next).max(now() + 4);
        }
    }

    pub(crate) fn start_due(
        &mut self,
        config: &Config,
    ) -> Option<tokio::task::JoinHandle<Result<bool>>> {
        if self.next? > now() {
            return None;
        }
        let (lock, stop) = self.runner.as_ref()?;
        let lock = lock.clone();
        let signal = stop.subscribe();
        let store = Store::new(config);
        self.next = None;
        Some(tokio::task::spawn_blocking(move || {
            let _lock = lock;
            let store = store?;
            let before = store.snapshot()?.inbox.last().map(|n| n.id);
            let after = schedule::tick(&store, now(), &Zone::current()?, &signal)?;
            Ok(after.inbox.last().map(|n| n.id) != before)
        }))
    }
}
#[cfg(test)]
pub(crate) fn make_due(config: &Config) {
    Store::new(config)
        .unwrap()
        .edit(|state| {
            state.schedules[0].next = Some(now());
            Ok(())
        })
        .unwrap();
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.clear();
    }
}
