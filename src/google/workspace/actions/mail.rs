use super::*;
use std::{borrow::Cow, fmt::Write};

const DRAFTS: &str = "/gmail/v1/users/me/drafts";
const MESSAGES: &str = "/gmail/v1/users/me/messages";
const UNSUPPORTED: Fault = Fault(
    "google_mail_format",
    "Use a complete plain-text draft or message with simple addresses and supported headers. Attachments, ambiguous headers and truncated forwarding are unsupported.",
);
const ADDRESS: Fault = Fault(
    "google_address",
    "Use distinct bare ASCII email addresses, up to ten recipients total.",
);

fn address(value: &str) -> Result<()> {
    let (local, domain) = value.split_once('@').ok_or(ADDRESS)?;
    if value.len() > 254
        || local.is_empty()
        || local.len() > 64
        || local.split('.').any(str::is_empty)
        || !local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_{}|~".contains(&b))
        || !domain.contains('.')
        || domain.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(ADDRESS);
    }
    Ok(())
}

pub(super) fn recipients(values: &[String]) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    if values.len() > 10 {
        return Err(ADDRESS);
    }
    for v in values {
        address(v)?;
        if !seen.insert(v.to_ascii_lowercase()) {
            return Err(ADDRESS);
        }
    }
    Ok(())
}

fn addresses(header: &str) -> Result<Vec<String>> {
    if header.is_empty() {
        return Ok(Vec::new());
    }
    header
        .split(',')
        .map(|item| {
            let item = item.trim();
            let addr = if let Some((display, rest)) = item.split_once('<') {
                if display.contains(['>', '@', ';', ':']) {
                    return Err(ADDRESS);
                }
                rest.strip_suffix('>').ok_or(ADDRESS)?
            } else {
                item
            };
            address(addr)?;
            Ok(addr.to_owned())
        })
        .collect()
}

fn header<'a>(msg: &'a Value, key: &str) -> Result<Cow<'a, str>> {
    let part = &msg["payload"];
    if part["headers"]
        .as_array()
        .ok_or(UNSUPPORTED)?
        .iter()
        .filter(|h| {
            h["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(key))
        })
        .count()
        > 1
    {
        return Err(UNSUPPORTED);
    }
    let v = gmail::header(part, key).unwrap_or("");
    if v.len() > 1000 {
        return Err(UNSUPPORTED);
    }
    if !v.contains(['\r', '\n']) {
        clean(v, 900, false)?;
        return Ok(Cow::Borrowed(v));
    }
    let mut lines = v.split("\r\n");
    let mut unfolded = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        if !line.starts_with([' ', '\t']) {
            return Err(UNSUPPORTED);
        }
        unfolded.push(' ');
        unfolded.push_str(line.trim_start_matches([' ', '\t']));
    }
    clean(&unfolded, 900, false)?;
    Ok(Cow::Owned(unfolded))
}

fn encoded(data: &[u8]) -> Result<String> {
    let mut result = crypto::encode(data)
        .map_err(|_| INVALID)?
        .replace('-', "+")
        .replace('_', "/");
    while !result.len().is_multiple_of(4) {
        result.push('=');
    }
    Ok(result)
}

// Gmail may return our own folded UTF-8 encoded words in a draft.
fn subject(msg: &Value) -> Result<String> {
    let raw = header(msg, "Subject")?;
    if !raw.contains("=?") {
        return Ok(raw.into_owned());
    }
    let mut decoded = String::new();
    for word in raw.split_ascii_whitespace() {
        let content = word
            .strip_prefix("=?UTF-8?B?")
            .and_then(|v| v.strip_suffix("?="))
            .ok_or(UNSUPPORTED)?;
        let data = crypto::decode(
            &content
                .trim_end_matches('=')
                .replace('+', "-")
                .replace('/', "_"),
        )
        .map_err(|_| UNSUPPORTED)?;
        decoded.push_str(std::str::from_utf8(&data).map_err(|_| UNSUPPORTED)?);
    }
    clean(&decoded, 480, false)?;
    Ok(decoded)
}

fn subject_words(mut input: &str) -> Result<String> {
    let mut words = Vec::new();
    while !input.is_empty() {
        let n = input.floor_char_boundary(input.len().min(42));
        words.push(format!("=?UTF-8?B?{}?=", encoded(&input.as_bytes()[..n])?));
        input = &input[n..];
    }
    Ok(words.join("\r\n "))
}

#[derive(Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Mail {
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    #[serde(default)]
    subject: String,
    body: String,
    #[serde(skip_deserializing)]
    thread: Option<String>,
    #[serde(skip_deserializing)]
    in_reply_to: String,
    #[serde(skip_deserializing)]
    references: String,
}

impl Mail {
    fn mime(&self, sender: &str, send: bool) -> Result<Value> {
        address(sender)?;
        let all = [&self.to[..], &self.cc, &self.bcc].concat();
        recipients(&all)?;
        if send && all.is_empty() {
            return Err(ADDRESS);
        }
        clean(&self.subject, 480, false)?;
        clean(&self.body, 12000, true)?;
        if self.body.trim().is_empty() || self.subject.contains("=?") {
            return Err(UNSUPPORTED);
        }
        let mut raw = format!("From: {sender}\r\n");
        for (name, list) in [("To", &self.to), ("Cc", &self.cc), ("Bcc", &self.bcc)] {
            if !list.is_empty() {
                write!(raw, "{name}: {}\r\n", list.join(",\r\n ")).unwrap();
            }
        }
        write!(raw, "Subject: {}\r\n", subject_words(&self.subject)?).unwrap();
        if self.thread.is_some() {
            for (key, v) in [
                ("In-Reply-To", &self.in_reply_to),
                ("References", &self.references),
            ] {
                if v.is_empty()
                    || v.len() > 940
                    || !v.split(' ').all(|id| {
                        id.starts_with('<')
                            && id.ends_with('>')
                            && id.contains('@')
                            && id[1..id.len() - 1]
                                .bytes()
                                .all(|b| b.is_ascii_graphic() && !b"<>".contains(&b))
                    })
                {
                    return Err(UNSUPPORTED);
                }
                write!(raw, "{key}: {v}\r\n").unwrap();
            }
        }
        raw.push_str("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        for line in encoded(self.body.replace('\n', "\r\n").as_bytes())?
            .as_bytes()
            .chunks(76)
        {
            raw.push_str(std::str::from_utf8(line).map_err(|_| INVALID)?);
            raw.push_str("\r\n");
        }
        let mut data = json!({"raw":crypto::encode(raw.as_bytes()).map_err(|_|INVALID)?});
        if let Some(id) = &self.thread {
            data["threadId"] = json!(id);
        }
        Ok(data)
    }
}

fn id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| gmail::message_id(s))
        .ok_or(INVALID)
}

pub(super) fn selection(name: &str, args: &Value) -> Result<String> {
    match name {
        "gmail_reply" | "gmail_forward" => {
            draft_arguments(name, args)?;
            Ok(format!("read Gmail message {}", id(&args["message_id"])?))
        }
        _ => {
            draft_arguments(name, args)?;
            Ok(format!(
                "read Gmail draft {} and check its version",
                id(&args["draft_id"])?
            ))
        }
    }
}

pub(super) fn draft_arguments(name: &str, args: &Value) -> Result<()> {
    if matches!(
        name,
        "gmail_revise_draft" | "gmail_update_draft" | "gmail_reply" | "gmail_forward"
    ) {
        let body = args["body"].as_str().ok_or(INVALID)?;
        clean(body, 12000, true)?;
        if body.trim().is_empty() {
            return Err(UNSUPPORTED);
        }
    }
    if matches!(name, "gmail_reply" | "gmail_forward") && !args["save_draft"].is_boolean()
        || name == "gmail_reply" && !args["reply_all"].is_boolean()
    {
        return Err(INVALID);
    }
    Ok(())
}

const DRAFT_FILTERS: Fault = Fault(
    "invalid_arguments",
    "Draft listing accepts only max_results (integer 1–10 or null) and page_token (a returned draft-page cursor or null). Omitted fields use their defaults.",
);

pub(in crate::google::workspace) struct DraftList {
    pub max: usize,
    pub page: Option<String>,
}

impl DraftList {
    pub(in crate::google::workspace) fn new(value: Value) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Args {
            max_results: Option<usize>,
            page_token: Option<String>,
        }
        let args: Args = parse(value).map_err(|_| DRAFT_FILTERS)?;
        Ok(Self {
            max: page_size(args.max_results).map_err(|_| DRAFT_FILTERS)?,
            page: page_token(args.page_token).map_err(|_| DRAFT_FILTERS)?,
        })
    }

    pub(in crate::google::workspace) fn scope(&self) -> String {
        format!("drafts:{}", self.max)
    }

    pub(in crate::google::workspace) async fn run(
        &self,
        reader: &Reader<'_, '_>,
        cursor: Option<&str>,
    ) -> Result<Batch> {
        let max = self.max.to_string();
        let mut fields = vec![
            ("maxResults", max.as_str()),
            ("fields", "drafts(id,message(id,threadId)),nextPageToken"),
        ];
        if let Some(cursor) = cursor {
            fields.push(("pageToken", cursor));
        }
        let data = reader
            .get(Endpoint::Gmail(parameters(DRAFTS, &fields)))
            .await?;
        let mut drafts = Vec::new();
        let mut unavailable = 0;
        if !data["drafts"].is_null() {
            for draft in data["drafts"]
                .as_array()
                .filter(|rows| rows.len() <= self.max)
                .ok_or(BAD_REPLY)?
            {
                let Ok(draft_id) = id(&draft["id"]) else {
                    unavailable += 1;
                    continue;
                };
                drafts.push(json!({"draft_id":draft_id,
                    "message_id":draft["message"]["id"].as_str().filter(|id| gmail::message_id(id)),
                    "thread_id":draft["message"]["threadId"].as_str().filter(|id| gmail::message_id(id))}));
            }
        }
        Batch::new(json!({"drafts":drafts, "unavailable_drafts":unavailable,
            "more_available":data["nextPageToken"].is_string()}))
        .page(self.scope(), &data["nextPageToken"])
    }
}

pub(super) async fn draft(reader: &Reader<'_, '_>, key: &str) -> Result<Value> {
    draft_message(reader, key, "format=full").await
}

pub(super) async fn draft_version(reader: &Reader<'_, '_>, key: &str) -> Result<Value> {
    draft_message(reader, key, "fields=id%2Cmessage%28id%29").await
}

async fn draft_message(reader: &Reader<'_, '_>, key: &str, query: &str) -> Result<Value> {
    let mut d = reader
        .get(Endpoint::Gmail(format!("{DRAFTS}/{key}?{query}")))
        .await?;
    if d["id"] != key || id(&d["message"]["id"]).is_err() {
        return Err(BAD_REPLY);
    }
    Ok(d["message"].take())
}

fn original(msg: &Value) -> Result<Mail> {
    if msg["payload"]["mimeType"] != "text/plain"
        || msg["payload"].get("parts").is_some()
        || !header(msg, "Resent-To")?.is_empty()
    {
        return Err(UNSUPPORTED);
    }
    let body = complete_text(msg)?;
    let parent = header(msg, "In-Reply-To")?;
    let references = header(msg, "References")?;
    if parent.is_empty() != references.is_empty() {
        return Err(UNSUPPORTED);
    }
    Ok(Mail {
        to: addresses(&header(msg, "To")?)?,
        cc: addresses(&header(msg, "Cc")?)?,
        bcc: addresses(&header(msg, "Bcc")?)?,
        subject: subject(msg)?,
        body,
        thread: if parent.is_empty() {
            None
        } else {
            Some(id(&msg["threadId"])?.into())
        },
        in_reply_to: parent.into_owned(),
        references: references.into_owned(),
    })
}

fn complete_text(msg: &Value) -> Result<String> {
    let value = gmail::readable(msg, id(&msg["id"])?)?;
    if value["body_available"] != true || value["body_truncated_or_incomplete"] != false {
        return Err(UNSUPPORTED);
    }
    Ok(value["body"].as_str().ok_or(UNSUPPORTED)?.into())
}

fn reply(msg: &Value, body: String, all: bool, sender: &str) -> Result<Mail> {
    let target = header(msg, "Reply-To")?;
    let target = if target.is_empty() {
        header(msg, "From")?
    } else {
        target
    };
    let to = addresses(&target)?;
    if to.len() != 1 {
        return Err(UNSUPPORTED);
    }
    let mut cc: Vec<String> = Vec::new();
    if all {
        for addr in addresses(&header(msg, "To")?)?
            .into_iter()
            .chain(addresses(&header(msg, "Cc")?)?)
        {
            if !addr.eq_ignore_ascii_case(sender)
                && !to.iter().chain(&cc).any(|v| v.eq_ignore_ascii_case(&addr))
            {
                cc.push(addr)
            }
        }
    }
    let parent = header(msg, "Message-ID")?;
    if parent.is_empty() || parent.contains(' ') {
        return Err(UNSUPPORTED);
    }
    let chain = header(msg, "References")?;
    let references = format!("{chain} {parent}").trim().to_owned();
    Ok(Mail {
        to,
        cc,
        body,
        subject: subject(msg)?,
        in_reply_to: parent.into_owned(),
        references,
        thread: Some(id(&msg["threadId"])?.into()),
        ..Default::default()
    })
}

pub(super) async fn prepare(
    name: &str,
    mut args: Value,
    reader: Option<&Reader<'_, '_>>,
    account: &Account,
    cached: Option<Value>,
) -> Result<Prepared> {
    let mut prior = None;
    let mut version = None;
    let mut kind = "new";
    let mut save = matches!(
        name,
        "gmail_create_draft" | "gmail_update_draft" | "gmail_revise_draft"
    );
    let mut source = None;
    let mail: Mail = match name {
        "gmail_reply" | "gmail_forward" => {
            let key = take(&mut args, "message_id")?;
            let key = id(&key)?;
            source = Some(key.to_owned());
            let msg = reader.ok_or(DENIED)?.get(gmail::detail(key, true)).await?;
            if msg["id"] != key {
                return Err(BAD_REPLY);
            }
            save = parse(take(&mut args, "save_draft")?)?;
            if name == "gmail_reply" {
                let all = parse(take(&mut args, "reply_all")?)?;
                kind = if all { "reply-all" } else { "reply" };
                reply(&msg, parse(args["body"].clone())?, all, &account.email)?
            } else {
                kind = "forward (text only, no attachments)";
                let mut mail: Mail = parse(args)?;
                let subject = subject(&msg)?;
                mail.subject = format!("Fwd: {subject}");
                write!(mail.body,"\n\n---------- Forwarded message ----------\nFrom: {}\nDate: {}\nSubject: {subject}\nTo: {}\n\n{}",header(&msg,"From")?,header(&msg,"Date")?,header(&msg,"To")?,complete_text(&msg)?).unwrap();
                mail
            }
        }
        "gmail_send" | "gmail_create_draft" => parse(args)?,
        _ => {
            let key = take(&mut args, "draft_id")?;
            let key = id(&key)?;
            let msg = match cached {
                Some(msg) => msg,
                None => draft(reader.ok_or(DENIED)?, key).await?,
            };
            let mid = id(&msg["id"])?;
            if name == "gmail_read_draft" {
                let mut out = gmail::readable(&msg, mid)?;
                out["draft_id"] = json!(key);
                out["bcc"] = json!(gmail::header(&msg["payload"], "Bcc").map(|s| clip(s, 500)));
                reader
                    .ok_or(DENIED)?
                    .turn
                    .draft_snapshot
                    .replace(Some((key.to_owned(), msg)));
                return Ok(Prepared::Read(out));
            }
            let existing = original(&msg)?;
            version = Some((key.to_owned(), mid.to_owned()));
            if name == "gmail_delete_draft" {
                return Ok(Prepared::Write(Box::new(Plan {
                    preview: json!({"permanent_delete":key,"message_id":mid,"existing":existing}),
                    endpoint: Endpoint::GmailWrite(Method::Delete, format!("{DRAFTS}/{key}")),
                    body: Value::Null,
                    verify: Verify::Delete,
                    draft_version: version,
                })));
            }
            if name == "gmail_revise_draft" {
                prior = Some(json!(&existing));
                Mail {
                    body: parse(args["body"].clone())?,
                    ..existing
                }
            } else if name == "gmail_update_draft" {
                prior = Some(json!(&existing));
                let mut replacement: Mail = parse(args)?;
                if existing.thread.is_some() {
                    if replacement.subject != existing.subject {
                        return Err(UNSUPPORTED);
                    }
                    replacement.thread = existing.thread;
                    replacement.in_reply_to = existing.in_reply_to;
                    replacement.references = existing.references;
                }
                replacement
            } else {
                existing
            }
        }
    };
    if mail.thread.is_some() && kind == "new" {
        kind = "threaded reply"
    }
    if mail.subject.to_ascii_lowercase().starts_with("fwd:") && kind == "new" {
        kind = "forward"
    }
    // A draft created here must fit the same complete-text reader used when sending it.
    if save && mail.body.len() > gmail::BODY_LIMIT {
        return Err(OUTPUT_LIMIT);
    }
    let message = mail.mime(&account.email, !save)?;
    let key = version.as_ref().map(|v| v.0.clone());
    let (method, path, body, verify) = match (&key, save) {
        (Some(id), true) => (
            Method::Put,
            format!("{DRAFTS}/{id}"),
            json!({"message":message}),
            Verify::Draft(key.clone()),
        ),
        (None, true) => (
            Method::Post,
            DRAFTS.into(),
            json!({"message":message}),
            Verify::Draft(None),
        ),
        (Some(id), false) => (
            Method::Post,
            format!("{DRAFTS}/send"),
            json!({"id":id,"message":message}),
            Verify::Send,
        ),
        (None, false) => (
            Method::Post,
            format!("{MESSAGES}/send"),
            message,
            Verify::Send,
        ),
    };
    Ok(Prepared::Write(Box::new(Plan {
        preview: json!({"operation":if save{"save draft only"}else{"SEND email"},"kind":kind,"draft_id":key,"source_message_id":source,"existing":prior,"proposed":mail}),
        endpoint: Endpoint::GmailWrite(method, path),
        body,
        verify,
        draft_version: version,
    })))
}

fn take(args: &mut Value, key: &str) -> Result<Value> {
    args.as_object_mut()
        .and_then(|v| v.remove(key))
        .ok_or(INVALID)
}
