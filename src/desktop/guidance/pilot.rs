//! The same Guide admission holds the foreground slot. Only compact evidence
//! and reviewed user requests cross a Pilot pause, never UIA IDs or approvals.
use super::*;
use crate::agent::application_ui::guidance::Anchor;
use std::sync::Mutex;

#[cfg(test)]
#[path = "pilot_tests.rs"]
mod tests;

const MAX_TURNS: usize = 16;
const UNCERTAIN: &str = "An earlier action has no confirmed outcome. Check the app. Reopen Pilot for a fresh action after checking.";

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
    pub(in crate::desktop) routing: bool,
    pub(in crate::desktop) mouse: bool,
    pub(in crate::desktop) chrome: bool,
    pub(in crate::desktop) chrome_pointer: Option<Arc<takeover::Control>>,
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
            routing: false,
            mouse: false,
            chrome: false,
            chrome_pointer: None,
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
            if let Some(control) = &self.chrome_pointer {
                control.cancel();
            }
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

    pub(in crate::desktop) fn stopped(&self) -> bool {
        self.check(&self.log.lock().unwrap()).is_err()
    }

    fn browser_request(&self, text: String) -> Result<crate::task::SubmitTask, String> {
        let mut log = self.log.lock().unwrap();
        self.check(&log)?;
        if !self.chrome
            || !self.act
            || self.mouse != self.chrome_pointer.is_some()
            || self.visual
            || !plain(&text, 1600)
        {
            return Err(
                "Enter a fresh Chrome request. No desktop steps can be resumed in Chrome.".into(),
            );
        }
        if log.uncertain != 0 {
            return Err(UNCERTAIN.into());
        }
        if log.turns >= MAX_TURNS {
            return Err("Pilot reached the session limit. Reopen it to start fresh.".into());
        }
        log.turns += 1;
        log.handoff = true;
        log.last_answer.clear();
        // No guide context, screen data, desktop grants or previous instructions cross this boundary.
        if let Some(pointer) = &self.chrome_pointer {
            return Ok(crate::task::SubmitTask {
                context: crate::task::TaskContext::PilotPointer(Arc::downgrade(pointer)),
                instruction: format!(
                    "Use the physical Chrome route for one reviewed mouse click. Never substitute extension input. Request: {text}"
                ),
                ..Default::default()
            });
        }
        Ok(crate::task::SubmitTask {
            instruction: format!(
                "Use only the paired Chrome extension for this request. Use new_tab for a default new tab. Browser operations use the extension instead of physical input. Report what was verified. Request: {text}"
            ),
            ..Default::default()
        })
    }

    pub(super) fn attach(&self, broker: &Permissions) -> Result<(), String> {
        let mut log = self.log.lock().unwrap();
        self.check(&log)?;
        if self.chrome
            || log.active.is_some()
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

impl Start {
    pub(in crate::desktop) fn chrome_act(&self) -> bool {
        self.pilot.as_ref().is_some_and(|turn| turn.chrome)
    }
}

// A routing turn holds the foreground slot, but acquires no inspection or action lease.
#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Route {
    Guide,
    Act,
    Mouse,
    Locate,
    Explain,
    Clarify,
}

fn read_route(calls: &[crate::chatgpt::FunctionCall]) -> Result<Route, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Choice {
        route: Route,
    }
    const INVALID: &str =
        "Pilot couldn't choose safely. Describe what you want to happen in this window.";
    let [call] = calls else {
        return Err(INVALID.into());
    };
    if call.id.is_empty()
        || call.namespace.is_some()
        || call.name != "pilot_intent"
        || call.arguments.len() > 96
    {
        return Err(INVALID.into());
    }
    let choice: Choice = serde_json::from_str(&call.arguments).map_err(|_| INVALID)?;
    match choice.route {
        Route::Clarify => Err(INVALID.into()),
        route => Ok(route),
    }
}

impl PilotTurn {
    fn routing_input(&self, text: &str) -> Result<Value, String> {
        let log = self.log.lock().unwrap();
        self.check(&log)?;
        if !self.routing
            || self.act
            || self.visual
            || self.mouse
            || self.chrome
            || !plain(text, 1600)
        {
            return Err(EXPIRED.into());
        }
        if log.turns >= MAX_TURNS {
            return Err("Pilot reached the session limit. Reopen it to start fresh.".into());
        }
        // Only previously admitted, same-window user text can clarify a follow-up.
        let previous = if log.handoff {
            None
        } else {
            log.requests.last()
        };
        Ok(json!({"request":text,"previous_request":previous}))
    }
}

pub(in crate::desktop) async fn run_route(
    mut start: Start,
    chat: &mut conversation::Session,
    config: &Config,
    signal: &mut watch::Receiver<u64>,
) {
    let Ok(Request(Command::Ask { text, image: false }, reply)) = start.input.try_recv() else {
        return;
    };
    let (cancel, mut interrupt) = watch::channel(0);
    let result = {
        let route = async {
            let turn = start.pilot.as_ref().ok_or(EXPIRED)?;
            let data = turn.routing_input(&text)?;
            let ready = || {
                if turn.stopped()
                    || reply.is_closed()
                    || start.anchor.current() != Some(start.hwnd)
                    || !start.anchor.active_for_pilot(start.ink)
                {
                    Err(EXPIRED.to_owned())
                } else {
                    Ok(())
                }
            };
            let tools = json!([{"type":"function","name":"pilot_intent","description":"Select one route only. Grants no permissions.","strict":true,
            "parameters":{"type":"object","properties":{"route":{"type":"string","enum":["guide","act","mouse","locate","explain","clarify"]}},"required":["route"],"additionalProperties":false}}]);
            let response = chat
                .guide_reply(config, data, None, tools, &mut interrupt, ready)
                .await?;
            Ok(Update {
                route: Some(read_route(&response.calls)?),
                ..Default::default()
            })
        };
        tokio::pin!(route);
        let outcome = tokio::select! {biased;
            _=start.stop.changed()=>None,
            _=signal.changed()=>None,
            _=tokio::time::sleep(Duration::from_secs(45))=>None,
            result=&mut route=>Some(result),
        };
        if let Some(result) = outcome {
            result
        } else {
            if let Some(turn) = &start.pilot {
                turn.cancel();
            }
            cancel.send_replace(1);
            // Drain any in-flight credential rotation before releasing the slot.
            let _ = route.await;
            Err("Pilot stopped or timed out before inspection.".into())
        }
    };
    let _ = reply.send(result);
}

// One isolated paired-browser task. No UIA guide lease is created on this path.
pub(in crate::desktop) async fn run_chrome(
    mut start: Start,
    manager: &TaskManager,
    signal: &mut watch::Receiver<u64>,
) {
    let Ok(Request(cmd, reply)) = start.input.try_recv() else {
        return;
    };
    let result = async {
        let turn = start.pilot.as_ref().ok_or(EXPIRED)?;
        turn.authorize(&cmd)?;
        let Command::Propose { text } = cmd else {
            return Err(EXPIRED.into());
        };
        if !start.chrome_act()
            || start.anchor.is_chrome() != Some(true)
            || start.anchor.current() != Some(start.hwnd)
            || !start.anchor.active_for_pilot(start.ink)
            || !manager
                .permissions()
                .chrome()
                .is_some_and(|c| c.connected())
            || *start.stop.borrow()
            || start.stop.has_changed().unwrap_or(true)
            || turn.stopped()
            || signal.has_changed().unwrap_or(true)
            || reply.is_closed()
        {
            return Err(CHANGED.into());
        }
        if let Some(control)=&turn.chrome_pointer
            && (!control.bind_pilot(start.anchor.clone(),start.ink) || !control.request_pointer()) {
            return Err(CHANGED.into());
        }
        let mut events = manager.subscribe();
        let id = manager
            .submit_task(turn.browser_request(text)?)
            .map_err(|_| "Chrome task unavailable. Check the connection and active tasks.")?;
        let outcome = wait_for_browser(manager, &id, &mut events, &mut start.stop, signal).await;
        if let Some(control)=&turn.chrome_pointer {
            control.cancel_unfinished();
            let counts=control.counts();
            let complete=counts==(1,1) && control.completed();
            turn.receipt("Chrome mouse click",&[],counts,complete,None);
            let _=VIEW.try_with(|view|control.finish(view));
            if complete {
                return Ok(Update{
                    message:if control.verified_operation()==Some("new_tab") {
                        "Moved the mouse and clicked New tab. Verified a new active tab in Chrome."
                    }else{"Moved the mouse and clicked once. Verified the requested Chrome control change."}.into(),
                    finished:true,pilot:Some(turn.snapshot()),..Default::default()
                });
            }
            if counts.0>0 {return Err("The click may have happened. Check Chrome before continuing. No retry.".into());}
            outcome?;
            return Err("No physical click verified. Check Tasks for the blocked step. No extension fallback.".into());
        }
        let message=outcome?;
        Ok(Update {
            message: message.into(),
            pilot: Some(turn.snapshot()),
            ..Default::default()
        })
    }
    .await;
    let _ = reply.send(result);
}

async fn wait_for_browser(
    manager: &TaskManager,
    id: &crate::task::TaskId,
    events: &mut tokio::sync::broadcast::Receiver<crate::task::TaskEvent>,
    stop: &mut watch::Receiver<bool>,
    signal: &mut watch::Receiver<u64>,
) -> Result<&'static str, String> {
    // Subscribe before admission. Only a Rust-verified receipt from this task
    // can establish that the new tab actually opened.
    use crate::task::{Progress, TaskEventKind};
    let mut tab = None;
    let mut pointer_blocked = false;
    let wait = async {
        loop {
            match events.recv().await {
                Ok(event) if &event.id == id => match event.kind {
                    TaskEventKind::Progress(Progress::Chrome {
                        state: "pointer_blocked",
                        ..
                    }) => pointer_blocked = true,
                    TaskEventKind::Progress(Progress::Chrome {
                        operation: "new_tab",
                        state,
                        ..
                    }) => tab = Some(state),
                    TaskEventKind::State(state) if state.terminal() => return Some(state),
                    _ => {}
                },
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let state = manager.get_task_status(Some(id.as_str())).ok()?.state;
                    if state.terminal() {
                        return Some(state);
                    }
                }
            }
        }
    };
    let outcome = tokio::select! {
        biased;
        _=stop.changed()=>None,
        _=signal.changed()=>None,
        done=tokio::time::timeout(Duration::from_secs(300),wait)=>done.ok().flatten(),
    };
    use crate::task::TaskState;
    let message = match outcome {
        Some(_) if pointer_blocked=>return Err("No click. Keep the exact control visible in the selected normal Chrome window. Webpage clicks require the paired extension 1.3.0 or newer.".into()),
        Some(_) if tab==Some("update_required")=>return Err("Reload J.A.R.V.I.S. paired Chrome 1.2.0 in chrome://extensions, reconnect and request the new tab again.".into()),
        Some(TaskState::Completed) if tab==Some("verified")=>"Chrome opened and activated a new tab. Verified through the paired extension.",
        Some(TaskState::Completed) => "Chrome task ended. Check the verified actions in Tasks.",
        Some(TaskState::Partial) => {
            "Partial Chrome task. Check the results in Tasks before continuing."
        }
        Some(TaskState::Failed) => {
            return Err("Chrome task failed. Check Tasks for details before trying again.".into());
        }
        _ => {
            let _ = manager.cancel_task(Some(id.as_str()));
            return Err(
                "Chrome task stopped. Check the browser for any unconfirmed effects.".into(),
            );
        }
    };
    Ok(message)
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
