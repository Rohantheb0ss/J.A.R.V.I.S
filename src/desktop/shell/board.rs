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
    anchor: Option<Anchor>,
    intro: Option<screen::Intro>,
    marks: Vec<diagram::Mark>,
    selection: Option<[i32; 4]>,
    cursor: Option<[i32; 2]>,
}

pub(super) async fn toggle(main: WebviewWindow, external: bool) -> Result<(), &'static str> {
    open(main, external, None).await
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
    let selection = window
        .state::<Board>()
        .0
        .lock()
        .map_err(|_| ERR)?
        .as_ref()
        .filter(|b| b.ink == handle)
        .ok_or(STALE)?
        .selection;
    let Some([x, y, w, h]) = selection else {
        return Ok(());
    };
    let mut r = RECT::default();
    if unsafe { GetWindowRect(handle as HWND, &mut r) } == 0 {
        return Err(STALE);
    }
    if r.left < x.saturating_add(w) && r.right > x && r.top < y.saturating_add(h) && r.bottom > y {
        place_guide(window, selection, false)?;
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
    let changed = {
        let board = window.state::<Board>();
        let mut binding = board.0.lock().unwrap();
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
