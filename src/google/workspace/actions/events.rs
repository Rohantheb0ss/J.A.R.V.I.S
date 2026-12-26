use super::zone::{ZONE, resolve, rules};
use super::*;
const EVENT: Fault = Fault(
    "google_event_unsupported",
    "Only complete, organizer-owned, non-recurring timed events are editable. Check the event in Calendar.",
);

pub(super) fn target(args: &Value) -> Result<&str> {
    let id = if args["calendar_id"].is_null() {
        "primary"
    } else {
        args["calendar_id"].as_str().ok_or(INVALID)?
    };
    if !ascii_field(id, 254)
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".@-+_#".contains(&b))
        || id.bytes().all(|b| b == b'.')
    {
        return Err(INVALID);
    }
    Ok(id)
}
fn event_id(args: &Value) -> Result<&str> {
    args["event_id"]
        .as_str()
        .filter(|s| gmail::message_id(s))
        .ok_or(INVALID)
}
pub(super) fn selection(name: &str, args: &Value) -> Result<String> {
    let calendar = target(args)?;
    let event = if name == "calendar_create_event" {
        "new event"
    } else {
        event_id(args)?
    };
    let mut label = format!("calendar {calendar}, event {event}");
    if name == "calendar_create_event"
        || ["start_time", "end_time", "time_zone"]
            .iter()
            .any(|key| !args[*key].is_null())
    {
        let (start, end, zone) = times(args)?;
        calendar::Window::new(
            json!({"start_time":start,"end_time":end,"calendar_id":calendar}),
            Some(zone),
        )?;
        label.push_str(&format!("; check availability {start} to {end} ({zone})"));
    }
    Ok(label)
}
fn times(args: &Value) -> Result<(String, String, &str)> {
    let zone = args["time_zone"].as_str().ok_or(ZONE)?;
    let tz = rules(zone)?;
    let start = resolve(args["start_time"].as_str().ok_or(INVALID)?, &tz)?;
    let end = resolve(args["end_time"].as_str().ok_or(INVALID)?, &tz)?;
    Ok((start, end, zone))
}

fn snapshot(v: &Value) -> Result<Value> {
    let mut event = calendar::event(v)?;
    event["description"] = v["description"].clone();
    event["title"] = v["summary"].clone();
    event["location"] = v["location"].clone();
    event["organizer"] = v["organizer"]["email"].clone();
    let mut guests = Vec::new();
    if !v["attendees"].is_null() {
        for a in v["attendees"]
            .as_array()
            .filter(|a| a.len() <= 50)
            .ok_or(EVENT)?
        {
            guests.push(a["email"].as_str().ok_or(EVENT)?);
        }
    }
    event["attendees"] = json!(guests);
    event["attendees_omitted"] = json!(v["attendeesOmitted"] == true);
    Ok(event)
}

pub(super) fn matches_change(event: &Value, change: &Value) -> bool {
    change.as_object().is_some_and(|fields| {
        fields.iter().all(|(key, value)| match key.as_str() {
            "start" | "end" => calendar::instant(&value["dateTime"])
                .is_ok_and(|t| calendar::instant(&event[key]["dateTime"]).ok() == Some(t)),
            "attendees" => value.as_array().is_some_and(|expected| {
                event["attendees"].as_array().is_some_and(|actual| {
                    expected.len() == actual.len()
                        && expected.iter().all(|guest| {
                            actual.iter().any(|a| {
                                a["email"]
                                    .as_str()
                                    .zip(guest["email"].as_str())
                                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                            })
                        })
                })
            }),
            "description" | "location" if value == "" => event[key].is_null() || event[key] == "",
            _ => &event[key] == value,
        })
    })
}

pub(super) async fn prepare(name: &str, args: Value, reader: &Reader<'_, '_>) -> Result<Prepared> {
    let calendar = target(&args)?;
    let encoded = form(&[("", calendar)]);
    let base = format!("/calendar/v3/calendars/{}/events", &encoded[1..]);
    let create = name == "calendar_create_event";
    let delete = name == "calendar_delete_event";
    let id = if create {
        unique()?
    } else {
        event_id(&args)?.to_string()
    };
    let path = format!("{base}/{id}");
    let mut prior = Value::Null;
    let mut tag = None;
    let mut updates = json!({});
    let mut available = Value::Null;
    let mut guests = Vec::<String>::new();
    if !create {
        let old = reader.get(Endpoint::Events(parameters(&path, &[("fields",
            "id,summary,start,end,location,status,recurringEventId,transparency,description,organizer,attendees,attendeesOmitted,locked,recurrence,eventType,etag,visibility")]))).await?;
        if old["id"] != id {
            return Err(BAD_REPLY);
        }
        prior = snapshot(&old)?;
        if name == "calendar_get_event" {
            prior["calendar_id"] = json!(calendar);
            return Ok(Prepared::Read(prior));
        }
        if old["status"] != "confirmed"
            || old["organizer"]["self"] != true
            || old.get("recurrence").is_some()
            || old.get("recurringEventId").is_some()
            || old["attendeesOmitted"] == true
            || old["locked"] == true
            || old["start"]["dateTime"].is_null()
            || old["end"]["dateTime"].is_null()
            || old.get("eventType").is_some_and(|t| t != "default")
        {
            return Err(EVENT);
        }
        let etag = old["etag"]
            .as_str()
            .filter(|s| {
                s.len() > 2
                    && s.len() <= 256
                    && s.starts_with('"')
                    && s.ends_with('"')
                    && s.bytes().all(|b| b.is_ascii_graphic())
                    && !s[1..s.len() - 1].contains('"')
            })
            .ok_or(EVENT)?;
        tag = Some(etag.to_owned());
        guests = parse(prior["attendees"].clone())?;
    } else {
        updates["id"] = json!(id);
        updates["visibility"] = json!("private");
        if !args["attendees"].is_null() {
            guests = parse(args["attendees"].clone())?;
            mail::recipients(&guests)?;
            if !guests.is_empty() {
                updates["attendees"] = json!(
                    guests
                        .iter()
                        .map(|email| json!({"email":email}))
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    if !delete {
        for (field, key, limit) in [
            ("title", "summary", 300),
            ("location", "location", 512),
            ("description", "description", 4000),
        ] {
            if args[field].is_null() && !(field == "title" && create) {
                continue;
            }
            let value = args[field].as_str().ok_or(INVALID)?;
            clean(value, limit, field == "description")?;
            if field == "title" && value.trim().is_empty() {
                return Err(INVALID);
            }
            updates[key] = json!(value);
        }
        if create
            || ["start_time", "end_time", "time_zone"]
                .iter()
                .any(|key| !args[*key].is_null())
        {
            let (start, end, zone) = times(&args)?;
            let window = calendar::Window::new(
                json!({"start_time":start,"end_time":end,"calendar_id":calendar}),
                Some(zone),
            )?;
            let busy = window.checked_busy(reader).await?;
            let warning = if busy.is_empty() {
                "Free at check time. No reservation."
            } else {
                "CONFLICT: occupied time overlaps this proposal. An edit may overlap the original event. Approve only if intentional."
            };
            let rules = rules(zone)?;
            let busy = busy
                .into_iter()
                .map(|(a, b)| {
                    Ok(json!({"start_time":a.in_zone(&rules)?,"end_time":b.in_zone(&rules)?}))
                })
                .collect::<Result<Vec<_>>>()?;
            available = json!({"warning":warning,"busy":busy});
            updates["start"] = json!({"dateTime":start,"timeZone":zone});
            updates["end"] = json!({"dateTime":end,"timeZone":zone});
        }
        if updates == json!({}) {
            return Err(INVALID);
        }
    }
    let notifications = if guests.is_empty() { "none" } else { "all" };
    let operation = match (delete, guests.is_empty(), create) {
        (true, false, _) => "CANCEL meeting and notify attendees",
        (true, true, _) => "DELETE private appointment",
        (_, false, true) => "CREATE and invite attendees",
        (_, false, false) => "UPDATE and notify attendees",
        (_, true, true) => "CREATE without invitations",
        _ => "UPDATE without attendees",
    };
    let mut proposed = if create {
        json!({"visibility":"private","location":null,"description":null})
    } else {
        prior.clone()
    };
    for (key, v) in updates.as_object().ok_or(INVALID)? {
        proposed[if key == "summary" { "title" } else { key }] = v.clone();
    }
    proposed["attendees"] = json!(guests);
    if delete {
        proposed = Value::Null;
    }
    let endpoint = Endpoint::EventWrite(
        if create {
            Method::Post
        } else if delete {
            Method::Delete
        } else {
            Method::Patch
        },
        format!(
            "{}?sendUpdates={notifications}",
            if create { &base } else { &path }
        ),
        tag,
    );
    Ok(Prepared::Write(Box::new(Plan {
        preview: json!({"calendar":calendar,"operation":operation,"event_id":id,"current":prior,"proposed":proposed,
            "availability":available,"sendUpdates":notifications,"provider_notice":"Google may still issue service notifications."}),
        endpoint,
        body: if delete { Value::Null } else { updates },
        draft_version: None,
        verify: if delete {
            Verify::Delete
        } else {
            Verify::Event { id, path, create }
        },
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_event_receipts_must_confirm_changed_fields() {
        let sent = json!({"summary":"test","start":{"dateTime":"2026-12-17T13:00:00+04:00"}});
        let mut reply = json!({"summary":"test","start":{"dateTime":"2026-12-17T09:00:00Z"}});
        assert!(matches_change(&reply, &sent));
        reply["summary"] = json!("wrong");
        assert!(!matches_change(&reply, &sent));
    }
}
