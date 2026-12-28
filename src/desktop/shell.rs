use super::*;
use std::{path::PathBuf, process::ExitCode};
use tauri::{Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

mod pilot;
mod quick;
pub(super) mod speech;

pub(super) mod board;

#[tauri::command]
async fn open_ink(window: WebviewWindow) -> Result<(), &'static str> {
    board::toggle(window, false).await
}

#[derive(Default)]
struct GuideLink(std::sync::Mutex<Option<Channel>>);
struct Channel {
    send: mpsc::Sender<guidance::Request>,
    stop: watch::Sender<bool>,
}
#[tauri::command]
fn ink_external(window: WebviewWindow) -> bool {
    window.label() == "ink" && board::target(&window).is_ok()
}
#[tauri::command]
fn hide_pointer(window: WebviewWindow) -> Result<(), String> {
    if window.label() != "ink" {
        return Err("Unavailable".into());
    }
    board::mark(&window, None, &[])
}
#[tauri::command]
async fn guide_request(
    window: WebviewWindow,
    link: tauri::State<'_, Link>,
    live: tauri::State<'_, GuideLink>,
    command: guidance::Command,
) -> Result<guidance::Update, String> {
    const FAIL: &str = "Guide unavailable. Use the drawing shortcut over an app. Check launch flags and finish any active task.";
    if window.label() != "ink" || board::is_pilot(&window) {
        return Err(FAIL.into());
    }
    let result = async {
        if !matches!(command, guidance::Command::Tick) {
            board::mark(&window, None, &[])?;
        }
        let action = matches!(command, guidance::Command::Propose { .. });
        let hwnd = board::target(&window)?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let pending = guidance::Request(command, tx);
        let sender = {
            let mut lock = live.0.lock().map_err(|_| FAIL)?;
            if let Some(mode) = pending.0.start_mode()
                && lock.as_ref().is_none_or(|c| c.send.is_closed())
            {
                let (send, input) = mpsc::channel(1);
                let (cancel, stop) = watch::channel(false);
                send.try_send(pending).map_err(|_| FAIL)?;
                let ink = window.hwnd().map_err(|_| FAIL)?.0 as usize;
                link.0
                    .try_send(Input::Guide((
                        guidance::Start {
                            mode,
                            anchor: board::anchor(&window)?,
                            hwnd,
                            ink,
                            input,
                            stop,
                            pilot: None,
                        },
                        None,
                    )))
                    .map_err(|_| FAIL)?;
                *lock = Some(Channel { send, stop: cancel });
            } else {
                lock.as_ref()
                    .ok_or(FAIL)?
                    .send
                    .try_send(pending)
                    .map_err(|_| FAIL)?;
            }
            lock.as_ref().ok_or(FAIL)?.send.clone()
        };
        let interrupted = if action {
            "Action interrupted. Check the window before another attempt."
        } else {
            FAIL
        };
        let reply = rx.await.map_err(|_| interrupted)??;
        if sender.is_closed()
            || !live
                .0
                .lock()
                .map_err(|_| FAIL)?
                .as_ref()
                .is_some_and(|c| c.send.same_channel(&sender))
            || (!action && board::target(&window)? != hwnd)
        {
            return Err(FAIL.into());
        }
        // A reviewed action may itself close the window. Keep its local receipt, never mark a replacement.
        if action {
            return Ok(reply);
        }
        board::mark(&window, reply.rect, &reply.marks)?;
        if sender.is_closed() {
            return Err(FAIL.into());
        }
        // Consecutive verified UIA steps both have empty strokes, even on the same control.
        if reply.advanced {
            let _ = window.emit_to("pointer", "pointer-changed", ());
        }
        Ok(reply)
    }
    .await;
    if result.is_err() {
        let _ = board::mark(&window, None, &[]);
    }
    result
}
// No deserializable guide request or provider tool can invoke this handoff.
#[tauri::command]
async fn propose_control(
    window: WebviewWindow,
    link: tauri::State<'_, Link>,
    live: tauri::State<'_, GuideLink>,
    text: String,
) -> Result<guidance::Update, String> {
    guide_request(window, link, live, guidance::Command::Propose { text }).await
}

#[tauri::command]
async fn guide_decide(
    window: WebviewWindow,
    link: tauri::State<'_, Link>,
    id: String,
    allow: bool,
) -> Result<(), &'static str> {
    if window.label() != "ink" {
        return Err("Unavailable");
    }
    let input = takeover::marker();
    if board::is_pilot(&window) && !window.state::<pilot::Pilot>().ticket(&window, &id, true) {
        return Err("This Pilot review has expired.");
    }
    let placement = if allow {
        board::clear_for_approval(&window)
    } else {
        Ok(())
    };
    link.0
        .try_send(Input::GuideDecision {
            input,
            id,
            allow: allow && placement.is_ok(),
        })
        .map_err(|_| "Decision unavailable")?;
    placement
}
#[tauri::command]
fn lesson_draft(window: WebviewWindow, text: String) -> Result<(), &'static str> {
    const ERR: &str = "Could not prepare the question.";
    if window.label() != "diagram"
        || text.trim().is_empty()
        || text.chars().count() > 1200
        || text.chars().any(char::is_control)
    {
        return Err(ERR);
    }
    let main = window.get_webview_window("main").ok_or(ERR)?;
    main.emit_to("main", "lesson-draft", text)
        .map_err(|_| ERR)?;
    window.minimize().map_err(|_| ERR)?;
    main.unminimize().map_err(|_| ERR)?;
    main.show().map_err(|_| ERR)?;
    main.set_focus().map_err(|_| ERR)
}

#[tauri::command]
async fn close_ink(window: WebviewWindow) -> Result<(), &'static str> {
    if window.label() != "ink" {
        return Err("Unavailable");
    }
    window.close().map_err(|_| "Could not close overlay.")
}

struct Link(mpsc::Sender<Input>);

// The hold belongs to this main webview and this Ready interval. End/cancel
// bypass both bounded command queues, including when start has not arrived.
#[derive(Default)]
struct OrbHold {
    ready: bool,
    last: u32,
    active: Option<(u32, tokio::sync::oneshot::Sender<()>)>,
}
type Holds = std::sync::Mutex<OrbHold>;

impl OrbHold {
    fn phase(&mut self, state: &str) {
        self.ready = state == "ready";
        if state != "listening" {
            self.active = None;
        }
    }

    fn begin(&mut self, id: u32) -> Result<tokio::sync::oneshot::Receiver<()>, String> {
        if !self.ready
            || id <= self.last
            || self.active.as_ref().is_some_and(|(_, tx)| !tx.is_closed())
        {
            return Err("Wait for Gemini Live to be ready, then hold the orb.".into());
        }
        self.last = id;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.active = Some((id, tx));
        Ok(rx)
    }

    fn end(&mut self, id: u32, finish: bool) {
        self.last = self.last.max(id);
        if let Some((_, tx)) = self.active.take_if(|(current, _)| id == *current)
            && finish
        {
            let _ = tx.send(());
        }
        // Dropping the sender cancels without finishing an utterance.
    }
}

type PendingDiagram = std::sync::Mutex<Option<diagram::Diagram>>;

#[tauri::command]
fn take_diagram(
    window: WebviewWindow,
    pending: tauri::State<'_, PendingDiagram>,
) -> Option<diagram::Diagram> {
    if window.label() != "diagram" {
        return None;
    }
    pending.lock().ok()?.take()
}

// Only the explanation view may operate its own frameless window.
#[tauri::command]
async fn diagram_control(window: WebviewWindow, action: String) -> Result<(), &'static str> {
    if window.label() != "diagram" {
        return Err("Unavailable");
    }
    let err = "Window control unavailable.";
    match action.as_str() {
        "drag" => window.start_dragging(),
        "minimize" => window.minimize(),
        "maximize" if window.is_maximized().map_err(|_| err)? => window.unmaximize(),
        "maximize" => window.maximize(),
        "close" => window.close(),
        _ => return Err(err),
    }
    .map_err(|_| err)
}

// Build on demand off the UI thread. On first load the listener may not yet
// exist, so the window also takes the latest diagram after subscribing.
#[tauri::command]
async fn show_diagram(
    window: WebviewWindow,
    pending: tauri::State<'_, PendingDiagram>,
    diagram: diagram::Diagram,
) -> Result<(), &'static str> {
    const ERR: &str = "Could not open the visual explanation.";
    if window.label() != "main" || !diagram.valid() {
        return Err(ERR);
    }
    let app = window.app_handle();
    *pending.lock().map_err(|_| ERR)? = Some(diagram);
    let open = || -> tauri::Result<()> {
        if let Some(board) = app.get_webview_window("diagram") {
            board.emit_to("diagram", "diagram-changed", ())?;
            board.unminimize()?;
            board.set_focus()?;
        } else {
            tauri::WebviewWindowBuilder::new(
                app,
                "diagram",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("J.A.R.V.I.S. · Visual explanation")
            .theme(Some(tauri::Theme::Dark))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .inner_size(810., 610.)
            .prevent_overflow()
            .min_inner_size(510., 440.)
            .center()
            .always_on_top(true)
            .build()?;
        }
        Ok(())
    };
    open().map_err(|_| {
        if let Ok(mut slot) = pending.lock() {
            slot.take();
        }
        ERR
    })
}

pub(crate) async fn select_google_client() -> crate::error::Result<PathBuf> {
    pick_file(false).await
}

pub(super) async fn select_skill() -> crate::error::Result<PathBuf> {
    pick_file(true).await
}

async fn pick_file(skill: bool) -> crate::error::Result<PathBuf> {
    use crate::error::Error;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::{
        Win32::UI::Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_FILEMUSTEXIST,
            OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        core::w,
    };
    tokio::task::spawn_blocking(move || {
        let mut file = vec![0u16; 32768];
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            lpstrTitle: if skill {
                w!("Select SKILL.md in a local skill folder")
            } else {
                w!("Select a Google Desktop OAuth client JSON file")
            },
            lpstrFilter: if skill {
                w!("Skill manifest\0SKILL.md\0")
            } else {
                w!("OAuth client JSON\0*.json\0")
            },
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT,
            ..Default::default()
        };
        // The dialog borrows the buffer only for this synchronous call.
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            return Err(if unsafe { CommDlgExtendedError() } == 0 {
                Error::Cancelled
            } else {
                Error::Turn("Could not open the file picker.")
            });
        }
        let length = file
            .iter()
            .position(|&unit| unit == 0)
            .ok_or(Error::Turn("Invalid file selection."))?;
        Ok(PathBuf::from(OsString::from_wide(&file[..length])))
    })
    .await
    .map_err(|_| Error::Turn("File selection failed."))?
}
// Only route the current Quick Ask turn and its delegated task. The full
// workspace remains the sole recipient of approvals and unrelated history.
#[derive(Default)]
struct QuickFeed {
    active: bool,
    finished: bool,
    task: Option<String>,
}

impl QuickFeed {
    fn accepts(&mut self, event: &Event) -> bool {
        match event {
            Event::ProfileChanged => {
                *self = Self::default();
                true
            }
            Event::QuickSent { .. } => {
                self.active = true;
                self.task = None;
                self.finished = false;
                true
            }
            Event::Busy { active: false } => {
                self.active = false;
                true
            }
            Event::Busy { active: true } | Event::QuickRejected => true,
            Event::Delta { .. } | Event::Answer { .. } | Event::Error { .. } => self.active,
            Event::Task {
                id,
                state,
                quick_candidate,
                ..
            } => {
                if self.active && *quick_candidate && self.task.as_ref() != Some(id) {
                    self.task = Some(id.clone());
                    self.finished = false;
                }
                if self.finished || self.task.as_ref() != Some(id) {
                    return false;
                }
                self.finished = matches!(*state, "completed" | "partial" | "cancelled" | "failed");
                true
            }
            _ => false,
        }
    }
}

fn routed(label: &str, input: Input) -> Result<Input, String> {
    match (label, input) {
        ("main", Input::QuickAsk { .. }) => Err("Invalid request".into()),
        ("main", input) => Ok(input),
        ("quick", Input::Ask { text, images }) if images.is_empty() => Ok(Input::QuickAsk {
            text,
            previous: None,
        }),
        ("quick", Input::Cancel) => Ok(Input::Cancel),
        _ => Err("Unavailable in Quick Ask".into()),
    }
}

// Raw IPC avoids base64 expansion in the webview. Only an explicit main-window
// action may submit a recording, never an assistant tool or Quick Ask.
#[tauri::command]
fn analyze_video(
    window: WebviewWindow,
    link: tauri::State<'_, Link>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), &'static str> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err("Expected a video.");
    };
    let recording = video::Recording::parse(window.label(), body)?;
    link.0
        .try_send(Input::Video(recording))
        .map_err(|_| "Assistant busy.")
}

#[tauri::command]
fn dispatch(
    window: WebviewWindow,
    link: tauri::State<'_, Link>,
    input: Input,
) -> Result<(), String> {
    let mut input = routed(window.label(), input)?;
    if matches!(input, Input::Revoke)
        && let Some(ink) = window.get_webview_window("ink")
        && board::is_pilot(&ink)
    {
        pilot::dismiss(&ink);
    }
    let holds = window.state::<Holds>();
    match input {
        Input::Ready => *holds.lock().unwrap() = OrbHold::default(),
        Input::HoldStart { id } => {
            if !window.is_focused().unwrap_or(false) {
                return Err("Focus J.A.R.V.I.S. to hold the orb.".into());
            }
            input = Input::Hold(holds.lock().unwrap().begin(id)?);
        }
        Input::HoldFinish { id } | Input::HoldCancel { id } => {
            holds
                .lock()
                .unwrap()
                .end(id, matches!(input, Input::HoldFinish { .. }));
            return Ok(());
        }
        Input::StopVoice | Input::Interrupt | Input::Revoke | Input::Cancel => {
            holds.lock().unwrap().active = None
        }
        _ => {}
    }
    if let Input::QuickAsk { previous, .. } = &mut input {
        previous.clone_from(&window.state::<quick::Previous>().0.lock().unwrap());
    }
    link.0
        .try_send(input)
        .map_err(|_| "Assistant busy or disconnected".into())
}

fn fit(x: i32, left: i32, available: u32, width: u32) -> i32 {
    let lo = i64::from(left);
    let hi = lo + i64::from(available.saturating_sub(width));
    i64::from(x).clamp(lo, hi.min(i64::from(i32::MAX))) as i32
}

#[tauri::command]
async fn layout(
    window: WebviewWindow,
    mode: String,
    pin: bool,
    position: Option<[i32; 2]>,
) -> Result<[i32; 2], String> {
    if window.label() != "main" {
        return Err("Use the workspace for this action.".into());
    }
    let apply = || -> tauri::Result<[i32; 2]> {
        let old = window.outer_position()?;
        if mode == "drag" {
            window.start_dragging()?;
            return Ok([old.x, old.y]);
        }
        if mode == "minimize" {
            window.minimize()?;
            return Ok([old.x, old.y]);
        }
        if mode == "restore" {
            window.unminimize()?;
            return Ok([old.x, old.y]);
        }
        if mode == "quit" {
            window.app_handle().exit(0);
            return Ok([old.x, old.y]);
        }
        let small = mode == "orb";
        if window.is_maximized()? {
            window.unmaximize()?;
        }
        let scale = window.scale_factor()?;
        let mut pos = position.unwrap_or([old.x, old.y]);
        let monitor = window
            .available_monitors()?
            .into_iter()
            .find(|m| {
                let r = m.work_area();
                fit(pos[0], r.position.x, r.size.width, 1) == pos[0]
                    && fit(pos[1], r.position.y, r.size.height, 1) == pos[1]
            })
            .or(window.current_monitor()?);
        window.set_always_on_top(pin && small)?;
        window.set_min_size(None::<LogicalSize<u32>>)?;
        window.set_resizable(!small)?;
        // The undecorated shadow adds a rectangular frame around the floating orb.
        window.set_shadow(!small)?;
        window.set_decorations(!small)?;
        if let Some(m) = monitor {
            let r = m.work_area();
            let (w, h) = if small { (164., 164.) } else { (1080., 720.) };
            let width = ((w * m.scale_factor()) as u32).min(r.size.width);
            let height = ((h * m.scale_factor()) as u32).min(r.size.height);
            window.set_size(PhysicalSize::new(width, height))?;
            if !small {
                if i64::from(pos[0]) + i64::from(width)
                    > i64::from(r.position.x) + i64::from(r.size.width)
                {
                    pos[0] =
                        pos[0].saturating_sub(width.saturating_sub((164. * scale) as u32) as i32);
                }
                pos[1] = pos[1].saturating_sub((height / 3) as i32);
            }
            pos = [
                fit(pos[0], r.position.x, r.size.width, width),
                fit(pos[1], r.position.y, r.size.height, height),
            ];
            window.set_position(PhysicalPosition::new(pos[0], pos[1]))?;
        }
        if !small {
            window.set_min_size(Some(LogicalSize::new(610, 480)))?;
        }
        Ok([old.x, old.y])
    };
    apply().map_err(|_| "Window layout unavailable".into())
}

pub(super) fn profiling() -> bool {
    cfg!(debug_assertions) && std::env::var("JARVIS_GUI_PROFILE").as_deref() == Ok("1")
}
#[tauri::command]
fn probe(window: WebviewWindow, stats: Option<[u32; 6]>) -> bool {
    if window.label() != "main" || !profiling() {
        return false;
    }
    if let Some([ready, fps10, orb, expanded, restored, task]) = stats {
        eprintln!(
            "GUI ready_ms={ready} idle_fps_x10={fps10} orb_width={orb} workspace_width={expanded} restored={restored} arithmetic_ms={task}"
        );
    }
    true
}

pub(super) fn start(config: Config, access: Access) -> tauri::Result<()> {
    let (tx, rx) = mpsc::channel(8);
    let (shutdown, quit) = watch::channel(false);
    let app = tauri::Builder::default()
        .manage(Link(tx))
        .manage(Holds::default())
        .manage(access)
        .manage(speech::Mic::default())
        .manage(board::Board::default())
        .manage(quick::Previous::default())
        .manage(GuideLink::default())
        .manage(pilot::Pilot::default())
        .manage(PendingDiagram::default())
        .setup(|app| Ok(quick::init(app)?))
        .invoke_handler(tauri::generate_handler![
            dispatch,
            analyze_video,
            speech::dictate,
            speech::dictation_ready,
            speech::dictation_control,
            layout,
            probe,
            show_diagram,
            take_diagram,
            diagram_control,
            pilot::open_pilot,
            pilot::pilot_info,
            pilot::pilot_pick,
            pilot::pilot_request,
            pilot::pilot_stop,
            pilot::pilot_close,
            open_ink,
            close_ink,
            board::ink_board,
            board::guide_intro,
            board::pointer_ink,
            lesson_draft,
            guide_request,
            hide_pointer,
            ink_external,
            guide_decide,
            propose_control,
            quick::quick_control
        ])
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(
                    event,
                    tauri::WindowEvent::Focused(false)
                        | tauri::WindowEvent::CloseRequested { .. }
                        | tauri::WindowEvent::Destroyed
                )
            {
                window.state::<Holds>().lock().unwrap().active = None;
            }
            if window.label() == "pointer" {
                return;
            }
            if window.label() == "ink" {
                if matches!(event, tauri::WindowEvent::Focused(false)) {
                    window.state::<speech::Mic>().cancel("ink");
                }
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    window.state::<speech::Mic>().cancel("ink");
                    window.state::<pilot::Pilot>().reset();
                    window.state::<GuideLink>().0.lock().unwrap().take();
                    board::destroyed(window);
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "diagram" {
                    return;
                }
                api.prevent_close();
                if window.label() == "quick" {
                    let _ = window.emit_to("quick", "quick-close", ());
                } else {
                    let _ = window.emit_to("main", "closing", ());
                }
            }
        })
        .build(tauri::generate_context!())?;
    // Configured windows are created on RunEvent::Ready, after build().
    let handle = app.handle().clone();
    let feed = std::sync::Mutex::new(QuickFeed::default());
    use std::sync::atomic::{AtomicUsize, Ordering};
    let owner = AtomicUsize::new(0);
    let view: View = Arc::new(move |event| {
        match &event {
            Event::Voice { state } => handle.state::<Holds>().lock().unwrap().phase(state),
            Event::OpenGuide(request) => {
                if let Some(main) = handle.get_webview_window("main") {
                    let launch = request.clone();
                    let _ = main.run_on_main_thread(quick::dismiss);
                    tauri::async_runtime::spawn(async move {
                        if let Err(message) = board::open(main.clone(), true, Some(launch)).await {
                            let _ = main.emit_to("main", "assistant", Event::Error { message });
                        }
                    });
                }
                return;
            }
            Event::ProfileChanged => {
                if let Some(ink) = handle.get_webview_window("ink")
                    && board::is_pilot(&ink)
                {
                    pilot::dismiss(&ink);
                }
            }
            Event::ChromeApproval { .. } if owner.load(Ordering::Acquire) != 0 => {
                // Pilot never receives a Chrome approval ticket. Surface the usual trusted dialog.
                if let Some(main) = handle.get_webview_window("main") {
                    let _ = main.unminimize();
                    let _ = main.show();
                    let _ = main.set_focus();
                }
            }
            Event::GuideOwner(hwnd) => {
                owner.store(*hwnd, Ordering::Release);
                return;
            }
            Event::PilotMark {
                ink: expected,
                rect,
            } => {
                if let Some(ink) = handle.get_webview_window("ink")
                    && owner.load(Ordering::Acquire) == *expected
                    && ink.hwnd().is_ok_and(|h| h.0 as usize == *expected)
                    && board::is_pilot(&ink)
                    && (rect.is_none() || ink.state::<pilot::Pilot>().running())
                    && board::mark(&ink, *rect, &[]).is_err()
                    && rect.is_some()
                {
                    pilot::emergency(&ink);
                }
                return;
            }
            Event::GuideApproval { id, .. } => {
                if let Some(ink) = handle.get_webview_window("ink")
                    && ink
                        .hwnd()
                        .is_ok_and(|h| h.0 as usize == owner.load(Ordering::Acquire))
                    && (!board::is_pilot(&ink)
                        || ink.state::<pilot::Pilot>().ticket(&ink, id, false))
                {
                    if board::is_pilot(&ink) {
                        ink.state::<pilot::Pilot>()
                            .notice(&ink, serde_json::json!(event));
                    } else {
                        let _ = ink.emit_to("ink", "guide-status", &event);
                    }
                }
                return;
            }
            Event::DesktopStatus { .. } if owner.load(Ordering::Acquire) != 0 => {
                if let Some(ink) = handle.get_webview_window("ink")
                    && ink
                        .hwnd()
                        .is_ok_and(|h| h.0 as usize == owner.load(Ordering::Acquire))
                    && board::is_pilot(&ink)
                {
                    ink.state::<pilot::Pilot>()
                        .notice(&ink, serde_json::json!(event));
                    return;
                }
            }
            Event::GuideEnded => {
                let expected = owner.swap(0, Ordering::AcqRel);
                if let Some(ink) = handle.get_webview_window("ink")
                    && ink.hwnd().is_ok_and(|h| h.0 as usize == expected)
                {
                    let _ = board::mark(&ink, None, &[]);
                    if board::is_pilot(&ink) {
                        ink.state::<pilot::Pilot>()
                            .notice(&ink, serde_json::json!(event));
                    } else {
                        let _ = ink.emit_to("ink", "guide-status", &event);
                    }
                }
                return;
            }
            Event::Dismiss => {
                let _ = handle.emit_to("ink", "guide-status", &event);
            }
            _ => {}
        }
        if feed.lock().unwrap().accepts(&event) {
            let _ = handle.emit_to("quick", "assistant", &event);
        }
        let _ = handle.emit_to("main", "assistant", event);
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let backend = std::thread::Builder::new()
        .name("assistant".into())
        .spawn(move || {
            runtime.block_on(VIEW.scope(view.clone(), serve(config, access, rx, quit, view)))
        })?;
    app.run_return(|_, _| {});
    shutdown.send_replace(true);
    let _ = backend.join();
    Ok(())
}
pub(crate) fn launch(path: Option<PathBuf>, access: Access) -> ExitCode {
    let config = path
        .map_or_else(Config::path, Ok)
        .and_then(|p| Config::load(&p));
    if config.is_ok_and(|cfg| start(cfg, access).is_ok()) {
        return ExitCode::SUCCESS;
    }
    eprintln!("Desktop startup failed. Check configuration and WebView2.");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orb_hold_requires_a_ready_session_and_its_exact_live_gesture() {
        use tokio::sync::oneshot::error::TryRecvError;
        let mut hold = OrbHold::default();
        assert!(hold.begin(1).is_err());
        hold.phase("ready");
        hold.end(2, true);
        assert!(hold.begin(2).is_err()); // delayed start after release
        let mut first = hold.begin(3).unwrap();
        hold.end(1, true);
        assert_eq!(first.try_recv(), Err(TryRecvError::Empty));
        hold.phase("listening");
        hold.end(3, true);
        hold.end(3, true);
        assert_eq!(first.try_recv(), Ok(()));
        hold.phase("ready");
        assert!(hold.begin(3).is_err());
        let mut second = hold.begin(4).unwrap();
        hold.phase("connecting");
        assert_eq!(second.try_recv(), Err(TryRecvError::Closed));
        hold.phase("ready");
        let mut third = hold.begin(5).unwrap();
        hold.end(5, false);
        assert_eq!(third.try_recv(), Err(TryRecvError::Closed));
    }

    #[test]
    fn quick_ask_can_submit_text_and_cancel_but_never_decide_or_read_other_turns() {
        assert!(matches!(
            routed(
                "quick",
                Input::Ask {
                    text: "fixture".into(),
                    images: vec![]
                }
            ),
            Ok(Input::QuickAsk { .. })
        ));
        assert!(matches!(routed("quick", Input::Cancel), Ok(Input::Cancel)));
        for input in [
            Input::Voice,
            Input::HoldStart { id: 1 },
            Input::HoldFinish { id: 1 },
            Input::HoldCancel { id: 1 },
            Input::Decide {
                id: "test".into(),
                allow: true,
            },
            Input::ConnectGoogle {},
            Input::EnableGmail {},
            Input::PublicWeb { enabled: true },
            Input::SetExaKey {
                key: crate::agent::web::Secret("fixture-exa-token".into()),
                remember: true,
            },
            Input::ForgetExaKey {},
            Input::Notebook {
                request: super::super::notebook::Command::Open {},
            },
            Input::Workflow {
                text: "request".into(),
                pause: true,
            },
            Input::ConnectChrome { remember: true },
            Input::DisconnectChrome {},
            Input::Ask {
                text: String::new(),
                images: vec!["private".into()],
            },
        ] {
            assert!(routed("quick", input).is_err());
        }
        assert!(routed("diagram", Input::Cancel).is_err());
        assert!(routed("ink", Input::Voice).is_err());
        let mut feed = QuickFeed::default();
        assert!(!feed.accepts(&Event::VoiceLevel {
            source: "listening",
            level: 0.2
        }));
        let delta = Event::Delta {
            text: "Fixture".into(),
        };
        assert!(!feed.accepts(&delta));
        assert!(feed.accepts(&Event::QuickSent {
            text: "test".into()
        }));
        assert!(feed.accepts(&delta));
        assert!(!feed.accepts(&Event::GoogleApproval {
            id: "decision".into(),
            preview: "secret".into(),
            write: true,
            seconds: 60
        }));
        assert!(!feed.accepts(&Event::Chrome {
            status: "pairing",
            code: Some("private".into()),
            error: None
        }));
        let task = |id: &str, state| Event::Task {
            quick_candidate: id != "old",
            id: id.to_owned(),
            state,
            objective: None,
            steps: vec![],
            result: None,
            error: None,
        };
        assert!(!feed.accepts(&task("old", "completed")));
        assert!(feed.accepts(&task("one", "running")));
        assert!(!feed.accepts(&task("old", "running")));
        assert!(feed.accepts(&Event::Busy { active: false }));
        assert!(feed.accepts(&task("one", "completed")));
        assert!(!feed.accepts(&task("one", "completed")));
        assert!(feed.accepts(&Event::ProfileChanged));
        assert!(!feed.accepts(&task("one", "completed")));
        assert!(!feed.accepts(&task("two", "running")));
        assert!(!feed.accepts(&delta));
    }
    #[test]
    fn monitor_edges_and_scaled_bounds() {
        assert_eq!(fit(-2000, -1920, 1920, 246), -1920);
        assert_eq!(fit(-50, -1920, 1920, 246), -246);
        assert_eq!(fit(999, 0, 600, 1200), 0);
    }
}
