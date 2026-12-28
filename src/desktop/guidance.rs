//! Read-only lessons only move a marker. A separate local handoff can stop
//! the lesson to request one exact, independently authorized native action.
use super::*;
use crate::{
    agent::application_ui::{Session, guidance::Observation},
    permissions::{Permissions, UiPurpose},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

mod pilot;
mod visual;
pub(super) use pilot::{PilotTurn, run_chrome, run_route};

#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod visual_tests;

type Rect = [i32; 4];
const LOST: &str = "Target unavailable or ambiguous. Reopen the guide on the intended window.";
const EXPIRED: &str = "Guide expired or cancelled. No further observations.";
const CHANGED: &str = "Control changed or moved outside the window. Ask again for a fresh guide.";
fn crop(o: &Observation, [x, y, w, h]: Rect) -> Result<[u32; 4], String> {
    let [left, top, width, height] = o.frame;
    let dx = i64::from(x) - i64::from(left);
    let dy = i64::from(y) - i64::from(top);
    if w < 32
        || h < 32
        || dx < 0
        || dy < 0
        || dx + i64::from(w) > i64::from(width)
        || dy + i64::from(h) > i64::from(height)
    {
        return Err(
            "Choose at least 32 × 32 physical pixels inside one window's client area.".into(),
        );
    }
    Ok([dx as u32, dy as u32, w as u32, h as u32])
}
fn rect(o: &Observation, n: &Value) -> Option<Rect> {
    let [x, y, r, b]: Rect = serde_json::from_value(n["bounds"].clone()).ok()?;
    let [l, t, w, h] = o.frame;
    (x >= l && y >= t && r <= l.checked_add(w)? && b <= t.checked_add(h)? && r > x && b > y)
        .then_some([x, y, r.checked_sub(x)?, b.checked_sub(y)?])
}
fn pick(o: &Observation, [x, y, w, h]: Rect) -> Result<String, String> {
    let cx = x.checked_add(w / 2).ok_or(LOST)?;
    let cy = y.checked_add(h / 2).ok_or(LOST)?;
    let mut hits = o
        .nodes
        .iter()
        .filter_map(|n| {
            let [l, t, width, height] = rect(o, n)?;
            if cx < l
                || cy < t
                || cx >= l + width
                || cy >= t + height
                || (!n["name"].is_string() && !n["automation_id"].is_string())
            {
                return None;
            }
            Some((
                i64::from(width) * i64::from(height),
                n["element_id"].as_str()?,
            ))
        })
        .collect::<Vec<_>>();
    hits.sort_unstable();
    match hits.as_slice() {
        [] => {
            Err("No named accessible control here. Choose a smaller area or preview a crop.".into())
        }
        [(a, _), (b, _), ..] if a == b => Err(LOST.into()),
        [(_, id), ..] => Ok((*id).into()),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    answer: String,
    steps: Vec<StepSpec>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepSpec {
    target: String,
    instruction: String,
    watch: String,
    state: Check,
    expected: String,
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Check {
    Point,
    Focused,
    Selected,
    Text,
    Number,
}
fn number(value: &str, expected: &str) -> bool {
    let value = value.trim();
    let value = value.strip_prefix("Display is ").unwrap_or(value);
    let mut groups = value.split(',');
    let first = groups.next().unwrap_or_default();
    if !value.is_ascii()
        || (value.contains(',')
            && (first.is_empty() || first.len() > 3 || groups.any(|s| s.len() != 3)))
    {
        return false;
    }
    !expected.is_empty()
        && expected.bytes().all(|b| b.is_ascii_digit())
        && value.replace(',', "") == expected
}
fn node<'a>(o: &'a Observation, id: &str) -> Result<&'a Value, String> {
    let mut found = o.nodes.iter().filter(|n| n["element_id"] == id);
    let Some(n) = found.next() else {
        return Err(LOST.into());
    };
    if found.next().is_some() {
        return Err(LOST.into());
    }
    Ok(n)
}
fn selected_id<'a>(binding: Option<&'a Value>, o: &Observation) -> Result<Option<&'a str>, String> {
    let Some(binding) = binding else {
        return Ok(None);
    };
    let id = binding[0].as_str().ok_or(CHANGED)?;
    if identity(node(o, id)?) != *binding {
        return Err(CHANGED.into());
    }
    Ok(Some(id))
}
fn matches_state(spec: &StepSpec, n: &Value) -> bool {
    match spec.state {
        Check::Point => false,
        Check::Focused => n["focused"] == true,
        Check::Selected => n["selected"] == true,
        Check::Text => n["name"].as_str().is_some_and(|s| {
            let label = s.trim();
            label == spec.expected
                || n["automation_id"] == "CalculatorExpression"
                    && label
                        .strip_prefix("Expression is ")
                        .is_some_and(|v| v == spec.expected)
        }),
        Check::Number => n["name"]
            .as_str()
            .is_some_and(|s| number(s, &spec.expected)),
    }
}
struct Walk {
    plan: Plan,
    source: Vec<Value>,
    index: usize,
    deadline: Instant,
    armed: bool,
    skipped: bool,
}
#[derive(Default, Serialize)]
pub(super) struct Update {
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<pilot::Route>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pilot: Option<Value>,
    pub(super) message: String,
    control: bool,
    pub(super) rect: Option<Rect>,
    #[serde(skip)]
    pub(super) advanced: bool,
    page: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "String::is_empty")]
    step: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    equation: String,
    #[serde(skip)]
    pub(super) marks: Vec<diagram::Mark>,
    pub(super) finished: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending: Vec<&'static str>,
    pub(super) watching: bool,
    preview: Option<String>,
}
impl Update {
    pub(super) fn mouse_route(&self) -> bool {
        self.route == Some(pilot::Route::Mouse)
    }
}
fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
impl Walk {
    fn new(plan: Plan, o: &Observation) -> Result<Self, String> {
        if plan.steps.len() > 12 || !plain(&plan.answer, 1200) {
            return Err("Invalid or oversized guidance.".into());
        }
        let mut source = Vec::new();
        for s in &plan.steps {
            let n = node(o, &s.target)?;
            let watched = node(o, &s.watch)?;
            if !plain(&s.instruction, 300)
                || !n["name"].is_string() && !n["automation_id"].is_string()
                || (s.state == Check::Point && plan.steps.len() != 1)
                || match s.state {
                    Check::Text => !plain(&s.expected, 160),
                    Check::Number => {
                        !plain(&s.expected, 16) || !s.expected.bytes().all(|b| b.is_ascii_digit())
                    }
                    _ => !s.expected.is_empty(),
                }
            {
                return Err("Unsupported guide step.".into());
            }
            // A label alone is never enough when more than one matching control exists.
            if o.nodes
                .iter()
                .filter(|p| {
                    p["name"] == n["name"]
                        && p["type"] == n["type"]
                        && p["automation_id"] == n["automation_id"]
                })
                .count()
                != 1
            {
                return Err(LOST.into());
            }
            source.push(json!([
                n["name"],
                n["type"],
                n["automation_id"],
                watched["type"],
                watched["automation_id"]
            ]));
        }
        Ok(Self {
            plan,
            source,
            index: 0,
            deadline: Instant::now() + Duration::from_secs(120),
            // Baseline each step on its first fresh presentation, after inference.
            armed: false,
            skipped: false,
        })
    }
    fn progress(&self) -> Value {
        json!({"presented":self.index,"skipped":self.skipped,
        "current":self.plan.steps.get(self.index).map(|s|s.instruction.as_str()),
        "remaining":self.plan.steps.len().saturating_sub(self.index)})
    }
    fn tick(&mut self, o: &Observation) -> Result<Update, String> {
        if Instant::now() >= self.deadline {
            return Err(EXPIRED.into());
        }
        let Some(s) = self.plan.steps.get(self.index) else {
            return Ok(Update {
                message: self.plan.answer.clone(),
                ..Default::default()
            });
        };
        let watch = node(o, &s.watch)?;
        let original = &self.source[self.index];
        if watch["type"] != original[3] || watch["automation_id"] != original[4] {
            return Err(CHANGED.into());
        }
        let n = node(o, &s.target)?;
        if n["name"] != original[0]
            || n["type"] != original[1]
            || n["automation_id"] != original[2]
            || (s.state != Check::Point && n["enabled"] != true)
        {
            return Err(CHANGED.into());
        }
        if o.nodes.iter().any(|p| {
            p["element_id"] != s.target
                && p["name"] == n["name"]
                && p["type"] == n["type"]
                && p["automation_id"] == n["automation_id"]
        }) {
            return Err(LOST.into());
        }
        let r = rect(o, n).ok_or(CHANGED)?;
        let reached = matches_state(s, watch);
        if !reached {
            self.armed = true;
        }
        if reached && self.armed {
            return self.advance(o, false);
        }
        let status = if reached {
            "Already visible · waiting for a new change"
        } else if s.state == Check::Point {
            "Pointing only"
        } else {
            "Waiting for the expected change"
        };
        Ok(Update {
            message: format!("{} / {} · {status}", self.index + 1, self.plan.steps.len()),
            step: s.instruction.clone(),
            rect: Some(r),
            watching: true,
            ..Default::default()
        })
    }
    fn advance(&mut self, o: &Observation, skip: bool) -> Result<Update, String> {
        self.skipped |= skip;
        self.index += 1;
        if self.index == self.plan.steps.len() {
            let message = if self.skipped {
                "Ended with skipped steps. Outcome unverified.".into()
            } else {
                let s = &self.plan.steps[self.index - 1];
                format!(
                    "Observed all {} expected state changes. Final check: {}",
                    self.index,
                    if s.expected.is_empty() {
                        &s.instruction
                    } else {
                        &s.expected
                    }
                )
            };
            return Ok(Update {
                message,
                finished: !self.skipped,
                ..Default::default()
            });
        }
        self.armed = false;
        let mut next = self.tick(o)?;
        next.advanced = !skip;
        Ok(next)
    }
}

// The foreground job owns the interaction, its transient crop and its deadline.
// Deserialized commands cannot invoke a control or start another task.
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    #[serde(skip)]
    Propose {
        text: String,
    },
    Changes,
    Locate {
        label: String,
    },
    Inspect {
        area: Option<Rect>,
    },
    Crop {
        area: Rect,
    },
    #[serde(skip)]
    PilotCapture,
    #[serde(skip)]
    PilotFind {
        text: String,
    },
    Ask {
        text: String,
        image: bool,
    },
    Tick,
    Skip,
    Slide {
        index: usize,
    },
    Discard,
}

// Bind the approval and follow-up requests to the same kind of guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Controls,
    Crop,
}

impl Command {
    pub(super) fn start_mode(&self) -> Option<Mode> {
        match self {
            Self::Inspect { .. } => Some(Mode::Controls),
            Self::Crop { .. } => Some(Mode::Crop),
            _ => None,
        }
    }
}

impl Mode {
    fn allows(self, cmd: &Command) -> bool {
        match cmd {
            Command::Propose { .. }
            | Command::Inspect { .. }
            | Command::Ask { image: false, .. }
            | Command::Locate { .. }
            | Command::Changes
            | Command::Skip => self == Self::Controls,
            Command::Crop { .. }
            | Command::PilotCapture
            | Command::PilotFind { .. }
            | Command::Ask { image: true, .. }
            | Command::Slide { .. } => self == Self::Crop,
            Command::Tick | Command::Discard => true,
        }
    }

    pub(super) fn preview(self, target: &str) -> String {
        match self {
            Self::Controls => format!(
                "Allow read-only inspection of {target} for this guide? Named controls and IDs, types, enabled, selected and focused states may go to ChatGPT with your question. No clicks, typing or images."
            ),
            Self::Crop => format!(
                "Allow local, read-only inspection of {target} for visual guidance? Capture and sending to ChatGPT each need separate approval."
            ),
        }
    }
}

pub(super) struct Request(pub Command, pub oneshot::Sender<Result<Update, String>>);
pub(super) struct Start {
    pub pilot: Option<PilotTurn>,
    pub anchor: crate::agent::application_ui::guidance::Anchor,
    pub mode: Mode,
    pub hwnd: usize,
    pub ink: usize,
    pub input: mpsc::Receiver<Request>,
    pub stop: watch::Receiver<bool>,
}
pub(super) struct Context<'a> {
    pub ui: &'a Session,
    pub control: bool,
    pub broker: &'a Permissions,
    pub chat: &'a mut conversation::Session,
    pub config: &'a Config,
}
// A sighting ties an approved crop to one frame and a bounded accessibility
// view. It is not proof that every pixel stayed unchanged. No repeat capture.
struct Site {
    area: Rect,
    frame: Rect,
    window: String,
    view: Vec<Value>,
    partial: bool,
}
impl Site {
    fn view(o: &Observation) -> Vec<Value> {
        o.nodes
            .iter()
            .map(|n| {
                json!([
                    identity(n),
                    n["bounds"],
                    n["scroll"],
                    n["selected"],
                    n["enabled"]
                ])
            })
            .collect()
    }
    fn new(o: &Observation, area: Rect) -> Self {
        Self {
            area,
            frame: o.frame,
            window: o.window.clone(),
            view: Self::view(o),
            partial: o.truncated,
        }
    }
    fn check(&self, o: &Observation) -> Result<(), String> {
        if o.window != self.window
            || o.frame != self.frame
            || self.partial != o.truncated
            || self.view != Self::view(o)
        {
            return Err("The window or page changed. Review a fresh preview.".into());
        }
        crop(o, self.area)?;
        Ok(())
    }
}
struct Preview {
    url: String,
    taken: Instant,
    site: Site,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    step: String,
    equation: String,
    caption: String,
    marks: Vec<diagram::Mark>,
}
struct Illustration {
    site: Site,
    steps: Vec<Page>,
    index: usize,
    deadline: Instant,
}
const DRAW_TOOL: &str = "illustrate_selection";
fn drawing_definition() -> Value {
    json!([{"type":"function","name":DRAW_TOOL,"strict":true,
    "description":"Draw on the provided crop, never outside it. 1–5 ordered teaching steps. Each has one concrete step, an equation if applicable, a reason and 1–4 strokes. Use 0–1000 for both axes with (0,0) top left. Ellipse xy is [cx,cy,rx,ry] inside the crop. Other xy lists are x,y pairs in order. Arrow ends at its tip. Area is a translucent polygon.",
    "parameters":{"type":"object","additionalProperties":false,"required":["steps"],"properties":{
    "steps":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["step","equation","caption","marks"],"properties":{
        "step":{"type":"string","description":"One short, specific operation or observation, up to 80 characters."},
        "equation":{"type":"string","description":"The worked line for this step, or empty for non-math. Up to 100 characters. Use Unicode, ^ for powers and {a + b}/{c + d} for fractions. No LaTeX or Markdown."},
        "caption":{"type":"string","description":"Why this step follows, in plain language. Explain the rule and what changed, without repeating the heading."},"marks":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["kind","ink","xy"],"properties":{
        "kind":{"type":"string","enum":["line","curve","arrow","area","ellipse"]},
        "ink":{"type":"string","enum":["mint","sky","amber","coral","iris"]},
        "xy":{"type":"array","items":{"type":"number"}}
    }}}}}}}}}])
}
impl Illustration {
    fn parse(response: &crate::chatgpt::Completion, site: Site) -> Result<Self, String> {
        const INVALID: &str =
            "The drawing was unclear or outside your selection. Nothing was drawn.";
        let [call] = response.calls.as_slice() else {
            return Err(INVALID.into());
        };
        if call.namespace.is_some() || call.name != DRAW_TOOL || call.arguments.len() > 8192 {
            return Err(INVALID.into());
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Drawing {
            steps: Vec<Page>,
        }
        let Drawing { mut steps } = serde_json::from_str(&call.arguments).map_err(|_| INVALID)?;
        if !(1..=5).contains(&steps.len())
            || !steps.iter_mut().all(|step| {
                plain(&step.step, 160)
                    && (step.equation.is_empty() || plain(&step.equation, 160))
                    && plain(&step.caption, 500)
                    && (1..=4).contains(&step.marks.len())
                    && step.marks.iter_mut().all(diagram::Mark::map_to_crop)
            })
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            site,
            steps,
            index: 0,
            deadline: Instant::now() + Duration::from_secs(120),
        })
    }
    fn show(&mut self, o: &Observation, index: usize) -> Result<Update, String> {
        self.site.check(o)?;
        if Instant::now() >= self.deadline {
            return Err(EXPIRED.into());
        }
        let step = self.steps.get(index).ok_or(EXPIRED)?;
        self.index = index;
        Ok(Update {
            step: step.step.clone(),
            equation: step.equation.clone(),
            message: step.caption.clone(),
            rect: Some(self.site.area),
            page: Some([index, self.steps.len()]),
            marks: step.marks.clone(),
            watching: true,
            ..Default::default()
        })
    }
}

// Only enum names survive an approved step. Re-inspect and resolve fresh
// targets under the same window lease on every explicit request to continue.
#[derive(Default)]
struct Continuation {
    verified: Vec<&'static str>,
    pending: Vec<&'static str>,
}
impl Continuation {
    fn accepts(&self, op: &str, tail: &[&str]) -> bool {
        self.pending
            .split_first()
            .is_none_or(|(next, rest)| *next == op && rest == tail)
    }
    fn update(&mut self, op: &'static str, tail: Vec<&'static str>, receipt: &str) {
        if !tail.is_empty() && receipt.starts_with("Partial workflow. Verified ") {
            self.verified.push(op);
            self.pending = tail;
        } else {
            *self = Self::default();
        }
    }
}

// One local baseline per approved guide. Keep no screen pixels, locations or reusable IDs.
#[derive(Default)]
struct ControlView {
    labels: std::collections::BTreeMap<String, usize>,
    partial: bool,
}

fn label(n: &Value) -> Option<&str> {
    n["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| n["automation_id"].as_str())
        .filter(|s| plain(s, 256))
}

impl ControlView {
    fn observe(o: &Observation) -> Self {
        let mut view = Self {
            partial: o.truncated,
            ..Self::default()
        };
        for n in &o.nodes {
            let Some(name) = label(n) else { continue };
            let mut line = format!("{} · {}", name, n["type"].as_str().unwrap_or("control"));
            if n["enabled"] == false {
                line.push_str(" · disabled");
            }
            if n["selected"] == true {
                line.push_str(" · selected");
            }
            if n["focused"] == true {
                line.push_str(" · focused");
            }
            *view.labels.entry(line).or_default() += 1;
        }
        view
    }
    fn compare(&mut self, o: &Observation) -> String {
        let old = std::mem::replace(self, Self::observe(o));
        let mut lines = Vec::new();
        for (direction, a, b) in [
            ("Now", &self.labels, &old.labels),
            ("Before", &old.labels, &self.labels),
        ] {
            let mut changed = a
                .iter()
                .filter(|(key, n)| **n > b.get(*key).copied().unwrap_or(0));
            for (name, count) in changed.by_ref().take(4) {
                lines.push(format!(
                    "{direction} · {name}{}",
                    if *count > 1 {
                        format!(" ×{count}")
                    } else {
                        String::new()
                    }
                ));
            }
            if changed.next().is_some() {
                lines.push(format!("{direction} · more changes omitted"));
            }
        }
        if lines.is_empty() {
            lines.push("No change detected in the named controls inspected.".into());
        }
        if old.partial || self.partial {
            lines.push("Partial view. Some controls may be missing.".into());
        }
        lines.join("\n")
    }
}

fn locate(o: &Observation, query: &str) -> Result<Walk, String> {
    let query = query.trim();
    if !plain(query, 128) {
        return Err("Enter a short control label.".into());
    }
    let mut hits = o
        .nodes
        .iter()
        .filter(|n| label(n).is_some_and(|s| s.trim().eq_ignore_ascii_case(query)));
    let item = hits
        .next()
        .ok_or("No exact match in this inspection. Try the full visible label.")?;
    if hits.next().is_some() {
        return Err(
            "Several controls have that label. Circle the intended control instead.".into(),
        );
    }
    let id = item["element_id"].as_str().ok_or(CHANGED)?.to_owned();
    let title = format!(
        "{} · {}",
        label(item).ok_or(CHANGED)?,
        if item["enabled"] == false {
            "disabled"
        } else {
            "located"
        }
    );
    Walk::new(
        Plan {
            answer: title.clone(),
            steps: vec![StepSpec {
                target: id.clone(),
                watch: id,
                state: Check::Point,
                instruction: title,
                expected: String::new(),
            }],
        },
        o,
    )
}

struct Interaction {
    pilot: Option<pilot::Run>,
    baseline: ControlView,
    mode: Mode,
    hwnd: usize,
    window: String,
    grant: String,
    selected: Option<Value>,
    prior: String,
    objective: String,
    continuation: Continuation,
    image: Option<Preview>,
    drawing: Option<Illustration>,
    walk: Option<Walk>,
}
fn identity(n: &Value) -> Value {
    json!([n["element_id"], n["type"], n["name"], n["automation_id"]])
}
fn summary(o: &Observation) -> Vec<Value> {
    o.nodes
        .iter()
        .filter(|n| n["name"].is_string() || n["automation_id"].is_string())
        .map(|n| {
            json!([
                n["element_id"],
                n["type"],
                n["name"],
                n["automation_id"],
                n["enabled"],
                n["selected"],
                n["focused"]
            ])
        })
        .collect()
}
fn definition() -> Value {
    json!([{"type":"function","name":"indicate","description":"Explain or propose a short read-only guide. No actions. Use exact current IDs. Each wait requires a fresh observable result.","strict":true,
    "parameters":{"type":"object","additionalProperties":false,"required":["answer","steps"],"properties":{
        "answer":{"type":"string"},"steps":{"type":"array","items":{"type":"object","additionalProperties":false,
        "required":["target","instruction","watch","state","expected"],"properties":{
            "target":{"type":"string"},"instruction":{"type":"string"},"watch":{"type":"string"},
            "state":{"type":"string","enum":["point","focused","selected","text","number"]},"expected":{"type":"string"}
        }}}}
    }}])
}
fn parse(reply: crate::chatgpt::Completion) -> Result<Plan, String> {
    match reply.calls.as_slice() {
        [] if plain(&reply.answer, 1200) => Ok(Plan {
            answer: reply.answer,
            steps: vec![],
        }),
        [call]
            if call.name == "indicate"
                && call.namespace.is_none()
                && call.arguments.len() <= 8192 =>
        {
            serde_json::from_str(&call.arguments)
                .map_err(|_| "Malformed guidance. No marker placed.".into())
        }
        _ => Err("No reliable guide was returned. Try asking for one step.".into()),
    }
}
impl Interaction {
    fn check(&self, broker: &Permissions) -> Result<(), String> {
        if let Some(run) = &self.pilot {
            run.check(self.hwnd)?;
        }
        if broker
            .application_ui_lease(&self.window)
            .is_some_and(|(id, _)| id == self.grant)
        {
            Ok(())
        } else {
            Err(EXPIRED.into())
        }
    }
    async fn propose(
        &mut self,
        ctx: &mut Context<'_>,
        mut o: Observation,
        progress: Option<Value>,
        text: String,
        signal: &mut watch::Receiver<u64>,
    ) -> Result<Update, String> {
        if !ctx.control || self.mode != Mode::Controls || self.image.is_some() {
            return Err("Control unavailable. Use a control guide with --allow-ui-control.".into());
        }
        if self.pilot.is_none() && !text.trim().is_empty() {
            self.continuation = Continuation::default();
        }
        let request = if text.trim().is_empty() {
            self.objective.clone()
        } else {
            text
        };
        if !plain(&request, 1600) {
            return Err("Enter the action you want to review.".into());
        }
        let selected = selected_id(self.selected.as_ref(), &o)?;
        if let Some(id) = selected {
            if node(&o, id)?["enabled"] != true {
                return Err(CHANGED.into());
            }
            // Also restrict the native allowlist. A circled control cannot become a batch on another target.
            o.nodes.retain(|n| n["element_id"] == id);
            o.truncated = true;
        }
        // Do not send a crop, generated explanation or model-provided instructions.
        let mut data = json!({"request":request,"previous_user_question":self.objective,"guide_progress":progress,
            "verified_operations":self.continuation.verified, "proposed_remaining": self.continuation.pending,"selected":selected,"window_id":o.window,
            "partial":o.truncated,"controls":summary(&o)});
        if let Some(run) = &self.pilot {
            data["pilot"] = run.turn.context();
            if run.turn.mouse {
                data["input_method"] = json!(
                    "Pilot Mouse. Propose one toggle checkbox, select list item/tab/radio or invoke button with an exact display check. Rust handles the pointer. No coordinates or other actions."
                );
            }
        }
        let broker = ctx.broker;
        let response = ctx
            .chat
            .guide_reply(
                ctx.config,
                data,
                None,
                ctx.ui.control_definition(),
                signal,
                || self.check(broker),
            )
            .await?;
        self.check(broker)?;
        if signal.has_changed().unwrap_or(true) {
            return Err(EXPIRED.into());
        }
        if let Some(run) = &self.pilot
            && response.calls.is_empty()
            && plain(&response.answer, 1200)
        {
            run.turn.answer(&response.answer);
            return Ok(Update {
                message: format!("No action attempted. {}", response.answer),
                ..Default::default()
            });
        }
        let mut calls = response.calls;
        let [call] = calls.as_mut_slice() else {
            return Err("No single safe action proposed. Specify the operation and target.".into());
        };
        if call.id.is_empty() || !crate::agent::application_ui::is_action(call) {
            return Err("Unsupported control proposal. No action attempted.".into());
        }
        if let Some(run) = &self.pilot {
            crate::agent::application_ui::bind_pilot_number(call, run.turn.transfer().as_deref())?;
        }
        let (op, tail) = crate::agent::application_ui::Turn::action_steps(call)
            .map_err(|_| "Invalid action proposal. Nothing was dispatched.")?;
        if !self.continuation.accepts(op, &tail) {
            return Err("The proposed sequence changed. No action attempted. Describe the next action explicitly.".into());
        }
        let _review = broker
            .review_control(&self.window, &self.grant)
            .ok_or(EXPIRED)?;
        let protection = broker.gui_control().ok_or(EXPIRED)?;
        let _marker = if let Some(run) = &self.pilot {
            // Recheck after installing the review, so a Stop racing setup
            // either invalidates this generation or latches this exact control.
            run.check(self.hwnd)?;
            if !protection.bind_pilot(run.anchor.clone(), run.panel)
                || (run.turn.mouse && !protection.request_pointer())
            {
                return Err(CHANGED.into());
            }
            Some(run.mark(&o, call)?)
        } else {
            None
        };
        // The guide yields to this review only. A stop drops the ticket,
        // then waits for any synchronous operation already in progress.
        let result = tokio::select! {
            biased;
            _ = protection.wait_for_stop() => {
                broker.cancel_ui_turn();
                Err("Action interrupted. Check the window before another request.".into())
            },
            result = ctx.ui.control_observed(broker, &self.grant, &o, call) => result,
        };
        ctx.ui.wait_for_idle().await;
        if let Some(run) = &self.pilot {
            if op == "invoke" && protection.counts().0 > 0 {
                run.turn.calculation(if protection.completed() {
                    protection.pilot_number()
                } else {
                    None
                });
            }
            run.turn.receipt(
                op,
                &tail,
                protection.counts(),
                protection.completed(),
                result.as_deref().ok(),
            );
        }
        if result
            .as_ref()
            .is_ok_and(|receipt| receipt.starts_with("Partial workflow. Verified "))
        {
            protection.progress(&format!("Remaining: {}.", tail.join(", ")));
        }
        let _ = VIEW.try_with(|view| protection.finish(view));
        if protection.interrupted() {
            return Err("Action interrupted. Check the window before another request.".into());
        }
        let message = result?;
        // No automatic follow-up, even if the provider claimed other steps remain.
        self.continuation.update(op, tail, &message);
        self.prior.clear();
        let verified = crate::agent::application_ui::verified_action(&message);
        let continuing = !self.continuation.pending.is_empty();
        if continuing {
            self.objective = request;
        } else {
            self.objective.clear();
        }
        let _ = VIEW.try_with(|v| {
            activity(
                v,
                "desktop",
                if continuing {
                    format!(
                        "Verified {op}. Proposed next steps (unexecuted) · {}",
                        self.continuation.pending.join(", ")
                    )
                } else if verified {
                    format!("Verified {op} by readback.")
                } else {
                    format!("Unverified {op}. Check the window before another action.")
                },
            )
        });
        Ok(Update {
            finished: verified,
            pending: self.continuation.pending.clone(),
            message,
            ..Default::default()
        })
    }
    fn show_slide(&mut self, o: &Observation, index: Option<usize>) -> Result<Update, String> {
        let book = self.drawing.as_mut().ok_or(EXPIRED)?;
        let mut update = book.show(o, index.unwrap_or(book.index))?;
        if self.pilot.is_some() {
            // On Tick our click-through marker is already above the window.
            // The shell checks hits again before keeping that marker visible.
            if index.is_some() && !visual::visible(self.pilot.as_ref(), self.hwnd, o.frame)() {
                return Err(visual::COVERED.into());
            }
            visual::describe(&mut update, o);
        }
        Ok(update)
    }

    async fn execute(
        &mut self,
        ctx: &mut Context<'_>,
        mut cmd: Command,
        signal: &mut watch::Receiver<u64>,
    ) -> Result<Update, String> {
        let Context {
            ui, broker, config, ..
        } = *ctx;
        let locating = if let Command::PilotFind { text } = cmd {
            if self.pilot.is_none() {
                return Err(EXPIRED.into());
            }
            cmd = Command::Ask { text, image: true };
            true
        } else {
            false
        };
        if let Some(run) = &self.pilot {
            run.check(self.hwnd)?;
            run.turn.authorize(&cmd)?;
        } else if matches!(cmd, Command::PilotCapture) {
            return Err(EXPIRED.into());
        }
        if matches!(
            cmd,
            Command::Ask { .. } | Command::Inspect { .. } | Command::Discard
        ) {
            self.continuation = Continuation::default();
        }
        if matches!(cmd, Command::Discard) {
            self.image = None;
            self.walk = None;
            self.drawing = None;
            return Ok(Update::default());
        }
        if !self.mode.allows(&cmd) {
            return Err(
                "Close this guide and start a new one to switch between controls and a crop."
                    .into(),
            );
        }
        if matches!(cmd, Command::Propose { .. })
            && (!ctx.control || (self.window.is_empty() && self.pilot.is_none()))
        {
            return Err(
                "Control needs --allow-ui-control and an approved inspection first.".into(),
            );
        }
        if self.mode == Mode::Crop && !broker.window_vision_enabled() {
            return Err("Visual guidance needs --allow-window-vision at launch.".into());
        }
        let progress = match cmd {
            Command::Propose { .. } | Command::Ask { image: false, .. } => {
                self.walk.as_ref().map(Walk::progress)
            }
            _ => None,
        };
        match cmd {
            Command::Tick | Command::Slide { .. } if self.drawing.is_some() => {
                if self
                    .drawing
                    .as_ref()
                    .is_some_and(|d| Instant::now() >= d.deadline)
                {
                    return Err(EXPIRED.into());
                }
            }
            Command::Slide { .. } => return Err(EXPIRED.into()),
            Command::Tick | Command::Skip
                if self
                    .walk
                    .as_ref()
                    .is_none_or(|w| Instant::now() >= w.deadline) =>
            {
                return Err(EXPIRED.into());
            }
            Command::Propose { .. }
            | Command::Inspect { .. }
            | Command::Locate { .. }
            | Command::Changes
            | Command::Crop { .. }
            | Command::PilotCapture
            | Command::Ask { .. } => {
                self.drawing = None;
                self.walk = None;
            }
            _ => (),
        }
        if !self.window.is_empty() {
            self.check(broker)?;
        }
        let o = ui
            .guide_inspect(
                broker,
                self.hwnd,
                (!self.window.is_empty()).then_some(self.window.as_str()),
            )
            .await?;
        if self.window.is_empty() {
            self.window.clone_from(&o.window);
            self.grant = broker.application_ui_lease(&o.window).ok_or(EXPIRED)?.0;
        }
        self.check(broker)?;
        if signal.has_changed().unwrap_or(true) {
            return Err(EXPIRED.into());
        }
        // Never send a declined inspection's objective in a subsequent request.
        if let Some(run) = &self.pilot
            && let Command::Propose { text } | Command::Ask { text, image: false } = &mut cmd
        {
            *text = run.turn.request(text, &mut self.continuation)?;
        }
        if self.mode == Mode::Controls
            && matches!(
                cmd,
                Command::Inspect { .. } | Command::Propose { .. } | Command::Ask { .. }
            )
        {
            self.baseline = ControlView::observe(&o);
        }
        let message = match cmd {
            Command::Discard | Command::PilotFind { .. } => unreachable!(),
            Command::Changes | Command::Locate { .. } if self.selected.is_some() => {
                return Err("Use Guide this app to explore the whole window.".into());
            }
            Command::Changes => self.baseline.compare(&o),
            Command::Locate { label } => {
                let mut walk = locate(&o, &label)?;
                let update = walk.tick(&o)?;
                self.walk = Some(walk);
                return Ok(update);
            }
            Command::Propose { text } => return self.propose(ctx, o, progress, text, signal).await,
            Command::Inspect { area } => {
                if let Some(r) = area {
                    if !shell::board::visible(self.hwnd, r) {
                        return Err(
                            "Part of the selection is covered. Uncover the original window and circle the area again.".into(),
                        );
                    }
                    let n = node(&o, &pick(&o, r)?)?;
                    self.selected = Some(identity(n));
                    let label = n["name"]
                        .as_str()
                        .or_else(|| n["automation_id"].as_str())
                        .unwrap_or("Unnamed control");
                    format!(
                        "Selected {label} · {}. Ask about this control.",
                        n["type"].as_str().unwrap_or("control")
                    )
                } else {
                    format!(
                        "{} named controls available{}. Ask for directions.",
                        summary(&o).len(),
                        if o.truncated { " (partial view)" } else { "" }
                    )
                }
            }
            Command::PilotCapture | Command::Crop { .. } => {
                self.image = None;
                // Only Circle accepts an explicit region. Pilot always uses the approved client.
                let area = match cmd {
                    Command::Crop { area } => area,
                    _ => o.frame,
                };
                let region = crop(&o, area)?;
                let visible = visual::visible(self.pilot.as_ref(), self.hwnd, area);
                if !visible() {
                    return Err(if self.pilot.is_some() {
                        visual::COVERED
                    } else {
                        "Part of the selection is covered. Uncover the original window and circle the area again."
                    }.into());
                }
                let data = ui
                    .guide_crop(broker, &self.window, o.frame, region, visible)
                    .await?;
                self.check(broker)?;
                if !visible() {
                    return Err("The marked area is now obscured. Discarded.".into());
                }
                let raw = data
                    .strip_prefix("data:image/png;base64,")
                    .ok_or(CHANGED)?
                    .to_owned();
                let mut images =
                    tokio::task::spawn_blocking(move || attachments::validate(vec![raw]))
                        .await
                        .map_err(|_| CHANGED)??;
                let url = images.remove(0)["image_url"]
                    .as_str()
                    .ok_or(CHANGED)?
                    .to_owned();
                self.check(broker)?;
                self.image = Some(Preview {
                    url: url.clone(),
                    taken: Instant::now(),
                    site: Site::new(&o, area),
                });
                return Ok(Update {
                    message: if self.pilot.is_some() {
                        "Local preview only. Check the whole image for private content. Sending it with your question to ChatGPT needs a separate approval."
                    } else {
                        "Review this crop before sending. Keep the page still while J.A.R.V.I.S. draws."
                    }.into(),
                    preview: Some(url),
                    ..Default::default()
                });
            }
            Command::Ask { text, image } => {
                if !plain(&text, 1600) {
                    return Err("Enter a short single-line question.".into());
                }
                let mut approval = None;
                let mut site = None;
                let mut captured_at = None;
                let pixels = if image {
                    let preview = self.image.take().ok_or(EXPIRED)?;
                    preview.check(&o)?;
                    if let Some(run) = &self.pilot {
                        if !visual::visible(Some(run), self.hwnd, o.frame)() {
                            return Err(visual::COVERED.into());
                        }
                        // Charge the shared budget without retaining this private question.
                        run.turn.visual_request(&text)?;
                    }
                    let prompt = format!(
                        "Send the previewed crop from {} to OpenAI via ChatGPT ({}) once, with your question? Deny to discard.",
                        self.window,
                        config
                            .chatgpt
                            .model
                            .as_deref()
                            .unwrap_or("configured model")
                    );
                    let decision = broker.approve_window(
                        &self.window,
                        &self.grant,
                        UiPurpose::Transmit,
                        prompt,
                    );
                    let expires = (preview.taken + visual::PREVIEW_LIFETIME).into();
                    approval = Some(
                        tokio::time::timeout_at(expires, decision)
                            .await
                            .map_err(|_| "Preview expired. Image discarded.")?
                            .map_err(|_| "Transmission denied or cancelled. Crop discarded.")?,
                    );
                    self.check(broker)?;
                    if self.pilot.is_some() {
                        let fresh = ui
                            .guide_inspect(broker, self.hwnd, Some(&self.window))
                            .await?;
                        preview.check(&fresh)?;
                        self.check(broker)?;
                    }
                    captured_at = Some(preview.taken);
                    site = Some(preview.site);
                    Some(preview.url)
                } else {
                    if self.image.is_some() {
                        return Err(EXPIRED.into());
                    }
                    None
                };
                let selected = selected_id(self.selected.as_ref(), &o)?;
                let mut data = if pixels.is_some() {
                    if locating {
                        json!({"question":text,"locate_visible_control":true})
                    } else {
                        json!({"question":text})
                    }
                } else {
                    json!({"question":text,"prior":self.prior,"original_question":self.objective,"guide_progress":progress,"selected":selected,"controls":summary(&o),"partial":o.truncated})
                };
                if !image && let Some(run) = &self.pilot {
                    data["pilot"] = run.turn.context();
                }
                let check = || {
                    self.check(broker)?;
                    if approval.as_ref().is_some_and(|a| a.lease.loss().is_some())
                        || captured_at.is_some_and(|t| t.elapsed() >= visual::PREVIEW_LIFETIME)
                    {
                        return Err(EXPIRED.into());
                    }
                    if image
                        && let Some(run) = &self.pilot
                        && (run.anchor.pilot_client() != Some(o.frame)
                            || !visual::visible(Some(run), self.hwnd, o.frame)())
                    {
                        return Err(visual::COVERED.into());
                    }
                    Ok(())
                };
                let response = ctx
                    .chat
                    .guide_reply(
                        config,
                        data,
                        pixels,
                        if image {
                            drawing_definition()
                        } else {
                            definition()
                        },
                        signal,
                        check,
                    )
                    .await?;
                self.check(broker)?;
                if let Some(site) = site {
                    if response.calls.is_empty() {
                        let answer = parse(response)?.answer;
                        let message = if self.pilot.is_some() {
                            let fresh = ui
                                .guide_inspect(broker, self.hwnd, Some(&self.window))
                                .await?;
                            site.check(&fresh)?;
                            check()?;
                            format!("Uncertain visual interpretation · {answer}")
                        } else {
                            answer
                        };
                        return Ok(Update {
                            message,
                            ..Default::default()
                        });
                    }
                    let book = Illustration::parse(&response, site)?;
                    if locating {
                        visual::single_target(&book.steps)?;
                    }
                    let fresh = ui
                        .guide_inspect(broker, self.hwnd, Some(&self.window))
                        .await?;
                    check()?;
                    self.drawing = Some(book);
                    return self.show_slide(&fresh, Some(0));
                }
                let plan = parse(response)?;
                if self.objective.is_empty() || (progress.is_none() && !plan.steps.is_empty()) {
                    self.objective.clone_from(&text);
                }
                let mut walk = Walk::new(plan, &o)?;
                let mut update = if walk.plan.steps.is_empty() {
                    walk.tick(&o)?
                } else {
                    let fresh = ui
                        .guide_inspect(broker, self.hwnd, Some(&self.window))
                        .await?;
                    walk.tick(&fresh)?
                };
                if let Some(run) = &self.pilot {
                    run.turn.answer(&walk.plan.answer);
                }
                self.prior = format!("{} — {}", text, walk.plan.answer);
                if update.watching {
                    update.message = format!("{}\n{}", walk.plan.answer, update.message);
                    self.walk = Some(walk);
                }
                return Ok(update);
            }
            Command::Slide { index } => return self.show_slide(&o, Some(index)),
            Command::Tick if self.drawing.is_some() => return self.show_slide(&o, None),
            Command::Tick | Command::Skip => {
                let walk = self.walk.as_mut().ok_or(EXPIRED)?;
                let update = if matches!(cmd, Command::Skip) {
                    walk.advance(&o, true)
                } else {
                    walk.tick(&o)
                }?;
                if !update.watching {
                    self.walk = None;
                }
                return Ok(update);
            }
        };
        Ok(Update {
            message,
            control: ctx.control && self.mode == Mode::Controls,
            ..Default::default()
        })
    }
}
pub(super) async fn run(mut start: Start, mut ctx: Context<'_>, signal: &mut watch::Receiver<u64>) {
    if let Some(turn) = &start.pilot
        && (!turn.compatible(start.mode) || turn.attach(ctx.broker).is_err())
    {
        return;
    }
    let mut state = Interaction {
        pilot: start.pilot.clone().map(|turn| pilot::Run {
            turn,
            anchor: start.anchor.clone(),
            panel: start.ink,
        }),
        mode: start.mode,
        baseline: ControlView::default(),
        hwnd: start.hwnd,
        window: String::new(),
        grant: String::new(),
        selected: None,
        prior: String::new(),
        objective: String::new(),
        continuation: Continuation::default(),
        drawing: None,
        image: None,
        walk: None,
    };
    let deadline = tokio::time::sleep(Duration::from_secs(300));
    tokio::pin!(deadline);
    let ui = ctx.ui;
    let broker = ctx.broker;
    let (cancel, mut interrupt) = watch::channel(0);
    let session = async {
        loop {
            let expiry = state
                .image
                .as_ref()
                .map(|p| p.taken + visual::PREVIEW_LIFETIME);
            let request = tokio::select! {biased;
                _=interrupt.changed()=>break,
                _=async {
                    if let Some(at) = expiry {
                        tokio::time::sleep_until(at.into()).await
                    }
                }, if expiry.is_some() => {
                    state.image = None;
                    continue;
                },
                request=start.input.recv()=>request,
            };
            let Some(Request(cmd, tx)) = request else {
                break;
            };
            if start.anchor.current() != Some(start.hwnd) {
                let _ = tx.send(Err(CHANGED.into()));
                break;
            }
            let mut result = state.execute(&mut ctx, cmd, &mut interrupt).await;
            if *interrupt.borrow() != 0 {
                break;
            }
            if let Some(turn) = &start.pilot
                && let Ok(update) = &mut result
            {
                turn.decorate(update);
            }
            // Pilot can reposition around the target. Its shell checks visibility
            // after placement, before showing a marker or accepting approval.
            if start.pilot.is_none()
                && result.as_ref().is_ok_and(|u| {
                    let guide = u.page.is_some().then_some(start.ink);
                    u.rect.is_some_and(|r| {
                        shell::board::marker_visible(start.hwnd, r, guide).is_err()
                    })
                })
            {
                result = Err("Marked control is obscured. Move the guide and ask again.".into());
            }
            if result.is_err() {
                state.continuation = Continuation::default();
                state.objective.clear();
                state.walk = None;
                state.drawing = None;
                state.image = None;
            }
            if tx.send(result).is_err() {
                break;
            }
        }
    };
    tokio::pin!(session);
    let stopping = tokio::select! {biased;
        _=start.stop.changed()=>true,
        _=signal.changed()=>true,
        _=&mut deadline=>true,
        _=&mut session=>false,
    };
    if let Some(turn) = &start.pilot {
        turn.cancel();
    }
    broker.cancel_ui_turn();
    if stopping {
        // Let an already issued credential refresh finish atomic rotation.
        cancel.send_replace(1);
        session.await;
    }
    ui.wait_for_idle().await;
}
