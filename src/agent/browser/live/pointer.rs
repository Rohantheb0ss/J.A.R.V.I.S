//! Physical Pilot clicks. Never forward a mutating command to the extension.
//! The browser confirms the session and document. Windows owns the final hit.
use super::*;
use crate::{
    agent::{
        application_ui::pointer as mouse,
        visual::uia::{Client, Object, Pattern},
        windows::desktop::actions::PhysicalCoordinates,
    },
    desktop::takeover::Control,
};
use windows_sys::Win32::Foundation::{HWND, POINT};

pub(super) fn physical(op: &str) -> ToolResult<bool> {
    match op {
        "list" | "read" | "wait" => Ok(false),
        "new_tab" | "focus" | "click" | "check" => Ok(true),
        _ => Err(ToolError::Limit(
            "Physical Chrome input supports one new tab, existing tab or verified visible control. No extension fallback.",
        )),
    }
}

fn ensure(valid: bool) -> ToolResult<()> {
    valid.then_some(()).ok_or(ToolError::BrowserStale)
}

#[derive(PartialEq, Debug)]
struct Hit {
    id: Vec<i32>,
    rect: [i32; 4],
}

impl Hit {
    fn read(item: &Object) -> ToolResult<Self> {
        ensure(item.enabled()? && !item.offscreen()? && !item.password()?)?;
        let b = item.bounds()?;
        Ok(Self {
            id: item.runtime_id()?,
            rect: [b.left, b.top, b.right, b.bottom],
        })
    }
}

#[derive(Default, PartialEq, Debug)]
struct Strip {
    ids: Vec<Vec<i32>>,
    selected: Option<Vec<i32>>,
    button: Option<Hit>,
}

impl Strip {
    fn verified(&self, op: &str, after: &Self) -> bool {
        let Some(selected) = &after.selected else {
            return false;
        };
        if !after.ids.contains(selected) || self.selected.as_ref() == Some(selected) {
            return false;
        }
        match op {
            "new_tab" => {
                after.ids.len() == self.ids.len() + 1
                    && !self.ids.contains(selected)
                    && after.ids.iter().filter(|id| *id != selected).eq(&self.ids)
            }
            "focus" => {
                after.ids == self.ids && self.button.as_ref().is_some_and(|hit| &hit.id == selected)
            }
            _ => false,
        }
    }
}

fn new_tab_label(name: &str) -> bool {
    ["New tab", "New tab (Ctrl+T)"]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

// Walk Chrome's own frame only. Never search a web document for a toolbar button.
fn surface(
    client: &Client,
    frame: HWND,
    cmd: &Value,
    guard: &impl Fn() -> ToolResult<()>,
) -> ToolResult<Strip> {
    let root = client.window(frame)?;
    let pid = root.pid()?;
    let top = root.bounds()?.top;
    let walker = client.raw_walker()?;
    let mut queue = std::collections::VecDeque::from([(root, 0)]);
    let mut strip = Strip::default();
    let mut rows = Vec::new();
    let mut budget: usize = 320;
    let page = cmd["control"].is_object();
    while let Some((parent, depth)) = queue.pop_front() {
        let mut child = walker.neighbor(&parent, true)?;
        while let Some(item) = child {
            // A guard check includes a round trip to the raw-input thread.
            // Check on entry and every eight read-only nodes, and again before input.
            if budget.is_multiple_of(8) {
                guard()?;
            }
            ensure(budget > 0)?;
            budget -= 1;
            child = walker.neighbor(&item, false)?;
            let role = item.role()?;
            if role == 50030 {
                if page && !item.offscreen()? {
                    let doc = Hit::read(&item)?;
                    if doc.rect[2] > doc.rect[0] && doc.rect[3] > doc.rect[1] {
                        ensure(strip.button.replace(doc).is_none())?;
                    }
                }
                continue;
            }
            if item.pid()? != pid {
                continue;
            }
            if role == 50019 && !page {
                let id = item.runtime_id()?;
                ensure(!strip.ids.contains(&id))?;
                if item
                    .query_pattern(Pattern::Select)?
                    .is_some_and(|p| p.state(6).is_ok_and(|v| v != 0))
                {
                    ensure(strip.selected.replace(id.clone()).is_none())?;
                }
                strip.ids.push(id);
                if !item.offscreen()? {
                    let bounds = item.bounds()?;
                    rows.push((bounds.top, bounds.bottom));
                    if cmd["action"] == "focus" && cmd["target"]["title"] == item.name()? {
                        ensure(strip.button.replace(Hit::read(&item)?).is_none())?;
                    }
                }
                continue;
            }
            if role == 50000
                && cmd["action"] == "new_tab"
                && !item.offscreen()?
                && item.bounds()?.top.saturating_sub(top) < 200
                && new_tab_label(&item.name()?)
            {
                ensure(strip.button.replace(Hit::read(&item)?).is_none())?;
            }
            // Do not walk into menus, editable fields, web contents or tab close buttons.
            if depth < 16
                && !matches!(
                    role,
                    50000 | 50004 | 50005 | 50007 | 50008 | 50009 | 50011 | 50019 | 50020 | 50022
                )
            {
                queue.push_back((item, depth + 1));
            }
        }
    }
    let hit = strip.button.as_ref().ok_or(ToolError::BrowserStale)?;
    if !page {
        let point = mouse::center(hit.rect)?;
        ensure(
            strip.selected.is_some()
                && point.y >= top
                && point.y.saturating_sub(top) < 200
                && rows.iter().any(|&(t, b)| point.y >= t && point.y < b),
        )?;
    }
    Ok(strip)
}

fn focused(list: &Value, cmd: &Value, after: bool) -> ToolResult<()> {
    ensure(list["status"] == "verified" && list["result"]["chromeWindowFocused"] == true)?;
    if cmd["action"] == "new_tab" {
        return Ok(());
    }
    let target = &cmd["target"];
    let rows = list["result"]["tabs"]
        .as_array()
        .ok_or(ToolError::BrowserStale)?;
    let row = rows
        .iter()
        .find(|r| r["tab"] == target["tab"])
        .ok_or(ToolError::BrowserStale)?;
    ensure(
        row["focused"] == true
            && row["window"] == target["window"]
            && row["origin"] == target["origin"]
            && row["revision"] == target["revision"]
            && row["title"] == target["title"],
    )?;
    if cmd["action"] == "focus" {
        ensure(
            row["active"] == after
                && rows
                    .iter()
                    .filter(|r| r["window"] == row["window"] && r["title"] == row["title"])
                    .count()
                    == 1,
        )
    } else {
        ensure(row["active"] == true && list["result"]["activeTab"] == row["tab"])
    }
}

fn point(surface: &Strip, probe: &Value) -> ToolResult<POINT> {
    let rect = surface.button.as_ref().ok_or(ToolError::BrowserStale)?.rect;
    if probe.is_null() {
        return mouse::center(rect);
    }
    ensure(probe["status"] == "verified")?;
    let [x, y, w, h]: [i32; 4] = serde_json::from_value(probe["result"]["viewport"].clone())
        .map_err(|_| ToolError::BrowserStale)?;
    let width = rect[2].saturating_sub(rect[0]);
    let height = rect[3].saturating_sub(rect[1]);
    ensure(
        (0..width).contains(&x)
            && (0..height).contains(&y)
            && w.abs_diff(width) <= 2
            && h.abs_diff(height) <= 2,
    )?;
    Ok(POINT {
        x: rect[0] + x,
        y: rect[1] + y,
    })
}

fn checked_hit(client: &Client, point: POINT, strip: &Strip, cmd: &Value) -> ToolResult<Hit> {
    let item = client.point(point)?;
    let hit = Hit::read(&item)?;
    if cmd["control"].is_object() {
        let role = item.role()?;
        ensure(
            matches!(
                (cmd["control"]["kind"].as_str(), role),
                (Some("link"), 50005)
                    | (Some("button" | "summary"), 50000)
                    | (Some("checkbox"), 50002)
                    | (Some("radio"), 50013)
            ) && cmd["control"]["label"] == item.name()?,
        )?;
    } else {
        ensure(Some(&hit) == strip.button.as_ref())?;
    }
    Ok(hit)
}

pub(super) fn perform(
    connection: &Connection,
    cmd: &Value,
    control: &Control,
    check: impl Fn() -> ToolResult<()>,
) -> ToolResult<Value> {
    let (anchor, panel) = control.pilot().ok_or(ToolError::Revoked)?;
    let _dpi = PhysicalCoordinates::enter()?;
    let frame = anchor.current().ok_or(ToolError::BrowserStale)? as HWND;
    let deadline = Instant::now() + Duration::from_secs(10);
    let guard = || {
        check()?;
        if Instant::now() >= deadline {
            return Err(ToolError::Timeout);
        }
        ensure(control.pointer() && control.armed() && connection.active())
    };
    guard()?;
    ensure(anchor.is_chrome() == Some(true) && anchor.restore_from(*panel, || guard().is_ok()))?;
    let until = Instant::now() + Duration::from_millis(220);
    while !anchor.foreground() {
        guard()?;
        ensure(Instant::now() < until && anchor.active_for_pilot(*panel))?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let current = || {
        guard()?;
        ensure(
            anchor.foreground()
                && anchor.current() == Some(frame as usize)
                && anchor.owns_panel(*panel),
        )
    };
    let listing = || connection.exchange(&json!({"action":"list","value":null}), &current, |_| {});
    let probe = |action: &str| {
        let mut packet = cmd.clone();
        packet["action"] = json!(action);
        connection.exchange(&packet, &current, |_| {})
    };
    current()?;
    focused(&listing()?, cmd, false)?;
    let client = Client::open()?;
    let before = surface(&client, frame, cmd, &current)?;
    let page = cmd["control"].is_object();
    let at = || {
        let result = if page {
            probe("pointer_probe")?
        } else {
            Value::Null
        };
        if page {
            ensure(result["status"] == "verified")?;
        }
        point(&before, &result)
    };
    let dest = at()?;
    let hit = checked_hit(&client, dest, &before, cmd)?;
    current()?;
    mouse::move_to(frame, dest)?;
    std::thread::sleep(Duration::from_millis(100));
    current()?;
    focused(&listing()?, cmd, false)?;
    ensure(surface(&client, frame, cmd, &current)? == before)?;
    let again = at()?;
    ensure(
        (again.x, again.y) == (dest.x, dest.y) && checked_hit(&client, dest, &before, cmd)? == hit,
    )?;
    if !control.dispatch(|| current().is_ok() && mouse::on_target(frame, dest)) {
        return Err(ToolError::Revoked);
    }
    mouse::click()?;
    control.checking_pilot();
    if page {
        std::thread::sleep(Duration::from_millis(175));
        current()?;
        let result = probe("pointer_result")?;
        current()?;
        // Once sent, even a stale reply is uncertain, never a rebind opportunity.
        ensure(result["status"] == "verified")?;
        let data = &result["result"];
        if cmd["control"]["kind"] == "link" {
            ensure(
                data["navigated"] == true
                    && data["source"] == cmd["control"]["href"]
                    && data["tabState"]["window"] == cmd["target"]["window"]
                    && data["tabState"]["active"] == true,
            )?;
        } else {
            ensure(
                data["matched"] == true
                    && data["kind"] == cmd["control"]["kind"]
                    && data["label"] == cmd["control"]["label"],
            )?;
        }
        return Ok(result);
    }
    let until = Instant::now() + Duration::from_secs(2);
    let op = cmd["action"].as_str().ok_or(ToolError::BrowserStale)?;
    loop {
        current()?;
        if let Ok(after) = surface(&client, frame, cmd, &current)
            && before.verified(op, &after)
        {
            focused(&listing()?, cmd, true)?;
            current()?;
            return Ok(if op == "new_tab" {
                json!({"status":"verified","result":{"created":true,"active":true}})
            } else {
                json!({"status":"verified","result":{"focused":true}})
            });
        }
        ensure(Instant::now() < until)?;
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pilot_chrome_physical_has_no_extension_mutation_fallback_or_read_only_success() {
        for op in OPS {
            match *op {
                "list" | "read" | "wait" => assert!(!physical(op).unwrap()),
                "new_tab" | "click" | "check" | "focus" => assert!(physical(op).unwrap()),
                _ => assert!(physical(op).is_err()),
            }
        }
        assert!(physical("pointer_probe").is_err());
        let mut flow = Workflow {
            pointer: Some(std::sync::Weak::new()),
            ..Default::default()
        };
        assert!(flow.guide().contains("physical"));
        flow.receipts.push("list".into());
        let result = flow.finish("Did it", false).unwrap();
        assert!(result.contains("Outstanding verified physical click") && !flow.completed);
        flow.exact_receipts.push("Physical click".into());
        assert!(flow.finish("Done", false).is_some() && flow.completed);
    }

    fn strip(ids: &[i32], current: i32) -> Strip {
        Strip {
            ids: ids.iter().map(|i| vec![*i]).collect(),
            selected: Some(vec![current]),
            button: Some(Hit {
                id: vec![3],
                rect: [-800, 60, 0, 660],
            }),
        }
    }

    #[test]
    fn pilot_chrome_new_tab_requires_one_new_selected_identity_and_no_other_tab_changes() {
        assert!(new_tab_label("New Tab") && new_tab_label("New tab (Ctrl+T)"));
        assert!(!new_tab_label("New Tab group") && !new_tab_label("Close New tab"));
        let before = strip(&[1, 3], 1);
        assert!(before.verified("new_tab", &strip(&[1, 2, 3], 2)));
        for after in [
            strip(&[1, 3], 3),
            strip(&[1, 2, 3], 3),
            strip(&[1, 2, 4], 2),
            strip(&[1, 2, 3, 4], 2),
        ] {
            assert!(!before.verified("new_tab", &after));
        }
        assert!(before.verified("focus", &strip(&[1, 3], 3)));
        assert!(!before.verified("focus", &strip(&[1, 3, 4], 4)));
        assert!(!before.verified("focus", &before));
    }

    #[test]
    fn pilot_chrome_physical_refuses_background_ambiguous_stale_or_misaligned_controls() {
        let target = json!({"tab":"t1","window":"w1","title":"Example","revision":4,"origin":"https://example.org","active":true,"focused":true});
        let mut cmd = json!({"action":"click","target":target});
        let mut list = json!({"status":"verified","result":{"chromeWindowFocused":true,"tabs":[target],"activeTab":"t1"}});
        assert!(focused(&list, &cmd, false).is_ok());
        list["result"]["chromeWindowFocused"] = json!(false);
        assert!(focused(&list, &cmd, false).is_err());
        assert!(focused(&list, &json!({"action":"new_tab"}), false).is_err());
        list["result"]["chromeWindowFocused"] = json!(true);
        cmd["target"]["revision"] = json!(7);
        assert!(focused(&list, &cmd, false).is_err());
        cmd["target"] = target.clone();
        cmd["action"] = json!("focus");
        assert!(focused(&list, &cmd, true).is_ok());
        let mut duplicate = target;
        duplicate["tab"] = json!("t2");
        duplicate["active"] = json!(false);
        list["result"]["tabs"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert!(focused(&list, &cmd, true).is_err());
        let view = strip(&[1], 1);
        let project = |v| point(&view, &json!({"status":"verified","result":{"viewport":v}}));
        let p = project([200, 140, 800, 600]).unwrap();
        assert_eq!((p.x, p.y), (-600, 200));
        assert!(project([800, 140, 800, 600]).is_err());
        assert!(project([0, -1, 800, 600]).is_err());
        assert!(project([0, 25, 1280, 720]).is_err());
    }
}
