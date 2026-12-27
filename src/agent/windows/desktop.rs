pub(in crate::agent) mod actions;
mod hosted;
pub(in crate::agent) use hosted::InspectionTarget;

use super::{Access, cancelled, collection, limit, processes, wide_label};
use crate::agent::tools::{ToolCancellation, ToolError, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    mem::size_of,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    UI::WindowsAndMessaging::{
        EnumWindows, GCW_ATOM, GW_OWNER, GWL_EXSTYLE, GetClassLongW, GetClassNameW,
        GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        IsZoomed, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    },
};

const MAX_WINDOW_SCAN: usize = 1024;
const MAX_WINDOW_IDS: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct ListArgs {
    pub limit: u32,
    #[serde(default)]
    pub include_title: bool,
    pub name_contains: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct ActiveArgs {
    #[serde(default)]
    pub include_title: bool,
}

#[derive(Clone)]
pub(in crate::agent) struct Inspection {
    pub access: Access,
    ids: Arc<Mutex<HashMap<WindowIdentity, usize>>>,
    pub targets: Option<Arc<actions::Targets>>,
    ui_windows: Option<Arc<Mutex<HashMap<InspectionTarget, usize>>>>,
}

impl Inspection {
    pub fn new(access: Access) -> Self {
        Self {
            access,
            ids: Arc::default(),
            targets: None,
            ui_windows: None,
        }
    }

    pub fn enable_management(&mut self) {
        self.targets = Some(Arc::new(actions::Targets::new()));
    }

    pub fn enable_ui(&mut self) {
        self.ui_windows = Some(Arc::default());
    }

    #[cfg(test)]
    pub(in crate::agent) fn fixture_alias(
        &self,
        fixture: &crate::agent::visual::TestFixture,
    ) -> String {
        let hwnd = fixture.identity.window().unwrap();
        let identity = identity(hwnd).unwrap();
        let cancel = ToolCancellation::default();
        let target = Some(InspectionTarget::fixture(fixture));
        self.alias(hwnd, identity, target, &cancel).unwrap()
    }

    // The trusted desktop shell snapshots the foreground HWND before taking focus.
    // Never enumerate neighbours or substitute the current foreground window.
    #[cfg(feature = "desktop")]
    pub(in crate::agent) fn guide_alias(
        &self,
        hwnd: HWND,
        cancel: &ToolCancellation,
    ) -> ToolResult<String> {
        let target = InspectionTarget::guide_at(hwnd, cancel)?;
        self.alias(hwnd, target.frame().identity, Some(target), cancel)
            .ok_or(ToolError::StaleTarget)
    }

    pub fn ui_window(&self, id: &str) -> ToolResult<InspectionTarget> {
        let index = id
            .strip_prefix("window-")
            .and_then(|id| id.parse::<usize>().ok())
            .ok_or(ToolError::StaleTarget)?;
        self.ui_windows
            .as_ref()
            .and_then(|windows| {
                windows
                    .lock()
                    .ok()?
                    .iter()
                    .find_map(|(pin, &value)| (value == index).then(|| pin.clone()))
            })
            .ok_or(ToolError::StaleTarget)
    }

    fn alias(
        &self,
        hwnd: HWND,
        identity: WindowIdentity,
        target: Option<InspectionTarget>,
        signal: &ToolCancellation,
    ) -> Option<String> {
        match &self.targets {
            Some(targets) => targets.track(hwnd, identity, signal),
            None => {
                let Some(windows) = &self.ui_windows else {
                    return self.id(identity);
                };
                let pin = target?;
                let mut windows = windows.lock().ok()?;
                let next = windows.len() + 1;
                if next > MAX_WINDOW_IDS && !windows.contains_key(&pin) {
                    return None;
                }
                Some(format!("window-{}", windows.entry(pin).or_insert(next)))
            }
        }
    }

    fn id(&self, identity: WindowIdentity) -> Option<String> {
        let mut ids = self.ids.lock().ok()?;
        let next = ids.len() + 1;
        if next > MAX_WINDOW_IDS && !ids.contains_key(&identity) {
            return None;
        }
        Some(format!("window-{}", ids.entry(identity).or_insert(next)))
    }

    fn check_titles(&self, requested: bool) -> ToolResult<()> {
        if requested && self.access != Access::WindowTitles {
            return Err(ToolError::DeniedTitles);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct WindowIdentity {
    handle: usize,
    process_id: u32,
    thread_id: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(in crate::agent) struct PinnedWindow {
    identity: WindowIdentity,
    created: u64,
    class: u32,
    #[cfg(test)]
    #[serde(skip)]
    fixture: Option<crate::agent::visual::FixtureIdentity>,
}

impl PinnedWindow {
    fn new(expected: WindowIdentity) -> Option<Self> {
        Self::pin(expected, actions::process_creation(expected.process_id)?)
    }

    fn pin(expected: WindowIdentity, created: u64) -> Option<Self> {
        let hwnd = expected.handle as HWND;
        let class = unsafe { GetClassLongW(hwnd, GCW_ATOM) };
        (class != 0 && is_current(hwnd, expected) && is_application(hwnd, false)).then_some(Self {
            identity: expected,
            created,
            class,
            #[cfg(test)]
            fixture: None,
        })
    }

    // GitHub's Windows runner is elevated. Only an owned practice window or one
    // of its children may use fixture identity in place of application discovery.
    #[cfg(test)]
    fn fixture(owner: crate::agent::visual::FixtureIdentity, hwnd: HWND) -> Option<Self> {
        if owner.window().ok()? != hwnd && !owner.covers(hwnd).ok()? {
            return None;
        }
        let expected = identity(hwnd)?;
        if expected.process_id != std::process::id() {
            return None;
        }
        if let Some(pin) = Self::new(expected) {
            return Some(pin);
        }
        let process = processes::open(expected.process_id)?;
        let mut pin = Self::pin(expected, actions::creation_time(&process)?)?;
        pin.fixture = Some(owner);
        Some(pin)
    }

    pub fn window(self) -> ToolResult<HWND> {
        #[cfg(test)]
        if let Some(owner) = self.fixture {
            return (Self::fixture(owner, self.identity.handle as HWND) == Some(self))
                .then_some(self.identity.handle as HWND)
                .ok_or(ToolError::StaleTarget);
        }
        if Self::new(self.identity) != Some(self) {
            return Err(ToolError::StaleTarget);
        }
        Ok(self.identity.handle as HWND)
    }

    pub fn process_id(self) -> u32 {
        self.identity.process_id
    }

    pub fn app_name(self) -> Option<String> {
        processes::open(self.process_id())
            .as_ref()
            .and_then(processes::image_name)
    }

    pub fn preview_bounds(self) -> ToolResult<String> {
        let _dpi = actions::PhysicalCoordinates::enter()?;
        let hwnd = self.window()?;
        let mut rect = RECT::default();
        let size = if unsafe { GetWindowRect(hwnd, &mut rect) } != 0 {
            dimensions(rect)
        } else {
            None
        };
        self.window()?;
        Ok(size.map_or_else(
            || "screen bounds unavailable".to_owned(),
            |(width, height)| format!("screen ({}, {}), {width} x {height}", rect.left, rect.top),
        ))
    }
}

#[derive(Serialize)]
struct Window {
    window_id: Option<String>,
    process_id: u32,
    app_name: Option<String>,
    state: &'static str,
    width_px: Option<u32>,
    height_px: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bounds: Option<actions::Bounds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    window_dpi: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hosted: Option<hosted::Summary>,
}

pub(in crate::agent) fn windows(
    inspection: &Inspection,
    args: ListArgs,
    signal: &ToolCancellation,
) -> ToolResult<Value> {
    inspection.check_titles(args.include_title)?;
    let _dpi = actions::PhysicalCoordinates::enter()?;
    let limit = limit(args.limit)?;
    let query = args
        .name_contains
        .as_deref()
        .map(super::query)
        .transpose()?;
    let (handles, mut partial) = enumerate(
        signal,
        if query.is_some() {
            MAX_WINDOW_SCAN
        } else {
            limit + 1
        },
    )?;
    let mut rows = Vec::new();
    for hwnd in handles {
        cancelled(signal)?;
        let Some(identity) = identity(hwnd) else {
            partial = true;
            continue;
        };
        let app_name = processes::open(identity.process_id)
            .as_ref()
            .and_then(processes::image_name);
        let title = args
            .include_title
            .then(|| read_title(hwnd, identity.process_id));
        let target = inspection
            .ui_windows
            .as_ref()
            .and_then(|_| InspectionTarget::discover(identity, app_name.as_deref(), signal));
        cancelled(signal)?;
        let hosted = target.as_ref().and_then(InspectionTarget::hosted_summary);
        if !matches_query(
            query.as_deref(),
            app_name.as_deref(),
            title.as_ref().and_then(|title| title.as_deref()),
        ) && !hosted
            .as_ref()
            .and_then(|info| info.app_name.as_deref())
            .is_some_and(|name| matches_query(query.as_deref(), Some(name), None))
        {
            partial |= app_name.is_none() || title == Some(None);
            continue;
        }
        let mut bounds = RECT::default();
        let size = if unsafe { GetWindowRect(hwnd, &mut bounds) } != 0 {
            dimensions(bounds)
        } else {
            None
        };
        let state = window_state(hwnd);
        if !is_current(hwnd, identity) {
            partial = true;
            continue;
        }
        let window_id = inspection.alias(hwnd, identity, target, signal);
        partial |=
            window_id.is_none() || app_name.is_none() || size.is_none() || title == Some(None);
        rows.push(Window {
            window_id,
            process_id: identity.process_id,
            app_name,
            state,
            width_px: size.map(|pair| pair.0),
            height_px: size.map(|pair| pair.1),
            bounds: size.and_then(|_| actions::Bounds::from_rect(bounds)),
            window_dpi: actions::dpi(hwnd),
            title,
            hosted,
        });
        if rows.len() > limit {
            break;
        }
    }
    Ok(collection("windows", rows, limit, partial))
}

pub(in crate::agent) fn active(
    inspection: &Inspection,
    args: ActiveArgs,
    signal: &ToolCancellation,
) -> ToolResult<Value> {
    active_from(inspection, args, signal, || unsafe {
        GetForegroundWindow()
    })
}

fn active_from(
    inspection: &Inspection,
    args: ActiveArgs,
    signal: &ToolCancellation,
    foreground: impl Fn() -> HWND,
) -> ToolResult<Value> {
    inspection.check_titles(args.include_title)?;
    cancelled(signal)?;
    let _dpi = actions::PhysicalCoordinates::enter()?;
    let hwnd = foreground();
    let unavailable = || json!({"status":"unavailable","window":null});
    let Some(identity) = identity(hwnd).filter(|_| is_application(hwnd, false)) else {
        return Ok(unavailable());
    };
    let app_name = processes::open(identity.process_id)
        .as_ref()
        .and_then(processes::image_name);
    let title = args
        .include_title
        .then(|| read_title(hwnd, identity.process_id));
    let bounds = actions::bounds(hwnd);
    let state = window_state(hwnd);
    let target = inspection
        .ui_windows
        .as_ref()
        .and_then(|_| InspectionTarget::discover(identity, app_name.as_deref(), signal));
    cancelled(signal)?;
    let hosted = target.as_ref().and_then(InspectionTarget::hosted_summary);
    let window_id = inspection.alias(hwnd, identity, target, signal);
    if !is_current(hwnd, identity) || foreground() != hwnd {
        return Ok(unavailable());
    }
    let partial =
        app_name.is_none() || window_id.is_none() || title == Some(None) || bounds.is_none();
    let mut window = json!({"window_id":window_id,"process_id":identity.process_id,"app_name":app_name,"state":state,"bounds":bounds,"window_dpi":actions::dpi(hwnd)});
    if let Some(title) = title {
        window["title"] = json!(title);
    }
    if let Some(hosted) = hosted {
        window["hosted"] = json!(hosted);
    }
    Ok(json!({"status":if partial {"partial"} else {"available"},"window":window}))
}

fn matches_query(query: Option<&str>, app: Option<&str>, title: Option<&str>) -> bool {
    query.is_none_or(|query| {
        [app, title]
            .into_iter()
            .flatten()
            .any(|label| label.to_lowercase().contains(query))
    })
}

fn window_state(hwnd: HWND) -> &'static str {
    if unsafe { IsIconic(hwnd) } != 0 {
        "minimized"
    } else if unsafe { IsZoomed(hwnd) } != 0 {
        "maximized"
    } else {
        "normal"
    }
}

pub(in crate::agent) fn applications(
    raw_limit: u32,
    signal: &ToolCancellation,
) -> ToolResult<Value> {
    let limit = limit(raw_limit)?;
    let (handles, mut partial) = enumerate(signal, MAX_WINDOW_SCAN)?;
    let mut apps = HashMap::<u32, usize>::new();
    for hwnd in handles {
        cancelled(signal)?;
        if let Some(id) = identity(hwnd) {
            *apps.entry(id.process_id).or_default() += 1;
        } else {
            partial = true;
        }
    }
    let mut apps: Vec<_> = apps.into_iter().collect();
    apps.sort_unstable_by_key(|&(pid, _)| pid);
    let truncated = apps.len() > limit;
    let mut rows = Vec::new();
    for (pid, window_count) in apps.into_iter().take(limit) {
        cancelled(signal)?;
        let app_name = processes::open(pid)
            .as_ref()
            .and_then(processes::image_name);
        partial |= app_name.is_none();
        rows.push(json!({"process_id":pid,"app_name":app_name,"application_windows":window_count}));
    }
    Ok(json!({"applications":rows,"truncated":truncated,"partial":partial}))
}

fn dimensions(rect: RECT) -> Option<(u32, u32)> {
    Some((
        u32::try_from(i64::from(rect.right) - i64::from(rect.left)).ok()?,
        u32::try_from(i64::from(rect.bottom) - i64::from(rect.top)).ok()?,
    ))
}

fn identity(hwnd: HWND) -> Option<WindowIdentity> {
    if hwnd.is_null() {
        return None;
    }
    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
    (thread_id != 0 && process_id != 0).then_some(WindowIdentity {
        handle: hwnd as usize,
        process_id,
        thread_id,
    })
}

#[cfg(feature = "desktop")]
impl InspectionTarget {
    pub(in crate::agent) fn guide_at(hwnd: HWND, cancel: &ToolCancellation) -> ToolResult<Self> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
        cancel.check()?;
        let owner = identity(hwnd)
            .filter(|id| {
                id.process_id != std::process::id() && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
            })
            .ok_or(ToolError::StaleTarget)?;
        let app = processes::open(owner.process_id)
            .as_ref()
            .and_then(processes::image_name)
            .ok_or(ToolError::StaleTarget)?;
        Self::discover(owner, Some(&app), cancel).ok_or(ToolError::StaleTarget)
    }
}

// Exact executable only. Never expose other windows, titles or a partial search.
#[cfg(feature = "desktop")]
pub(in crate::agent) fn named_window(exe: &str) -> Option<InspectionTarget> {
    let cancel = ToolCancellation::default();
    let (handles, truncated) = enumerate(&cancel, MAX_WINDOW_SCAN).ok()?;
    if truncated {
        return None;
    }
    let mut found = None;
    for hwnd in handles {
        let Ok(target) = InspectionTarget::guide_at(hwnd, &cancel) else {
            continue;
        };
        let name = match target.hosted_summary() {
            Some(hosted) => hosted.app_name,
            None => target.frame().app_name(),
        };
        if name.is_some_and(|name| name.eq_ignore_ascii_case(exe)) {
            if found.is_some() {
                return None;
            }
            found = Some(target);
        }
    }
    found
}

fn is_current(hwnd: HWND, expected: WindowIdentity) -> bool {
    identity(hwnd) == Some(expected)
}

fn read_title(hwnd: HWND, process: u32) -> Option<String> {
    // Other processes' captions come from the window manager. For an in-process
    // window GetWindowText would synchronously send WM_GETTEXT to its UI thread.
    if process == std::process::id() {
        return None;
    }
    let mut text = [0u16; 121];
    let length = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
    (length > 0)
        .then(|| wide_label(&text[..length as usize], 120))
        .flatten()
}

struct Enumeration<'a> {
    handles: Vec<HWND>,
    signal: &'a ToolCancellation,
    targets: usize,
    scanned: usize,
    inhibited: bool,
}

fn enumerate(signal: &ToolCancellation, targets: usize) -> ToolResult<(Vec<HWND>, bool)> {
    let mut state = Enumeration {
        handles: Vec::new(),
        signal,
        targets,
        scanned: 0,
        inhibited: false,
    };
    let result = unsafe {
        EnumWindows(
            Some(collect_window),
            std::ptr::from_mut(&mut state) as LPARAM,
        )
    };
    cancelled(signal)?;
    if result == 0 && !state.inhibited {
        return Err(ToolError::WindowsApi(
            "Windows could not enumerate the current desktop.",
        ));
    }
    Ok((state.handles, state.scanned > MAX_WINDOW_SCAN))
}

pub(super) fn visible_process(pid: u32, cancel: &ToolCancellation) -> ToolResult<bool> {
    let (windows, _) = enumerate(cancel, MAX_WINDOW_SCAN)?;
    Ok(windows
        .into_iter()
        .any(|hwnd| identity(hwnd).is_some_and(|id| id.process_id == pid)))
}

pub(super) fn find_visible_window(
    cancel: &ToolCancellation,
    mut matches: impl FnMut(HWND, u32) -> bool,
) -> ToolResult<Option<bool>> {
    let (mut windows, _) = enumerate(cancel, 128)?;
    let foreground = unsafe { GetForegroundWindow() };
    windows.sort_by_key(|hwnd| *hwnd != foreground);
    for hwnd in windows {
        cancelled(cancel)?;
        if let Some(before) = identity(hwnd)
            && matches(hwnd, before.process_id)
            && is_current(hwnd, before)
            && is_application(hwnd, true)
        {
            return Ok(Some(unsafe { GetForegroundWindow() } == hwnd));
        }
    }
    Ok(None)
}

unsafe extern "system" fn collect_window(hwnd: HWND, state: LPARAM) -> i32 {
    // EnumWindows calls synchronously with the context pointer passed by enumerate.
    let state = unsafe { &mut *(state as *mut Enumeration<'_>) };
    state.scanned += 1;
    if state.scanned > MAX_WINDOW_SCAN
        || state.handles.len() >= state.targets
        || cancelled(state.signal).is_err()
    {
        state.inhibited = true;
        return 0;
    }
    if is_application(hwnd, true) {
        state.handles.push(hwnd);
    }
    1
}

fn is_application(hwnd: HWND, filter_owned: bool) -> bool {
    if hwnd.is_null()
        || unsafe {
            IsWindowVisible(hwnd) == 0 || hwnd == GetDesktopWindow() || hwnd == GetShellWindow()
        }
    {
        return false;
    }
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    let system_chrome = length > 0
        && matches!(
            String::from_utf16_lossy(&class[..length as usize]).as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        );
    let mut cloaked = 0u32;
    // DWM cloaking hides windows on another virtual desktop and suspended app surfaces.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            std::ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    if system_chrome || cloaked != 0 {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    !filter_owned
        || style & WS_EX_APPWINDOW != 0
        || (style & WS_EX_TOOLWINDOW == 0 && unsafe { GetWindow(hwnd, GW_OWNER).is_null() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_filter_excludes_missing_and_shell_windows() {
        assert!(!is_application(std::ptr::null_mut(), true));
        assert!(!is_application(unsafe { GetDesktopWindow() }, true));
        assert!(!is_application(unsafe { GetShellWindow() }, false));
    }

    #[test]
    fn titles_require_a_separate_grant_before_window_inspection() {
        let scope = Inspection::new(Access::Detailed);
        let cancel = ToolCancellation::default();
        assert!(matches!(
            active(
                &scope,
                ActiveArgs {
                    include_title: true
                },
                &cancel
            ),
            Err(ToolError::DeniedTitles)
        ));
        assert!(matches!(
            windows(
                &scope,
                ListArgs {
                    limit: 2,
                    include_title: true,
                    name_contains: None,
                },
                &cancel
            ),
            Err(ToolError::DeniedTitles)
        ));
        assert!(scope.check_titles(false).is_ok());
    }

    #[test]
    fn window_filter_matches_only_the_supplied_app_and_approved_title() {
        assert!(matches_query(Some("calc"), Some("Calculator.exe"), None));
        assert!(matches_query(
            Some("practice"),
            Some("Test.exe"),
            Some("Practice window")
        ));
        assert!(!matches_query(Some("practice"), Some("Test.exe"), None));
    }

    #[test]
    fn foreground_rechecks_the_sampled_window_without_inspecting_other_apps() {
        let _desktop = crate::agent::visual::TEST_DESKTOP.lock().unwrap();
        let cancel = ToolCancellation::default();
        let fixture = crate::agent::visual::TestFixture::start(&cancel).unwrap();
        let hwnd = fixture.identity.window().unwrap();
        let inspection = Inspection::new(Access::Detailed);
        let args = || ActiveArgs {
            include_title: false,
        };
        let result = active_from(&inspection, args(), &cancel, || hwnd).unwrap();
        assert_eq!(result["window"]["process_id"], std::process::id());
        assert_eq!(result["window"]["state"], "normal");
        assert!(result["window"]["bounds"]["width"].is_number());
        assert!(result["window"].get("title").is_none());
        let changed = std::cell::Cell::new(false);
        let stale = active_from(&inspection, args(), &cancel, || {
            if changed.replace(true) {
                std::ptr::null_mut()
            } else {
                hwnd
            }
        })
        .unwrap();
        assert_eq!(stale["status"], "unavailable");
    }

    #[test]
    fn window_aliases_are_stable_within_a_task_and_replaced_on_identity_change() {
        let scope = Inspection::new(Access::Detailed);
        let identity = WindowIdentity {
            handle: 0x123456,
            process_id: 3,
            thread_id: 9,
        };
        assert_eq!(scope.id(identity).as_deref(), Some("window-1"));
        assert_eq!(scope.id(identity).as_deref(), Some("window-1"));
        assert_eq!(
            scope
                .id(WindowIdentity {
                    process_id: 4,
                    ..identity
                })
                .as_deref(),
            Some("window-2")
        );
        assert_eq!(
            dimensions(RECT {
                left: -20,
                right: 40,
                top: -10,
                bottom: 90
            }),
            Some((60, 100))
        );
        assert_eq!(
            dimensions(RECT {
                left: 5,
                right: 4,
                ..Default::default()
            }),
            None
        );
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop with an allowed foreground window"]
    fn windows_desktop_reports_actual_windows_and_a_foreground_app() {
        let scope = Inspection::new(Access::Detailed);
        let cancel = ToolCancellation::default();
        let windows = windows(
            &scope,
            ListArgs {
                limit: 16,
                include_title: false,
                name_contains: None,
            },
            &cancel,
        )
        .unwrap();
        let rows = windows["windows"].as_array().unwrap();
        assert!(!rows.is_empty() && rows.len() <= 16);
        assert!(rows.iter().all(|row| row.get("title").is_none()));
        let apps = applications(16, &cancel).unwrap();
        assert!(!apps["applications"].as_array().unwrap().is_empty());
        let active = active(
            &scope,
            ActiveArgs {
                include_title: false,
            },
            &cancel,
        )
        .unwrap();
        assert!(active["window"]["process_id"].is_number(), "{active}");
        assert!(active["window"].get("title").is_none());
    }
}
