//! The visual guide can describe a potential native match. It never hands
//! coordinates, control IDs or a visual result to Act.
use super::*;

pub(super) const COVERED: &str = "Move Pilot beside the selected window and uncover its entire client area. Restore or resize the app if needed.";
pub(super) const PREVIEW_LIFETIME: Duration = Duration::from_secs(90);

impl Preview {
    pub(super) fn check(&self, o: &Observation) -> Result<(), String> {
        if self.taken.elapsed() >= PREVIEW_LIFETIME {
            return Err(EXPIRED.into());
        }
        self.site.check(o)
    }
}

pub(super) fn visible(
    pilot: Option<&pilot::Run>,
    hwnd: usize,
    area: Rect,
) -> impl Fn() -> bool + Copy + Send + 'static {
    let panel = pilot.map(|run| run.panel);
    #[cfg(test)]
    let fixture = pilot.is_some_and(|run| run.panel == 0 && run.anchor.is_fixture());
    move || {
        #[cfg(test)]
        if fixture {
            return true;
        }
        match panel {
            Some(panel) => shell::board::pilot_visible(hwnd, panel, area),
            None => shell::board::visible(hwnd, area),
        }
    }
}

pub(super) fn single_target(steps: &[Page]) -> Result<(), String> {
    if let [page] = steps
        && let [mark] = page.marks.as_slice()
        && mark.hint_point().is_some()
    {
        return Ok(());
    }
    Err("Could not isolate one visible target. Nothing was drawn or clicked.".into())
}

fn native_label<'a>(update: &Update, o: &'a Observation) -> Option<&'a str> {
    let [mark] = update.marks.as_slice() else {
        return None;
    };
    if o.truncated || update.rect != Some(o.frame) {
        return None;
    }
    let [u, v] = mark.hint_point()?;
    let [x, y, w, h] = o.frame;
    let px = x.checked_add((u * f64::from(w)).floor() as i32)?;
    let py = y.checked_add((v * f64::from(h)).floor() as i32)?;
    let id = pick(o, [px, py, 1, 1]).ok()?;
    let n = node(o, &id).ok()?;
    let name = n["name"].as_str()?;
    if n["enabled"] != true || !plain(name, 128) || locate(o, name).is_err() {
        return None;
    }
    Some(name)
}

pub(super) fn describe(update: &mut Update, o: &Observation) {
    let next = match native_label(update, o) {
        Some(name) => format!(" Current accessible control · {name}. Act needs a fresh review."),
        None => " Check the location yourself. No native match confirmed.".into(),
    };
    update.message = format!("Visual estimate · {}{next}", update.message);
}
