pub(super) mod apps;
pub(super) mod audio;
pub(super) mod control;
pub(super) mod desktop;
pub(super) mod processes;
pub(super) mod resources;
pub(super) mod vision;

use super::tools::{ToolCancellation, ToolError, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Access {
    #[default]
    Basic,
    Detailed,
    WindowTitles,
}

impl Access {
    pub(crate) fn model_permissions(self) -> Value {
        json!({
            "--allow-system-details": self.detailed(),
            "--allow-window-titles": self == Self::WindowTitles
        })
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Basic => {
                "basic resource counters. Drive, process, app and window details require --allow-system-details"
            }
            Self::Detailed => {
                "resource counters and drive, process, app and window details. Window titles require --allow-window-titles"
            }
            Self::WindowTitles => {
                "resource counters and drive, process, app and window details, including specifically requested window titles"
            }
        }
    }

    pub(crate) fn detailed(self) -> bool {
        self != Self::Basic
    }
}

pub(super) const MAX_RESULTS: u32 = 32;
pub(super) const QUERY_CHARS: usize = 80;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SearchArgs {
    pub name_contains: String,
    pub limit: u32,
}

pub(super) fn query(raw: &str) -> ToolResult<String> {
    let value = raw.trim();
    if value.is_empty()
        || value.chars().count() > QUERY_CHARS
        || value.chars().any(char::is_control)
    {
        return Err(ToolError::Invalid(
            "Provide a search term of 1 to 80 characters without control characters.",
        ));
    }
    Ok(value.to_lowercase())
}

pub(super) fn limit(raw: u32) -> ToolResult<usize> {
    if !(1..=MAX_RESULTS).contains(&raw) {
        return Err(ToolError::Invalid(
            "The result limit must be between 1 and 32.",
        ));
    }
    Ok(raw as usize)
}

pub(super) fn collection<T: serde::Serialize>(
    key: &str,
    mut rows: Vec<T>,
    limit: usize,
    incomplete: bool,
) -> Value {
    let truncated = rows.len() > limit;
    rows.truncate(limit);
    json!({(key): rows, "truncated": truncated, "partial": incomplete})
}

pub(super) fn cancelled(signal: &ToolCancellation) -> ToolResult<()> {
    signal.check()
}

const SAMPLE_DURATION: Duration = Duration::from_millis(250);

pub(super) fn sample_wait(start: Instant, signal: &ToolCancellation) -> ToolResult<()> {
    loop {
        cancelled(signal)?;
        let remaining = SAMPLE_DURATION.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(20)));
    }
}

pub(super) fn ticks(value: FILETIME) -> u64 {
    (u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)
}

pub(super) fn percent(part: u64, total: u64) -> Option<f64> {
    (total != 0 && part <= total).then(|| (1000.0 * part as f64 / total as f64).round() / 10.0)
}

pub(super) fn label(text: &str, max: usize) -> Option<String> {
    let value: String = text
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(max)
        .collect();
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) fn wide_label(units: &[u16], max: usize) -> Option<String> {
    let len = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    label(&String::from_utf16_lossy(&units[..len]), max)
}

pub(super) struct Handle(HANDLE);

impl Handle {
    pub fn from_raw(raw: HANDLE) -> Option<Self> {
        (!raw.is_null() && raw != INVALID_HANDLE_VALUE).then_some(Self(raw))
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}
