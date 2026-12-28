//! The UI thread owns the shortcut, native region and one focus-return handle.
use super::*;
use std::cell::RefCell;
use tauri::Manager;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{
        CombineRgn, CreateEllipticRgn, CreateRoundRectRgn, DeleteObject, HRGN, RGN_OR, SetWindowRgn,
    },
    UI::{
        Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow,
            IsWindowVisible, KillTimer, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
            SetForegroundWindow, SetTimer, SetWindowPos, WM_HOTKEY, WM_NCDESTROY, WM_TIMER,
        },
    },
};

const UNAVAILABLE: &str = "Quick Ask is unavailable. Open Settings to retry.";
type Result<T> = std::result::Result<T, &'static str>;

fn binding_parts(binding: &str) -> Result<(u32, u32)> {
    let invalid = "Choose two or more modifiers and Space, a letter or a digit.";
    let (prefix, key) = binding.rsplit_once('+').ok_or(invalid)?;
    let modifiers = match prefix {
        "Ctrl+Alt" => MOD_CONTROL | MOD_ALT,
        "Ctrl+Shift" => MOD_CONTROL | MOD_SHIFT,
        "Alt+Shift" => MOD_ALT | MOD_SHIFT,
        "Ctrl+Alt+Shift" => MOD_CONTROL | MOD_ALT | MOD_SHIFT,
        _ => return Err(invalid),
    };
    let vk = match key.as_bytes() {
        b"Space" => 32,
        [c @ (b'A'..=b'Z' | b'0'..=b'9')] => u32::from(*c),
        _ => return Err(invalid),
    };
    Ok((modifiers | MOD_NOREPEAT, vk))
}

#[derive(Default)]
struct Registration {
    active: String,
    id: i32,
}

impl Registration {
    fn change(&mut self, hwnd: HWND, binding: &str) -> Result<()> {
        if self.active == binding {
            return Ok(());
        }
        let id = self.id ^ 1;
        if !binding.is_empty() {
            let (modifiers, vk) = binding_parts(binding)?;
            if unsafe { RegisterHotKey(hwnd, id, modifiers, vk) } == 0 {
                return Err(
                    "Windows could not register this shortcut. It may be reserved or in use by another app. Choose a different combination.",
                );
            }
        }
        if !self.active.is_empty() && unsafe { UnregisterHotKey(hwnd, self.id) } == 0 {
            if !binding.is_empty() {
                unsafe {
                    UnregisterHotKey(hwnd, id);
                }
            }
            return Err(UNAVAILABLE);
        }
        self.active = binding.into();
        self.id = id;
        Ok(())
    }
}

// A critically damped spring keeps velocity across frames and rounds only
// at the native window boundary, including the last few pixels of travel.
#[derive(Clone, Copy, Default)]
struct Glide {
    fraction: f64,
    speed: f64,
}

impl Glide {
    fn step(&mut self, from: i32, target: i32, dt: f64, decay: f64) -> i32 {
        let distance = f64::from(from - target) + self.fraction;
        let slope = self.speed + 12.5 * distance;
        let offset = (distance + slope * dt) * decay;
        self.speed = (self.speed - 12.5 * slope * dt) * decay;
        if offset.abs() < 0.5 && self.speed.abs() < 3. {
            *self = Self::default();
            return target;
        }
        let pixels = offset.round();
        self.fraction = offset - pixels;
        target + pixels as i32
    }
}

#[derive(Clone, Copy)]
struct Placement {
    glide: [Glide; 2],
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f64,
    above: bool,
    area: [i32; 4],
}

fn place([left, top, w, h]: [i32; 4], scale: f64, [x, y]: [i32; 2]) -> Result<Placement> {
    let px = |n: f64| (n * scale).round() as i32;
    let width = px(500.).min(w);
    let above = y > top + h / 2;
    let gap = px(12.);
    let space = if above { y - top } else { top + h - y };
    let height = px(320.).min(space - gap);
    if width < px(320.) || height < px(156.) {
        return Err("Quick Ask needs more display space. Open the full workspace.");
    }
    Ok(Placement {
        glide: Default::default(),
        x: fit(x - px(38.), left, w as u32, width as u32),
        y: if above { y - gap - height } else { y + gap },
        width,
        height,
        scale,
        above,
        area: [left, top, w, h],
    })
}

impl Placement {
    fn px(self, value: f64) -> i32 {
        (value * self.scale).round() as i32
    }

    fn bar_y(self) -> i32 {
        if self.above {
            self.y + self.height - self.px(80.)
        } else {
            self.y
        }
    }

    // Let the compact bar travel the whole work area. Grow the reply into
    // the larger free side without moving the input under the pointer.
    fn with_panel(mut self, visible: bool) -> Self {
        self.glide = Default::default();
        let bar = self.bar_y();
        let h = self.px(80.);
        let [_, top, _, height] = self.area;
        self.height = h;
        self.y = bar;
        if visible {
            let above = bar + h - top;
            let below = top + height - bar;
            self.above = above > below;
            self.height = self.px(320.).min(above.max(below));
            if self.above {
                self.y -= self.height - h;
            }
        }
        self
    }

    fn gaze(self, [x, y]: [i32; 2]) -> [i16; 2] {
        let dx = f64::from(x - self.x - self.px(40.));
        let dy = f64::from(y - self.bar_y() - self.px(40.));
        let distance = dx.hypot(dy).max(52. * self.scale);
        [dx, dy].map(|d| (100. * d / distance).round() as i16)
    }

    // Only used for the compact bar. A small dead zone makes the controls
    // easy to reach instead of pushing the bar away as the pointer enters.
    fn follow(mut self, [x, y]: [i32; 2], elapsed: f64) -> Self {
        let pad = self.px(6.);
        if (self.x - pad..=self.x + self.width + pad).contains(&x)
            && (self.y - pad..=self.y + self.height + pad).contains(&y)
        {
            self.glide = Default::default();
            return self;
        }
        let [left, top, w, h] = self.area;
        let gap = self.px(12.);
        let target_y = if y >= self.y + self.height || (y >= self.y && self.above) {
            y - gap - self.height
        } else {
            y + gap
        };
        let target_x = fit(x - self.px(38.), left, w as u32, self.width as u32);
        let target_y = fit(target_y, top, h as u32, self.height as u32);
        let dt = elapsed.min(0.05);
        let decay = (-12.5 * dt).exp();
        self.x = self.glide[0].step(self.x, target_x, dt, decay);
        self.y = self.glide[1].step(self.y, target_y, dt, decay);
        self
    }

    // Match the 80px orb, 56px prompt and reply bounds in QuickAsk.css.
    // Windows excludes the gaps from hit testing, including WebView2 child windows.
    fn region(self, panel: bool) -> Result<HRGN> {
        let px = |n: f64| (n * self.scale).round() as i32;
        let top = if self.above { self.height - px(80.) } else { 0 };
        let radius = px(32.);
        unsafe {
            let region = CreateRoundRectRgn(
                px(84.),
                top + px(12.),
                self.width + 1,
                top + px(68.) + 1,
                radius,
                radius,
            );
            if region.is_null() {
                return Err(UNAVAILABLE);
            }
            let add = |shape: HRGN| {
                if shape.is_null() {
                    DeleteObject(region);
                    return Err(UNAVAILABLE);
                }
                let ok = CombineRgn(region, region, shape, RGN_OR);
                DeleteObject(shape);
                if ok == 0 {
                    DeleteObject(region);
                    return Err(UNAVAILABLE);
                }
                Ok(())
            };
            add(CreateEllipticRgn(
                px(4.),
                top + px(4.),
                px(76.),
                top + px(76.),
            ))?;
            if panel {
                let (start, end) = if self.above {
                    (0, top)
                } else {
                    (px(80.), self.height)
                };
                add(CreateRoundRectRgn(
                    px(84.),
                    start,
                    self.width + 1,
                    end + 1,
                    radius,
                    radius,
                ))?;
            }
            Ok(region)
        }
    }

    fn apply(self, hwnd: HWND, panel: bool) -> Result<()> {
        let region = self.region(panel)?;
        // On success Windows takes ownership of the region.
        if unsafe { SetWindowRgn(hwnd, region, 1) } == 0 {
            unsafe {
                DeleteObject(region);
            }
            return Err(UNAVAILABLE);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Previous(
    pub std::sync::Mutex<Option<crate::agent::application_ui::guidance::Anchor>>,
);

pub(super) fn dismiss() {
    OVERLAY.with(|slot| {
        if let Some(overlay) = slot.borrow_mut().as_mut() {
            let _ = overlay.hide(false);
        }
    });
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Motion {
    Off,
    Eyes,
    Follow,
}

const TRACK_TIMER: usize = 0x4a525143;

struct Tracking {
    mode: Motion,
    last: std::time::Instant,
    gaze: Option<[i16; 2]>,
    interval: u32,
}

struct Overlay {
    tracking: Option<Tracking>,
    main: WebviewWindow,
    quick: WebviewWindow,
    hotkey: Registration,
    ink: Registration,
    pilot: Registration,
    emergency: Registration,
    placement: Option<Placement>,
    previous: HWND,
    previous_thread: u32,
    ready: bool,
    panel: bool,
    blocked: bool,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

fn hwnd(window: &WebviewWindow) -> Result<HWND> {
    window.hwnd().map(|h| h.0).map_err(|_| UNAVAILABLE)
}

impl Overlay {
    fn at_cursor(&self, [x, y]: [i32; 2]) -> Result<Placement> {
        let monitor = self
            .quick
            .monitor_from_point(f64::from(x), f64::from(y))
            .map_err(|_| UNAVAILABLE)?
            .ok_or(UNAVAILABLE)?;
        let area = monitor.work_area();
        place(
            [
                area.position.x,
                area.position.y,
                area.size.width as i32,
                area.size.height as i32,
            ],
            monitor.scale_factor(),
            [x, y],
        )
    }

    fn position(&mut self, p: Placement, panel: bool) -> Result<()> {
        let window = hwnd(&self.quick)?;
        let resize = self.panel != panel
            || self.placement.is_none_or(|old| {
                (old.width, old.height, old.scale) != (p.width, p.height, p.scale)
            });
        if unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                p.x,
                p.y,
                p.width,
                p.height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )
        } == 0
        {
            return Err(UNAVAILABLE);
        }
        if resize {
            p.apply(window, panel)?;
        }
        if self.placement.is_some_and(|old| old.above != p.above) {
            self.quick
                .emit_to("quick", "quick-side", p.above)
                .map_err(|_| UNAVAILABLE)?;
        }
        self.placement = Some(p);
        self.panel = panel;
        Ok(())
    }

    fn motion(&mut self, mode: Motion) -> Result<()> {
        let owner = hwnd(&self.main)?;
        if mode == Motion::Off || self.placement.is_none() {
            if self.tracking.take().is_some() {
                unsafe {
                    KillTimer(owner, TRACK_TIMER);
                }
            }
        } else {
            if unsafe { SetTimer(owner, TRACK_TIMER, 16, None) } == 0 {
                return Err(UNAVAILABLE);
            }
            if let Some(p) = &mut self.placement {
                p.glide = Default::default();
            }
            self.tracking = Some(Tracking {
                mode,
                last: std::time::Instant::now(),
                gaze: None,
                interval: 16,
            });
        }
        Ok(())
    }

    fn tick(&mut self, owner: HWND) -> Result<()> {
        let (Some(p), Some(track)) = (self.placement, self.tracking.as_mut()) else {
            return Ok(());
        };
        let window = hwnd(&self.quick)?;
        let mut cursor = POINT::default();
        if unsafe {
            GetForegroundWindow() != window
                || IsWindowVisible(window) == 0
                || IsIconic(window) != 0
                || GetCursorPos(&mut cursor) == 0
        } {
            return self.motion(Motion::Off);
        }
        let point = [cursor.x, cursor.y];
        let now = std::time::Instant::now();
        let elapsed = (now - track.last).as_secs_f64();
        track.last = now;
        let mut next = p;
        if track.mode == Motion::Follow && !self.panel {
            let [left, top, w, h] = p.area;
            next = if (left..left + w).contains(&cursor.x) && (top..top + h).contains(&cursor.y) {
                p.follow(point, elapsed)
            } else {
                let other = self.at_cursor(point)?;
                if other.area == p.area {
                    p.follow(point, elapsed)
                } else {
                    other.with_panel(false)
                }
            };
        }
        let moved = (next.x, next.y) != (p.x, p.y) || next.area != p.area;
        if moved {
            self.position(next, false)?;
        } else {
            self.placement = Some(next);
        }
        let Some(track) = self.tracking.as_mut() else {
            return Ok(());
        };
        // Only send a changed, normalized direction to the Quick Ask webview.
        let gaze = next.gaze(point);
        let changed = track.gaze != Some(gaze);
        if changed {
            self.quick
                .emit_to("quick", "quick-gaze", gaze.map(|n| f64::from(n) / 100.))
                .map_err(|_| UNAVAILABLE)?;
            track.gaze = Some(gaze);
        }
        let gliding = next.glide.iter().any(|axis| axis.speed != 0.);
        let interval = if moved || changed || gliding { 16 } else { 50 };
        if interval != track.interval {
            if unsafe { SetTimer(owner, TRACK_TIMER, interval, None) } == 0 {
                return Err(UNAVAILABLE);
            }
            track.interval = interval;
        }
        Ok(())
    }

    fn hide(&mut self, restore: bool) -> Result<()> {
        self.motion(Motion::Off)?;
        if self.placement.is_none() {
            return Ok(());
        }
        self.quick.state::<speech::Mic>().cancel("quick");
        let foreground = unsafe { GetForegroundWindow() };
        let owns_focus = foreground == hwnd(&self.quick)?;
        let previous = std::mem::replace(&mut self.previous, std::ptr::null_mut());
        self.placement = None;
        let _ = self.quick.emit_to("quick", "quick-visible", None::<bool>);
        let pinned = self.quick.state::<Previous>().0.lock().unwrap().take();
        if restore
            && owns_focus
            && unsafe { IsWindow(previous) } != 0
            && self.previous_thread != 0
            && unsafe { GetWindowThreadProcessId(previous, std::ptr::null_mut()) }
                == self.previous_thread
            && pinned.is_none_or(|a| a.current() == Some(previous as usize))
        {
            unsafe {
                SetForegroundWindow(previous);
            }
        }
        self.quick.hide().map_err(|_| UNAVAILABLE)
    }

    fn full(&mut self, conversation: bool) -> Result<()> {
        self.hide(false)?;
        if conversation {
            self.main
                .emit_to("main", "quick-open", ())
                .map_err(|_| UNAVAILABLE)?;
        }
        self.main.unminimize().map_err(|_| UNAVAILABLE)?;
        self.main.show().map_err(|_| UNAVAILABLE)?;
        self.main.set_focus().map_err(|_| UNAVAILABLE)
    }

    fn toggle(&mut self) -> Result<()> {
        if self.blocked {
            return self.full(false);
        }
        if self.placement.is_some() {
            return self.hide(true);
        }
        if !self.ready {
            return Err(UNAVAILABLE);
        }
        let cursor = self.quick.cursor_position().map_err(|_| UNAVAILABLE)?;
        let p = self
            .at_cursor([cursor.x as i32, cursor.y as i32])?
            .with_panel(self.panel);
        self.previous = unsafe { GetForegroundWindow() };
        self.previous_thread =
            unsafe { GetWindowThreadProcessId(self.previous, std::ptr::null_mut()) };
        let access = self.quick.state::<Access>();
        *self.quick.state::<Previous>().0.lock().unwrap() = if access.details && access.inspection {
            crate::agent::application_ui::guidance::Anchor::pin(self.previous as usize)
        } else {
            None
        };
        self.position(p, self.panel)?;
        self.quick.show().map_err(|_| UNAVAILABLE)?;
        self.quick.set_focus().map_err(|_| UNAVAILABLE)?;
        self.quick
            .emit_to("quick", "quick-visible", Some(p.above))
            .map_err(|_| UNAVAILABLE)
    }
}

const SUBCLASS: usize = 0x4a56;

unsafe extern "system" fn hotkey_proc(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_TIMER && w == TRACK_TIMER {
        OVERLAY.with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut()
                && let Some(overlay) = slot.as_mut()
                && overlay.tick(window).is_err()
            {
                let _ = overlay.motion(Motion::Off);
            }
        });
        return 0;
    }
    if message == WM_HOTKEY {
        let handled = OVERLAY.with(|state| {
            let Ok(mut state) = state.try_borrow_mut() else {
                return false;
            };
            let Some(overlay) = state.as_mut() else {
                return false;
            };
            // Stop bypasses both the foreground command queue and approval UI.
            if !overlay.emergency.active.is_empty() && overlay.emergency.id as usize == w {
                if let Some(panel) = overlay.main.get_webview_window("ink") {
                    super::pilot::emergency(&panel);
                }
                return true;
            }
            if !overlay.pilot.active.is_empty() && overlay.pilot.id as usize == w {
                let main = overlay.main.clone();
                let foreground = unsafe { GetForegroundWindow() } as usize;
                let access = main.state::<Access>();
                let target = (access.details && access.inspection).then_some(foreground);
                tauri::async_runtime::spawn(async move {
                    if let Err(message) = super::board::open_pilot(main.clone(), target).await {
                        let _ = main.emit_to("main", "quick-error", message);
                    }
                });
                return true;
            }
            if !overlay.ink.active.is_empty() && overlay.ink.id as usize == w {
                let main = overlay.main.clone();
                if overlay.blocked && main.get_webview_window("ink").is_none() {
                    let _ = overlay.full(false);
                    return true;
                }
                if overlay.hide(true).is_err() {
                    return true;
                }
                // WebView2 creation must not block this window procedure.
                tauri::async_runtime::spawn(async move {
                    if let Err(message) = super::board::toggle(main.clone(), true).await {
                        let _ = main.emit_to("main", "quick-error", message);
                    }
                });
                return true;
            }
            if overlay.hotkey.active.is_empty() || overlay.hotkey.id as usize != w {
                return false;
            }
            if let Err(message) = overlay.toggle() {
                let _ = overlay.full(false);
                let _ = overlay.main.emit_to("main", "quick-error", message);
            }
            true
        });
        if handled {
            return 0;
        }
    } else if message == WM_NCDESTROY {
        OVERLAY.with(|state| {
            if let Some(mut overlay) = state.borrow_mut().take() {
                let _ = overlay.hotkey.change(window, "");
                let _ = overlay.ink.change(window, "");
                let _ = overlay.pilot.change(window, "");
                let _ = overlay.emergency.change(window, "");
            }
        });
        unsafe {
            RemoveWindowSubclass(window, Some(hotkey_proc), SUBCLASS);
        }
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

pub(super) fn init(app: &tauri::App) -> tauri::Result<()> {
    let main = app
        .get_webview_window("main")
        .expect("configured main window");
    let quick = app
        .get_webview_window("quick")
        .expect("configured Quick Ask window");
    let window = main.hwnd()?.0;
    if unsafe { SetWindowSubclass(window, Some(hotkey_proc), SUBCLASS, 0) } != 0 {
        OVERLAY.with(|slot| {
            slot.replace(Some(Overlay {
                main,
                quick,
                hotkey: Registration {
                    id: 0x4a50,
                    ..Default::default()
                },
                ink: Registration {
                    id: 0x4a52,
                    ..Default::default()
                },
                pilot: Registration {
                    id: 0x4a54,
                    ..Default::default()
                },
                emergency: Registration {
                    id: 0x4a56,
                    ..Default::default()
                },
                placement: None,
                tracking: None,
                previous: std::ptr::null_mut(),
                previous_thread: 0,
                ready: false,
                panel: false,
                blocked: false,
            }))
        });
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Register { binding: String },
    Ink { binding: String },
    Pilot { binding: String },
    Emergency { binding: String },
    Ready,
    Hide,
    Open,
    Panel { visible: bool },
    Motion { mode: Motion },
    Block { blocked: bool },
}

#[tauri::command]
pub(super) async fn quick_control(window: WebviewWindow, command: Command) -> Result<()> {
    let main = window.label() == "main";
    if (!main && window.label() != "quick")
        || main
            != matches!(
                command,
                Command::Register { .. }
                    | Command::Ink { .. }
                    | Command::Pilot { .. }
                    | Command::Emergency { .. }
                    | Command::Block { .. }
            )
    {
        return Err(UNAVAILABLE);
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            let result = OVERLAY.with(|slot| {
                let mut slot = slot.borrow_mut();
                let overlay = slot.as_mut().ok_or(UNAVAILABLE)?;
                match command {
                    Command::Register { binding } => {
                        overlay.hotkey.change(hwnd(&overlay.main)?, &binding)
                    }
                    Command::Ink { binding } => overlay.ink.change(hwnd(&overlay.main)?, &binding),
                    Command::Pilot { binding } => {
                        overlay.pilot.change(hwnd(&overlay.main)?, &binding)?;
                        *overlay
                            .main
                            .state::<super::pilot::Pilot>()
                            .shortcut
                            .lock()
                            .unwrap() = binding.clone();
                        if binding.is_empty() {
                            overlay.emergency.change(hwnd(&overlay.main)?, "")?;
                        }
                        if binding.is_empty()
                            && let Some(panel) = overlay.main.get_webview_window("ink")
                            && super::board::is_pilot(&panel)
                        {
                            super::pilot::emergency(&panel);
                            super::board::close_pilot(&panel)?;
                        }
                        Ok(())
                    }
                    Command::Emergency { binding } => {
                        overlay.emergency.change(hwnd(&overlay.main)?, &binding)?;
                        let _ = overlay.main.emit_to(
                            "ink",
                            "guide-status",
                            serde_json::json!({"kind":"pilot_shortcut","binding":binding}),
                        );
                        *overlay
                            .main
                            .state::<super::pilot::Pilot>()
                            .emergency
                            .lock()
                            .unwrap() = binding;
                        Ok(())
                    }
                    Command::Ready => {
                        overlay.ready = true;
                        Ok(())
                    }
                    Command::Hide => overlay.hide(true),
                    Command::Open => overlay.full(true),
                    Command::Block { blocked } => {
                        overlay.blocked = blocked;
                        if blocked { overlay.full(false) } else { Ok(()) }
                    }
                    Command::Motion { mode } => overlay.motion(mode),
                    Command::Panel { visible } => {
                        if let Some(p) = overlay.placement
                            && visible != overlay.panel
                        {
                            overlay.position(p.with_panel(visible), visible)?;
                        } else {
                            overlay.panel = visible;
                        }
                        Ok(())
                    }
                }
            });
            let _ = send.send(result);
        })
        .map_err(|_| UNAVAILABLE)?;
    receive.await.map_err(|_| UNAVAILABLE)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_follow_eases_then_holds_for_clicks_and_stays_on_monitor() {
        let mut p = place([-1920, 0, 1920, 1080], 1.5, [-1800, 120])
            .unwrap()
            .with_panel(false);
        let first = p.follow([-900, 750], 0.016);
        assert!(first.x > p.x && first.x < -957 && first.y > p.y && first.y < 612);
        let held = p.follow([p.x + 300, p.y + 60], 0.05);
        assert_eq!((held.x, held.y), (p.x, p.y));
        for _ in 0..90 {
            p = p.follow([-900, 750], 0.016);
        }
        assert_eq!((p.x, p.y), (-957, 612));
        for _ in 0..90 {
            p = p.follow([-1, 1], 0.016);
        }
        assert_eq!((p.x + p.width, p.y), (0, 19));
    }

    #[test]
    fn quick_follow_accelerates_smoothly_and_is_independent_of_frame_rate() {
        let p = place([0, 0, 1920, 1080], 1., [200, 180])
            .unwrap()
            .with_panel(false);
        let target = [1200, 180];
        let a = p.follow(target, 0.016);
        let b = a.follow(target, 0.016);
        assert!(a.x > p.x && a.x - p.x < 40);
        assert!(b.x - a.x > a.x - p.x);
        let mut slow = p;
        let mut fast = p;
        for _ in 0..10 {
            slow = slow.follow(target, 0.032);
            fast = fast.follow(target, 0.016).follow(target, 0.016);
        }
        assert!((slow.x - fast.x).abs() <= 1);
        assert!(slow.x > p.x + 850 && slow.x < p.x + 1000);
        let mut tiny = p;
        for _ in 0..100 {
            tiny = tiny.follow([201, 180], 0.016);
        }
        assert_eq!(tiny.x, p.x + 1);
    }

    #[test]
    fn quick_gaze_and_input_anchor_survive_reply_expansion() {
        for y in [20, 1020] {
            let p = place([0, 0, 1600, 1080], 1.25, [500, y])
                .unwrap()
                .with_panel(false);
            let expanded = p.with_panel(true);
            assert_eq!(p.y, expanded.bar_y());
            assert_eq!(p.y, expanded.with_panel(false).y);
            assert_eq!(p.gaze([p.x + 50, p.y + 50]), [0, 0]);
            assert_eq!(expanded.gaze([p.x - 100, p.y + 50]), [-100, 0]);
            assert_eq!(expanded.gaze([p.x + 900, p.y + 50]), [100, 0]);
            assert_eq!(expanded.above, y > 540);
            assert!(expanded.y >= 0 && expanded.y + expanded.height <= 1080);
        }
    }

    #[test]
    fn placement_stays_in_work_area_and_clear_of_cursor() {
        for (left, top, width, height, scale) in [
            (0, 0, 1920, 1032, 1.),
            (-2560, -240, 2560, 1400, 1.5),
            (56, -1080, 1864, 1080, 2.),
            (0, 48, 800, 552, 1.25),
        ] {
            for x in [left, left + width / 2, left + width - 1] {
                for y in [top, top + height / 2, top + height - 1] {
                    let p = place([left, top, width, height], scale, [x, y]).unwrap();
                    assert!(p.x >= left && p.x + p.width <= left + width);
                    assert!(p.y >= top && p.y + p.height <= top + height);
                    assert!(p.y > y || p.y + p.height <= y);
                    assert_eq!(p.above, y > top + height / 2);
                }
            }
        }
    }

    #[test]
    fn shortcut_remapping_handles_real_windows_conflict_and_cleanup() {
        assert_ne!(
            binding_parts("Ctrl+Alt+P").unwrap(),
            binding_parts("Ctrl+Alt+Shift+P").unwrap()
        );
        let mut registration = Registration::default();
        let mut competing = Registration {
            id: 200,
            ..Default::default()
        };
        let thread = std::ptr::null_mut();
        let binding = "Ctrl+Alt+Shift+7";
        // Register on this test thread only, without reading user input.
        registration.change(thread, binding).unwrap();
        registration.change(thread, binding).unwrap();
        assert!(competing.change(thread, binding).is_err());
        registration.change(thread, "Ctrl+Alt+Shift+8").unwrap();
        competing.change(thread, binding).unwrap();
        assert!(registration.change(thread, binding).is_err());
        assert_eq!(registration.active, "Ctrl+Alt+Shift+8");
        registration.change(thread, "").unwrap();
        competing.change(thread, "Ctrl+Alt+Shift+8").unwrap();
        competing.change(thread, "").unwrap();
        for bad in ["A", "Ctrl+Alt+Escape", "Alt+Shift+F12", "Ctrl+Alt+Space+S"] {
            assert!(binding_parts(bad).is_err());
        }
    }

    #[test]
    fn region_cuts_out_empty_space_and_hidden_reply() {
        use windows_sys::Win32::Graphics::Gdi::PtInRegion;
        let position = place([0, 0, 1920, 1080], 1., [20, 30]).unwrap();
        for panel in [true, false] {
            let region = position.region(panel).unwrap();
            unsafe {
                assert_ne!(PtInRegion(region, 40, 40), 0);
                assert_ne!(PtInRegion(region, 275, 40), 0);
                assert_eq!(PtInRegion(region, 0, 0), 0);
                assert_eq!(PtInRegion(region, 10, 180), 0);
                assert_eq!(PtInRegion(region, 275, 180) != 0, panel);
                DeleteObject(region);
            }
        }
    }
}
