use super::{WindowIdentity, identity, is_application};
use crate::agent::{
    tools::{ToolCancellation, ToolError, ToolResult},
    windows::{
        Handle,
        control::{ActionLog, next_id, outcome},
        processes, ticks,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    mem::size_of,
    ptr::null_mut,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::{
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcessToken},
    },
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            GetForegroundWindow, GetPropW, GetWindowRect, IsIconic, IsZoomed, MONITORINFOF_PRIMARY,
            RemovePropW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER,
            SetForegroundWindow, SetPropW, SetWindowPos, ShowWindow,
        },
    },
};

#[derive(Clone, Copy)]
struct Tracked {
    identity: WindowIdentity,
    created: u64,
    marker: usize,
}

pub(in crate::agent) struct Targets {
    scope: u64,
    property: Vec<u16>,
    entries: Mutex<HashMap<String, Tracked>>,
}

impl Targets {
    pub(in crate::agent) fn new() -> Self {
        let scope = next_id();
        Self {
            scope,
            property: format!("Jarvis.Window.{}.{scope}", std::process::id())
                .encode_utf16()
                .chain([0])
                .collect(),
            entries: Mutex::default(),
        }
    }

    pub(super) fn track(
        &self,
        hwnd: HWND,
        expected: WindowIdentity,
        cancel: &ToolCancellation,
    ) -> Option<String> {
        let created = process_creation(expected.process_id)?;
        let mut entries = self.entries.lock().ok()?;
        if let Some((id, _)) = entries
            .iter()
            .find(|(_, tracked)| tracked.identity == expected && self.current(hwnd, **tracked))
        {
            return Some(id.clone());
        }
        if entries.len() >= super::MAX_WINDOW_IDS || identity(hwnd) != Some(expected) {
            return None;
        }
        cancel.check().ok()?;
        let marker = entries.len() + 1;
        if unsafe { SetPropW(hwnd, self.property.as_ptr(), marker as _) } == 0 {
            return None;
        }
        let tracked = Tracked {
            identity: expected,
            created,
            marker,
        };
        let id = format!("window-{}-{marker}", self.scope);
        entries.insert(id.clone(), tracked);
        self.current(hwnd, tracked).then_some(id)
    }

    fn current(&self, hwnd: HWND, expected: Tracked) -> bool {
        identity(hwnd) == Some(expected.identity)
            && process_creation(expected.identity.process_id) == Some(expected.created)
            && is_application(hwnd, true)
            && unsafe { GetPropW(hwnd, self.property.as_ptr()) } as usize == expected.marker
    }

    fn get(&self, id: &str) -> ToolResult<Tracked> {
        self.entries
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .ok_or(ToolError::StaleTarget)
    }
}

impl Drop for Targets {
    fn drop(&mut self) {
        for tracked in self.entries.get_mut().unwrap().values() {
            let hwnd = tracked.identity.handle as HWND;
            if unsafe { GetPropW(hwnd, self.property.as_ptr()) } as usize == tracked.marker {
                unsafe { RemovePropW(hwnd, self.property.as_ptr()) };
            }
        }
    }
}

pub(super) fn process_creation(pid: u32) -> Option<u64> {
    let (mut current, mut target) = (0, 0);
    if unsafe {
        ProcessIdToSessionId(std::process::id(), &mut current) == 0
            || ProcessIdToSessionId(pid, &mut target) == 0
            || current != target
            || current == 0
    } {
        return None;
    }
    let process = processes::open(pid)?;
    if !limited_token(unsafe { GetCurrentProcess() }) || !limited_token(process.raw()) {
        return None;
    }
    creation_time(&process)
}

pub(in crate::agent) fn creation_time(process: &Handle) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    let mut exit_code = 0;
    (unsafe {
        GetProcessTimes(
            process.raw(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        ) != 0
            && GetExitCodeProcess(process.raw(), &mut exit_code) != 0
            && exit_code == 259
    })
    .then(|| ticks(created))
}

pub(in crate::agent) fn limited_token(process: windows_sys::Win32::Foundation::HANDLE) -> bool {
    let mut raw = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return false;
    }
    let Some(token) = Handle::from_raw(raw) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            std::ptr::from_mut(&mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        ) != 0
            && elevation.TokenIsElevated == 0
    }
}

pub(in crate::agent) struct PhysicalCoordinates(DPI_AWARENESS_CONTEXT);

impl PhysicalCoordinates {
    pub(in crate::agent) fn enter() -> ToolResult<Self> {
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.is_null() {
            return Err(ToolError::WindowsApi(
                "Could not establish physical desktop coordinates.",
            ));
        }
        Ok(Self(previous))
    }
}

impl Drop for PhysicalCoordinates {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct Bounds {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Bounds {
    pub(super) fn from_rect(rect: RECT) -> Option<Self> {
        Some(Self {
            x: rect.left,
            y: rect.top,
            width: rect.right.checked_sub(rect.left)?,
            height: rect.bottom.checked_sub(rect.top)?,
        })
    }

    fn fits(self, area: Self) -> bool {
        self.width >= 120
            && self.height >= 80
            && self.x >= area.x
            && self.y >= area.y
            && i64::from(self.x) + i64::from(self.width)
                <= i64::from(area.x) + i64::from(area.width)
            && i64::from(self.y) + i64::from(self.height)
                <= i64::from(area.y) + i64::from(area.height)
    }
}

pub(super) fn bounds(hwnd: HWND) -> Option<Bounds> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0)
        .then(|| Bounds::from_rect(rect))
        .flatten()
}

pub(super) fn dpi(hwnd: HWND) -> Option<u32> {
    let value = unsafe { GetDpiForWindow(hwnd) };
    (value != 0).then_some(value)
}

#[derive(Serialize)]
struct Display {
    desktop: Bounds,
    work_area: Bounds,
    primary: bool,
}

fn displays(cancel: &ToolCancellation) -> ToolResult<Vec<Display>> {
    let mut result = Vec::<Display>::new();
    cancel.check()?;
    let ok = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(collect_display),
            std::ptr::from_mut(&mut result) as LPARAM,
        )
    };
    if ok == 0 || result.is_empty() {
        return Err(ToolError::WindowsApi(
            "Could not enumerate all desktop work areas.",
        ));
    }
    Ok(result)
}

unsafe extern "system" fn collect_display(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    // EnumDisplayMonitors provides this context synchronously.
    let result = unsafe { &mut *(data as *mut Vec<Display>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if result.len() >= 32 || unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return 0;
    }
    let (Some(desktop), Some(work_area)) = (
        Bounds::from_rect(info.rcMonitor),
        Bounds::from_rect(info.rcWork),
    ) else {
        return 0;
    };
    result.push(Display {
        desktop,
        work_area,
        primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}

pub(in crate::agent) fn geometry(cancel: &ToolCancellation) -> ToolResult<Value> {
    let _dpi = PhysicalCoordinates::enter()?;
    Ok(json!({"units":"physical_pixels","displays":displays(cancel)?}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct MoveArgs {
    pub window_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl MoveArgs {
    pub(in crate::agent) fn action(&self) -> WindowAction {
        WindowAction::MoveResize(Bounds {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        })
    }
}

#[derive(Clone, Copy)]
pub(in crate::agent) enum WindowAction {
    Focus,
    Minimize,
    Maximize,
    Restore,
    MoveResize(Bounds),
}

struct WindowState {
    foreground: bool,
    mode: &'static str,
    geometry: Option<Bounds>,
}

impl WindowState {
    fn query(hwnd: HWND) -> Self {
        Self {
            foreground: unsafe { GetForegroundWindow() } == hwnd,
            mode: if unsafe { IsIconic(hwnd) } != 0 {
                "minimized"
            } else if unsafe { IsZoomed(hwnd) } != 0 {
                "maximized"
            } else {
                "normal"
            },
            geometry: bounds(hwnd),
        }
    }

    fn matches(&self, action: WindowAction) -> bool {
        match action {
            WindowAction::Focus => self.foreground,
            WindowAction::Minimize => self.mode == "minimized",
            WindowAction::Maximize => self.mode == "maximized",
            WindowAction::Restore => self.mode == "normal",
            WindowAction::MoveResize(target) => {
                self.mode == "normal" && self.geometry == Some(target)
            }
        }
    }

    fn observed(&self) -> Value {
        json!({"foreground":self.foreground,"state":self.mode,"bounds":self.geometry})
    }
}

pub(in crate::agent) fn manage(
    targets: &Targets,
    action: WindowAction,
    name: &'static str,
    id: &str,
    log: &ActionLog,
    cancel: &ToolCancellation,
) -> ToolResult<Value> {
    let _dpi = PhysicalCoordinates::enter()?;
    let target = targets.get(id)?;
    let hwnd = target.identity.handle as HWND;
    let bounds = match action {
        WindowAction::MoveResize(bounds) => {
            if !displays(cancel)?.iter().any(|m| bounds.fits(m.work_area)) {
                return Err(ToolError::Invalid(
                    "Use positive dimensions of at least 120 by 80 pixels entirely within one monitor work area.",
                ));
            }
            Some(bounds)
        }
        _ => None,
    };
    if !targets.current(hwnd, target) {
        return Err(ToolError::StaleTarget);
    }
    let request = json!({"window_id":id,"bounds":bounds});
    let before = WindowState::query(hwnd);
    if !targets.current(hwnd, target) {
        return Err(ToolError::StaleTarget);
    }
    if before.matches(action) {
        return Ok(
            json!({"action":name,"validated_request":request,"permission":"granted",
            "attempted":false,"outcome":"already_satisfied","observed":before.observed()}),
        );
    }
    if bounds.is_some() && before.mode != "normal" {
        return Err(ToolError::Invalid(
            "Restore this window to normal state before moving or resizing it.",
        ));
    }
    log.admit(name, &request, cancel)?;
    let api = unsafe {
        match action {
            WindowAction::Focus => Some(SetForegroundWindow(hwnd) != 0),
            WindowAction::MoveResize(b) => Some(
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    b.x,
                    b.y,
                    b.width,
                    b.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                ) != 0,
            ),
            WindowAction::Minimize | WindowAction::Maximize | WindowAction::Restore => {
                let command = match action {
                    WindowAction::Minimize => SW_MINIMIZE,
                    WindowAction::Maximize => SW_MAXIMIZE,
                    _ => SW_RESTORE,
                };
                // ShowWindow does not return success.
                ShowWindow(hwnd, command);
                None
            }
        }
    };
    let deadline = Instant::now() + Duration::from_millis(650);
    let mut observed = Value::Null;
    let status = loop {
        if !targets.current(hwnd, target) {
            break if api == Some(false) {
                "failed"
            } else {
                "unknown"
            };
        }
        let state = WindowState::query(hwnd);
        if !targets.current(hwnd, target) {
            break "unknown";
        }
        observed = state.observed();
        if state.matches(action) {
            break "verified";
        }
        if api == Some(false) {
            break "failed";
        }
        if cancel.check().is_err() {
            break "cancelled_unknown";
        }
        if Instant::now() >= deadline {
            break if observed != before.observed() {
                "partial"
            } else {
                "unverified"
            };
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    log.record(name, status);
    let mut result = outcome(name, request, api.unwrap_or(false), status, observed);
    result["api_accepted"] = json!(api);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_geometry_checks_each_negative_and_positive_work_area() {
        let left = Bounds {
            x: -2560,
            y: -200,
            width: 2560,
            height: 1400,
        };
        let right = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let right_half = Bounds {
            x: 960,
            y: 0,
            width: 960,
            height: 1040,
        };
        assert!(right_half.fits(right));
        assert!(
            Bounds {
                x: -2560,
                y: 0,
                ..right_half
            }
            .fits(left)
        );
        assert!(
            !Bounds {
                x: -480,
                ..right_half
            }
            .fits(left)
        );
        assert!(
            !Bounds {
                x: -480,
                ..right_half
            }
            .fits(right)
        );
        assert!(
            !Bounds {
                width: 0,
                ..right_half
            }
            .fits(right)
        );
        assert!(
            !Bounds {
                x: i32::MAX,
                ..right_half
            }
            .fits(right)
        );
    }

    #[test]
    #[ignore = "creates and manipulates only a temporary native window on the interactive desktop"]
    fn windows_controls_and_revalidates_a_temporary_window() {
        use windows_sys::{
            Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
            },
            core::w,
        };
        struct Fixture(HWND);
        impl Drop for Fixture {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let cancel = ToolCancellation::default();
        let _dpi = PhysicalCoordinates::enter().unwrap();
        let areas = displays(&cancel).unwrap();
        let work = areas.iter().find(|area| area.primary).unwrap().work_area;
        let fixture = Fixture(unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!("J.A.R.V.I.S. disposable test window"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                work.x + 20,
                work.y + 20,
                420,
                320,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        });
        let hwnd = fixture.0;
        assert!(!hwnd.is_null());
        let targets = Targets::new();
        let target = identity(hwnd).unwrap();
        let id = targets
            .track(hwnd, target, &cancel)
            .expect("fixture must be eligible for desktop control");
        let log = ActionLog::default();
        for (action, name) in [
            (WindowAction::Focus, "focus_window"),
            (WindowAction::Minimize, "minimize_window"),
            (WindowAction::Restore, "restore_window"),
            (WindowAction::Maximize, "maximize_window"),
            (WindowAction::Restore, "restore_window"),
            (
                WindowAction::MoveResize(Bounds {
                    x: work.x + 34,
                    y: work.y + 36,
                    width: 390,
                    height: 285,
                }),
                "move_resize_window",
            ),
        ] {
            // A fresh log also simulates each new objective without an earlier action ID.
            let result =
                manage(&targets, action, name, &id, &ActionLog::default(), &cancel).unwrap();
            if name == "focus_window" {
                assert_eq!(
                    result["observed"]["foreground"],
                    unsafe { GetForegroundWindow() } == hwnd
                );
            } else {
                assert!(
                    matches!(
                        result["outcome"].as_str(),
                        Some("verified" | "already_satisfied")
                    ),
                    "{result}"
                );
                assert!(WindowState::query(hwnd).matches(action));
            }
        }
        // The same handle, process and thread are insufficient after a window-instance marker disappears.
        let original = targets.get(&id).unwrap();
        unsafe { RemovePropW(hwnd, targets.property.as_ptr()) };
        assert!(!targets.current(hwnd, original));
        assert!(matches!(
            manage(
                &targets,
                WindowAction::Minimize,
                "minimize_window",
                &id,
                &log,
                &cancel
            ),
            Err(ToolError::StaleTarget)
        ));
        let new = targets.track(hwnd, target, &cancel).unwrap();
        assert_ne!(new, id);
        assert!(targets.current(hwnd, targets.get(&new).unwrap()));
    }
}
