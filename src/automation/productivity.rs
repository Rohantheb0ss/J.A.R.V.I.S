//! Foreground views and disabled, fixed-text reminders only. No account client here.
use super::{
    GoalState, State, fail, now,
    schedule::{self, Target, Trigger, Zone},
    store::Store,
};
use crate::{config::Config, interaction::Fault};
use serde_json::{Value, json};

const INVALID: Fault = Fault(
    "invalid_arguments",
    "Use one future UTC instant or a Windows local HH:MM and optional weekday (Sunday 0 through Saturday 6).",
);
const UNAVAILABLE: Fault = Fault(
    "productivity_unavailable",
    "Could not access local goals or stage this reminder. Check automation status and the schedule list before retrying.",
);

pub(crate) fn definitions() -> [Value; 2] {
    [
        json!({"type":"function","name":"productivity_overview","strict":true,
         "description":"With local permission read up to five active goal objectives and five next authorized reminder texts and UTC times. No execution.",
         "parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false}}),
        json!({"type":"function","name":"stage_productivity_reminder","strict":true,
         "description":"Stage a disabled local reminder with fixed wording on explicit request. Choose at_utc once OR Windows local_time HH:MM daily with optional weekday 0 Sun to 6 Sat. Null unused fields. Separate CLI review and enable required.",
         "parameters":{"type":"object","properties":{
             "purpose":{"type":"string","enum":["briefing","planning","follow_up","appointment"]},
             "at_utc":{"type":["string","null"]},"local_time":{"type":["string","null"]},
             "weekday":{"type":["integer","null"],"minimum":0,"maximum":6}
         },"required":["purpose","at_utc","local_time","weekday"],"additionalProperties":false}}),
    ]
}

pub(crate) struct Request(Option<(&'static str, Trigger)>);

impl Request {
    pub(crate) fn parse(name: &str, args: Value) -> Result<Self, Fault> {
        if name == "productivity_overview" && args == json!({}) {
            return Ok(Self(None));
        }
        if name != "stage_productivity_reminder" {
            return Err(INVALID);
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Args {
            purpose: String,
            at_utc: Option<String>,
            local_time: Option<String>,
            weekday: Option<u16>,
        }
        let args: Args = serde_json::from_value(args).map_err(|_| INVALID)?;
        let message = match args.purpose.as_str() {
            "briefing" => "Open J.A.R.V.I.S. to request your daily briefing.",
            "planning" => "Review your priorities and plan the week.",
            "follow_up" => "Review your follow-up commitment.",
            "appointment" => "Prepare for your upcoming appointment.",
            _ => return Err(INVALID),
        };
        let trigger = match (args.at_utc, args.local_time, args.weekday) {
            (Some(at), None, None) => {
                let time = schedule::parse_utc(&at).map_err(|_| INVALID)?;
                if time <= now() || time >= now() + 30 * 86400 {
                    return Err(INVALID);
                }
                Trigger::Once(time)
            }
            (None, Some(local), weekday) if weekday.is_none_or(|d| d < 7) => Zone::current()
                .and_then(|z| z.wall(&local, weekday))
                .map_err(|_| INVALID)?,
            _ => return Err(INVALID),
        };
        Ok(Self(Some((message, trigger))))
    }

    pub(crate) fn stages(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn notice(&self) -> String {
        match &self.0 {
            None=>"Local briefing read. Send up to five active goal objectives and five upcoming authorized reminder texts and UTC times to authenticated ChatGPT. No goal execution.".into(),
            Some((message,trigger))=>{
                let timing = match trigger {
                    Trigger::Once(at)=>schedule::utc(*at),
                    Trigger::Wall{minute,weekday,zone}=>format!("{:02}:{:02} {zone:?} {}",minute/60,minute%60,
                        weekday.map_or_else(||"daily".to_owned(),|d|format!("weekday {d} (0 Sunday)"))),
                    Trigger::Interval(_)=>unreachable!()
                };
                format!("Save one DISABLED local reminder {message:?} at {timing}. Send only the schedule ID and status to authenticated ChatGPT. Requires separate local enable. No Google access.")
            }
        }
    }

    pub(crate) fn run(self, config: &Config, valid: impl Fn() -> bool) -> Result<Value, Fault> {
        let store = Store::new(config).map_err(|_| UNAVAILABLE)?;
        if !valid() {
            return Err(UNAVAILABLE);
        }
        let Some((message, trigger)) = self.0 else {
            return store
                .snapshot()
                .map(|state| overview(&state, now()))
                .map_err(|_| UNAVAILABLE);
        };
        let id = store
            .edit(|state| {
                if state.stop || !valid() || matches!(trigger, Trigger::Once(t) if t<=now()) {
                    return Err(fail("Stopped or expired reminder."));
                }
                Ok(state
                    .save_schedule(None, Target::Reminder(message.into()), trigger)?
                    .id)
            })
            .map_err(|_| UNAVAILABLE)?;
        Ok(
            json!({"schedule_id":id,"status":"disabled_pending_local_enable","next_step":format!("automation schedule enable {id}")}),
        )
    }
}

fn overview(state: &State, time: u64) -> Value {
    let mut goals = state.goals.iter().rev().filter(|g| {
        matches!(
            g.state,
            GoalState::Running | GoalState::Paused | GoalState::Ready
        )
    });
    let selected: Vec<_> = goals
        .by_ref()
        .take(5)
        .map(|g| json!({"goal_id":g.id,"state":g.state,"objective":g.plan.objective}))
        .collect();
    let mut reminders: Vec<_> = state
        .schedules
        .iter()
        .filter_map(|s| {
            let Target::Reminder(text) = &s.target else {
                return None;
            };
            let next = s.next?;
            (next >= time && next < s.authorized_until?).then_some((next, s.id, text))
        })
        .collect();
    reminders.sort_unstable();
    let items: Vec<_> = reminders
        .iter()
        .take(5)
        .map(
            |(at, id, text)| json!({"schedule_id":id,"next_utc":schedule::utc(*at),"message":text}),
        )
        .collect();
    json!({"automation_stopped":state.stop,"goals":selected,"reminders":items,"more_goals":goals.next().is_some(),"more_reminders":reminders.len()>5})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn productivity_reminder_never_enables_execution_or_copies_private_text() {
        let root =
            tempfile::tempdir_in(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target"))
                .unwrap();
        let mut config = Config::default();
        config.automation.directory = Some(root.path().join("state"));
        let request = |args| Request::parse("stage_productivity_reminder", args);
        let at = schedule::utc(now() + 3600);
        assert!(
            request(json!({"purpose":"appointment","at_utc":at,"message":"Mail body"})).is_err()
        );
        let args = json!({"purpose":"briefing","at_utc":at});
        assert!(
            request(args.clone())
                .unwrap()
                .run(&config, || false)
                .is_err()
        );
        let out = request(args).unwrap().run(&config, || true).unwrap();
        assert_eq!(out["status"], "disabled_pending_local_enable");
        let mut state = Store::new(&config).unwrap().snapshot().unwrap();
        assert_eq!(state.schedules.len(), 1);
        assert!(state.schedules[0].authorized_until.is_none());
        assert!(matches!(state.schedules[0].target, Target::Reminder(_)));
        assert_eq!(overview(&state, now())["reminders"], json!([]));
        state.schedules[0]
            .enable(now(), 2, &Zone::current().unwrap())
            .unwrap();
        assert_eq!(overview(&state, now())["reminders"][0]["next_utc"], at);
    }
}
