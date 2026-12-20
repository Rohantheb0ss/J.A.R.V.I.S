use super::{
    BAD_REPLY, Batch, Endpoint, INVALID, Reader, Result, clip, field, page_size, page_token,
    parameters, parse,
};
use crate::{agent::web::email_text, automation::schedule, chatgpt::crypto};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MESSAGES: &str = "/gmail/v1/users/me/messages";
const METADATA: &str = "id,threadId,labelIds,snippet,internalDate,payload(headers(name,value))";
const FULL: &str = "id,threadId,labelIds,internalDate,payload";
pub(super) const BODY_LIMIT: usize = 5600;
const MIME_PARTS: usize = 128;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    query: String,
    max_results: Option<usize>,
    after: Option<String>,
    before: Option<String>,
    page_token: Option<String>,
}

pub(super) struct Search {
    pub(super) query: String,
    pub(super) max: usize,
    pub(super) page: Option<String>,
}

impl Search {
    pub(super) fn new(value: Value) -> Result<Self> {
        let args: Arguments = parse(value)?;
        let mut query = args.query.trim().to_owned();
        if query.len() > 600
            || query.chars().any(|ch| ch.is_control())
            || clip(&query, query.len()) != query
        {
            return Err(INVALID);
        }
        let after = args
            .after
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(day)
            .transpose()?;
        let before = args
            .before
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(day)
            .transpose()?;
        if matches!((after, before), (Some(a), Some(b)) if a >= b) {
            return Err(INVALID);
        }
        if !query.is_empty() && (after.is_some() || before.is_some()) {
            query = format!("({query})");
        }
        for (operator, value) in [("after", after), ("before", before)] {
            if let Some(seconds) = value {
                if !query.is_empty() {
                    query.push(' ');
                }
                use std::fmt::Write as _;
                let _ = write!(query, "{operator}:{seconds}");
            }
        }
        if query.is_empty() {
            return Err(INVALID);
        }
        Ok(Self {
            query,
            max: page_size(args.max_results)?,
            page: page_token(args.page_token.filter(|value| !value.trim().is_empty()))?,
        })
    }

    pub(super) fn scope(&self) -> String {
        format!("gmail:{}:{}", self.max, self.query)
    }

    pub(super) async fn run(&self, reader: &Reader<'_, '_>, cursor: Option<&str>) -> Result<Batch> {
        let count = self.max.to_string();
        let mut fields = vec![
            ("q", self.query.as_str()),
            ("maxResults", &count),
            ("fields", "messages(id,threadId),nextPageToken"),
        ];
        if let Some(cursor) = cursor {
            fields.push(("pageToken", cursor));
        }
        let result = reader
            .get(Endpoint::Gmail(parameters(MESSAGES, &fields)))
            .await?;
        let mut items = Vec::new();
        let mut unavailable = BTreeMap::<&str, usize>::new();
        let mut ids = Vec::new();
        if !result["messages"].is_null() {
            let messages = result["messages"]
                .as_array()
                .filter(|items| items.len() <= self.max)
                .ok_or(BAD_REPLY)?;
            for message in messages {
                let id = message["id"]
                    .as_str()
                    .filter(|s| message_id(s))
                    .ok_or(BAD_REPLY)?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            // One foreground approval covers this bounded metadata page. Keep provider order.
            for pair in ids.chunks(2) {
                let (first, second) = tokio::join!(biased;
                    reader.get(detail(pair[0],false)),
                    async { match pair.get(1) {
                        Some(id)=>Some(reader.get(detail(id,false)).await),
                        None=>None,
                    }}
                );
                for (id, reply) in pair.iter().zip(std::iter::once(first).chain(second)) {
                    match reply.and_then(|value| metadata(&value, id)) {
                        Ok(value) => items.push(value),
                        Err(fault)
                            if matches!(
                                fault.0,
                                "google_not_found"
                                    | "google_network"
                                    | "google_timeout"
                                    | "google_unavailable"
                            ) || fault.0 == BAD_REPLY.0 =>
                        {
                            *unavailable.entry(fault.0).or_default() += 1;
                        }
                        Err(fault) => return Err(fault),
                    }
                }
            }
        }
        Batch::new(json!({"messages":items,
            "unavailable_messages":unavailable.values().sum::<usize>(),
            "metadata_complete":unavailable.is_empty(),"metadata_errors":unavailable}))
        .page(self.scope(), &result["nextPageToken"])
    }
}

fn day(date: &str) -> Result<u64> {
    if date.len() != 10 {
        return Err(INVALID);
    }
    schedule::parse_utc(&format!("{date}T00:00:00Z")).map_err(|_| INVALID)
}

pub(super) fn message_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) fn detail(id: &str, full: bool) -> Endpoint {
    // Gmail's metadata format only guarantees the ID, labels, and headers.
    // Partial full-format responses can include the snippet without MIME data.
    let fields = [
        ("format", "full"),
        ("fields", if full { FULL } else { METADATA }),
    ];
    Endpoint::Gmail(parameters(&format!("{MESSAGES}/{id}"), &fields))
}

pub(super) fn header<'a>(part: &'a Value, name: &str) -> Option<&'a str> {
    part["headers"].as_array()?.iter().find_map(|item| {
        item["name"]
            .as_str()
            .filter(|value| value.eq_ignore_ascii_case(name))?;
        item["value"].as_str()
    })
}

pub(super) fn metadata(value: &Value, requested: &str) -> Result<Value> {
    if value["id"].as_str() != Some(requested) {
        return Err(BAD_REPLY);
    }
    let thread = value["threadId"]
        .as_str()
        .filter(|id| message_id(id))
        .ok_or(BAD_REPLY)?;
    let hdr = |name, limit| header(&value["payload"], name).map(|value| clip(value, limit));
    let timestamp = value["internalDate"]
        .as_str()
        .and_then(|ms| ms.parse::<u64>().ok())
        .map(|ms| schedule::utc(ms / 1000))
        .filter(|date| date != "unavailable");
    let labels = value["labelIds"].as_array().map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| {
                matches!(
                    *s,
                    "SENT" | "UNREAD" | "IMPORTANT" | "STARRED" | "DRAFT" | "INBOX"
                )
            })
            .take(6)
            .collect::<Vec<_>>()
    });
    Ok(json!({
        "message_id":requested,"thread_id":thread,"timestamp_utc":timestamp,
        "system_labels":labels,
        "date_header":hdr("Date",120),"sender":hdr("From",240),"recipients":hdr("To",240),
        "cc":hdr("Cc",160),"reply_to":hdr("Reply-To",160),"subject":hdr("Subject",240),
        "snippet":field(&value["snippet"],360)
    }))
}

pub(super) async fn read(reader: &Reader<'_, '_>, id: &str) -> Result<Batch> {
    let value = reader.get(detail(id, true)).await?;
    Ok(Batch::new(readable(&value, id)?))
}

pub(super) fn readable(value: &Value, id: &str) -> Result<Value> {
    let mut output = metadata(value, id)?;
    let mut remaining = MIME_PARTS;
    let mut incomplete = false;
    let body = extract(&value["payload"], &mut remaining, 0, &mut incomplete).unwrap_or_default();
    output["body_available"] = json!(!body.text.is_empty());
    output["body"] = json!(body.text);
    output["body_truncated_or_incomplete"] = json!(incomplete || body.truncated);
    Ok(output)
}

#[derive(Default)]
struct Body {
    text: String,
    plain: bool,
    truncated: bool,
}

impl Body {
    fn append(&mut self, other: Self) {
        if other.text.is_empty() {
            return;
        }
        let separator = if self.text.is_empty() { "" } else { "\n\n" };
        let available = BODY_LIMIT.saturating_sub(self.text.len() + separator.len());
        if available > 0 {
            self.text.push_str(separator);
            self.text.push_str(
                &other.text[..other
                    .text
                    .floor_char_boundary(available.min(other.text.len()))],
            );
        }
        self.plain |= other.plain;
        self.truncated |= other.truncated || available < other.text.len();
    }
}

fn extract(
    part: &Value,
    remaining: &mut usize,
    depth: usize,
    incomplete: &mut bool,
) -> Option<Body> {
    if *remaining == 0 || depth > 12 {
        *incomplete = true;
        return None;
    }
    *remaining -= 1;
    if part["filename"]
        .as_str()
        .is_some_and(|name| !name.is_empty())
        || header(part, "Content-Disposition").is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"))
        })
    {
        return None;
    }
    let Some(mime) = part["mimeType"].as_str() else {
        *incomplete = true;
        return None;
    };
    let mime = mime.to_ascii_lowercase();
    if mime.starts_with("multipart/") {
        let Some(parts) = part["parts"]
            .as_array()
            .filter(|parts| !parts.is_empty() && parts.len() <= MIME_PARTS)
        else {
            *incomplete = true;
            return None;
        };
        if mime == "multipart/related" || mime == "multipart/signed" {
            let start = (mime == "multipart/related")
                .then(|| parameter(header(part, "Content-Type"), "start"))
                .flatten();
            let root = match start {
                Some(id) => parts.iter().find(|child| {
                    header(child, "Content-ID")
                        .is_some_and(|value| content_id(value) == content_id(id))
                }),
                None => parts.first(),
            };
            if let Some(root) = root {
                let body = extract(root, remaining, depth + 1, incomplete);
                *incomplete |= body.is_none();
                return body;
            }
            *incomplete = true;
            return None;
        }
        if mime == "multipart/encrypted" {
            *incomplete = true;
            return None;
        }
        let mut combined = Body::default();
        let mut alternate_incomplete = false;
        for child in parts {
            if *remaining == 0 {
                *incomplete = true;
                break;
            }
            let mut child_incomplete = false;
            let body = extract(child, remaining, depth + 1, &mut child_incomplete);
            if mime != "multipart/alternative" {
                *incomplete |= child_incomplete;
                if let Some(body) = body {
                    combined.append(body);
                }
                continue;
            }
            let Some(mut body) = body.filter(|body| !body.text.is_empty()) else {
                alternate_incomplete |= child_incomplete;
                continue;
            };
            body.truncated |= child_incomplete;
            if body.plain && !body.truncated {
                return Some(body);
            }
            if combined.text.is_empty() || (combined.truncated && !body.truncated) {
                combined = body;
            }
        }
        if mime == "multipart/alternative" && combined.text.is_empty() {
            *incomplete |= alternate_incomplete;
        }
        return Some(combined);
    }
    if !matches!(mime.as_str(), "text/plain" | "text/html") {
        *incomplete = true;
        return None;
    }
    let Some(data) = part["body"]["data"].as_str() else {
        *incomplete |=
            part["body"]["attachmentId"].is_string() || part["body"]["size"].as_u64() != Some(0);
        return None;
    };
    if data.is_empty() {
        *incomplete |= part["body"]["size"].as_u64().is_some_and(|size| size > 0);
        return None;
    }
    let unpadded = data.trim_end_matches('=');
    if data.len() - unpadded.len() > 2 {
        *incomplete = true;
        return None;
    }
    let Ok(bytes) = crypto::decode(unpadded) else {
        *incomplete = true;
        return None;
    };
    let text = decode_text(&bytes, header(part, "Content-Type"), incomplete);
    let text = text.trim_start_matches('\u{feff}');
    let (text, truncated) = if mime == "text/html" {
        let result = email_text(text, BODY_LIMIT);
        *incomplete |= result.0.trim().is_empty() && !text.trim().is_empty();
        result
    } else {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        (clip(&text, BODY_LIMIT), text.len() > BODY_LIMIT)
    };
    Some(Body {
        text,
        plain: mime == "text/plain",
        truncated,
    })
}

fn content_id(value: &str) -> &str {
    value.trim().trim_start_matches('<').trim_end_matches('>')
}

fn parameter<'a>(content_type: Option<&'a str>, key: &str) -> Option<&'a str> {
    content_type?.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then(|| value.trim().trim_matches(['"', '\'']))
    })
}

fn decode_text(bytes: &[u8], content_type: Option<&str>, incomplete: &mut bool) -> String {
    let charset = parameter(content_type, "charset").map(str::to_ascii_lowercase);
    match charset.as_deref() {
        Some("iso-8859-1" | "latin1") => bytes.iter().copied().map(char::from).collect(),
        Some("windows-1252" | "cp1252") => {
            const HIGH: [char; 32] = [
                '€', '�', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '�', 'Ž', '�',
                '�', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '�', 'ž', 'Ÿ',
            ];
            bytes
                .iter()
                .copied()
                .map(|b| {
                    if (0x80..=0x9f).contains(&b) {
                        HIGH[usize::from(b - 0x80)]
                    } else {
                        char::from(b)
                    }
                })
                .collect()
        }
        _ => {
            let text = String::from_utf8_lossy(bytes);
            *incomplete |= matches!(text, std::borrow::Cow::Owned(_))
                || !matches!(
                    charset.as_deref(),
                    None | Some("utf-8" | "utf8" | "us-ascii" | "ascii")
                );
            text.into_owned()
        }
    }
}
