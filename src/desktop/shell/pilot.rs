//! The existing ink surface may host one private UIA guide. Only the trusted
//! Pilot IPC can choose Act. Neither browser tasks nor microphone events can.
use super::*;
use crate::agent::application_ui::guidance::Anchor;
use guidance::{Command, Mode, PilotTurn, Update};
use std::sync::Mutex;

const STALE: &str = "Pilot stopped or its target changed. Review the window before continuing.";
const BUSY: &str = "Pause and wait for the previous step to finish first.";

#[derive(Default)]
pub(super) struct Pilot {
    pub shortcut: Mutex<String>,
    pub emergency: Mutex<String>,
    session: Mutex<Session>,
    // Reject concurrent requests instead of buffering clicks behind approval.
    request: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Session {
    epoch: u64,
    history: Option<PilotTurn>,
    scope: u64,
    choosing: bool,
    candidate: Option<(u64, Anchor)>,
    run: Option<Run>,
    mouse_prompt: Option<(usize, String, std::time::Instant)>,
}

struct Run {
    epoch: u64,
    ink: usize,
    act: bool,
    channel: Channel,
    // Dropped by the existing foreground loop after UIA retires and the
    // broker closes this guide. A new objective cannot overtake retirement.
    retired: watch::Receiver<()>,
    approval: Option<String>,
}

impl Run {
    fn ticket(&mut self, id: &str, take: bool) -> bool {
        if !self.live() {
            return false;
        }
        if take {
            self.approval.take_if(|current| current == id).is_some()
        } else {
            self.approval = Some(id.to_owned());
            true
        }
    }
    fn live(&self) -> bool {
        !*self.channel.stop.borrow() && !self.channel.send.is_closed()
    }
}

impl Session {
    fn stop(&mut self) -> Option<watch::Receiver<()>> {
        self.epoch = self.epoch.wrapping_add(1);
        self.mouse_prompt = None;
        self.choosing = false;
        self.candidate = None;
        if let Some(turn) = &self.history {
            turn.cancel();
        }
        let run = self.run.as_mut()?;
        run.approval = None;
        run.channel.stop.send_replace(true);
        Some(run.retired.clone())
    }

    fn retire(&mut self) {
        if self
            .run
            .as_ref()
            .is_some_and(|r| r.retired.has_changed().is_err())
        {
            self.run = None;
        }
    }

    fn begin(
        &mut self,
        ink: usize,
        act: bool,
        input: mpsc::Sender<guidance::Request>,
        stop: watch::Sender<bool>,
        retired: watch::Receiver<()>,
    ) -> PilotTurn {
        let turn = self
            .history
            .clone()
            .unwrap_or_default()
            .begin(crate::permissions::next_id(), act);
        self.history = Some(turn.clone());
        self.run = Some(Run {
            epoch: self.epoch,
            ink,
            act,
            channel: Channel { send: input, stop },
            retired,
            approval: None,
        });
        turn
    }
}

impl Pilot {
    // Only the global opener, deliberately armed by Change window, can offer a
    // new native identity. Neither foreground changes nor a webview HWND bind it.
    pub(super) fn choosing(&self) -> bool {
        self.session.lock().unwrap().choosing
    }

    pub(super) fn offer(&self, ink: &WebviewWindow, anchor: Option<Anchor>) {
        let mut session = self.session.lock().unwrap();
        if !session.choosing {
            return;
        }
        let id = crate::permissions::next_id();
        let label = anchor.as_ref().and_then(|a| {
            let [x, y, w, h] = a.pilot_client()?;
            Some(format!("{} · {w}×{h} at ({x}, {y})", a.label()?))
        });
        session.candidate = anchor.filter(|_| label.is_some()).map(|a| (id, a));
        let epoch = session.epoch;
        drop(session);
        let _ = ink.emit_to(
            "ink",
            "guide-status",
            serde_json::json!({"kind":"pilot_candidate","epoch":epoch,"id":id,"label":label}),
        );
    }

    pub(super) fn reset(&self) {
        let mut session = self.session.lock().unwrap();
        session.stop();
        session.history = None;
        session.scope = 0;
        session.run = None;
    }
    // Tag messages before crossing the asynchronous webview boundary.
    pub(super) fn notice(&self, window: &WebviewWindow, mut event: serde_json::Value) {
        let epoch = {
            let mut state = self.session.lock().unwrap();
            let Some(run) = &state.run else { return };
            let epoch = run.epoch;
            if event["kind"] == "guide_ended" && state.epoch == epoch {
                state.epoch = epoch.wrapping_add(1);
            }
            epoch
        };
        event["epoch"] = epoch.into();
        let _ = window.emit_to("ink", "guide-status", event);
    }
    pub(super) fn can_dictate(&self) -> bool {
        self.request.try_lock().is_ok() && !self.choosing()
    }
    pub(super) fn running(&self) -> bool {
        self.session
            .lock()
            .unwrap()
            .run
            .as_ref()
            .is_some_and(Run::live)
    }
    pub(super) fn ticket(&self, window: &WebviewWindow, id: &str, take: bool) -> bool {
        let Ok(handle) = window.hwnd() else {
            return false;
        };
        let mut session = self.session.lock().unwrap();
        let Some(run) = session.run.as_mut().filter(|r| r.ink == handle.0 as usize) else {
            return false;
        };
        run.ticket(id, take)
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Route { text: String },
    Ask { act: bool, text: String },
    Mouse { text: String },
    Capture,
    Explain { text: String },
    Locate { text: String },
    Slide { index: usize },
    Tick,
    Skip,
}

impl Request {
    fn command(self, access: Access, current: Option<bool>) -> Result<(bool, Command), String> {
        if !access.details || !access.inspection {
            return Err("Pilot needs system details and UI inspection at launch.".into());
        }
        match self {
            Self::Route { text } if current.is_none() && !text.is_empty() => {
                Self::Ask { act: false, text }.command(access, current)
            }
            Self::Mouse { text } => Self::Ask { act: true, text }.command(access, current),
            Self::Ask { act, text } => {
                if current.is_some_and(|was| was != act) {
                    return Err("Pause before changing modes.".into());
                }
                if act && !access.control {
                    return Err("Desktop control is disabled. Ask for instructions instead.".into());
                }
                // Empty text means explicit Resume. PilotTurn checks history, mode and uncertainty.
                if (!text.is_empty() && text.trim().is_empty())
                    || text.len() > 1600
                    || crate::terminal::safe_text(&text) != text
                {
                    return Err("Use up to 1,600 bytes of plain text.".into());
                }
                Ok((
                    act,
                    if act {
                        Command::Propose { text }
                    } else {
                        Command::Ask { text, image: false }
                    },
                ))
            }
            Self::Capture if access.vision && current.is_none() => {
                Ok((false, Command::PilotCapture))
            }
            Self::Locate { text } => {
                let (_, Command::Ask { text, .. }) =
                    Self::Explain { text }.command(access, current)?
                else {
                    return Err(STALE.into());
                };
                Ok((false, Command::PilotFind { text }))
            }
            Self::Explain { text }
                if access.vision
                    && current == Some(false)
                    && !text.trim().is_empty()
                    && text.len() <= 1600
                    && crate::terminal::safe_text(&text) == text =>
            {
                Ok((false, Command::Ask { text, image: true }))
            }
            Self::Slide { index } if access.vision && current == Some(false) => {
                Ok((false, Command::Slide { index }))
            }
            Self::Tick if current == Some(false) => Ok((false, Command::Tick)),
            Self::Skip if current == Some(false) => Ok((false, Command::Skip)),
            _ => Err("Start a guide first.".into()),
        }
    }
}

#[tauri::command]
pub(super) async fn open_pilot(window: WebviewWindow) -> Result<(), &'static str> {
    if window.label() != "main" {
        return Err(STALE);
    }
    board::open_pilot(window, None).await
}

#[tauri::command]
pub(super) fn pilot_info(window: WebviewWindow) -> Result<serde_json::Value, &'static str> {
    if !board::is_pilot(&window) {
        return Err(STALE);
    }
    let state = window.state::<Pilot>();
    let access = window.state::<Access>();
    let inspection = access.details && access.inspection;
    let target = if inspection {
        board::pilot_label(&window)
    } else {
        None
    };
    let shortcut = state.shortcut.lock().unwrap().clone();
    let emergency = state.emergency.lock().unwrap().clone();
    let session = state.session.lock().unwrap();
    Ok(
        serde_json::json!({"target":target,"chrome":target.is_some() && board::anchor(&window).is_ok_and(|a|a.is_chrome()==Some(true)),"inspection":inspection,"vision":inspection && access.vision,"control":inspection && access.control,
        "shortcut":shortcut,"emergency":emergency,"epoch":session.epoch,
        "history":session.history.as_ref().map(PilotTurn::snapshot)}),
    )
}

#[tauri::command]
pub(super) fn pilot_pick(
    window: WebviewWindow,
    epoch: u64,
    id: Option<u64>,
) -> Result<(), &'static str> {
    let access = window.state::<Access>();
    if !board::is_pilot(&window)
        || !access.details
        || !access.inspection
        || !window.is_focused().unwrap_or(false)
        || window.state::<speech::Mic>().busy()
    {
        return Err(STALE);
    }
    let state = window.state::<Pilot>();
    let _single = state.request.try_lock().map_err(|_| BUSY)?;
    if window.state::<speech::Mic>().busy() {
        return Err(STALE);
    }
    let panel = window.hwnd().map_err(|_| STALE)?.0 as usize;
    let mut s = state.session.lock().unwrap();
    s.retire();
    if s.epoch != epoch || s.run.is_some() {
        return Err(STALE);
    }
    let Some(id) = id else {
        s.choosing = true;
        s.candidate = None;
        return Ok(());
    };
    let (_, target) = s.candidate.take_if(|(n, _)| *n == id).ok_or(STALE)?;
    if !s.choosing || !target.active_for_pilot(panel) || target.label().is_none() {
        return Err(STALE);
    }
    board::rebind(&window, panel, target)?;
    s.choosing = false;
    s.epoch = s.epoch.wrapping_add(1);
    s.scope = id;
    if let Some(history) = &s.history {
        history.changed_target();
    }
    Ok(())
}

#[tauri::command]
pub(super) async fn pilot_request(
    window: WebviewWindow,
    command: Request,
    epoch: u64,
) -> Result<Update, String> {
    if !board::is_pilot(&window) {
        return Err(STALE.into());
    }
    let state = window.state::<Pilot>();
    let _single = state.request.try_lock().map_err(|_| BUSY)?;
    let hwnd = board::target(&window)?;
    let ink = window.hwnd().map_err(|_| STALE)?.0 as usize;
    let anchor = board::anchor(&window)?;
    if anchor.current() != Some(hwnd) {
        return Err(STALE.into());
    }
    if window.state::<speech::Mic>().busy() {
        return Err("Finish dictation first.".into());
    }
    if !matches!(command, Request::Tick) {
        board::mark(&window, None, &[])?;
    }
    let label = anchor.label().ok_or(STALE)?;
    let access = *window.state::<Access>();
    if matches!(command, Request::Capture) && access.vision {
        board::prepare_pilot_view(&window, hwnd)?;
    }
    let (reply, rx) = tokio::sync::oneshot::channel();
    let chrome = anchor.is_chrome().ok_or(STALE)?;
    let routing = matches!(command, Request::Route { .. });
    let mouse = matches!(command, Request::Mouse { .. });
    let routed_text = match &command {
        Request::Route { text } if chrome => Some(text.clone()),
        _ => None,
    };
    let (send, act, retirement) = {
        let mut session = state.session.lock().unwrap();
        if session.epoch != epoch || session.choosing {
            return Err(STALE.into());
        }
        session.retire();
        let choice = session.mouse_prompt.take();
        if chrome
            && mouse
            && !matches!((&command,choice),
            (Request::Mouse{text}, Some((target,question,at))) if question==*text && target==hwnd && at.elapsed().as_secs()<15)
        {
            return Err("Ask explicitly to use the mouse in this Chrome window.".into());
        }
        if session
            .run
            .as_ref()
            .is_some_and(|r| !r.live() || r.ink != ink)
        {
            return Err(BUSY.into());
        }
        let (act, cmd) = command.command(access, session.run.as_ref().map(|r| r.act))?;
        if session.run.is_some()
            && act
            && session
                .history
                .as_ref()
                .is_none_or(|turn| turn.mouse != mouse)
        {
            return Err("Pause before changing input methods.".into());
        }
        let visual = matches!(
            cmd,
            Command::PilotCapture
                | Command::PilotFind { .. }
                | Command::Slide { .. }
                | Command::Ask { image: true, .. }
        );
        let mode = if visual { Mode::Crop } else { Mode::Controls };
        if session.run.is_some()
            && !matches!(cmd, Command::Tick)
            && !session
                .history
                .as_ref()
                .is_some_and(|turn| turn.compatible(mode))
        {
            return Err("Discard the image or finish the current guide before switching.".into());
        }
        let pending = guidance::Request(cmd, reply);
        let send = if let Some(run) = &session.run {
            run.channel.send.try_send(pending).map_err(|_| BUSY)?;
            run.channel.send.clone()
        } else {
            let (send, input) = mpsc::channel(1);
            let (stopper, stop) = watch::channel(false);
            let (done, retired) = watch::channel(());
            send.try_send(pending).map_err(|_| BUSY)?;
            let mut pilot = session.begin(ink, act, send.clone(), stopper, retired);
            pilot.routing = routing;
            pilot.mouse = mouse;
            pilot.chrome = chrome && act;
            if pilot.chrome && mouse {
                pilot.chrome_pointer = Some(Arc::new(takeover::Control::new(Default::default())));
            }
            pilot.bind(session.scope, label, visual);
            session.history = Some(pilot.clone());
            let start = guidance::Start {
                anchor,
                hwnd,
                ink,
                input,
                stop,
                mode,
                pilot: Some(pilot),
            };
            window
                .state::<Link>()
                .0
                .try_send(Input::Guide((start, Some(done))))
                .map_err(|_| BUSY)?;
            send
        };
        let retirement = if routing {
            session.run.as_ref().map(|run| run.retired.clone())
        } else {
            None
        };
        (send, act, retirement)
    };
    let result = rx.await.map_err(|_| STALE)?;
    // The next request must never race the selector for the foreground slot.
    if let Some(mut retired) = retirement {
        let _ = retired.changed().await;
    }
    let valid = || {
        let session = state.session.lock().unwrap();
        session.epoch == epoch
            && session.run.as_ref().is_some_and(|r| {
                r.channel.send.same_channel(&send)
                    && (r.live() || ((routing || (act && chrome)) && !*r.channel.stop.borrow()))
            })
    };
    if !board::is_pilot(&window) {
        return Err(STALE.into());
    }
    let update = match result {
        Ok(reply) if valid() => reply,
        Ok(_) => return Err(STALE.into()),
        Err(error) => {
            if valid() {
                let _ = board::mark(&window, None, &[]);
            }
            return Err(error);
        }
    };
    if update.mouse_route()
        && let Some(text) = routed_text
    {
        let mut session = state.session.lock().unwrap();
        if session.epoch != epoch || session.history.as_ref().is_none_or(PilotTurn::stopped) {
            return Err(STALE.into());
        }
        session.mouse_prompt = Some((hwnd, text, std::time::Instant::now()));
    }
    if !act && !routing {
        if board::target(&window)? != hwnd {
            return Err(STALE.into());
        }
        board::mark(&window, update.rect, &update.marks)?;
        if !valid() {
            let _ = board::mark(&window, None, &[]);
            return Err(STALE.into());
        }
        if update.advanced {
            let _ = window.emit_to("pointer", "pointer-changed", ());
        }
    }
    Ok(update)
}

fn interrupt(window: &WebviewWindow) -> Option<watch::Receiver<()>> {
    let stopped = window.state::<Pilot>().session.lock().unwrap().stop();
    window.state::<speech::Mic>().cancel("ink");
    let _ = board::mark(window, None, &[]);
    stopped
}

pub(super) fn dismiss(window: &WebviewWindow) {
    interrupt(window);
    window.state::<Pilot>().reset();
    let _ = board::close_pilot(window);
}

pub(super) fn emergency(window: &WebviewWindow) {
    if board::is_pilot(window) {
        interrupt(window);
        let _ = window.emit_to(
            "ink",
            "guide-status",
            serde_json::json!({"kind":"pilot_paused"}),
        );
    }
}

#[tauri::command]
pub(super) async fn pilot_stop(window: WebviewWindow) -> Result<(), &'static str> {
    if !board::is_pilot(&window) {
        return Err(STALE);
    }
    let retirement = interrupt(&window);
    let state = window.state::<Pilot>();
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        if let Some(mut retired) = retirement {
            let _ = retired.changed().await;
        }
        // Also retire the IPC waiter. Dictation must not race a stale request.
        drop(state.request.lock().await);
    })
    .await
    .map_err(|_| BUSY)?;
    Ok(())
}
#[tauri::command]
pub(super) async fn pilot_close(window: WebviewWindow) -> Result<(), &'static str> {
    if !board::is_pilot(&window) {
        return Err(STALE);
    }
    interrupt(&window);
    board::close_pilot(&window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pilot_mode_is_local_explicit_and_cannot_request_pixels_or_confirmation() {
        use serde_json::{from_value, json};
        for invalid in [
            json!({"action":"approve","id":"old","allow":true}),
            json!({"action":"ask","act":false,"text":"look","image":true}),
            json!({"action":"ask","act":true,"text":"go","approve":true}),
            json!({"action":"ask","text":"open"}),
            json!({"action":"mouse","text":"click","x":1,"y":2}),
            json!({"action":"mouse","text":"test","approved":true}),
            json!({"action":"locate","text":"anything","click":true}),
        ] {
            assert!(from_value::<Request>(invalid).is_err());
        }
        let ask = |act| Request::Ask {
            act,
            text: "yes".into(),
        };
        let read = Access {
            details: true,
            inspection: true,
            ..Default::default()
        };
        let full = Access {
            control: true,
            ..read
        };
        for act in [true, false] {
            let resume =
                from_value::<Request>(json!({"action":"ask","act":act,"text":""})).unwrap();
            assert!(
                matches!(resume.command(full,None),Ok((_,Command::Ask{text,..}|Command::Propose{text})) if text.is_empty())
            );
        }
        assert!(ask(false).command(Access::default(), None).is_err());
        assert!(matches!(
            ask(false).command(read, None),
            Ok((false, Command::Ask { image: false, .. }))
        ));
        let mouse = || Request::Mouse {
            text: "Click".into(),
        };
        assert!(mouse().command(read, None).is_err());
        assert!(mouse().command(full, Some(false)).is_err());
        assert!(matches!(
            mouse().command(full, None),
            Ok((true, Command::Propose { .. }))
        ));
        assert!(ask(true).command(read, None).is_err());
        assert!(ask(true).command(full, Some(false)).is_err());
        assert!(ask(false).command(full, Some(true)).is_err());
        assert!(Request::Tick.command(full, Some(true)).is_err());
        assert!(matches!(
            ask(true).command(full, None),
            Ok((true, Command::Propose { .. }))
        ));
    }
    #[test]
    fn pilot_capture_requires_vision_and_a_new_read_only_run() {
        let check = Access {
            details: true,
            inspection: true,
            ..Default::default()
        };
        assert!(Request::Capture.command(check, None).is_err());
        let allowed = Access {
            vision: true,
            ..check
        };
        let locate = || Request::Locate {
            text: "Find".into(),
        };
        assert!(locate().command(check, Some(false)).is_err());
        assert!(locate().command(allowed, Some(true)).is_err());
        assert!(locate().command(allowed, None).is_err());
        assert!(matches!(
            locate().command(allowed, Some(false)),
            Ok((false, Command::PilotFind { .. }))
        ));
        assert!(Request::Capture.command(allowed, Some(true)).is_err());
        assert!(Request::Capture.command(allowed, Some(false)).is_err());
        assert!(matches!(
            Request::Capture.command(allowed, None),
            Ok((false, Command::PilotCapture))
        ));
        assert!(
            Request::Explain {
                text: "show".into()
            }
            .command(allowed, None)
            .is_err()
        );
        assert!(
            Request::Explain {
                text: "show".into()
            }
            .command(allowed, Some(true))
            .is_err()
        );
    }

    #[test]
    fn pilot_correction_latches_before_retirement_and_cancels_handoff() {
        let mut times = Vec::new();
        for _ in 0..16 {
            let mut session = Session::default();
            let (input, _recv) = mpsc::channel(1);
            let (stop, signal) = watch::channel(false);
            let (done, retired) = watch::channel(());
            session.begin(12, true, input, stop, retired);
            session.choosing = true;
            let start = std::time::Instant::now();
            let waiting = session.stop().unwrap();
            times.push(start.elapsed().as_nanos());
            assert!(*signal.borrow() && !session.choosing);
            assert!(!session.run.as_ref().unwrap().live());
            assert!(waiting.has_changed().is_ok());
            drop(done);
            session.retire();
            assert!(session.run.is_none());
        }
        eprintln!("Pilot session stop signal (ns): {times:?}");
    }

    #[test]
    fn pilot_stop_invalidates_tickets_and_waits_for_retirement_before_revising() {
        let mut session = Session::default();
        let (input, _recv) = mpsc::channel(1);
        let (stop, signal) = watch::channel(false);
        let (done, retired) = watch::channel(());
        session.begin(12, true, input, stop, retired);
        let run = session.run.as_mut().unwrap();
        assert!(run.ticket("exact", false));
        assert!(!run.ticket("old", true));
        assert!(run.ticket("exact", true));
        assert!(!run.ticket("exact", true));
        assert!(run.ticket("next", false));
        let original = session.epoch;
        session.stop();
        assert!(*signal.borrow());
        assert_ne!(session.epoch, original);
        session.retire();
        assert!(!session.run.as_mut().unwrap().ticket("next", true));
        drop(done);
        session.retire();
        assert!(session.run.is_none() && session.history.is_some());
    }
}
