//! Read-only hit testing and local crop preparation for a user-summoned overlay.
//! The shell supplies the original HWND. The renderer/model never supplies one.
use super::*;
use crate::{
    agent::{
        browser::base64,
        windows::{desktop::actions::PhysicalCoordinates, vision as pixels},
    },
    permissions::UiPurpose,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{
        GetClientRect, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
        SetForegroundWindow,
    },
};

/// Kept in the native overlay state only. Includes process creation time,
/// frame class, thread and hosted child identity, never a webview-supplied ID.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Anchor(InspectionTarget);

// The normal shell cannot pin our own windows. In a test the only exception is
// this exact disposable fixture, retained across the worker's blocking calls.
#[cfg(test)]
static PILOT_FIXTURE: Mutex<Option<crate::agent::visual::TestFixture>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn pilot_fixture() -> (Anchor, impl Drop) {
    struct Owned;
    impl Drop for Owned {
        fn drop(&mut self) {
            PILOT_FIXTURE.lock().unwrap().take();
        }
    }
    let fixture = crate::agent::visual::TestFixture::start(&ToolCancellation::default()).unwrap();
    let anchor = Anchor(InspectionTarget::fixture(&fixture));
    assert!(PILOT_FIXTURE.lock().unwrap().replace(fixture).is_none());
    (anchor, Owned)
}

impl Anchor {
    pub(crate) fn named(exe: &str) -> Option<Self> {
        let target = crate::agent::windows::desktop::named_window(exe)?;
        vision::check_apps(&target).ok()?;
        Some(Self(target))
    }

    pub(crate) fn pin(hwnd: usize) -> Option<Self> {
        let target = InspectionTarget::guide_at(hwnd as HWND, &ToolCancellation::default()).ok()?;
        vision::check_apps(&target).ok()?;
        Some(Self(target))
    }

    pub(crate) fn current(&self) -> Option<usize> {
        let hwnd = self.0.capture_frame(&ToolCancellation::default()).ok()?;
        (unsafe { IsIconic(hwnd) } == 0).then_some(hwnd as usize)
    }

    pub(crate) fn is_chrome(&self) -> Option<bool> {
        self.0
            .content()
            .ok()
            .and_then(|app| app.app_name())
            .map(|name| name.eq_ignore_ascii_case("chrome.exe"))
    }

    pub(crate) fn pilot_client(&self) -> Option<[i32; 4]> {
        let _dpi = PhysicalCoordinates::enter().ok()?;
        self.current()?;
        vision::check_apps(&self.0).ok()?;
        client_frame(&self.0).ok()
    }

    pub(crate) fn label(&self) -> Option<String> {
        self.current()?;
        vision::check_apps(&self.0).ok()?;
        let content = self.0.content().ok()?;
        let app = content.app_name()?;
        Some(format!(
            "{} · PID {}",
            safe_text(&app),
            content.process_id()
        ))
    }

    pub(crate) fn foreground(&self) -> bool {
        #[cfg(test)]
        if self.is_fixture() {
            return true;
        }
        self.current()
            .is_some_and(|hwnd| unsafe { GetForegroundWindow() } as usize == hwnd)
    }

    #[cfg(test)]
    pub(crate) fn is_fixture(&self) -> bool {
        PILOT_FIXTURE.lock().unwrap().as_ref().is_some_and(|f| {
            f.identity
                .window()
                .is_ok_and(|h| self.current() == Some(h as usize))
        })
    }

    pub(crate) fn active_for_pilot(&self, panel: usize) -> bool {
        #[cfg(test)]
        if self.is_fixture() {
            return panel == 0;
        }
        if !self.owns_panel(panel) {
            return false;
        }
        self.current().is_some_and(|target| {
            let foreground = unsafe { GetForegroundWindow() } as usize;
            foreground == target || foreground == panel
        })
    }

    pub(crate) fn owns_panel(&self, panel: usize) -> bool {
        #[cfg(test)]
        if self.is_fixture() {
            return panel == 0;
        }
        let mut pid = 0;
        panel != 0
            && unsafe {
                GetWindowThreadProcessId(panel as HWND, &mut pid) != 0
                    && pid == std::process::id()
                    && IsWindowVisible(panel as HWND) != 0
            }
    }

    /// Only return focus from this exact, still-visible local panel. A different
    /// foreground window is an interruption, never permission to follow it.
    pub(crate) fn restore_from(&self, panel: usize, allowed: impl FnOnce() -> bool) -> bool {
        #[cfg(test)]
        if self.is_fixture() {
            return panel == 0 && allowed();
        }
        let Some(hwnd) = self.current() else {
            return false;
        };
        if !self.owns_panel(panel) || vision::check_apps(&self.0).is_err() {
            return false;
        }
        if !allowed() {
            return false;
        }
        let foreground = unsafe { GetForegroundWindow() } as usize;
        if foreground == panel {
            unsafe { SetForegroundWindow(hwnd as HWND) };
        }
        foreground == panel || foreground == hwnd
    }

    pub(super) fn matches(&self, target: &InspectionTarget) -> bool {
        self.0 == *target && self.current().is_some()
    }
}

pub(crate) struct Observation {
    pub window: String,
    // Physical desktop origin followed by client width and height.
    pub frame: [i32; 4],
    pub nodes: Vec<Value>,
    pub truncated: bool,
}

fn client_frame(target: &InspectionTarget) -> ToolResult<[i32; 4]> {
    let hwnd = target.frame().window()?;
    let mut rect = RECT::default();
    let mut point = POINT::default();
    if unsafe {
        IsIconic(hwnd) != 0
            || GetClientRect(hwnd, &mut rect) == 0
            || ClientToScreen(hwnd, &mut point) == 0
    } || rect.right <= 0
        || rect.bottom <= 0
    {
        return Err(ToolError::StaleTarget);
    }
    Ok([point.x, point.y, rect.right, rect.bottom])
}

// Only repeat a read. Its caller keeps the same deadline, lease, pinned
// window and (if known) root. Never wrap a prompt, dispatch or readback.
pub(super) fn fresh_read<T>(mut inspect: impl FnMut() -> ToolResult<T>) -> ToolResult<T> {
    match inspect() {
        Err(ToolError::StaleTarget) => inspect(),
        result => result,
    }
}

#[test]
fn pilot_stale_read_retries_once_and_never_retries_denial() {
    let mut n = 0;
    assert_eq!(
        fresh_read(|| {
            n += 1;
            if n == 1 {
                Err(ToolError::StaleTarget)
            } else {
                Ok(n)
            }
        })
        .unwrap(),
        2
    );
    for error in [
        ToolError::Revoked,
        ToolError::Cancelled,
        ToolError::ConfirmationDenied,
        ToolError::Timeout,
    ] {
        let mut only = Some(error);
        assert!(fresh_read::<()>(|| Err(only.take().unwrap())).is_err());
    }
    let mut calls = 0;
    assert!(
        fresh_read::<()>(|| {
            calls += 1;
            Err(ToolError::StaleTarget)
        })
        .is_err()
    );
    assert_eq!(calls, 2);
}

impl Session {
    fn guidance_turn<'a>(&'a self, broker: &'a Permissions) -> ToolResult<Turn<'a>> {
        if self.registry.windows.access.detailed()
            && let Some(turn) = self.turn(broker, MAX_BYTES, 6)
        {
            return Ok(turn);
        }
        Err(ToolError::DeniedDesktop(
            "an idle desktop guidance session with system details and UI inspection",
        ))
    }

    pub(crate) async fn guide_inspect(
        &self,
        broker: &Permissions,
        hwnd: usize,
        previous: Option<&str>,
    ) -> Result<Observation, String> {
        self.observe_client(broker, hwnd, previous)
            .await
            .map_err(|e| match e {
                ToolError::StaleTarget=>"Could not verify the selected window. Stop, select the window again and approve a fresh inspection. No action attempted.".into(),
                other=>other.to_string(),
            })
    }

    async fn observe_client(
        &self,
        broker: &Permissions,
        hwnd: usize,
        previous: Option<&str>,
    ) -> ToolResult<Observation> {
        let mut turn = self.guidance_turn(broker)?;
        let window = if let Some(id) = previous {
            id.to_owned()
        } else {
            let windows = self.registry.windows.clone();
            tokio::time::timeout(
                turn.timeout,
                self.registry.blocking(None, move |cancel| {
                    #[cfg(test)]
                    if let Some(fixture) = PILOT_FIXTURE.lock().unwrap().as_ref()
                        && fixture.identity.window()? as usize == hwnd
                    {
                        cancel.check()?;
                        return Ok(windows.fixture_alias(fixture));
                    }
                    windows.guide_alias(hwnd as HWND, &cancel)
                }),
            )
            .await
            .map_err(|_| ToolError::Timeout)??
        };
        turn.check()?;
        let target = self.registry.windows.ui_window(&window)?;
        let (grant, lease) = match broker.application_ui_lease(&window) {
            // Window numbers are session-local. Never adopt a lease for a
            // matching number issued to a different inspection registry.
            Some(pair)
                if self
                    .refs
                    .lock()
                    .unwrap()
                    .roots
                    .get(&window)
                    .is_some_and(|(id, _)| id == &pair.0) =>
            {
                pair
            }
            Some(_) => return Err(ToolError::StaleTarget),
            None if previous.is_some() => return Err(ToolError::Revoked),
            None => turn.approve(&window, target.clone()).await?,
        };
        turn.bound = Some((window.clone(), lease.clone()));
        turn.check()?;
        let refs = self.refs.clone();
        let deadline = Instant::now() + turn.timeout;
        let observed = tokio::time::timeout(
            turn.timeout,
            self.registry.blocking(Some(lease), move |cancel| {
                let _dpi = PhysicalCoordinates::enter()?;
                if target.frame().window()? as usize != hwnd {
                    return Err(ToolError::StaleTarget);
                }
                vision::check_apps(&target)?;
                let frame = client_frame(&target)?;
                fresh_read(|| {
                    checkpoint(&cancel, deadline)?;
                    if target.frame().window()? as usize != hwnd || client_frame(&target)? != frame
                    {
                        return Err(ToolError::StaleTarget);
                    }
                    vision::check_apps(&target)?;
                    let args = Args {
                        window_id: window.clone(),
                        element_id: None,
                        max_depth: Some(MAX_DEPTH),
                        max_nodes: Some(MAX_NODES),
                        max_bytes: Some(MAX_BYTES),
                    };
                    let mut pending = refs.lock().unwrap().clone();
                    let mut tree = helper::tree(
                        &target,
                        args,
                        grant.clone(),
                        &mut pending,
                        true,
                        &cancel,
                        deadline,
                    )?;
                    if client_frame(&target)? != frame {
                        return Err(ToolError::StaleTarget);
                    }
                    let truncated = tree["truncated"] == true;
                    let nodes =
                        std::mem::take(tree["nodes"].as_array_mut().ok_or(ToolError::StaleTarget)?);
                    if nodes.iter().any(|node| {
                        ["name", "automation_id"]
                            .iter()
                            .any(|field| node[*field].as_str().is_some_and(vision::sensitive_label))
                    }) {
                        return Err(vision::PRIVATE);
                    }
                    checkpoint(&cancel, deadline)?;
                    *refs.lock().unwrap() = pending;
                    Ok(Observation {
                        window: window.clone(),
                        frame,
                        nodes,
                        truncated,
                    })
                })
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        turn.check()?;
        Ok(observed)
    }

    pub(crate) async fn guide_crop(
        &self,
        broker: &Permissions,
        window: &str,
        frame: [i32; 4],
        crop: [u32; 4],
        visible: impl FnOnce() -> bool + Send + 'static,
    ) -> Result<String, String> {
        self.capture_selection(broker, window, frame, crop, visible)
            .await
            .map_err(|e| e.to_string())
    }

    async fn capture_selection(
        &self,
        broker: &Permissions,
        window: &str,
        frame: [i32; 4],
        crop: [u32; 4],
        visible: impl FnOnce() -> bool + Send + 'static,
    ) -> ToolResult<String> {
        let mut turn = self.guidance_turn(broker)?;
        if !broker.window_vision_enabled() {
            return Err(ToolError::DeniedDesktop("window vision"));
        }
        let (grant, lease) = broker
            .application_ui_lease(window)
            .ok_or(ToolError::Revoked)?;
        turn.bound = Some((window.into(), lease.clone()));
        let target = self.registry.windows.ui_window(window)?;
        let runtime = self
            .refs
            .lock()
            .unwrap()
            .roots
            .get(window)
            .filter(|(id, _)| id == &grant)
            .ok_or(ToolError::StaleTarget)?
            .1
            .clone();
        let size = pixels::Size(frame[2], frame[3]);
        pixels::check_crop(size, crop)?;
        let (target, label) = tokio::time::timeout(
            turn.timeout,
            self.registry.blocking(Some(lease), move |cancel| {
                let _dpi = PhysicalCoordinates::enter()?;
                vision::check_apps(&target)?;
                if pixels::measure(&target, &cancel)? != size || client_frame(&target)? != frame {
                    return Err(ToolError::StaleTarget);
                }
                let label = window_label(&target)?;
                Ok((target, label))
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        turn.check()?;
        let [x, y, w, h] = crop;
        let prompt = format!(
            "Capture once locally?\n{window} | {label}\nRender this window in memory and keep only the {w} × {h} pixel rectangle at client ({x}, {y}) for review. Keep the same page open. Deny for sensitive information. Nothing is sent yet."
        );
        let approval = broker
            .approve_window(window, &grant, UiPurpose::Capture, prompt)
            .await
            .map_err(vision::decision)?;
        turn.check()?;
        let deadline = Instant::now() + turn.timeout;
        let url = tokio::time::timeout(
            turn.timeout,
            self.registry
                .blocking(Some(approval.lease.clone()), move |cancel| {
                    let _dpi = PhysicalCoordinates::enter()?;
                    vision::check_apps(&target)?;
                    helper::screen(&target, &runtime, &cancel, deadline)?;
                    if client_frame(&target)? != frame {
                        return Err(ToolError::StaleTarget);
                    }
                    if !visible() {
                        return Err(ToolError::Unsupported(
                            "Uncover the selection and move the panel away before capture.",
                        ));
                    }
                    let mut png = pixels::capture_region(&target, size, &cancel, Some(crop))?;
                    helper::screen(&target, &runtime, &cancel, deadline)?;
                    if client_frame(&target)? != frame || pixels::measure(&target, &cancel)? != size
                    {
                        return Err(ToolError::StaleTarget);
                    }
                    let encoded = format!("data:image/png;base64,{}", base64(&png));
                    png.fill(0);
                    Ok(encoded)
                }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        turn.check()?;
        if approval.lease.loss().is_some() {
            return Err(ToolError::Revoked);
        }
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::visual::{TEST_DESKTOP, TestFixture};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetDlgItem, SW_SHOWNA, ShowWindow};

    #[test]
    fn guidance_owned_window_requires_approval_rechecks_identity_and_rejects_passwords() {
        check_window(false);
    }

    #[test]
    fn guidance_paired_chrome_keeps_its_pipe_but_still_needs_independent_window_approvals() {
        check_window(true);
    }

    fn check_window(paired: bool) {
        let _desktop = TEST_DESKTOP.lock().unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(async {
                let cancel = ToolCancellation::default();
                let fixture = TestFixture::start(&cancel).unwrap();
                let hwnd = fixture.identity.window().unwrap();
                let session = Session::new(WindowsAccess::Detailed);
                let window = session.registry.windows.fixture_alias(&fixture);
                let broker = Permissions::default();
                let inspect = || session.guide_inspect(&broker, hwnd as usize, Some(&window));
                assert!(inspect().await.is_err());
                let _peer = paired.then(|| {
                    use crate::agent::browser::live::Connection;
                    let (server, key) = Connection::new().unwrap();
                    let peer = Connection::fixture_pipe(&key);
                    assert!(server.connected());
                    assert!(broker.attach_chrome(server));
                    assert!(session.guidance_turn(&broker).is_err());
                    peer
                });
                assert!(broker.begin_guidance(false));
                assert!(inspect().await.is_err());
                let mut turn = session.guidance_turn(&broker).unwrap();
                let decide = |allow: bool| {
                    let mut notices = broker.notices();
                    let broker = &broker;
                    async move {
                        tokio::time::timeout(Duration::from_secs(8), notices.changed())
                            .await
                            .unwrap()
                            .unwrap();
                        let code = notices.borrow().as_ref().unwrap().code;
                        assert!(broker.foreground_pending(code));
                        assert!(broker.guide_pending(code));
                        assert!(!broker.chrome_pending(code, false));
                        assert!(!broker.chrome_pending(code, true));
                        assert!(broker.decide(code, allow));
                    }
                };
                let call = FunctionCall {
                    id: "owned".into(),
                    namespace: Some(NAMESPACE.into()),
                    name: Tool::InspectWindow.name().into(),
                    arguments: json!({"window_id":window}).to_string(),
                };
                let (result, ()) = tokio::join!(turn.execute(&call), decide(true));
                result.unwrap();
                let (grant, _) = broker.application_ui_lease(&window).unwrap();
                let other = Session::new(WindowsAccess::Detailed);
                assert_eq!(other.registry.windows.fixture_alias(&fixture), window);
                assert!(
                    other
                        .guide_inspect(&broker, hwnd as usize, Some(&window))
                        .await
                        .is_err()
                );
                let started = Instant::now();
                let first = inspect().await.unwrap();
                let first_time = started.elapsed();
                assert!(
                    session
                        .guide_inspect(&broker, 0, Some(&window))
                        .await
                        .is_err()
                );
                let started = Instant::now();
                let second = inspect().await.unwrap();
                eprintln!(
                    "Owned UIA reads {:?} and {:?}, {} nodes",
                    first_time,
                    started.elapsed(),
                    second.nodes.len()
                );
                let id = |o: &Observation| {
                    o.nodes
                        .iter()
                        .find(|n| n["automation_id"] == "100")
                        .unwrap()["element_id"]
                        .clone()
                };
                assert_eq!(id(&first), id(&second));
                assert!(
                    first
                        .nodes
                        .iter()
                        .any(|n| n["automation_id"] == "104" && n["name"].is_string())
                );
                let crop =
                    || session.guide_crop(&broker, &window, first.frame, [0, 0, 64, 64], || true);
                assert!(crop().await.is_err());
                broker.enable_window_vision();
                let mut moved = first.frame;
                moved[0] += 1;
                assert!(
                    session
                        .guide_crop(&broker, &window, moved, [0, 0, 64, 64], || true)
                        .await
                        .is_err()
                );
                let (denied, ()) = tokio::join!(crop(), decide(false));
                assert!(denied.is_err());
                let mut notices = broker.notices();
                let (cancelled, ()) = tokio::join!(crop(), async {
                    tokio::time::timeout(Duration::from_secs(8), notices.changed())
                        .await
                        .unwrap()
                        .unwrap();
                    broker.cancel_ui_turn();
                });
                assert!(cancelled.is_err());
                let (covered, ()) = tokio::join!(
                    session.guide_crop(&broker, &window, first.frame, [0, 0, 64, 64], || false),
                    decide(true)
                );
                assert!(covered.unwrap_err().contains("Uncover"));
                let (approved, ()) = tokio::join!(crop(), decide(true));
                assert!(approved.unwrap().starts_with("data:image/png;base64,iVBOR"));
                // Local capture approval never carries over to transmission.
                let (refused, ()) = tokio::join!(
                    broker.approve_window(
                        &window,
                        &grant,
                        crate::permissions::UiPurpose::Transmit,
                        "Send fixture?".into()
                    ),
                    decide(false)
                );
                assert!(refused.is_err());
                unsafe {
                    ShowWindow(GetDlgItem(hwnd, 117), SW_SHOWNA);
                }
                assert!(inspect().await.is_err());
                let (sensitive, ()) = tokio::join!(crop(), decide(true));
                assert!(sensitive.is_err());
                assert_eq!(broker.revoke(Some(&grant)).0, 1);
                assert!(inspect().await.is_err());
                assert!(crop().await.is_err());
                broker.end_guidance(false);
                assert!(session.guidance_turn(&broker).is_err());
                if paired {
                    assert!(broker.enabled());
                    assert!(broker.chrome().unwrap().connected());
                }
            })
    }
}
