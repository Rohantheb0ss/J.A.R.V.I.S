use serde_json::Value;
use std::fmt::Write;

pub(super) fn render(name: &str, account: &str, plan: &Value) -> String {
    let mut out = format!("EXTERNAL ACTION {name}\nAccount: {account}\n");
    if name.starts_with("calendar_") {
        fields(
            &mut out,
            plan,
            &[
                ("operation", "Operation"),
                ("calendar", "Calendar"),
                ("event_id", "Event ID"),
                ("sendUpdates", "Attendee notifications"),
                ("provider_notice", "Provider notice"),
            ],
        );
        event(&mut out, "Previous event", &plan["current"]);
        event(&mut out, "Proposed event", &plan["proposed"]);
        fields(
            &mut out,
            &plan["availability"],
            &[("warning", "Availability")],
        );
        if let Some(rows) = plan["availability"]["busy"]
            .as_array()
            .or_else(|| plan["availability"]["busy_utc"].as_array())
        {
            for row in rows {
                fields(
                    &mut out,
                    row,
                    &[("start_time", "  Busy from"), ("end_time", "  Busy until")],
                );
            }
        }
    } else {
        fields(
            &mut out,
            plan,
            &[
                ("operation", "Operation"),
                ("kind", "Type"),
                ("draft_id", "Draft ID"),
                ("source_message_id", "Source message ID"),
                ("permanent_delete", "Permanently delete draft"),
                ("message_id", "Draft message version"),
            ],
        );
        mail(&mut out, "Previous message", &plan["existing"]);
        mail(&mut out, "Proposed message", &plan["proposed"]);
    }
    out.push_str("END ACTION. Result IDs may be sent to authenticated ChatGPT. Approve only this exact change.");
    out
}

fn fields(out: &mut String, value: &Value, fields: &[(&str, &str)]) {
    for &(key, label) in fields {
        let value = &value[key];
        if let Some(text) = value.as_str() {
            let _ = writeln!(out, "{label}: {}", text.escape_debug());
        } else if let Some(values) = value.as_array() {
            let joined = values
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "{label}: {}",
                if joined.is_empty() { "(none)" } else { &joined }
            );
        }
    }
}

fn block(out: &mut String, label: &str, value: &Value) {
    if let Some(text) = value.as_str() {
        let _ = writeln!(out, "{label}:");
        for line in text.split('\n') {
            let _ = writeln!(out, "  | {line}");
        }
    }
}

fn mail(out: &mut String, label: &str, value: &Value) {
    if value.is_null() {
        return;
    }
    let _ = writeln!(out, "{label}");
    fields(
        out,
        value,
        &[
            ("to", "To"),
            ("cc", "Cc"),
            ("bcc", "Bcc"),
            ("subject", "Subject"),
            ("thread", "Thread"),
            ("in_reply_to", "In reply to"),
            ("references", "References"),
        ],
    );
    block(out, "Message body", &value["body"]);
}

fn event(out: &mut String, label: &str, value: &Value) {
    if value.is_null() {
        return;
    }
    let _ = writeln!(out, "{label}");
    fields(
        out,
        value,
        &[
            ("title", "Title"),
            ("organizer", "Organizer"),
            ("attendees", "Attendees"),
            ("location", "Location"),
            ("visibility", "Visibility"),
        ],
    );
    for (key, label) in [("start", "Start"), ("end", "End")] {
        let time = &value[key];
        fields(
            out,
            time,
            &[
                ("date", label),
                ("date_time", label),
                ("dateTime", label),
                ("time_zone", "Time zone"),
                ("timeZone", "Time zone"),
            ],
        );
    }
    block(out, "Description", &value["description"]);
}
