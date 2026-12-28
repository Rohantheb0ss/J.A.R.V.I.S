use super::{PinnedWindow, WindowIdentity, identity, processes};
use crate::agent::{
    tools::{ToolCancellation, ToolError, ToolResult},
    windows::apps::launch::process_aumid,
};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    System::SystemInformation::GetSystemDirectoryW,
    UI::WindowsAndMessaging::{
        EnumChildWindows, GA_ROOT, GetAncestor, GetClassNameW, IsChild, IsWindowVisible,
    },
};

const HOST_IMAGE: &str = "ApplicationFrameHost.exe";
const FRAME_CLASS: &str = "ApplicationFrameWindow";
const CONTENT_CLASS: &str = "Windows.UI.Core.CoreWindow";
const MAX_CHILD_WINDOWS: usize = 64;

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(in crate::agent) struct InspectionTarget {
    frame: PinnedWindow,
    hosted: Hosted,
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Hosted {
    Standard,
    Unavailable,
    Content {
        window: PinnedWindow,
        app_id: String,
        app_name: String,
    },
}

#[derive(Serialize)]
pub(super) struct Summary {
    status: &'static str,
    pub(super) app_name: Option<String>,
    process_id: Option<u32>,
}

impl InspectionTarget {
    #[cfg(test)]
    pub(in crate::agent) fn fixture(owned: &crate::agent::visual::TestFixture) -> Self {
        let hwnd = owned.identity.window().unwrap();
        let frame = PinnedWindow::fixture(owned.identity, hwnd).unwrap();
        Self {
            frame,
            hosted: Hosted::Standard,
        }
    }

    pub(super) fn discover(
        expected: WindowIdentity,
        app_name: Option<&str>,
        cancel: &ToolCancellation,
    ) -> Option<Self> {
        cancel.check().ok()?;
        // Never target the assistant's own chat or trusted approval surfaces.
        if expected.process_id == std::process::id() {
            return None;
        }
        let frame = PinnedWindow::new(expected)?;
        let hwnd = expected.handle as HWND;
        let hosted = if app_name.is_some_and(|name| name.eq_ignore_ascii_case(HOST_IMAGE))
            && class_is(hwnd, FRAME_CLASS)
            && system_frame(expected.process_id)
        {
            discover_content(hwnd, expected.process_id, cancel).unwrap_or(Hosted::Unavailable)
        } else {
            Hosted::Standard
        };
        frame.window().ok()?;
        Some(Self { frame, hosted })
    }

    pub(in crate::agent) fn frame(&self) -> PinnedWindow {
        self.frame
    }

    pub(in crate::agent) fn is_hosted(&self) -> bool {
        !matches!(self.hosted, Hosted::Standard)
    }

    pub(in crate::agent) fn capture_frame(&self, cancel: &ToolCancellation) -> ToolResult<HWND> {
        cancel.check()?;
        let frame = self.frame.window()?;
        self.content()?;
        // The outer client may contain more than the original provider after a switch.
        if self.is_hosted() {
            let current = discover_content(frame, self.frame.process_id(), cancel);
            cancel.check()?;
            return self.confirm_hosted_frame(current.as_ref());
        }
        cancel.check()?;
        Ok(frame)
    }

    fn confirm_hosted_frame(&self, current: Option<&Hosted>) -> ToolResult<HWND> {
        let frame = self.frame.window()?;
        if let Some(Hosted::Content { window, .. }) = current
            && current == Some(&self.hosted)
            && attached(frame, window.window()?)
        {
            return Ok(frame);
        }
        Err(ToolError::StaleTarget)
    }

    pub(in crate::agent) fn content(&self) -> ToolResult<PinnedWindow> {
        let frame = self.frame.window()?;
        match &self.hosted {
            Hosted::Standard => Ok(self.frame),
            Hosted::Unavailable => Err(ToolError::Unsupported(
                "No unique packaged content window is attached to this frame. Rediscover it after the application is visible.",
            )),
            Hosted::Content { window, app_id, .. } => {
                let hwnd = window.window()?;
                if !attached(frame, hwnd)
                    || !class_is(hwnd, CONTENT_CLASS)
                    || !process_aumid(window.process_id())
                        .is_some_and(|current| current.eq_ignore_ascii_case(app_id))
                {
                    return Err(ToolError::StaleTarget);
                }
                Ok(*window)
            }
        }
    }

    pub(super) fn hosted_summary(&self) -> Option<Summary> {
        match &self.hosted {
            Hosted::Standard => None,
            Hosted::Unavailable => Some(Summary {
                status: "unavailable",
                app_name: None,
                process_id: None,
            }),
            Hosted::Content {
                window, app_name, ..
            } => Some(Summary {
                status: "available",
                app_name: Some(app_name.clone()),
                process_id: Some(window.process_id()),
            }),
        }
    }
}

fn discover_content(frame: HWND, frame_pid: u32, cancel: &ToolCancellation) -> Option<Hosted> {
    let (hwnd, expected) = unique_content(child_windows(frame, cancel)?.into_iter().filter_map(
        |hwnd| {
            cancel.check().ok()?;
            if !attached(frame, hwnd) || !class_is(hwnd, CONTENT_CLASS) {
                return None;
            }
            let expected = identity(hwnd)?;
            (expected.process_id != frame_pid).then_some((hwnd, expected))
        },
    ))?;
    cancel.check().ok()?;
    let window = PinnedWindow::new(expected)?;
    let app_id = process_aumid(expected.process_id)?;
    let app_name = window.app_name()?;
    (window.window().ok()? == hwnd && attached(frame, hwnd)).then_some(Hosted::Content {
        window,
        app_id,
        app_name,
    })
}

fn unique_content<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

fn attached(frame: HWND, child: HWND) -> bool {
    !child.is_null()
        && unsafe {
            IsChild(frame, child) != 0
                && GetAncestor(child, GA_ROOT) == frame
                && IsWindowVisible(child) != 0
        }
}

fn class_is(hwnd: HWND, expected: &str) -> bool {
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) } as usize;
    name.get(..len)
        .is_some_and(|name| name.iter().copied().eq(expected.encode_utf16()))
}

fn system_frame(pid: u32) -> bool {
    let mut directory = [0u16; 260];
    let len =
        unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    if len == 0 || len >= directory.len() {
        return false;
    }
    let system = String::from_utf16_lossy(&directory[..len]);
    processes::open(pid)
        .as_ref()
        .and_then(processes::image_path)
        .is_some_and(|path| host_path_matches(&path, &system))
}

fn host_path_matches(path: &str, system: &str) -> bool {
    path.eq_ignore_ascii_case(&format!("{}\\{HOST_IMAGE}", system.trim_end_matches('\\')))
}

struct ChildScan<'a> {
    children: Vec<HWND>,
    stopped: bool,
    cancel: &'a ToolCancellation,
}

fn child_windows(frame: HWND, cancel: &ToolCancellation) -> Option<Vec<HWND>> {
    if frame.is_null() || cancel.check().is_err() {
        return None;
    }
    let mut scan = ChildScan {
        children: Vec::new(),
        stopped: false,
        cancel,
    };
    unsafe {
        EnumChildWindows(
            frame,
            Some(collect_child),
            std::ptr::from_mut(&mut scan) as LPARAM,
        );
    }
    (!scan.stopped).then_some(scan.children)
}

unsafe extern "system" fn collect_child(hwnd: HWND, state: LPARAM) -> i32 {
    // EnumChildWindows invokes this callback synchronously.
    let scan = unsafe { &mut *(state as *mut ChildScan<'_>) };
    if scan.children.len() == MAX_CHILD_WINDOWS || scan.cancel.check().is_err() {
        scan.stopped = true;
        return 0;
    }
    scan.children.push(hwnd);
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::visual::{TEST_DESKTOP, TestFixture};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetDlgItem;

    #[test]
    fn hosted_selection_requires_the_system_executable_and_an_unambiguous_child() {
        let system = r"C:\Windows\System32";
        assert!(host_path_matches(
            r"c:\windows\system32\APPLICATIONFRAMEHOST.EXE",
            system
        ));
        assert!(!host_path_matches(
            r"C:\Users\Example\ApplicationFrameHost.exe",
            system
        ));
        assert!(!host_path_matches(
            r"C:\Windows\System32\copy\ApplicationFrameHost.exe",
            system
        ));
        assert_eq!(unique_content([101].into_iter()), Some(101));
        assert_eq!(unique_content([101, 102].into_iter()), None);
        assert_eq!(unique_content(std::iter::empty::<u32>()), None);
    }

    #[test]
    fn vision_hosted_capture_binds_the_matching_content_child_to_the_original_frame() {
        let _desktop = TEST_DESKTOP.lock().unwrap();
        let cancel = ToolCancellation::default();
        let owned = TestFixture::start(&cancel).unwrap();
        let frame = owned.identity.window().unwrap();
        let child = unsafe { GetDlgItem(frame, 100) };
        let pin = |handle| PinnedWindow::fixture(owned.identity, handle).unwrap();
        // Stand in for packaged process discovery using only our two native handles.
        let content = |id: &str| Hosted::Content {
            window: pin(child),
            app_id: id.into(),
            app_name: "fixture.exe".into(),
        };
        let target = InspectionTarget {
            frame: pin(frame),
            hosted: content("fixture"),
        };
        assert_eq!(
            target
                .confirm_hosted_frame(Some(&content("fixture")))
                .unwrap(),
            frame
        );
        assert!(
            target
                .confirm_hosted_frame(Some(&content("replacement")))
                .is_err()
        );
        assert!(target.confirm_hosted_frame(None).is_err());
        assert!(
            target
                .confirm_hosted_frame(Some(&Hosted::Unavailable))
                .is_err()
        );
        // A synthetic button must never pass actual packaged identity checks.
        assert!(target.capture_frame(&cancel).is_err());
    }

    #[test]
    fn hosted_child_scan_cannot_return_children_of_a_different_owned_window() {
        let _desktop = TEST_DESKTOP.lock().unwrap();
        let cancel = ToolCancellation::default();
        let first = TestFixture::start(&cancel).unwrap();
        let second = TestFixture::start(&cancel).unwrap();
        let frame = first.identity.window().unwrap();
        let other = second.identity.window().unwrap();
        let child = unsafe { GetDlgItem(frame, 100) };
        let unrelated = unsafe { GetDlgItem(other, 100) };
        assert!(attached(frame, child));
        assert!(!attached(frame, unrelated));
        assert!(PinnedWindow::fixture(first.identity, unrelated).is_none());
        let pin = PinnedWindow::fixture(first.identity, child).unwrap();
        assert!(!attached(frame, frame));
        assert!(child_windows(std::ptr::null_mut(), &cancel).is_none());
        let children = child_windows(frame, &cancel).unwrap();
        assert!(children.contains(&child));
        assert!(!children.contains(&unrelated));
        let (tx, rx) = tokio::sync::watch::channel(false);
        tx.send(true).unwrap();
        assert!(child_windows(frame, &ToolCancellation::for_task(rx)).is_none());
        drop(first);
        assert!(pin.window().is_err());
    }
}
