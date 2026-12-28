//! One reviewed, bounded UI Automation operation per exact confirmation.
use super::*;
use crate::agent::visual::Operation;
use std::fmt::Write;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetLastActivePopup, GetWindowLongW, IsWindowVisible, WS_DISABLED,
};

#[cfg(all(test, feature = "desktop"))]
mod observed;
mod sequence;
#[cfg(test)]
mod tests;

pub(in crate::agent) fn action_properties() -> Value {
    let verbs = [
        "invoke",
        "focus",
        "set_value",
        "select",
        "expand",
        "collapse",
        "toggle",
        "scroll_up",
        "scroll_down",
        "scroll_left",
        "scroll_right",
    ];
    json!({
        "window_id":{"type":"string"},
        "action":{"type":"string","enum":verbs,"description":"One action. Select the exposed item, scroll the container. Both use native readback."},
        "remaining_actions":{"type":"array","items":{"type":"string","enum":verbs},"description":"0-32 later operations. Tracking only."},
        "element_ids":{"type":"array","items":{"type":"string"},"description":"Exactly one fresh element ID. Only invoke allows 1-10 ordered button IDs."},
        "value":{"type":["string","null"],"description":"Required for set_value, otherwise null. One line, max 256 UTF-16 units. No secrets."},
        "verify_element_id":{"type":["string","null"],"description":"Only invoke with expected_name. Display ID required for sequences. Otherwise null."},
        "expected_name":{"type":["string","null"],"description":"Only invoke with verify_element_id. Exact final display text, max 150 UTF-16 units. Otherwise null."}
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    window_id: String,
    action: Operation,
    #[serde(default)]
    remaining_actions: Vec<Operation>,
    element_ids: Vec<String>,
    value: Option<String>,
    verify_element_id: Option<String>,
    expected_name: Option<String>,
}

fn printable(text: &str) -> bool {
    !vision::sensitive_label(text)
        && safe_text(text) == text
        && !text.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '\u{200b}'..='\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{feff}'
                )
        })
}

impl Action {
    fn parse(raw: &str) -> ToolResult<Self> {
        // Keep strict deserialization authoritative. Only diagnose the shape on
        // failure, without echoing provider-supplied strings or unknown keys.
        arguments(raw).map_err(|_| {
            let Ok(Value::Object(fields)) = serde_json::from_str(raw) else {
                return ToolError::Invalid("interact_window requires one JSON object.");
            };
            let valid_op = |v: &Value| Operation::deserialize(v).is_ok();
            let message = if !fields.get("window_id").is_some_and(Value::is_string) {
                "window_id must be a string."
            } else if !fields.get("action").is_some_and(valid_op) {
                "action must be one listed operation."
            } else if !fields
                .get("element_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| ids.iter().all(Value::is_string))
            {
                "element_ids must be an array of ID strings."
            } else if fields
                .get("remaining_actions")
                .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().all(valid_op)))
            {
                "remaining_actions must be an array of operation names."
            } else if fields
                .get("value")
                .is_some_and(|v| !v.is_null() && !v.is_string())
            {
                "value must be a string or null."
            } else if fields
                .get("verify_element_id")
                .is_some_and(|v| !v.is_null() && !v.is_string())
            {
                "verify_element_id must be a string or null."
            } else if fields
                .get("expected_name")
                .is_some_and(|v| !v.is_null() && !v.is_string())
            {
                "expected_name must be a string or null."
            } else {
                "Remove duplicate or unknown interact_window fields."
            };
            ToolError::Invalid(message)
        })
    }

    fn gui_receipt(&self, receipt: String) -> String {
        if self.remaining_actions.is_empty() {
            return receipt;
        }
        let pending = self
            .remaining_actions
            .iter()
            .map(|op| op.name())
            .collect::<Vec<_>>();
        format!(
            "Partial workflow. {receipt} Proposed later operations, not attempted: {}.",
            pending.join(", ")
        )
    }

    fn validate(&self, observed: &[String]) -> ToolResult<()> {
        let invoke = matches!(self.action, Operation::Invoke);
        if self.value.as_ref().is_some_and(|v| {
            !printable(v)
                || v.chars().filter(|c| c.is_numeric()).count() >= 12
                || (v
                    .trim()
                    .chars()
                    .all(|c| c.is_numeric() || matches!(c, ' ' | '-'))
                    && v.chars().filter(|c| c.is_numeric()).count() >= 4)
                || v.split(|c: char| !c.is_numeric() && !matches!(c, ' ' | '-'))
                    .any(|part| part.chars().filter(|c| c.is_numeric()).count() >= 6)
        }) {
            return Err(ToolError::Unsupported(
                "value contains unsafe or sensitive text.",
            ));
        }
        if self.expected_name.as_ref().is_some_and(|v| !printable(v)) {
            return Err(ToolError::Unsupported(
                "expected_name contains unsafe or sensitive text.",
            ));
        }
        if self.remaining_actions.len() > 32 {
            return Err(ToolError::Invalid(
                "remaining_actions permits at most 32 operations.",
            ));
        }
        if !invoke && self.element_ids.len() != 1 {
            return Err(ToolError::Invalid(
                "element_ids requires exactly one current control ID for this action.",
            ));
        }
        if !(1..=10).contains(&self.element_ids.len()) {
            return Err(ToolError::Invalid(
                "invoke requires 1-10 ordered button IDs in element_ids.",
            ));
        }
        if !invoke && (self.verify_element_id.is_some() || self.expected_name.is_some()) {
            return Err(ToolError::Invalid(
                "verify_element_id and expected_name must both be null outside invoke. State is verified automatically.",
            ));
        }
        if self.verify_element_id.is_some() != self.expected_name.is_some()
            || (self.element_ids.len() > 1 && self.verify_element_id.is_none())
        {
            return Err(ToolError::Invalid(
                "Supply verify_element_id and expected_name together for invoke. Both are required for a sequence.",
            ));
        }
        if self
            .expected_name
            .as_ref()
            .is_some_and(|v| v.trim().is_empty() || v.encode_utf16().count() > 150)
        {
            return Err(ToolError::Invalid(
                "expected_name must be nonblank and at most 150 UTF-16 units.",
            ));
        }
        if matches!(self.action, Operation::SetValue) != self.value.is_some() {
            return Err(ToolError::Invalid(
                "value must be a string for set_value and null for every other action.",
            ));
        }
        if self
            .value
            .as_ref()
            .is_some_and(|v| v.encode_utf16().count() > 256)
        {
            return Err(ToolError::Invalid("value exceeds 256 UTF-16 units."));
        }
        if self
            .element_ids
            .iter()
            .chain(&self.verify_element_id)
            .any(|id| !observed.contains(id))
        {
            return Err(ToolError::StaleTarget);
        }
        Ok(())
    }
}

// These references and the untrusted local preview live only through confirmation.
struct Plan {
    target: InspectionTarget,
    action: Action,
    check: Preflight,
    #[cfg(feature = "desktop")]
    protection: Option<Arc<crate::desktop::takeover::Control>>,
}

// No broker tickets, alias grants, proposed text or expected answers in IPC.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preflight {
    root: Vec<i32>,
    operation: Operation,
    controls: Vec<Location>,
    display: Option<Location>,
    empty_edit: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    path: Vec<usize>,
    runtime: Vec<i32>,
}

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    role: i32,
    name: String,
    automation_id: String,
    toggle: Option<i32>,
    scroll_position: Option<f64>,
}

impl Identity {
    fn safe(&self) -> bool {
        printable(&self.name)
            && printable(&self.automation_id)
            && self.name.encode_utf16().count() <= 150
            && self.automation_id.encode_utf16().count() <= 96
            && (!self.name.trim().is_empty() || !self.automation_id.trim().is_empty())
            && (!matches!(self.role, 50004 | 50030) || self.name.is_empty())
    }

    fn describe(&self) -> String {
        format!(
            "{} {:?} (automation ID {:?})",
            role_name(self.role),
            self.name,
            self.automation_id
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Review {
    controls: Vec<Identity>,
    display: Option<Identity>,
}

#[cfg(feature = "desktop")]
impl Session {
    pub(crate) fn control_definition(&self) -> Value {
        json!([{"type":"namespace","name":NAMESPACE,"description":"Exact, locally approved actions in the inspected window.",
            "tools":[Tool::InteractWindow.definition(&self.registry)]}])
    }

    pub(crate) async fn control_observed(
        &self,
        broker: &Permissions,
        grant: &str,
        observation: &guidance::Observation,
        call: &FunctionCall,
    ) -> Result<String, String> {
        if !self.registry.windows.access.detailed() || !broker.ui_control_enabled() {
            return Err(
                "Desktop control requires system details, inspection and control access.".into(),
            );
        }
        let mut turn = self
            .turn(broker, MAX_BYTES, 6)
            .ok_or("The control session ended.")?;
        let (_, lease) = broker
            .application_ui_lease(&observation.window)
            .filter(|(id, _)| id == grant)
            .ok_or("The inspection permission changed. Inspect again.")?;
        turn.bound = Some((observation.window.clone(), lease));
        turn.observed = observation
            .nodes
            .iter()
            .filter_map(|n| n["element_id"].as_str().map(str::to_owned))
            .collect();
        turn.review_and_run(call, Some(&observation.nodes))
            .await
            .map_err(|e| e.to_string())
    }
}

impl Identity {
    fn matches_observation(&self, id: &str, nodes: &[Value]) -> bool {
        let same = |node: &Value| {
            node["type"] == role_name(self.role)
                && node["name"].as_str().unwrap_or_default() == self.name
                && node["automation_id"].as_str().unwrap_or_default() == self.automation_id
        };
        let mut matching = nodes
            .iter()
            .filter(|node| node["element_id"] == id || same(node));
        let Some(node) = matching.next() else {
            return false;
        };
        matching.next().is_none()
            && node["element_id"] == id
            && node["enabled"] == true
            && same(node)
    }
}

impl Turn<'_> {
    pub(crate) async fn inspect_after_action(
        &mut self,
        call: &FunctionCall,
    ) -> ToolResult<(Value, &'static str, Vec<&'static str>)> {
        let action: Action = arguments(&call.arguments)?;
        let expand = matches!(action.action, Operation::Expand);
        let target = (expand || scroll_direction(action.action).is_some())
            .then(|| action.element_ids[0].clone());
        self.observed.clear();
        self.visual_metadata.clear();
        let mut tree = self.refresh_after_navigation(target.as_deref()).await?;
        // Menus may be siblings of the expander. Never broaden beyond this window.
        if expand
            && !tree["nodes"].as_array().is_some_and(|nodes| {
                nodes
                    .iter()
                    .skip(1)
                    .any(|n| n["selected"].is_boolean() || n["type"] == "menu item")
            })
        {
            tree = self.refresh(None).await?;
        }
        Ok((
            tree,
            action.action.name(),
            action
                .remaining_actions
                .iter()
                .map(|op| op.name())
                .collect(),
        ))
    }

    pub(crate) async fn refresh_after_navigation(
        &mut self,
        element: Option<&str>,
    ) -> ToolResult<Value> {
        self.observed.clear();
        self.visual_metadata.clear();
        match self.refresh(element).await {
            Err(ToolError::StaleTarget) if element.is_some() => self.refresh(None).await,
            result => result,
        }
    }

    pub(crate) fn bound_window(&self) -> Option<&str> {
        self.bound.as_ref().map(|(id, _)| id.as_str())
    }

    pub(crate) fn action_steps(
        call: &FunctionCall,
    ) -> ToolResult<(&'static str, Vec<&'static str>)> {
        let action: Action = arguments(&call.arguments)?;
        Ok((
            action.action.name(),
            action
                .remaining_actions
                .iter()
                .map(|op| op.name())
                .collect(),
        ))
    }

    // Only pre-dispatch argument faults may request a new proposal. The worker
    // boundary below converts every possible post-dispatch failure to a receipt.
    pub(crate) async fn interact(&self, call: &FunctionCall) -> Result<String, &'static str> {
        match self.request_action(call).await {
            Ok(receipt) if self.check().is_ok() => Ok(receipt),
            Ok(_) => Ok(
                "Access withdrawn. An action may have occurred. Check the window locally.".into(),
            ),
            Err(ToolError::Invalid(reason)) => Err(reason),
            Err(ToolError::StaleTarget) => Err(STALE_ACTION),
            Err(error) => Ok(format!("No desktop action attempted. {error}")),
        }
    }

    async fn request_action(&self, call: &FunctionCall) -> ToolResult<String> {
        self.review_and_run(call, None).await
    }

    async fn review_and_run(
        &self,
        call: &FunctionCall,
        observed: Option<&[Value]>,
    ) -> ToolResult<String> {
        self.check()?;
        if !is_action(call) || !self.permissions.ui_control_enabled() {
            return Err(ToolError::DeniedDesktop("--allow-ui-control"));
        }
        let action = Action::parse(&call.arguments)?;
        let window = &action.window_id;
        if self.bound.as_ref().is_none_or(|(id, _)| id != window) {
            return Err(ToolError::DeniedDesktop(
                "inspection of this exact window first",
            ));
        }
        action.validate(&self.observed)?;
        let (grant, lease) = self
            .permissions
            .application_ui_lease(window)
            .ok_or(ToolError::Revoked)?;
        let target = self.session.registry.windows.ui_window(window)?;
        let plan = {
            let refs = self.session.refs.lock().unwrap();
            let root = refs
                .roots
                .get(window)
                .filter(|(id, _)| *id == grant)
                .ok_or(ToolError::StaleTarget)?
                .1
                .clone();
            let resolve = |id: &String| {
                refs.resolve(window, &grant, id).map(|e| Location {
                    path: e.path,
                    runtime: e.runtime,
                })
            };
            let controls = action
                .element_ids
                .iter()
                .map(resolve)
                .collect::<ToolResult<_>>()?;
            let display = action.verify_element_id.as_ref().map(resolve).transpose()?;
            let reviewed = observed.is_some();
            #[cfg(feature = "desktop")]
            let protection = self.permissions.gui_control();
            #[cfg(feature = "desktop")]
            let reviewed = reviewed || protection.is_some();
            Plan {
                #[cfg(feature = "desktop")]
                protection,
                target,
                check: Preflight {
                    root,
                    operation: action.action,
                    controls,
                    display,
                    empty_edit: reviewed && matches!(action.action, Operation::SetValue),
                },
                action,
            }
        };
        let timeout = self.timeout;
        let registry = &self.session.registry;
        let (plan, review, preview) = tokio::time::timeout(
            timeout,
            registry.blocking(Some(lease), move |cancel| {
                let deadline = Instant::now() + timeout;
                let review = helper::review(&plan.target, &plan.check, &cancel, deadline)?;
                let preview = plan.preview(&review)?;
                checkpoint(&cancel, deadline)?;
                Ok((plan, review, preview))
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        if let Some(nodes) = observed {
            let controls = review.controls.iter().zip(&plan.action.element_ids);
            let display = review.display.iter().zip(&plan.action.verify_element_id);
            if controls
                .chain(display)
                .any(|(identity, id)| !identity.matches_observation(id, nodes))
            {
                return Err(ToolError::StaleTarget);
            }
        }
        self.check()?;
        let approval = self
            .permissions
            .approve_ui_action(&plan.action.window_id, &grant, preview)
            .await
            .map_err(|decision| match decision {
                Decision::Denied => ToolError::ConfirmationDenied,
                Decision::Expired => ToolError::ConfirmationExpired,
                _ => ToolError::Revoked,
            })?;
        self.check()?;
        // Retain the broker ticket until the worker returns. Dropping it (including on
        // cancellation) revokes the worker lease. The ticket depends on the window grant.
        #[cfg(feature = "desktop")]
        let operation = plan.action.action.name();
        #[cfg(feature = "desktop")]
        if let Some(control) = &plan.protection {
            let proposed = &plan.action.remaining_actions;
            let extra = if proposed.is_empty() {
                String::new()
            } else {
                format!(
                    " Later: {} ({} proposed).",
                    proposed[0].name(),
                    proposed.len()
                )
            };
            control.progress(&format!("Requested {operation}.{extra}"));
        }
        let count = plan.check.controls.len();
        #[cfg(feature = "desktop")]
        let protection = plan.protection.clone();
        let progress = Arc::new(Mutex::new(sequence::Progress::default()));
        let worker = progress.clone();
        let gui = observed.is_some();
        let result = tokio::time::timeout(
            timeout,
            registry.blocking(Some(approval.lease.clone()), move |cancel| {
                with_reader(
                    &plan.target,
                    &cancel,
                    Instant::now() + timeout,
                    |client, reader| {
                        let receipt = plan.run(client, &reader, &review, &worker)?;
                        let verified = verified_action(&receipt);
                        let receipt = if gui {
                            plan.action.gui_receipt(receipt)
                        } else {
                            receipt
                        };
                        Ok((receipt, verified))
                    },
                )
            }),
        )
        .await;
        let reason = match result {
            Ok(Ok((receipt, _verified))) if self.check().is_ok() => {
                #[cfg(feature = "desktop")]
                if _verified && let Some(control) = protection {
                    control.verified(operation);
                }
                return Ok(receipt);
            }
            Ok(Ok(_)) => "access withdrawn",
            Ok(Err(ToolError::Unsupported(reason))) => reason,
            Ok(Err(error)) => error.code(),
            Err(_) => "timeout",
        };
        // Never classify a timeout as a retryable argument fault. Closing the
        // counter here also blocks a late worker from starting the next step.
        Ok(progress.lock().unwrap().stop(count, reason))
    }
}

pub(crate) const STALE_ACTION: &str = "Control reference changed before dispatch. Use the fresh inspection of the same window. Require an exact match for the requested control and selection pattern.";

pub(super) const NONEMPTY: &str =
    "Desktop text entry requires an empty field. Clear or review it locally first.";

impl Preflight {
    fn resolve(
        &self,
        client: &Client,
        reader: &Reader<'_>,
        entry: &Location,
    ) -> ToolResult<Object> {
        let root = reader.probe(|| client.window(reader.hwnd))?;
        if entry.path.is_empty()
            || reader.probe(|| root.handle())? != reader.hwnd
            || !reader.eligible(&root)?
            || !reader.probe(|| root.enabled())?
            || reader.probe(|| root.runtime_id())? != self.root
        {
            return Err(ToolError::StaleTarget);
        }
        reader.resolve(root, &entry.path, &entry.runtime)
    }

    fn prepare(
        &self,
        reader: &Reader<'_>,
        item: &Object,
    ) -> ToolResult<(Identity, Option<Object>)> {
        let (identity, pattern) = reader.prepare(item, self.operation)?;
        if self.empty_edit
            && !reader
                .probe(|| pattern.as_ref().ok_or(ToolError::StaleTarget)?.text(4, 1))?
                .is_empty()
        {
            return Err(ToolError::Unsupported(NONEMPTY));
        }
        Ok((identity, pattern))
    }

    fn check_surface(&self, client: &Client, reader: &Reader<'_>) -> ToolResult<()> {
        vision::safety_check(client, reader, &self.root, false)
    }

    pub(super) fn read(
        &self,
        target: &InspectionTarget,
        client: &Client,
        reader: &Reader<'_>,
    ) -> ToolResult<Review> {
        ready(target, reader)?;
        vision::check_apps(target)?;
        self.check_surface(client, reader)?;
        let controls = self
            .controls
            .iter()
            .map(|entry| {
                let item = self.resolve(client, reader, entry)?;
                self.prepare(reader, &item).map(|(identity, _)| identity)
            })
            .collect::<ToolResult<_>>()?;
        let display = self
            .display
            .as_ref()
            .map(|entry| reader.display(&self.resolve(client, reader, entry)?))
            .transpose()?;
        Ok(Review { controls, display })
    }

    fn validate(&self, review: &Review) -> ToolResult<()> {
        if self.controls.len() != review.controls.len()
            || self.display.is_some() != review.display.is_some()
            || review.display.as_ref().is_some_and(|d| {
                !d.safe()
                    || !matches!(d.role, 50020 | 50017)
                    || d.name.trim().is_empty()
                    || d.toggle.is_some()
                    || d.scroll_position.is_some()
            })
            || review.controls.iter().any(|c| {
                !c.safe()
                    || (matches!(self.operation, Operation::SetValue) && c.role != 50004)
                    || matches!(self.operation, Operation::Toggle) != c.toggle.is_some()
                    || c.toggle.is_some_and(|t| !(0..=2).contains(&t))
                    || scroll_direction(self.operation).is_some() != c.scroll_position.is_some()
                    || c.scroll_position
                        .is_some_and(|p| !(0.0..=100.0).contains(&p))
            })
        {
            return Err(ToolError::StaleTarget);
        }
        Ok(())
    }
}

fn ready(target: &InspectionTarget, reader: &Reader<'_>) -> ToolResult<()> {
    let frame = target.capture_frame(reader.cancel)?;
    let popup = unsafe { GetLastActivePopup(frame) };
    if target.content()?.window()? != reader.hwnd
        || unsafe { IsIconic(frame) != 0 || IsHungAppWindow(reader.hwnd) != 0 }
    {
        return Err(ToolError::StaleTarget);
    }
    if unsafe {
        (!popup.is_null() && popup != frame && IsWindowVisible(popup) != 0)
            || GetWindowLongW(reader.hwnd, GWL_STYLE) as u32 & WS_DISABLED != 0
            || GetWindowLongW(frame, GWL_STYLE) as u32 & WS_DISABLED != 0
    } {
        return Err(ToolError::Unsupported(
            "A popup or disabled window blocks this action.",
        ));
    }
    checkpoint(reader.cancel, reader.deadline)
}

impl Plan {
    fn ready(&self, reader: &Reader<'_>) -> ToolResult<()> {
        vision::check_apps(&self.target)?;
        ready(&self.target, reader)
    }

    fn preview(&self, review: &Review) -> ToolResult<String> {
        self.check.validate(review)?;
        vision::check_apps(&self.target)?;
        let mut preview = format!(
            "One-time desktop action | {} | {}\nReview all steps. App labels are untrusted. Actions can have external effects.",
            self.action.window_id,
            window_label(&self.target)?
        );
        for (i, identity) in review.controls.iter().enumerate() {
            if self.check.controls.len() > 1 && identity.role != 50000 {
                return Err(ToolError::Unsupported(
                    "Sequences require accessible buttons.",
                ));
            }
            write!(
                preview,
                "\n  {}. {} {} | {}",
                i + 1,
                self.action.action.name(),
                self.action.element_ids[i],
                identity.describe()
            )
            .unwrap();
            if let Some(state) = identity.toggle {
                write!(preview, " (current toggle state {state})").unwrap();
            }
            if let Some(position) = identity.scroll_position {
                write!(preview, " (scroll position {position:.1}%)").unwrap();
            }
        }
        if matches!(self.action.action, Operation::Focus) {
            preview
                .push_str("\n  Request keyboard focus. This may switch your active application.");
        }
        if let Some(value) = &self.action.value {
            write!(
                preview,
                "\n  Replace the entire field with {value:?}. Never approve credentials."
            )
            .unwrap();
        }
        if let Some(identity) = &review.display {
            write!(
                preview,
                "\n  Check {} | {} for a change to {:?}",
                self.action.verify_element_id.as_deref().unwrap(),
                identity.describe(),
                self.action.expected_name.as_deref().unwrap()
            )
            .unwrap();
            if identity.automation_id == "CalculatorResults" {
                preview.push_str("\n  Calculator integer comparisons allow the display prefix and thousands separators.");
            }
        } else if matches!(self.action.action, Operation::Invoke) {
            preview.push_str("\n  No display check. The effect will be unverified.");
        }
        Ok(preview)
    }

    fn run(
        &self,
        client: &Client,
        reader: &Reader<'_>,
        review: &Review,
        progress: &Mutex<sequence::Progress>,
    ) -> ToolResult<String> {
        let action = self.action.action;
        let keypad = review
            .display
            .as_ref()
            .filter(|d| d.automation_id == "CalculatorResults")
            .and_then(|_| {
                sequence::keypad(review.controls.iter().map(|c| c.automation_id.as_str()))
            });
        for (index, (entry, approved)) in
            self.check.controls.iter().zip(&review.controls).enumerate()
        {
            self.ready(reader)?;
            self.check.check_surface(client, reader)?;
            if let (Some(display), Some(before)) = (&self.check.display, &review.display) {
                let expected = keypad
                    .as_ref()
                    .and_then(|checks| checks[..index].iter().rev().flatten().next());
                let deadline = Instant::now() + Duration::from_millis(650);
                loop {
                    let actual = reader.display(&self.check.resolve(client, reader, display)?)?;
                    if before.role != actual.role
                        || before.automation_id != actual.automation_id
                        || (index == 0 && actual != *before)
                    {
                        return Err(ToolError::StaleTarget);
                    }
                    let Some(expected) = expected else { break };
                    if sequence::integer(&actual.name).as_ref() == Some(expected) {
                        if keypad.as_ref().unwrap()[index - 1].is_some() {
                            progress.lock().unwrap().checked();
                        }
                        break;
                    }
                    if Instant::now() >= deadline {
                        return Err(ToolError::Unsupported(
                            "The intermediate Calculator display did not match.",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                    self.ready(reader)?;
                }
            }
            let item = self.check.resolve(client, reader, entry)?;
            let (current, pattern) = self.check.prepare(reader, &item)?;
            if current != *approved
                || !reader.eligible(&item)?
                || !reader.probe(|| item.enabled())?
            {
                return Err(ToolError::StaleTarget);
            }
            self.ready(reader)?;
            {
                // Serialize the dispatch counter with timeout retirement. The
                // input receiver must still be healthy at each native command.
                let mut progress = progress.lock().unwrap();
                #[cfg(feature = "desktop")]
                if let Some(control) = &self.protection
                    && !control.dispatch(|| {
                        checkpoint(reader.cancel, reader.deadline).is_ok() && !progress.stopped()
                    })
                {
                    return Err(ToolError::Revoked);
                }
                if !progress.begin() {
                    return Err(ToolError::Cancelled);
                }
            }
            match action {
                Operation::Focus => item.command(3)?,
                Operation::SetValue => pattern
                    .unwrap()
                    .set_value(self.action.value.as_deref().unwrap())?,
                Operation::Collapse => pattern.unwrap().command(4)?,
                op if let Some(direction) = scroll_direction(op) => {
                    let (horizontal, forward) = direction;
                    let amount = if forward { 3 } else { 0 };
                    let (x, y) = if horizontal { (amount, 2) } else { (2, amount) };
                    pattern.unwrap().scroll_by(x, y)?;
                }
                _ => pattern.unwrap().command(3)?,
            }
            progress.lock().unwrap().returned();
            checkpoint(reader.cancel, reader.deadline)?;
        }
        // Invoke is asynchronous. Poll readback only, never repeat a dispatch.
        self.check.check_surface(client, reader)?;
        let deadline = Instant::now() + Duration::from_millis(650);
        loop {
            self.ready(reader)?;
            if matches!(action, Operation::Invoke) {
                let (Some(entry), Some(before)) = (&self.check.display, &review.display) else {
                    return Ok("Invoke requested. Effect unverified because no display check was specified.".into());
                };
                let item = self.check.resolve(client, reader, entry)?;
                let actual = reader.display(&item)?;
                if before.role != actual.role || before.automation_id != actual.automation_id {
                    return Err(ToolError::StaleTarget);
                }
                self.ready(reader)?;
                let verified = sequence::matches_result(
                    &actual.automation_id,
                    &before.name,
                    &actual.name,
                    self.action.expected_name.as_deref().unwrap(),
                );
                if verified || Instant::now() >= deadline {
                    let status = if verified {
                        "Verified display change"
                    } else {
                        "Unverified result"
                    };
                    return Ok(format!(
                        "{status} after {} invocation(s). Observed display (untrusted) {:?}.",
                        self.check.controls.len(),
                        actual.name
                    ));
                }
            } else {
                let item = self
                    .check
                    .resolve(client, reader, &self.check.controls[0])?;
                if reader.verified(&item, &self.action, &review.controls[0])? {
                    self.ready(reader)?;
                    let mut receipt = format!(
                        "Verified {} on {} in {} by reading back its state.",
                        action.name(),
                        self.action.element_ids[0],
                        self.action.window_id
                    );
                    // The item may disappear before the menu is inspected again.
                    // Readback verified the exact reviewed, printable identity.
                    if matches!(action, Operation::Select) && !review.controls[0].name.is_empty() {
                        write!(
                            receipt,
                            " Selected label (untrusted) {:?}.",
                            review.controls[0].name
                        )
                        .unwrap();
                    }
                    return Ok(receipt);
                }
                if Instant::now() >= deadline {
                    return Ok(if matches!(action,Operation::SetValue) {
                        "Unverified text replacement. The field may be partially updated. Check it before any retry."
                    } else {
                        "Unverified interaction. The expected control state was not observed."
                    }.into());
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Reader<'_> {
    fn identity(&self, item: &Object) -> ToolResult<Identity> {
        let role = self.probe(|| item.role())?;
        let name = if matches!(role, 50004 | 50030) {
            String::new()
        } else {
            self.probe(|| item.text(23, 151))?
        };
        let automation_id = self.probe(|| item.text(29, 97))?;
        let identity = Identity {
            role,
            name,
            automation_id,
            toggle: None,
            scroll_position: None,
        };
        if !identity.safe() || (role == 50004 && vision::private_edit(self, item)?) {
            return Err(ToolError::Unsupported(
                "No safe, complete control label or ID for confirmation.",
            ));
        }
        Ok(identity)
    }

    fn display(&self, item: &Object) -> ToolResult<Identity> {
        let identity = self.identity(item)?;
        if !matches!(identity.role, 50020 | 50017) || identity.name.trim().is_empty() {
            return Err(ToolError::Unsupported(
                "Choose an accessible text or status display.",
            ));
        }
        Ok(identity)
    }

    fn prepare(&self, item: &Object, op: Operation) -> ToolResult<(Identity, Option<Object>)> {
        if !self.probe(|| item.enabled())? {
            return Err(ToolError::Unsupported("The selected control is disabled."));
        }
        let mut identity = self.identity(item)?;
        let Some(kind) = op.pattern() else {
            if self.probe(|| item.state(27))? == 0 {
                return Err(ToolError::Unsupported(
                    "The control cannot receive keyboard focus.",
                ));
            }
            return Ok((identity, None));
        };
        let pattern = self
            .probe(|| item.query_pattern(kind))?
            .ok_or(ToolError::Unsupported(
                "The control lacks the requested UI Automation pattern.",
            ))?;
        if let Some((horizontal, forward)) = scroll_direction(op) {
            let position = self.probe(|| pattern.scroll_position(horizontal))?;
            if !(0.0..=100.0).contains(&position)
                || (forward && position == 100.0)
                || (!forward && position == 0.0)
            {
                return Err(ToolError::Unsupported(
                    "The container cannot scroll farther in that direction.",
                ));
            }
            identity.scroll_position = Some(position);
        }
        match op {
            Operation::SetValue
                if identity.role != 50004 || self.probe(|| pattern.state(5))? != 0 =>
            {
                return Err(ToolError::Unsupported(
                    "Requires a writable non-password edit field.",
                ));
            }
            Operation::Toggle => identity.toggle = Some(self.probe(|| pattern.state(4))?),
            Operation::Expand | Operation::Collapse if self.probe(|| pattern.state(5))? == 3 => {
                return Err(ToolError::Unsupported("This item cannot expand."));
            }
            _ => {}
        }
        Ok((identity, Some(pattern)))
    }

    fn verified(&self, item: &Object, action: &Action, approved: &Identity) -> ToolResult<bool> {
        if let Some((horizontal, forward)) = scroll_direction(action.action) {
            let identity = self.identity(item)?;
            if identity.role != approved.role
                || identity.name != approved.name
                || identity.automation_id != approved.automation_id
            {
                return Err(ToolError::StaleTarget);
            }
            let pattern = self
                .probe(|| item.query_pattern(Pattern::Scroll))?
                .ok_or(ToolError::StaleTarget)?;
            let position = self.probe(|| pattern.scroll_position(horizontal))?;
            let before = approved.scroll_position.ok_or(ToolError::StaleTarget)?;
            return Ok(scroll_moved(before, position, forward));
        }
        let (mut identity, pattern) = self.prepare(item, action.action)?;
        let toggle = identity.toggle.take();
        if identity.role != approved.role
            || identity.automation_id != approved.automation_id
            || identity.name != approved.name
        {
            return Err(ToolError::StaleTarget);
        }
        self.probe(|| match action.action {
            Operation::Focus => item.focused(),
            Operation::Select => Ok(pattern.unwrap().state(6)? != 0),
            Operation::Toggle => Ok(toggle != approved.toggle),
            Operation::Expand | Operation::Collapse => {
                Ok(pattern.unwrap().state(5)?
                    == i32::from(matches!(action.action, Operation::Expand)))
            }
            Operation::SetValue => {
                Ok(pattern.unwrap().text(4, 257)? == action.value.as_deref().unwrap())
            }
            _ => Err(ToolError::Unknown),
        })
    }
}

fn scroll_direction(op: Operation) -> Option<(bool, bool)> {
    Some(match op {
        Operation::ScrollUp => (false, false),
        Operation::ScrollDown => (false, true),
        Operation::ScrollLeft => (true, false),
        Operation::ScrollRight => (true, true),
        _ => return None,
    })
}

fn scroll_moved(before: f64, after: f64, forward: bool) -> bool {
    (0.0..=100.0).contains(&after)
        && if forward {
            after > before
        } else {
            after < before
        }
}

#[test]
fn ambiguous_or_disabled_observations_and_untrusted_preflights_fail_closed() {
    let id = Identity {
        role: 50000,
        name: "Sort".into(),
        automation_id: "SortList".into(),
        toggle: None,
        scroll_position: None,
    };
    let mut row = json!({"type":"button","name":"Sort","automation_id":"SortList","element_id":"ui-1","enabled":true});
    let mut other = row.clone();
    other["element_id"] = json!("ui-2");
    assert!(!id.matches_observation("ui-1", &[row.clone(), other]));
    row["enabled"] = json!(false);
    assert!(!id.matches_observation("ui-1", &[row]));
    let check = Preflight {
        root: vec![1],
        controls: vec![Location {
            path: vec![1],
            runtime: vec![2],
        }],
        operation: Operation::Invoke,
        display: None,
        empty_edit: false,
    };
    let mut review = Review {
        controls: vec![id],
        display: None,
    };
    assert!(check.validate(&review).is_ok());
    review.controls[0].name = "Password".into();
    assert!(check.validate(&review).is_err());
    review.controls.clear();
    assert!(check.validate(&review).is_err());
}

#[test]
fn owned_edit_change_and_new_password_field_stop_later_actions() {
    use crate::agent::visual::{TEST_DESKTOP, TestFixture};
    use windows_sys::{
        Win32::UI::WindowsAndMessaging::{GetDlgItem, SW_SHOWNA, SetWindowTextW, ShowWindow},
        core::w,
    };
    let _guard = TEST_DESKTOP.lock().unwrap();
    let cancel = ToolCancellation::default();
    let fixture = TestFixture::start(&cancel).unwrap();
    let session = Session::new(WindowsAccess::Detailed);
    let window = session.registry.windows.fixture_alias(&fixture);
    let target = session.registry.windows.ui_window(&window).unwrap();
    with_reader(
        &target,
        &cancel,
        Instant::now() + Duration::from_secs(6),
        |client, reader| {
            let edit = unsafe { GetDlgItem(reader.hwnd, 112) };
            let field = client.window(edit)?;
            let check = Preflight {
                root: client.window(reader.hwnd)?.runtime_id()?,
                controls: vec![],
                operation: Operation::SetValue,
                display: None,
                empty_edit: true,
            };
            assert_ne!(unsafe { SetWindowTextW(edit, w!("")) }, 0);
            check.prepare(&reader, &field)?;
            assert_ne!(unsafe { SetWindowTextW(edit, w!("Local correction")) }, 0);
            assert!(matches!(
                check.prepare(&reader, &field),
                Err(ToolError::Unsupported(NONEMPTY))
            ));
            check.check_surface(client, &reader)?;
            unsafe {
                ShowWindow(GetDlgItem(reader.hwnd, 117), SW_SHOWNA);
            }
            assert!(
                client
                    .window(unsafe { GetDlgItem(reader.hwnd, 100) })?
                    .enabled()?
            );
            assert!(matches!(
                check.check_surface(client, &reader),
                Err(ToolError::Unsupported(vision::PRIVATE_REASON))
            ));
            assert_eq!(fixture.counter(), 0);
            Ok(())
        },
    )
    .unwrap();
}
