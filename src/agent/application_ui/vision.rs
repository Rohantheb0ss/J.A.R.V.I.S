//! A one-use capture and an independent, locally approved image request.
use super::*;
use crate::{
    agent::{
        browser::base64,
        windows::{
            desktop::actions::PhysicalCoordinates,
            vision::{self, Size},
        },
    },
    permissions::{UiPurpose, WebGrant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    window_id: String,
}

pub(crate) struct ApprovedImage<'a> {
    pub(crate) authorization: WebGrant<'a>,
    pub(crate) url: String,
    pub(crate) metadata: &'a [Value],
    pub(crate) dimensions: (i32, i32),
}

pub(super) const PRIVATE_REASON: &str = "Possible credentials, password manager or authentication interface. Choose a non-sensitive window.";
pub(super) const INCOMPLETE: &str =
    "The window is too complex to complete the control safety check.";
pub(super) const PRIVATE: ToolError = ToolError::Unsupported(PRIVATE_REASON);

fn sensitive_app(app: &str) -> bool {
    let name = app.to_ascii_lowercase();
    [
        "password",
        "keepass",
        "bitwarden",
        "dashlane",
        "lastpass",
        "nordpass",
        "protonpass",
        "enpass",
        "keeper",
        "roboform",
        "authenticator",
        "credential",
        "logonui",
        "consent.exe",
        "securityhealth",
        "accountscontrol",
        "authhost",
        "authui",
        "webauth",
        "aad.broker",
        "lockapp",
        "vault",
        "authy",
    ]
    .iter()
    .any(|marker| name.contains(marker))
}

pub(super) fn sensitive_label(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    // Match visible labels and compact or separator-delimited Automation IDs.
    let id: String = lower.chars().filter(char::is_ascii_alphanumeric).collect();
    looks_sensitive(value)
        || lower.contains("[withheld]")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part == "otp")
        || [
            "password",
            "passcode",
            "signin",
            "login",
            "onetimecode",
            "otpcode",
            "otpinput",
            "otpfield",
            "enterotp",
            "totp",
            "verificationcode",
            "authenticationcode",
            "securitykey",
            "unlockvault",
            "recoverycode",
            "securitycode",
            "enterpin",
            "enteryourpin",
            "twofactor",
            "authenticator",
            "recoveryphrase",
            "passkey",
            "creditcard",
            "debitcard",
            "cardnumber",
            "cardholder",
            "cardexpir",
            "paymentdetails",
            "paymentmethod",
            "cardsecurity",
            "ccnumber",
            "cccsc",
            "cvv",
            "cvc",
        ]
        .iter()
        .any(|marker| id.contains(marker))
}

pub(super) fn check_apps(target: &InspectionTarget) -> ToolResult<()> {
    let mut affinity = 0;
    let frame = target.frame().window()?;
    if unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity(frame, &mut affinity)
    } == 0
        || affinity != 0
    {
        return Err(PRIVATE);
    }
    for window in [target.frame(), target.content()?] {
        if window.app_name().is_none_or(|name| sensitive_app(&name)) {
            return Err(PRIVATE);
        }
    }
    Ok(())
}

pub(super) fn safety_check(
    client: &Client,
    reader: &Reader<'_>,
    runtime: &[i32],
    for_capture: bool,
) -> ToolResult<()> {
    let root = reader.probe(|| client.window(reader.hwnd))?;
    if !reader.eligible(&root)?
        || reader.probe(|| root.handle())? != reader.hwnd
        || reader.probe(|| root.runtime_id())? != runtime
    {
        return Err(ToolError::StaleTarget);
    }
    if for_capture {
        if reader.probe(|| client.has_password(&root))? {
            return Err(PRIVATE);
        }
    } else {
        check_controls(client, reader, &root)?;
    }
    // Run a local screen independently of model-chosen inspection limits. This
    // catches sign-in prompts that appear during the approval or menu delay.
    let mut remaining = MAX_NODES;
    screen_children(reader, &root, runtime, MAX_DEPTH, &mut remaining)
}

// Expanded Win32 combos can return their window root as a child. FindFirst
// then traverses a cycle inside COM without checking cancellation. Check the
// raw tree (including non-controls and offscreen nodes) without reading values.
// Stop at the window boundary. The root's siblings are other applications.
pub(super) fn check_controls(
    client: &Client,
    reader: &Reader<'_>,
    root: &Object,
) -> ToolResult<()> {
    fn visit(
        reader: &Reader<'_>,
        item: &Object,
        root_id: &[i32],
        depth: usize,
        left: &mut usize,
    ) -> ToolResult<()> {
        if reader.probe(|| item.password())? {
            return Err(PRIVATE);
        }
        let mut child = reader.adjacent(item, true)?;
        while let Some(node) = child {
            if *left == 0 || depth >= MAX_PATH {
                return Err(ToolError::Unsupported(INCOMPLETE));
            }
            *left -= 1;
            if reader.belongs(&node)? {
                if reader.probe(|| node.runtime_id())? == root_id {
                    break;
                }
                visit(reader, &node, root_id, depth + 1, left)?;
            }
            child = reader.adjacent(&node, false)?;
        }
        Ok(())
    }
    if !reader.belongs(root)? {
        return Err(ToolError::StaleTarget);
    }
    let walker = reader.probe(|| client.raw_walker())?;
    let raw = Reader {
        walker: &walker,
        raw: true,
        ..*reader
    };
    let mut left = MAX_REFS;
    visit(
        &raw,
        root,
        &reader.probe(|| root.runtime_id())?,
        0,
        &mut left,
    )
}

pub(super) fn private_edit(reader: &Reader<'_>, item: &Object) -> ToolResult<bool> {
    // An edit's accessible name may contain its content. Classify it only
    // locally and never return the label to the renderer or provider.
    if reader.probe(|| item.password())? {
        return Ok(true);
    }
    let label = reader.probe(|| item.text(23, 151))?;
    Ok(label.encode_utf16().count() > 150 || sensitive_label(&label))
}

fn screen_children(
    reader: &Reader<'_>,
    parent: &Object,
    root_id: &[i32],
    depth: usize,
    remaining: &mut usize,
) -> ToolResult<()> {
    if depth == 0 || *remaining == 0 {
        return Ok(());
    }
    let mut child = reader.adjacent(parent, true)?;
    while let Some(item) = child {
        *remaining -= 1;
        if reader.eligible(&item)? {
            if reader.probe(|| item.runtime_id())? == root_id {
                break;
            }
            let role = reader.probe(|| item.role())?;
            if sensitive_label(&reader.probe(|| item.automation_id())?)
                || (role == 50004 && private_edit(reader, &item)?)
                || (!matches!(role, 50004 | 50030 | 50032)
                    && sensitive_label(&reader.probe(|| item.name())?))
            {
                return Err(PRIVATE);
            }
            screen_children(reader, &item, root_id, depth - 1, remaining)?;
        }
        if *remaining == 0 {
            break;
        }
        child = reader.adjacent(&item, false)?;
    }
    Ok(())
}

fn snapshot(
    target: &InspectionTarget,
    size: Size,
    runtime: &[i32],
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<(String, usize)> {
    let _dpi = PhysicalCoordinates::enter()?;
    check_apps(target)?;
    helper::screen(target, runtime, cancel, deadline)?;
    checkpoint(cancel, deadline)?;
    let mut png = vision::capture(target, size, cancel)?;
    helper::screen(target, runtime, cancel, deadline)?;
    if vision::measure(target, cancel)? != size {
        return Err(ToolError::StaleTarget);
    }
    let mut url = String::from("data:image/png;base64,");
    url.push_str(&base64(&png));
    png.fill(0);
    Ok((url, png.len()))
}

impl Turn<'_> {
    pub(super) fn note_controls(&mut self, nodes: &[Value]) {
        for node in nodes {
            for field in ["name", "automation_id"] {
                self.sensitive |= node[field].as_str().is_some_and(sensitive_label);
            }
            if self.visual_metadata.len() < 32 && node["name"].is_string() {
                self.visual_metadata
                    .push(json!({"type":node["type"],"name":node["name"]}));
            }
        }
    }

    pub(crate) async fn approved_image(
        &self,
        call: &FunctionCall,
        model: &str,
    ) -> Result<ApprovedImage<'_>, String> {
        self.prepare_image(call, model)
            .await
            .map_err(|error| format!("No screenshot sent. {error}"))
    }

    async fn prepare_image(
        &self,
        call: &FunctionCall,
        model: &str,
    ) -> ToolResult<ApprovedImage<'_>> {
        self.check()?;
        if !is_vision(call) || !self.permissions.window_vision_enabled() {
            return Err(ToolError::DeniedDesktop(
                "--allow-window-vision in read-only mode",
            ));
        }
        if self.session.image_input == Some(false) {
            return Err(ToolError::Unsupported(
                "The selected native ChatGPT model advertises text-only input. Start a new assistant session with an explicitly chosen image-capable --native-model to use screenshots.",
            ));
        }
        let ImageArgs { window_id } = arguments(&call.arguments)?;
        if self.observed.is_empty() || self.bound.as_ref().is_none_or(|(id, _)| id != &window_id) {
            return Err(ToolError::DeniedDesktop(
                "inspection of this window in the current turn",
            ));
        }
        if self.sensitive {
            return Err(PRIVATE);
        }
        let (grant, lease) = self
            .permissions
            .application_ui_lease(&window_id)
            .ok_or(ToolError::Revoked)?;
        let runtime = self
            .session
            .refs
            .lock()
            .unwrap()
            .roots
            .get(&window_id)
            .filter(|(id, _)| *id == grant)
            .ok_or(ToolError::StaleTarget)?
            .1
            .clone();
        let target = self.session.registry.windows.ui_window(&window_id)?;
        let registry = &self.session.registry;
        let timeout = self.timeout;
        let (target, label, size) = tokio::time::timeout(
            timeout,
            registry.blocking(Some(lease), move |cancel| {
                let _dpi = PhysicalCoordinates::enter()?;
                check_apps(&target)?;
                let size = vision::measure(&target, &cancel)?;
                let label = window_label(&target)?;
                Ok((target, label, size))
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        self.check()?;
        let identity = format!(
            "{window_id} | {label} | {} × {} client pixels",
            size.0, size.1
        );
        let delay = self.session.capture_delay;
        let prompt = format!(
            "Capture ONCE in memory?\n  {identity}\n  Delay after approval: {delay}s. Keep this exact window and page open.\n  Tabs and private text may appear. Deny for credentials or authentication. No image leaves this computer at this step."
        );
        let capture = self
            .permissions
            .approve_window(&window_id, &grant, UiPurpose::Capture, prompt)
            .await
            .map_err(decision)?;
        for _ in 0..u32::from(delay) * 10 {
            self.check()?;
            if capture.lease.loss().is_some() {
                return Err(ToolError::Revoked);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.check()?;
        let (target, url, bytes) = tokio::time::timeout(
            timeout,
            registry.blocking(Some(capture.lease.clone()), move |cancel| {
                let (url, bytes) =
                    snapshot(&target, size, &runtime, &cancel, Instant::now() + timeout)?;
                Ok((target, url, bytes))
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        if capture.lease.loss().is_some() {
            return Err(ToolError::Revoked);
        }
        drop(capture);
        self.check()?;
        let support = if self.session.image_input.is_none() {
            " Image support is unconfirmed."
        } else {
            ""
        };
        let prompt = format!(
            "Send this captured image ONCE to OpenAI via authenticated ChatGPT ({model})?\n  {identity} | {bytes} PNG bytes\n  Includes your current question and up to 32 inspected labels.{support} Provider data policies apply. Deny to discard the image."
        );
        let authorization = self
            .permissions
            .approve_window(&window_id, &grant, UiPurpose::Transmit, prompt)
            .await
            .map_err(decision)?;
        self.check()?;
        tokio::time::timeout(
            timeout,
            registry.blocking(Some(authorization.lease.clone()), move |cancel| {
                target.capture_frame(&cancel)?;
                cancel.check()
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        self.check()?;
        Ok(ApprovedImage {
            authorization,
            url,
            metadata: &self.visual_metadata,
            dimensions: (size.0, size.1),
        })
    }
}

pub(super) fn decision(decision: Decision) -> ToolError {
    match decision {
        Decision::Denied => ToolError::ConfirmationDenied,
        Decision::Expired => ToolError::ConfirmationExpired,
        _ => ToolError::Revoked,
    }
}

#[cfg(test)]
impl Session {
    pub(crate) fn owned_vision_window(&self) -> impl Drop + use<> {
        let fixture =
            crate::agent::visual::TestFixture::start(&ToolCancellation::default()).unwrap();
        assert_eq!(self.registry.windows.fixture_alias(&fixture), "window-1");
        fixture
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::visual::{TEST_DESKTOP, TestFixture};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetDlgItem, SW_SHOWMINNOACTIVE, SW_SHOWNA, ShowWindow,
    };

    #[test]
    fn vision_owned_capture_checks_dimensions_password_minimization_and_cancellation() {
        let _desktop = TEST_DESKTOP.lock().unwrap();
        let cancel = ToolCancellation::default();
        let session = Session::new(WindowsAccess::Detailed);
        let fixture = TestFixture::start(&cancel).unwrap();
        let id = session.registry.windows.fixture_alias(&fixture);
        let target = session.registry.windows.ui_window(&id).unwrap();
        let hwnd = fixture.identity.window().unwrap();
        let _dpi = PhysicalCoordinates::enter().unwrap();
        let size = vision::measure(&target, &cancel).unwrap();
        let runtime = Client::open()
            .unwrap()
            .window(hwnd)
            .unwrap()
            .runtime_id()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        let (url, length) = snapshot(&target, size, &runtime, &cancel, deadline).unwrap();
        assert!(url.starts_with("data:image/png;base64,iVBOR") && length > 100);
        assert!(matches!(
            snapshot(
                &target,
                Size(size.0 - 1, size.1),
                &runtime,
                &cancel,
                deadline
            ),
            Err(ToolError::StaleTarget)
        ));
        let (tx, rx) = tokio::sync::watch::channel(false);
        tx.send(true).unwrap();
        assert!(matches!(
            vision::capture(&target, size, &ToolCancellation::for_task(rx)),
            Err(ToolError::Cancelled)
        ));
        unsafe {
            ShowWindow(GetDlgItem(hwnd, 117), SW_SHOWNA);
        }
        assert!(matches!(
            snapshot(&target, size, &runtime, &cancel, deadline),
            Err(ToolError::Unsupported(_))
        ));
        unsafe {
            ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
        }
        assert!(vision::measure(&target, &cancel).is_err());
    }
    #[test]
    fn vision_blocks_sensitive_processes_and_authentication_cues() {
        for app in [
            "1Password.exe",
            "KeePassXC.exe",
            "Bitwarden.exe",
            "CredentialUIBroker.exe",
        ] {
            assert!(sensitive_app(app));
        }
        assert!(!sensitive_app("CalculatorApp.exe"));
        for name in [
            "Enter your PIN",
            "PasswordField",
            "Verification code",
            "Sign in",
            "Passkey",
            "Card number",
            "billing-credit_card",
            "cardSecurityCode",
            "CVV2",
            "CVC",
            "OTP",
            "OneTimeCode",
            "OtpInput",
        ] {
            assert!(sensitive_label(name));
        }
        assert!(!sensitive_label("dot product"));
        assert!(!sensitive_label("First card"));
    }
}
