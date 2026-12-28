//! One drawing surface and a separate, non-interactive guide marker.
//! Screen coordinates stay physical until WebView2 renders the local content.
use super::*;
use crate::agent::application_ui::guidance::Anchor;
use std::sync::Mutex;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible,
        WindowFromPoint,
    },
};

const ERR: &str = "Could not open desktop ink.";
const STALE: &str =
    "Restore the original app and summon desktop ink again with the drawing shortcut.";
const BLOCKED: &str =
    "The control is obscured or out of view. Move the palette or uncover the app and check again.";

#[derive(Default)]
pub(super) struct Board(Mutex<Option<Binding>>);

struct Binding {
    ink: usize,
    external: bool,
    pilot: bool,
    expanded: bool,
    anchor: Option<Anchor>,
    intro: Option<screen::Intro>,
    marks: Vec<diagram::Mark>,
    selection: Option<[i32; 4]>,
    cursor: Option<[i32; 2]>,
}

pub(super) async fn toggle(main: WebviewWindow, external: bool) -> Result<(), &'static str> {
    open(main, external, None).await
}

const PILOT_ERR: &str = "Could not open Pilot. Check the selected display and try again.";

pub(super) fn is_pilot(window: &WebviewWindow) -> bool {
    if window.label() != "ink" {
        return false;
    }
    let Ok(handle) = window.hwnd() else {
        return false;
    };
    window.state::<Board>().0.lock().is_ok_and(|board| {
        board
            .as_ref()
            .is_some_and(|b| b.ink == handle.0 as usize && b.pilot)
    })
}

pub(super) fn pilot_label(window: &WebviewWindow) -> Option<String> {
    if !is_pilot(window) {
        return None;
    }
    anchor(window).ok()?.label()
}

pub(super) fn rebind(
    window: &WebviewWindow,
    panel: usize,
    target: Anchor,
) -> Result<(), &'static str> {
    let state = window.state::<Board>();
    let mut lock = state.0.lock().map_err(|_| STALE)?;
    let b = lock
        .as_mut()
        .filter(|b| b.ink == panel && b.pilot)
        .ok_or(STALE)?;
    if b.anchor.as_ref() == Some(&target) {
        return Err("That window is already selected. Choose another one.");
    }
    b.anchor = Some(target);
    b.marks.clear();
    b.selection = None;
    Ok(())
}

pub(super) fn close_pilot(window: &WebviewWindow) -> Result<(), &'static str> {
    if !matches!(window.label(), "ink" | "main") {
        return Err(PILOT_ERR);
    }
    let ink = window.get_webview_window("ink").ok_or(PILOT_ERR)?;
    if !is_pilot(&ink) {
        return Err(PILOT_ERR);
    }
    if let Ok(anchor) = anchor(&ink) {
        anchor.restore_from(ink.hwnd().map_err(|_| PILOT_ERR)?.0 as usize, || true);
    }
    ink.close().map_err(|_| PILOT_ERR)
}

// All rectangles are physical. Use the nearest available strip and shrink
// only when leaving the complete target exposed requires it.
fn pilot_bounds(
    [left, top, w, h]: [i32; 4],
    scale: f64,
    [x, y]: [i32; 2],
    expanded: bool,
    avoid: Option<[i32; 4]>,
) -> Option<[i32; 4]> {
    let px = |n: f64| (n * scale).round() as i32;
    let right = left.checked_add(w)?;
    let bottom = top.checked_add(h)?;
    let [l, t, r, b] = if let Some([ax, ay, aw, ah]) = avoid {
        if aw <= 0 || ah <= 0 {
            return None;
        }
        let gap = px(12.);
        [
            ax.saturating_sub(gap).clamp(left, right),
            ay.saturating_sub(gap).clamp(top, bottom),
            ax.checked_add(aw)?.saturating_add(gap).clamp(left, right),
            ay.checked_add(ah)?.saturating_add(gap).clamp(top, bottom),
        ]
    } else {
        [right, bottom, left, top]
    };
    [
        [left, top, l, bottom],
        [left, top, right, t],
        [r, top, right, bottom],
        [left, b, right, bottom],
    ]
    .into_iter()
    .filter_map(|[left, top, right, bottom]| {
        let width = (right - left).min(px(410.));
        let height = (bottom - top).min(px(if expanded { 500. } else { 366. }));
        if width < px(320.) || height < px(240.) {
            return None;
        }
        let nx = x.clamp(left, right - width);
        let ny = y.clamp(top, bottom - height);
        let distance = u64::from(x.abs_diff(nx)) + u64::from(y.abs_diff(ny));
        Some((
            (
                i64::from(width) * i64::from(height),
                std::cmp::Reverse(distance),
            ),
            [nx, ny, width, height],
        ))
    })
    .max_by_key(|(score, _)| *score)
    .map(|(_, bounds)| bounds)
}

fn size_pilot(
    window: &WebviewWindow,
    monitor: &tauri::Monitor,
    origin: [i32; 2],
    expanded: bool,
    avoid: Option<[i32; 4]>,
) -> Result<(), &'static str> {
    let area = monitor.work_area();
    let [x, y, w, h] = pilot_bounds(
        [
            area.position.x,
            area.position.y,
            area.size.width as i32,
            area.size.height as i32,
        ],
        monitor.scale_factor(),
        origin,
        expanded,
        avoid,
    )
    .ok_or("Pilot needs more space. Move it to a larger screen or uncover the target.")?;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|_| PILOT_ERR)?;
    window
        .set_size(PhysicalSize::new(w as u32, h as u32))
        .map_err(|_| PILOT_ERR)
}

fn pin_foreground(hwnd: usize) -> Option<Anchor> {
    if unsafe { GetForegroundWindow() } as usize != hwnd {
        return None;
    }
    let anchor = Anchor::pin(hwnd)?;
    let label = anchor.label()?;
    let app = label.split(" · PID ").next()?.to_ascii_lowercase();
    if matches!(
        app.trim_end_matches(".exe"),
        "windowsterminal" | "windowsterminalpreview" | "openconsole" | "conhost" | "jarvis"
    ) {
        return None;
    }
    anchor.foreground().then_some(anchor)
}

pub(super) async fn open_pilot(
    main: WebviewWindow,
    foreground: Option<usize>,
) -> Result<(), &'static str> {
    if main.label() != "main" {
        return Err(PILOT_ERR);
    }
    if let Some(ink) = main.get_webview_window("ink") {
        if !is_pilot(&ink) {
            return Err("Close the drawing or Guide before opening Pilot.");
        }
        // A repeat opener only stages a candidate when the owner armed the picker.
        // The old target stays pinned until a separate local confirmation.
        if let Some(hwnd) = foreground
            && ink.state::<pilot::Pilot>().choosing()
        {
            let target = pin_foreground(hwnd);
            ink.state::<pilot::Pilot>().offer(&ink, target);
        }
        return ink.set_focus().map_err(|_| PILOT_ERR);
    }
    let access = main.state::<Access>();
    let anchor = foreground
        .filter(|_| access.details && access.inspection)
        .and_then(pin_foreground);
    let cursor = main.cursor_position().map_err(|_| PILOT_ERR)?;
    let monitor = main
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .ok_or(PILOT_ERR)?;
    let scale = monitor.scale_factor();
    let origin = [
        (cursor.x - 40. * scale).round() as i32,
        (cursor.y + 12. * scale).round() as i32,
    ];
    let ink = tauri::WebviewWindowBuilder::new(
        main.app_handle(),
        "ink",
        tauri::WebviewUrl::App("index.html#pilot".into()),
    )
    .title("J.A.R.V.I.S. · Pilot")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .content_protected(true)
    .visible(false)
    .focused(false)
    .build()
    .map_err(|_| PILOT_ERR)?;
    let show = || -> Result<(), &'static str> {
        let handle = ink.hwnd().map_err(|_| PILOT_ERR)?.0 as usize;
        *main.state::<Board>().0.lock().map_err(|_| PILOT_ERR)? = Some(Binding {
            ink: handle,
            external: true,
            pilot: true,
            expanded: false,
            anchor,
            intro: None,
            marks: vec![],
            selection: None,
            cursor: None,
        });
        size_pilot(&ink, &monitor, origin, false, None)?;
        ink.show().map_err(|_| PILOT_ERR)?;
        ink.set_focus().map_err(|_| PILOT_ERR)
    };
    show().inspect_err(|_| {
        let _ = ink.destroy();
    })
}

#[tauri::command]
pub(super) fn guide_intro(window: WebviewWindow) -> Option<screen::Intro> {
    if window.label() != "ink" {
        return None;
    }
    let hwnd = window.hwnd().ok()?.0 as usize;
    window
        .state::<Board>()
        .0
        .lock()
        .ok()?
        .as_mut()
        .filter(|binding| binding.ink == hwnd)?
        .intro
        .take()
}

pub(super) async fn open(
    main: WebviewWindow,
    external: bool,
    request: Option<screen::Launch>,
) -> Result<(), &'static str> {
    if main.label() != "main" {
        return Err(ERR);
    }
    if let Some(ink) = main.get_webview_window("ink") {
        if is_pilot(&ink) {
            return Err("Dismiss Pilot before opening desktop ink or Guide.");
        }
        if request.is_some() {
            return Err("Close the existing drawing or guide before opening another one.");
        }
        return ink.close().map_err(|_| ERR);
    }
    let foreground = unsafe { GetForegroundWindow() } as usize;
    let cursor = if let Some(launch) = &request {
        let hwnd = launch.anchor.current().ok_or(STALE)?;
        let mut r = RECT::default();
        if unsafe { GetWindowRect(hwnd as HWND, &mut r) } == 0 {
            return Err(STALE);
        }
        Some(PhysicalPosition::new(
            f64::from(r.left.midpoint(r.right)),
            f64::from(r.top.midpoint(r.bottom)),
        ))
    } else if external {
        Some(main.cursor_position().map_err(|_| ERR)?)
    } else {
        None
    };
    let monitor = if let Some(cursor) = cursor {
        main.monitor_from_point(cursor.x, cursor.y)
    } else {
        main.current_monitor()
    }
    .ok()
    .flatten()
    .ok_or(ERR)?;
    let area = monitor.work_area();
    let anchor = if let Some(launch) = &request {
        Some(launch.anchor.clone())
    } else if external {
        Anchor::pin(foreground)
    } else {
        None
    };
    let ink = tauri::WebviewWindowBuilder::new(
        main.app_handle(),
        "ink",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("J.A.R.V.I.S. · Desktop ink")
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()
    .map_err(|_| ERR)?;
    let show = || -> tauri::Result<()> {
        let handle = ink.hwnd()?.0 as usize;
        let board = main.state::<Board>();
        *board.0.lock().unwrap() = Some(Binding {
            ink: handle,
            external,
            pilot: false,
            expanded: false,
            anchor,
            intro: request.map(|r| r.intro),
            marks: vec![],
            selection: None,
            cursor: cursor.map(|p| {
                [
                    (p.x - f64::from(area.position.x)).round() as i32,
                    (p.y - f64::from(area.position.y)).round() as i32,
                ]
            }),
        });
        ink.set_position(area.position)?;
        ink.set_size(area.size)?;
        if !external {
            main.minimize()?;
        }
        ink.show()?;
        ink.set_focus()
    };
    show().map_err(|_| {
        let _ = ink.destroy();
        ERR
    })
}

pub(super) fn target(window: &WebviewWindow) -> Result<usize, String> {
    anchor(window)?.current().ok_or_else(|| STALE.into())
}

pub(super) fn anchor(window: &WebviewWindow) -> Result<Anchor, String> {
    if !matches!(window.label(), "ink" | "main") {
        return Err(STALE.into());
    }
    let ink = window.get_webview_window("ink").ok_or(STALE)?;
    let handle = ink.hwnd().map_err(|_| STALE)?.0 as usize;
    let anchor = window
        .state::<Board>()
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|b| b.ink == handle)
        .and_then(|b| b.anchor.clone())
        .ok_or(STALE)?;
    Ok(anchor)
}

fn dock_bounds([x, y, w, h]: [i32; 4], scale: f64, right: bool) -> [i32; 4] {
    let px = |n: f64| (n * scale).round() as i32;
    let width = px(395.).min(w);
    let height = px(440.).min(h);
    let pad = px(12.).min((w - width) / 2);
    [
        if right { x + w - width - pad } else { x + pad },
        y + px(12.).min(h - height),
        width,
        height,
    ]
}

// Work area and selection are physical desktop rectangles. The guide must
// fit in one of the four strips outside the *entire* enclosing rectangle.
fn free_dock(
    [left, top, w, h]: [i32; 4],
    scale: f64,
    [x, y, width, height]: [i32; 4],
    switch: Option<bool>,
) -> Option<[i32; 4]> {
    if w <= 0 || h <= 0 || width <= 0 || height <= 0 {
        return None;
    }
    let right = left.checked_add(w)?;
    let bottom = top.checked_add(h)?;
    let gap = (8.0 * scale).round() as i32;
    let before = x.saturating_sub(gap).clamp(left, right);
    let after = x.checked_add(width)?.saturating_add(gap).clamp(left, right);
    let above = y.saturating_sub(gap).clamp(top, bottom);
    let below = y
        .checked_add(height)?
        .saturating_add(gap)
        .clamp(top, bottom);
    let prefer_right = switch.unwrap_or(right - after >= before - left);
    let min_width = (248.0 * scale).ceil() as i32;
    let min_height = (156.0 * scale).ceil() as i32;
    [
        ([left, top, w, above - top], prefer_right),
        ([left, below, w, bottom - below], prefer_right),
        ([left, top, before - left, h], false),
        ([after, top, right - after, h], true),
    ]
    .into_iter()
    .filter(|([_, _, sw, sh], _)| *sw >= min_width && *sh >= min_height)
    .map(|(space, on_right)| {
        let bounds = dock_bounds(space, scale, on_right);
        let size = i64::from(bounds[2]) * i64::from(bounds[3]);
        let free = i64::from(space[2]) * i64::from(space[3]);
        ((switch == Some(on_right), size, free), bounds)
    })
    .max_by_key(|(score, _)| *score)
    .map(|(_, bounds)| bounds)
}

const TOO_LARGE: &str =
    "There’s no room for the guide beside this selection. Close it and circle a smaller area.";

fn place_guide(
    window: &WebviewWindow,
    avoid: Option<[i32; 4]>,
    switch: bool,
) -> Result<(), &'static str> {
    let monitor = window.current_monitor().ok().flatten().ok_or(ERR)?;
    let area = monitor.work_area();
    let work = [
        area.position.x,
        area.position.y,
        area.size.width as i32,
        area.size.height as i32,
    ];
    let midpoint = work[0] + work[2] / 2;
    let side = if switch {
        Some(
            window.inner_position().map_err(|_| ERR)?.x
                + window.inner_size().map_err(|_| ERR)?.width as i32 / 2
                <= midpoint,
        )
    } else {
        None
    };
    let scale = monitor.scale_factor();
    let fitted = avoid.and_then(|r| free_dock(work, scale, r, side));
    // Still dock the error message, so a failed selection never leaves a
    // monitor-sized input surface covering the application.
    let [x, y, w, h] = fitted.unwrap_or_else(|| {
        let right = side.unwrap_or_else(|| {
            target(window).ok().is_none_or(|hwnd| {
                let mut r = RECT::default();
                (unsafe { GetWindowRect(hwnd as HWND, &mut r) }) == 0
                    || r.left + (r.right - r.left) / 2 <= midpoint
            })
        });
        dock_bounds(work, scale, right)
    });
    window
        .set_size(PhysicalSize::new(w as u32, h as u32))
        .map_err(|_| ERR)?;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|_| ERR)?;
    if avoid.is_some() && fitted.is_none() {
        return Err(TOO_LARGE);
    }
    Ok(())
}

// The owner can drag the panel during review. Preserve their placement unless
// it now covers the selected pixels. Never move the target or another app.
pub(super) fn clear_for_approval(window: &WebviewWindow) -> Result<(), &'static str> {
    let handle = window.hwnd().map_err(|_| ERR)?.0 as usize;
    let (selection, pilot, expanded) = window
        .state::<Board>()
        .0
        .lock()
        .map_err(|_| ERR)?
        .as_ref()
        .filter(|b| b.ink == handle)
        .map(|b| (b.selection, b.pilot, b.expanded))
        .ok_or(STALE)?;
    if pilot && !anchor(window).map_err(|_| STALE)?.active_for_pilot(handle) {
        return Err("Return to the selected app and reopen Pilot.");
    }
    let Some([x, y, w, h]) = selection else {
        return Ok(());
    };
    let mut r = RECT::default();
    if unsafe { GetWindowRect(handle as HWND, &mut r) } == 0 {
        return Err(STALE);
    }
    if overlaps([x, y, w, h], r) {
        if pilot {
            let monitor = window.current_monitor().ok().flatten().ok_or(PILOT_ERR)?;
            size_pilot(window, &monitor, [r.left, r.top], expanded, selection)?;
            // Query through the window dispatcher before testing Win32 hits,
            // so its queued move has been applied.
            window.inner_position().map_err(|_| PILOT_ERR)?;
        } else {
            place_guide(window, selection, false)?;
        }
    }
    if pilot {
        marker_visible(target(window).map_err(|_| STALE)?, [x, y, w, h], None)?;
    }
    Ok(())
}

#[tauri::command]
pub(super) async fn ink_board(
    window: WebviewWindow,
    mode: String,
    selection: Option<[i32; 4]>,
) -> Result<[i32; 2], String> {
    if window.label() != "ink" {
        return Err(ERR.into());
    }
    // Start native dragging immediately while the primary button is held.
    if mode == "drag" {
        window.start_dragging().map_err(|_| ERR)?;
        return Ok([0, 0]);
    }
    let origin = window.inner_position().map_err(|_| ERR)?;
    if is_pilot(&window) {
        let expanded = match mode.as_str() {
            "expand" => true,
            "compact" => false,
            "origin" => return Ok([origin.x, origin.y]),
            _ => return Err(PILOT_ERR.into()),
        };
        let handle = window.hwnd().map_err(|_| PILOT_ERR)?.0 as usize;
        let avoid = {
            let board = window.state::<Board>();
            let mut lock = board.0.lock().map_err(|_| PILOT_ERR)?;
            let b = lock
                .as_mut()
                .filter(|b| b.ink == handle && b.pilot)
                .ok_or(PILOT_ERR)?;
            b.expanded = expanded;
            b.selection
        };
        let monitor = window.current_monitor().ok().flatten().ok_or(PILOT_ERR)?;
        size_pilot(&window, &monitor, [origin.x, origin.y], expanded, avoid)?;
        return Ok([origin.x, origin.y]);
    }
    match mode.as_str() {
        "origin" => (),
        "summon" => {
            let handle = window.hwnd().map_err(|_| ERR)?.0 as usize;
            return window
                .state::<Board>()
                .0
                .lock()
                .map_err(|_| ERR)?
                .as_mut()
                .filter(|b| b.ink == handle)
                .and_then(|b| b.cursor.take())
                .ok_or_else(|| ERR.into());
        }
        "dock" | "move" => {
            let handle = window.hwnd().map_err(|_| ERR)?.0 as usize;
            let avoid = {
                let board = window.state::<Board>();
                let mut lock = board.0.lock().map_err(|_| ERR)?;
                let binding = lock.as_mut().filter(|b| b.ink == handle).ok_or(STALE)?;
                if mode == "dock" {
                    binding.selection = selection.map(|[x, y, w, h]| {
                        [origin.x.saturating_add(x), origin.y.saturating_add(y), w, h]
                    });
                }
                binding.selection
            };
            place_guide(&window, avoid, mode == "move")?;
        }
        _ => return Err(ERR.into()),
    }
    Ok([origin.x, origin.y])
}

// Sample the exact target only. A hit on another app, assistant toolbar or
// obscuring popup never counts as proof of a user action.
fn check_hits([x, y, w, h]: [i32; 4], mut owns: impl FnMut(i32, i32) -> bool) -> bool {
    if !(1..=16384).contains(&w) || !(1..=16384).contains(&h) {
        return false;
    }
    let (Some(right), Some(bottom)) = (x.checked_add(w - 1), y.checked_add(h - 1)) else {
        return false;
    };
    [x, x + w / 2, right]
        .into_iter()
        .all(|a| [y, y + h / 2, bottom].into_iter().all(|b| owns(a, b)))
}

// Only an existing illustration may wait behind its own guide. Keep
// checking all remaining samples for other windows, even after a guide hit.
fn marker_hits(
    rect: [i32; 4],
    target: usize,
    guide: Option<usize>,
    mut owner: impl FnMut(i32, i32) -> usize,
) -> Result<bool, &'static str> {
    let mut clear = true;
    let valid = check_hits(rect, |x, y| {
        let hit = owner(x, y);
        if hit != 0 && Some(hit) == guide {
            clear = false;
            true
        } else {
            hit == target
        }
    });
    valid.then_some(clear).ok_or(BLOCKED)
}

pub(in crate::desktop) fn marker_visible(
    hwnd: usize,
    rect: [i32; 4],
    guide: Option<usize>,
) -> Result<bool, &'static str> {
    let target = hwnd as HWND;
    if target.is_null() || unsafe { IsWindowVisible(target) == 0 || IsIconic(target) != 0 } {
        return Err(BLOCKED);
    }
    marker_hits(rect, hwnd, guide, |x, y| unsafe {
        GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as usize
    })
}

fn overlaps([x, y, w, h]: [i32; 4], r: RECT) -> bool {
    r.left < x.saturating_add(w) && r.right > x && r.top < y.saturating_add(h) && r.bottom > y
}

// Move only our own panel, before any approval. The actual capture derives a
// fresh client rectangle and independently checks the panel and target again.
pub(super) fn prepare_pilot_view(window: &WebviewWindow, hwnd: usize) -> Result<(), &'static str> {
    let pinned = anchor(window).map_err(|_| STALE)?;
    if pinned.current() != Some(hwnd) {
        return Err(STALE);
    }
    let client = pinned.pilot_client().ok_or(STALE)?;
    let handle = window.hwnd().map_err(|_| STALE)?.0 as usize;
    let state = window.state::<Board>();
    state
        .0
        .lock()
        .map_err(|_| STALE)?
        .as_mut()
        .filter(|b| b.pilot && b.ink == handle)
        .ok_or(STALE)?
        .selection = Some(client);
    clear_for_approval(window)
}

pub(in crate::desktop) fn pilot_visible(hwnd: usize, panel: usize, area: [i32; 4]) -> bool {
    use windows_sys::Win32::{
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow},
    };
    if panel == 0 || !visible(hwnd, area) {
        return false;
    }
    // Include small overlapping windows between the hit-test samples. Never
    // inspect their titles or contents. A single client is the pixel source.
    let mut above = hwnd as HWND;
    for _ in 0..256 {
        above = unsafe { GetWindow(above, GW_HWNDPREV) };
        if above.is_null() {
            return true;
        }
        if unsafe { IsWindowVisible(above) == 0 || IsIconic(above) != 0 } {
            continue;
        }
        let mut r = RECT::default();
        if unsafe { GetWindowRect(above, &mut r) } == 0 {
            return false;
        }
        if overlaps(area, r) {
            let mut hidden = 0u32;
            unsafe {
                DwmGetWindowAttribute(
                    above,
                    DWMWA_CLOAKED as u32,
                    std::ptr::from_mut(&mut hidden).cast(),
                    size_of::<u32>() as u32,
                )
            };
            if hidden == 0 {
                return false;
            }
        }
    }
    false
}

pub(in crate::desktop) fn visible(hwnd: usize, rect: [i32; 4]) -> bool {
    marker_visible(hwnd, rect, None) == Ok(true)
}

#[tauri::command]
pub(super) fn pointer_ink(window: WebviewWindow) -> Vec<diagram::Mark> {
    if window.label() != "pointer" {
        return vec![];
    }
    window
        .state::<Board>()
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map_or_else(Vec::new, |b| b.marks.clone())
}

pub(super) fn mark(
    window: &WebviewWindow,
    rect: Option<[i32; 4]>,
    marks: &[diagram::Mark],
) -> Result<(), String> {
    if !matches!(window.label(), "ink" | "main") {
        return Err(ERR.into());
    }
    let existing = window.get_webview_window("pointer");
    let pilot = is_pilot(window);
    let changed = {
        let board = window.state::<Board>();
        let mut binding = board.0.lock().unwrap();
        if pilot && let Some(b) = binding.as_mut() {
            b.selection = rect;
        }
        if let Some(b) = binding.as_mut()
            && b.marks != marks
        {
            b.marks = marks.to_vec();
            true
        } else {
            false
        }
    };
    let Some([x, y, w, h]) = rect else {
        if let Some(marker) = existing {
            marker.hide().map_err(|_| ERR)?;
            if changed {
                let _ = marker.emit_to("pointer", "pointer-changed", ());
            }
        }
        return Ok(());
    };
    let place = || -> Result<bool, String> {
        let hwnd = target(window)?;
        if pilot {
            clear_for_approval(window)?;
        }
        let guide = if marks.is_empty() {
            None
        } else {
            Some(window.hwnd().map_err(|_| ERR)?.0 as usize)
        };
        if !marker_visible(hwnd, [x, y, w, h], guide)? {
            return Ok(false);
        }
        let marker = match existing {
            Some(marker) => {
                if changed {
                    marker
                        .emit_to("pointer", "pointer-changed", ())
                        .map_err(|_| ERR)?;
                }
                marker
            }
            None => {
                let marker = tauri::WebviewWindowBuilder::new(
                    window.app_handle(),
                    "pointer",
                    tauri::WebviewUrl::App("index.html".into()),
                )
                .title("J.A.R.V.I.S. · Pointer")
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .content_protected(pilot)
                .focusable(false)
                .focused(false)
                .visible(false)
                .build()
                .map_err(|_| ERR)?;
                if marker
                    .set_ignore_cursor_events(true)
                    .and_then(|_| marker.set_enabled(false))
                    .is_err()
                {
                    let _ = marker.destroy();
                    return Err(ERR.into());
                }
                marker
            }
        };
        marker
            .set_position(PhysicalPosition::new(
                x.saturating_sub(20),
                y.saturating_sub(20),
            ))
            .map_err(|_| ERR)?;
        marker
            .set_size(PhysicalSize::new((w + 40) as u32, (h + 40) as u32))
            .map_err(|_| ERR)?;
        if target(window)? != hwnd {
            return Err(BLOCKED.into());
        }
        if !marker_visible(hwnd, [x, y, w, h], guide)? {
            return Ok(false);
        }
        marker.show().map_err(|_| ERR)?;
        if pilot {
            let origin = window.inner_position().map_err(|_| PILOT_ERR)?;
            let size = window.inner_size().map_err(|_| PILOT_ERR)?;
            let dx =
                f64::from(x) + f64::from(w) / 2. - f64::from(origin.x) - f64::from(size.width) / 2.;
            let dy = f64::from(y) + f64::from(h) / 2.
                - f64::from(origin.y)
                - f64::from(size.height) / 2.;
            let _ = window.emit_to(
                "ink",
                "guide-status",
                serde_json::json!({
                    "kind":"pilot_direction", "degrees":dy.atan2(dx).to_degrees()
                }),
            );
        }
        Ok(true)
    };
    match place() {
        Ok(true) => Ok(()),
        // Clear the cached strokes too, so the next clear tick redraws them.
        Ok(false) => mark(window, None, &[]),
        Err(error) => {
            if let Some(marker) = window.get_webview_window("pointer") {
                let _ = marker.hide();
            }
            Err(error)
        }
    }
}

pub(super) fn destroyed(window: &tauri::Window) {
    let binding = window.state::<Board>().0.lock().unwrap().take();
    if let Some(marker) = window.get_webview_window("pointer") {
        let _ = marker.destroy();
    }
    if binding.is_some_and(|b| !b.external)
        && let Some(main) = window.get_webview_window("main")
    {
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pilot_panel_exclusion_detects_a_small_overlap_between_samples() {
        let r = RECT {
            left: -142,
            top: 57,
            right: -4,
            bottom: 287,
        };
        assert!(overlaps([-1920, 0, 1800, 1000], r));
        assert!(!overlaps([-1920, 0, 1778, 1000], r));
    }

    #[test]
    fn pilot_clamps_to_mixed_dpi_work_area_and_leaves_the_target_visible() {
        let area = [-1920, -450, 1870, 1010];
        for scale in [1., 1.25, 1.5, 2.] {
            for expanded in [false, true] {
                for pointer in [[-1919, -440], [-55, 550], [-1100, 150]] {
                    let [x, y, w, h] = pilot_bounds(area, scale, pointer, expanded, None).unwrap();
                    assert!(x >= -1920 && y >= -450 && x + w <= -50 && y + h <= 560);
                    let avoid = [x + 150, y + 80, 100, 70];
                    let [a, b, c, d] =
                        pilot_bounds(area, scale, [x, y], expanded, Some(avoid)).unwrap();
                    assert!(a + c <= x + 150 || a >= x + 250 || b + d <= y + 80 || b >= y + 150);
                }
            }
        }
        assert_eq!(pilot_bounds(area, 1.5, [0, 0], false, Some(area)), None);
        assert_eq!(
            pilot_bounds(area, 1., [0, 0], true, Some([i32::MAX, 0, 1, 1])),
            None
        );
    }

    #[test]
    fn pilot_rejects_an_obscuring_popup_or_stale_marker() {
        assert!(marker_hits([20, 20, 8, 8], 77, None, |_, _| 78).is_err());
        assert!(marker_hits([20, 20, 8, 8], 77, None, |_, _| 77).unwrap());
        assert!(marker_hits([20, 20, 8, 8], 77, None, |_, _| 0).is_err());
    }
    #[test]
    fn guidance_dock_respects_negative_areas_taskbar_offsets_and_scaling() {
        for (area, scale) in [
            ([-2560, -504, 2560, 1400], 1.5),
            ([60, 28, 820, 520], 1.25),
            ([0, 0, 300, 320], 2.),
        ] {
            let [left, top, width, height] = area;
            for right in [false, true] {
                let [x, y, w, h] = dock_bounds(area, scale, right);
                assert!(x >= left && y >= top && x + w <= left + width && y + h <= top + height);
                assert!(w > 0 && h > 0);
            }
        }
    }

    #[test]
    fn guidance_dock_keeps_the_entire_selection_clear_at_125_percent() {
        let work = [0, 0, 1366, 728];
        let centered = [365, 152, 636, 397];
        for right in [true, false] {
            let [x, y, w, h] = free_dock(work, 1.25, centered, Some(right)).unwrap();
            assert!(x >= 0 && y >= 0 && x + w <= 1366 && y + h <= 728);
            assert!(w >= 310 && h >= 195);
            if right {
                assert!(x >= 1001)
            } else {
                assert!(x + w <= 365)
            }
        }
        // Only the short strip above this wide selection can fit the controls.
        let [_, y, _, h] = free_dock(work, 1.25, [100, 220, 1140, 343], None).unwrap();
        assert!(y + h <= 220 && h >= 195);
        let [_, y, _, h] = free_dock(work, 1.25, [100, 75, 1140, 415], None).unwrap();
        assert!(y >= 490 && y + h <= 728);
    }

    #[test]
    fn guidance_dock_preserves_full_size_and_rejects_no_space_or_invalid_bounds() {
        let work = [-1920, -200, 1920, 1040];
        let [x, y, w, h] = free_dock(work, 1.5, [-510, -130, 430, 850], None).unwrap();
        assert_eq!([w, h], [593, 660]);
        assert!(x >= -1920 && x + w <= -510 && y >= -200 && y + h <= 840);
        assert!(free_dock(work, 1.5, work, None).is_none());
        assert!(free_dock(work, 1.5, [i32::MAX, 0, 50, 50], None).is_none());
        assert!(free_dock(work, 1.5, [0, 0, -20, 50], None).is_none());
    }

    #[test]
    fn guidance_drag_only_suspends_drawings_for_our_own_guide() {
        let rect = [-100, 20, 30, 10];
        let target = 7;
        let guide = 9;
        let crossing = |x, _| if x < -90 { guide } else { target };
        assert_eq!(marker_hits(rect, target, Some(guide), crossing), Ok(false));
        assert_eq!(
            marker_hits(rect, target, Some(guide), |_, _| target),
            Ok(true)
        );
        // Captures and control checks must still see only the exact target.
        assert!(marker_hits(rect, target, None, crossing).is_err());
        assert!(
            marker_hits(rect, target, Some(guide), |x, _| if x < -90 {
                guide
            } else {
                11
            })
            .is_err()
        );
        assert!(marker_hits(rect, target, Some(guide), |_, _| 0).is_err());
    }

    #[test]
    fn guidance_rejects_occluded_and_overflowing_marks() {
        let rect = [-100, 20, 30, 10];
        assert!(check_hits(rect, |x, y| (-100..-70).contains(&x)
            && (20..30).contains(&y)));
        assert!(!check_hits(rect, |x, y| (x, y) != (-85, 25)));
        assert!(!check_hits([i32::MAX, 0, 3, 2], |_, _| true));
        assert!(!check_hits([0, 0, 0, 10], |_, _| true));
    }
}
