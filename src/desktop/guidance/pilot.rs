//! The same Guide admission holds the foreground slot. Only compact evidence
//! and reviewed user requests cross a Pilot pause, never UIA IDs or approvals.
use super::*;
use crate::agent::application_ui::guidance::Anchor;
use std::sync::Mutex;

#[cfg(test)]
#[path = "pilot_tests.rs"]
mod tests;

const MAX_TURNS: usize = 16;
const UNCERTAIN: &str = "An earlier action has no confirmed outcome. Check the app in Guide. Reopen Pilot for a fresh action after checking.";

#[derive(Default)]
struct Log {
    generation: u64,
    cancelled: bool,
    active: Option<Permissions>,
    turns: usize,
    requests: Vec<String>,
    last_answer: String,
    verified: Vec<String>,
    operations: Vec<&'static str>,
    sources: Vec<String>,
    pending: Vec<&'static str>,
    uncertain: usize,
    observed: usize,
    finished: bool,
    incomplete: usize,
    last_act: bool,
    scope: u64,
    target: String,
    // Only a checked calculator readback may become input to another app.
    calculation: Option<(u64, String, String)>,
    transferred: bool,
    handoff: bool,
    pending_owner: Option<(u64, usize)>,
}

impl Log {
    fn stale_tail(&self) -> bool {
        !self.pending.is_empty() && self.pending_owner != Some((self.scope, self.requests.len()))
    }
}

#[derive(Clone, Default)]
pub(in crate::desktop) struct PilotTurn {
    revision: u64,
    act: bool,
    pub(super) visual: bool,
    generation: u64,
    log: Arc<Mutex<Log>>,
}

impl PilotTurn {
    // Only bounded history crosses generations. Broker access belongs to one run.
    pub(in crate::desktop) fn begin(self, revision: u64, act: bool) -> Self {
        self.cancel();
        let generation = {
            let mut log = self.log.lock().unwrap();
            if self.generation != log.generation {
                return self.clone();
            }
            log.generation += 1;
            log.cancelled = false;
            log.generation
        };
        Self {
            revision,
            act,
            visual: false,
            generation,
            log: self.log,
        }
    }

    pub(in crate::desktop) fn changed_target(&self) {
        let mut log = self.log.lock().unwrap();
        log.handoff = true;
        log.last_answer.clear();
    }

    pub(in crate::desktop) fn bind(&mut self, scope: u64, label: String, visual: bool) {
        self.visual = visual;
        let mut log = self.log.lock().unwrap();
        if log.scope != scope {
            log.last_answer.clear();
            log.handoff = !log.requests.is_empty();
        }
        log.scope = scope;
        log.target = label;
    }

    pub(in crate::desktop) fn compatible(&self, mode: Mode) -> bool {
        (mode == Mode::Crop) == self.visual && !(self.visual && self.act)
    }

    pub(in crate::desktop) fn cancel(&self) {
        let mut log = self.log.lock().unwrap();
        if self.generation == log.generation {
            log.cancelled = true;
            if let Some(broker) = log.active.take() {
                if let Some(control) = broker.gui_control() {
                    control.cancel();
                }
                broker.cancel_ui_turn();
            }
        }
    }

    fn check(&self, log: &Log) -> Result<(), String> {
        if self.generation == 0 || self.generation != log.generation || log.cancelled {
            return Err(EXPIRED.into());
        }
        Ok(())
    }

    pub(super) fn attach(&self, broker: &Permissions) -> Result<(), String> {
        let mut log = self.log.lock().unwrap();
        self.check(&log)?;
        if log.active.is_some()
            || broker.window_vision_enabled() != self.visual
            || (self.visual && self.act)
        {
            return Err(EXPIRED.into());
        }
        log.active = Some(broker.clone());
        Ok(())
    }

    pub(super) fn authorize(&self, cmd: &Command) -> Result<(), String> {
        self.check(&self.log.lock().unwrap())?;
        let allowed = if self.visual {
            !self.act
                && matches!(
                    cmd,
                    Command::PilotCapture
                        | Command::Ask { image: true, .. }
                        | Command::Tick
                        | Command::Slide { .. }
                )
        } else {
            match cmd {
                Command::Inspect { area: None } => true,
                Command::Ask { image: false, .. } | Command::Tick | Command::Skip => !self.act,
                Command::Propose { .. } => self.act,
                _ => false,
            }
        };
        if !allowed {
            return Err("This request is unavailable in the selected Pilot mode.".into());
        }
        Ok(())
    }

    pub(super) fn visual_request(&self, text: &str) -> Result<(), String> {
        let mut log = self.log.lock().unwrap();
        self.check(&log)?;
        if !self.visual || self.act || !plain(text, 1600) {
            return Err(EXPIRED.into());
        }
        if log.turns >= MAX_TURNS {
            return Err("Pilot reached the session limit. Reopen it to start fresh.".into());
        }
        log.turns += 1;
        Ok(())
    }

    pub(super) fn request(&self, text: &str, steps: &mut Continuation) -> Result<String, String> {
        let mut log = self.log.lock().unwrap();
        self.check(&log)?;
        if self.act && log.uncertain != 0 {
            return Err(UNCERTAIN.into());
        }
        if log.turns >= MAX_TURNS {
            return Err("Pilot reached the session limit. Reopen it to start fresh.".into());
        }
        let text = text.trim();
        *steps = Continuation::default();
        if text.is_empty() {
            if self.act && log.incomplete > 0 {
                return Err("An earlier sequence stopped part way through. Check the current state and specify a revised next step.".into());
            }
            if log.handoff
                || log.stale_tail()
                || log.requests.is_empty()
                || log.finished
                || log.last_act != self.act
            {
                return Err("No unfinished request to resume. Enter a fresh objective.".into());
            }
            if self.act {
                steps.pending.clone_from(&log.pending);
                steps.verified.clone_from(&log.operations);
            }
        } else {
            if !plain(text, 1600) {
                return Err("Enter a single line of up to 1,600 bytes.".into());
            }
            log.handoff = false;
            log.last_act = self.act;
            log.requests.push(text.to_owned());
            // A follow-up question cannot complete an outstanding operation.
            // Only a verified receipt below supersedes the previous tail.
            log.finished = false;
        }
        log.turns += 1;
        Ok(log.requests.last().unwrap().clone())
    }

    pub(super) fn context(&self) -> Value {
        let log = self.log.lock().unwrap();
        json!({"current_target":log.target, "pending":log.pending,"historical_tail":log.stale_tail(), "verified_calculation":log.calculation.as_ref().map(|(scope,app,n)|json!({"from":app,"value":n,"transferable":*scope!=log.scope && !log.transferred})),
            "user_requests":log.requests, "previous_answer":(!self.act).then_some(&log.last_answer), "verified_prefix_only":log.incomplete,
            "verified_operations":log.operations, "verified_targets":log.sources, "observed_guide_changes":log.observed,
            "uncertain_dispatches":log.uncertain, "turns_left":MAX_TURNS-log.turns})
    }

    pub(super) fn transfer(&self) -> Option<String> {
        let log = self.log.lock().unwrap();
        self.check(&log).ok()?;
        let (scope, _, n) = log.calculation.as_ref()?;
        (self.act
            && !self.visual
            && !log.transferred
            && *scope != log.scope
            && log.uncertain == 0
            && log.incomplete == 0)
            .then(|| n.clone())
    }

    pub(super) fn calculation(&self, number: Option<String>) {
        let mut log = self.log.lock().unwrap();
        if self.generation == log.generation && self.act && !self.visual {
            log.transferred = false;
            log.calculation = number.map(|n| (log.scope, log.target.clone(), n));
        }
    }

    pub(super) fn answer(&self, answer: &str) {
        let mut log = self.log.lock().unwrap();
        if self.check(&log).is_ok() {
            log.last_answer = answer.to_owned();
        }
    }

    pub(super) fn receipt(
        &self,
        op: &'static str,
        tail: &[&'static str],
        (sent, covered): (usize, usize),
        complete: bool,
        result: Option<&str>,
    ) {
        // A native call may have finished while the owner was pressing Stop.
        // Record that evidence even after cancellation, before releasing the lane.
        if sent == 0 {
            return;
        }
        let mut log = self.log.lock().unwrap();
        if complete && covered == sent {
            log.incomplete = 0;
            let detail = result
                .filter(|s| {
                    s.starts_with("Verified ") || s.starts_with("Partial workflow. Verified ")
                })
                .map_or_else(
                    || format!("Verified {op} by readback ({sent} commands)."),
                    |s| s.chars().take(512).collect(),
                );
            let app = log.target.clone();
            log.verified.push(if app.is_empty() {
                detail
            } else {
                format!("{app} · {detail}")
            });
            if op == "set_value" {
                log.transferred = true;
            }
            log.operations.push(op);
            log.sources.push(app);
            log.pending = tail.to_vec();
            log.pending_owner = Some((log.scope, log.requests.len()));
            log.finished = tail.is_empty();
        } else {
            if covered > 0 {
                log.incomplete = covered;
                let app = log.target.clone();
                log.verified.push(format!(
                    "{app} · Readback covered {covered} commands before {op} stopped. Sequence incomplete."
                ));
            }
            log.uncertain += sent.saturating_sub(covered);
            log.pending.clear();
            log.finished = false;
        }
    }

    pub(super) fn decorate(&self, update: &mut Update) {
        if !self.act && (update.advanced || update.finished) {
            let mut log = self.log.lock().unwrap();
            log.observed += 1;
            log.finished = update.finished;
        }
        update.control = self.act;
        update.pilot = Some(self.snapshot());
    }

    pub(in crate::desktop) fn snapshot(&self) -> Value {
        let log = self.log.lock().unwrap();
        json!({"revision":self.revision,"act":self.act, "objective":log.requests.first().map_or("",String::as_str),
            "latest":log.requests.last().map_or("",String::as_str), "verified":log.verified, "pending":log.pending,
            "uncertain":log.uncertain!=0, "unverified":log.uncertain, "observed":log.observed,
            "handoff":log.handoff, "stale_tail":log.stale_tail(),"budget":MAX_TURNS-log.turns,"finished":log.finished, "incomplete":log.incomplete})
    }
}

pub(super) struct Run {
    pub turn: PilotTurn,
    pub anchor: Anchor,
    pub panel: usize,
}

impl Run {
    pub(super) fn check(&self, hwnd: usize) -> Result<(), String> {
        self.turn.check(&self.turn.log.lock().unwrap())?;
        if self.anchor.current() != Some(hwnd) || !self.anchor.active_for_pilot(self.panel) {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn mark(
        &self,
        o: &Observation,
        call: &crate::chatgpt::FunctionCall,
    ) -> Result<Mark, String> {
        let target =
            crate::agent::application_ui::Turn::action_target(call).map_err(|_| CHANGED)?;
        let n = node(o, &target)?;
        let bounds = rect(o, n).filter(|_| n["enabled"] == true).ok_or(CHANGED)?;
        let mark = Mark(self.panel);
        mark.show(Some(bounds));
        Ok(mark)
    }
}

pub(super) struct Mark(usize);
impl Mark {
    fn show(&self, rect: Option<Rect>) {
        let _ = VIEW.try_with(|view| view(Event::PilotMark { ink: self.0, rect }));
    }
}
impl Drop for Mark {
    fn drop(&mut self) {
        self.show(None);
    }
}
