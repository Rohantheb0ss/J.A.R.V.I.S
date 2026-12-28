//! Only the center of a reviewed UIA control. No coordinates accepted from IPC or a model.
use super::*;
use windows_sys::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{
        GA_ROOT, GUITHREADINFO, GetAncestor, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo,
        WindowFromPoint,
    },
};

pub(super) fn approved_center(
    op: Operation,
    controls: &[Identity],
    bounds: &[[i32; 4]],
) -> ToolResult<POINT> {
    if let ([control], [rect]) = (controls, bounds)
        && !control.name.trim().is_empty()
        && matches!(
            (op, control.role),
            (Operation::Invoke, 50000)
                | (Operation::Toggle, 50002)
                | (Operation::Select, 50007 | 50013 | 50019)
        )
    {
        return center(*rect);
    }
    Err(ToolError::Unsupported(
        "Mouse needs one named button with a display check, checkbox, list item, tab or radio button. No click attempted.",
    ))
}

pub(in crate::agent) fn center([l, t, r, b]: [i32; 4]) -> ToolResult<POINT> {
    if l >= r || t >= b {
        return Err(ToolError::StaleTarget);
    }
    Ok(POINT {
        x: l.midpoint(r).clamp(l, r - 1),
        y: t.midpoint(b).clamp(t, b - 1),
    })
}

fn visible(frame: HWND, point: POINT) -> bool {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        !frame.is_null()
            && GetForegroundWindow() == frame
            && GetAncestor(WindowFromPoint(point), GA_ROOT) == frame
            && GetGUIThreadInfo(0, &mut gui) != 0
            && gui.hwndActive == frame
            && gui.hwndCapture.is_null()
            && gui.hwndMenuOwner.is_null()
            && gui.hwndMoveSize.is_null()
    }
}

pub(in crate::agent) fn on_target(frame: HWND, point: POINT) -> bool {
    let mut at = POINT::default();
    visible(frame, point)
        && unsafe { GetCursorPos(&mut at) != 0 }
        && at.x == point.x
        && at.y == point.y
}

pub(in crate::agent) fn move_to(frame: HWND, point: POINT) -> ToolResult<()> {
    if cfg!(test)
        || !visible(frame, point)
        || unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(point.x, point.y) }
            == 0
        || !on_target(frame, point)
    {
        return Err(ToolError::StaleTarget);
    }
    Ok(())
}

pub(in crate::agent) fn click() -> ToolResult<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
        SendInput,
    };
    if cfg!(test) {
        return Err(ToolError::Revoked);
    }
    let pair = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP].map(|flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    let size = size_of::<INPUT>() as i32;
    let inserted = unsafe { SendInput(2, pair.as_ptr(), size) };
    if inserted == 2 {
        return Ok(());
    }
    // Only release a partially inserted down event. Never issue a second down.
    if inserted == 1 {
        unsafe {
            SendInput(1, &pair[1], size);
        }
    }
    Err(ToolError::Unsupported(
        "Mouse input was not confirmed. Check the target before continuing.",
    ))
}

#[test]
fn pilot_mouse_has_no_raw_input_or_off_control_target() {
    assert!(center([4, 4, 4, 5]).is_err());
    let p = center([-11, -5, -10, -4]).unwrap();
    assert_eq!((p.x, p.y), (-11, -5));
    assert!(approved_center(Operation::Invoke, &[], &[[0, 0, 10, 10]]).is_err());
    assert!(move_to(std::ptr::null_mut(), p).is_err());
    assert!(click().is_err());
}

#[test]
fn pilot_mouse_requires_exact_operation_and_control_role() {
    let mut control = Identity {
        role: 50002,
        name: "Show details".into(),
        automation_id: "details".into(),
        toggle: Some(0),
        scroll_position: None,
    };
    let bounds = [[10, 20, 60, 80]];
    let check = |op, item: &Identity| approved_center(op, std::slice::from_ref(item), &bounds);
    let p = check(Operation::Toggle, &control).unwrap();
    assert_eq!((p.x, p.y), (35, 50));
    for op in [
        Operation::Select,
        Operation::Invoke,
        Operation::SetValue,
        Operation::Focus,
    ] {
        assert!(check(op, &control).is_err());
    }
    control.name.clear();
    assert!(check(Operation::Toggle, &control).is_err());
}
