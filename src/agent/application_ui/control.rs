//! One reviewed, bounded UI Automation operation per exact confirmation.
use super::*;
use crate::agent::visual::Operation;
use std::fmt::Write;
use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW, WS_DISABLED};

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
    !looks_sensitive(text)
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

    fn validate(&self, observed: &[String]) -> ToolResult<()> {
        let invoke = matches!(self.action, Operation::Invoke);
        if self.value.as_ref().is_some_and(|v| !printable(v)) {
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
    root: Vec<i32>,
    action: Action,
    controls: Vec<Element>,
    display: Option<Element>,
}

#[derive(PartialEq)]
struct Identity {
    role: i32,
    name: String,
    automation_id: String,
    toggle: Option<i32>,
    scroll_position: Option<f64>,
}

impl Identity {
    fn describe(&self) -> String {
        format!(
            "{} {:?} (automation ID {:?})",
            role_name(self.role),
            self.name,
            self.automation_id
        )
    }
}

struct Review {
    controls: Vec<Identity>,
    display: Option<Identity>,
    preview: String,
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
            let resolve = |id: &String| refs.resolve(window, &grant, id);
            let controls = action
                .element_ids
                .iter()
                .map(resolve)
                .collect::<ToolResult<_>>()?;
            let display = action.verify_element_id.as_ref().map(resolve).transpose()?;
            Plan {
                target,
                root,
                action,
                controls,
                display,
            }
        };
        let timeout = self.timeout;
        let registry = &self.session.registry;
        let (plan, review) = tokio::time::timeout(
            timeout,
            registry.blocking(Some(lease), move |cancel| {
                let review = with_reader(
                    &plan.target,
                    &cancel,
                    Instant::now() + timeout,
                    |client, reader| plan.review(client, &reader),
                )?;
                Ok((plan, review))
            }),
        )
        .await
        .map_err(|_| ToolError::Timeout)??;
        self.check()?;
        let approval = self
            .permissions
            .approve_ui_action(&plan.action.window_id, &grant, review.preview.clone())
            .await
            .map_err(|decision| match decision {
                Decision::Denied => ToolError::ConfirmationDenied,
                Decision::Expired => ToolError::ConfirmationExpired,
                _ => ToolError::Revoked,
            })?;
        self.check()?;
        // Retain the broker ticket until the worker returns. Dropping it (including on
        // cancellation) revokes the worker lease. The ticket depends on the window grant.
        let result = tokio::time::timeout(
            timeout,
            registry.blocking(Some(approval.lease.clone()), move |cancel| {
                with_reader(
                    &plan.target,
                    &cancel,
                    Instant::now() + timeout,
                    |client, reader| plan.run(client, &reader, &review),
                )
            }),
        )
        .await;
        Ok(match result {
            Ok(Ok(receipt)) => receipt,
            _ => "Interaction unverified. The operation may be partial. Check the window before any retry.".into(),
        })
    }
}

pub(crate) const STALE_ACTION: &str = "Control reference changed before dispatch. Use the fresh inspection of the same window. Require an exact match for the requested control and selection pattern.";

impl Plan {
    fn resolve(&self, client: &Client, reader: &Reader<'_>, entry: &Element) -> ToolResult<Object> {
        let root = reader.probe(|| client.window(reader.hwnd))?;
        if entry.path.is_empty()
            || reader.probe(|| root.handle())? != reader.hwnd
            || !reader.eligible(&root)?
            || !reader.probe(|| root.enabled())?
            || reader.probe(|| root.runtime_id())? != self.root
        {
            return Err(ToolError::StaleTarget);
        }
        reader.resolve(root, entry)
    }

    fn ready(&self, reader: &Reader<'_>) -> ToolResult<()> {
        let frame = self.target.frame().window()?;
        if self.target.content()?.window()? != reader.hwnd
            || unsafe {
                IsIconic(frame) != 0
                    || GetWindowLongW(frame, GWL_STYLE) as u32 & WS_DISABLED != 0
                    || IsHungAppWindow(reader.hwnd) != 0
            }
        {
            return Err(ToolError::StaleTarget);
        }
        checkpoint(reader.cancel, reader.deadline)
    }

    fn review(&self, client: &Client, reader: &Reader<'_>) -> ToolResult<Review> {
        self.ready(reader)?;
        let mut preview = format!(
            "One-time desktop action | {} | {}\nReview all steps. App labels are untrusted. Actions can have external effects.",
            self.action.window_id,
            window_label(&self.target)?
        );
        let mut controls = Vec::new();
        for (i, entry) in self.controls.iter().enumerate() {
            let item = self.resolve(client, reader, entry)?;
            let (identity, _) = reader.prepare(&item, self.action.action)?;
            if self.controls.len() > 1 && identity.role != 50000 {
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
            controls.push(identity);
        }
        if let Some(value) = &self.action.value {
            write!(
                preview,
                "\n  Replace the entire field with {value:?}. Never approve credentials."
            )
            .unwrap();
        }
        let display = self
            .display
            .as_ref()
            .map(|entry| {
                let item = self.resolve(client, reader, entry)?;
                let identity = reader.display(&item)?;
                write!(
                    preview,
                    "\n  Check {} | {} for a change to {:?}",
                    self.action.verify_element_id.as_deref().unwrap(),
                    identity.describe(),
                    self.action.expected_name.as_deref().unwrap()
                )
                .unwrap();
                Ok::<_, ToolError>(identity)
            })
            .transpose()?;
        if display.is_none() && matches!(self.action.action, Operation::Invoke) {
            preview.push_str("\n  No display check. The effect will be unverified.");
        }
        Ok(Review {
            controls,
            display,
            preview,
        })
    }

    fn run(&self, client: &Client, reader: &Reader<'_>, review: &Review) -> ToolResult<String> {
        let action = self.action.action;
        if let (Some(entry), Some(before)) = (&self.display, &review.display) {
            let item = self.resolve(client, reader, entry)?;
            if reader.display(&item)? != *before {
                return Err(ToolError::StaleTarget);
            }
        }
        for (entry, approved) in self.controls.iter().zip(&review.controls) {
            let item = self.resolve(client, reader, entry)?;
            let (current, pattern) = reader.prepare(&item, action)?;
            if current != *approved
                || !reader.eligible(&item)?
                || !reader.probe(|| item.enabled())?
            {
                return Err(ToolError::StaleTarget);
            }
            self.ready(reader)?;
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
            checkpoint(reader.cancel, reader.deadline)?;
        }
        // Invoke is asynchronous. Poll readback only, never repeat a dispatch.
        let deadline = Instant::now() + Duration::from_millis(650);
        loop {
            self.ready(reader)?;
            if matches!(action, Operation::Invoke) {
                let (Some(entry), Some(before)) = (&self.display, &review.display) else {
                    return Ok("Invoke requested. Effect unverified because no display check was specified.".into());
                };
                let item = self.resolve(client, reader, entry)?;
                let actual = reader.display(&item)?;
                if before.role != actual.role || before.automation_id != actual.automation_id {
                    return Err(ToolError::StaleTarget);
                }
                let verified = actual.name != before.name
                    && Some(&actual.name) == self.action.expected_name.as_ref();
                if verified || Instant::now() >= deadline {
                    let status = if verified {
                        "Verified display change"
                    } else {
                        "Unverified result"
                    };
                    return Ok(format!(
                        "{status} after {} invocation(s). Observed display (untrusted) {:?}.",
                        self.controls.len(),
                        actual.name
                    ));
                }
            } else {
                let item = self.resolve(client, reader, &self.controls[0])?;
                if reader.verified(&item, &self.action, &review.controls[0])? {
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
                    return Ok(
                        "Unverified interaction. The expected control state was not observed."
                            .into(),
                    );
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
        if !printable(&name)
            || !printable(&automation_id)
            || name.encode_utf16().count() > 150
            || automation_id.encode_utf16().count() > 96
            || (name.trim().is_empty() && automation_id.trim().is_empty())
        {
            return Err(ToolError::Unsupported(
                "No safe, complete control label or ID for confirmation.",
            ));
        }
        Ok(Identity {
            role,
            name,
            automation_id,
            toggle: None,
            scroll_position: None,
        })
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
