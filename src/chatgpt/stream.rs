use super::calls::{Calls, FunctionCall};
use super::{diagnostics, fail, http, missing_terminal, provider_error};
use crate::{error::Result, terminal::safe_text};
use serde_json::Value;
use std::{collections::BTreeMap, io::Write};

const STREAM_LIMIT: usize = 2 * 1024 * 1024;
const PROBE_LIMIT: usize = 16 * 1024;
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
pub(super) const ANSWER_LIMIT: usize = 256 * 1024;

pub(super) async fn receive(
    mut response: http::Response,
    out: &mut impl Write,
    bearer: &str,
    agent: bool,
) -> Result<Completion> {
    let content_type = response.content_type();
    let (prefix, is_sse) = match (response.status, &content_type) {
        (200, Ok(Some(value))) => (
            Vec::new(),
            http::media_type(value).eq_ignore_ascii_case("text/event-stream"),
        ),
        (200, Ok(None)) => probe_sse(&mut response).await?,
        _ => (Vec::new(), false),
    };
    if !is_sse {
        return Err(diagnostics::http_failure(
            &mut response,
            &content_type,
            "OpenAI did not return a Responses event stream.",
            bearer,
            prefix,
        )
        .await);
    }
    let mut frames = Frames::default();
    let mut answer = Answer {
        calls: agent.then(Calls::default),
        ..Answer::default()
    };
    let request_id = response
        .request_id
        .take()
        .filter(|id| bearer.is_empty() || !id.contains(bearer));
    // Feed the exact bytes used for recognition, including any partial next event.
    let mut prefix = (!prefix.is_empty()).then_some(prefix);
    loop {
        let chunk = match prefix.take() {
            Some(bytes) => bytes,
            None => response.chunk().await?,
        };
        if chunk.is_empty() {
            return Err(missing_terminal());
        }
        if let Some(done) = answer.events(frames.feed(&chunk)?, out, request_id.as_deref())? {
            return Ok(done);
        }
    }
}

async fn probe_sse(response: &mut http::Response) -> Result<(Vec<u8>, bool)> {
    let mut prefix = Vec::new();
    let mut frames = Frames::default();
    let mut limit = PROBE_LIMIT;
    while prefix.len() < limit {
        let chunk = response.chunk_up_to(limit - prefix.len()).await?;
        if chunk.is_empty() {
            break;
        }
        prefix.extend_from_slice(&chunk);
        if !sse_prelude(&prefix) {
            break;
        }
        for frame in frames.feed(&chunk)? {
            if frame.is_empty() {
                continue;
            }
            match responses_event(&frame) {
                Some(true) => return Ok((prefix, true)),
                Some(false) if limit == PROBE_LIMIT => {}
                _ => return Ok((prefix, false)),
            }
        }
        if prefix.len() == PROBE_LIMIT && frames.pending_data_object() {
            // A response.created event can echo the request's instructions and tools.
            // Finish only the object frame already in progress using the normal stream limit.
            limit += STREAM_LIMIT;
        }
    }
    Ok((prefix, false))
}

fn sse_prelude(prefix: &[u8]) -> bool {
    if UTF8_BOM.starts_with(prefix) {
        return true;
    }
    let initial = prefix
        .strip_prefix(UTF8_BOM)
        .unwrap_or(prefix)
        .trim_ascii_start();
    [b"data:".as_slice(), b"event:", b":", b"id:", b"retry:"]
        .iter()
        .any(|field| initial.starts_with(field) || field.starts_with(initial))
}

fn responses_event(frame: &[u8]) -> Option<bool> {
    let event = serde_json::from_slice::<Value>(frame).ok()?;
    Some(match event["type"].as_str()? {
        "response.created" | "response.failed" | "response.incomplete" => {
            event["response"].is_object()
        }
        "response.output_text.delta" | "response.refusal.delta" => {
            part_id(&event).is_ok() && event["delta"].is_string()
        }
        "response.output_item.added" if event["item"]["type"] == "function_call" => {
            event["output_index"].is_u64()
                && event["item"]["id"].is_string()
                && event["item"]["name"].is_string()
                && event["item"]["call_id"].is_string()
        }
        "response.completed" => event["response"]["status"] == "completed",
        "error" => {
            event["error"].is_object() || event["code"].is_string() || event["message"].is_string()
        }
        _ => false,
    })
}

#[derive(Default)]
pub(super) struct Frames {
    line: Vec<u8>,
    data: Vec<u8>,
    first_line_read: bool,
    skip_lf: bool,
}

impl Frames {
    fn pending_data_object(&self) -> bool {
        let data = self.data.trim_ascii_start();
        if !data.is_empty() {
            return data.starts_with(b"{");
        }
        let line = if self.first_line_read {
            self.line.as_slice()
        } else {
            self.line.strip_prefix(UTF8_BOM).unwrap_or(&self.line)
        };
        line.strip_prefix(b"data:")
            .is_some_and(|data| data.trim_ascii_start().starts_with(b"{"))
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>> {
        let mut frames = Vec::new();
        for segment in chunk.split_inclusive(|b| matches!(*b, b'\r' | b'\n')) {
            if std::mem::take(&mut self.skip_lf) && segment == b"\n" {
                continue;
            }
            let ending = segment.last().filter(|b| matches!(b, b'\r' | b'\n'));
            let text = &segment[..segment.len() - usize::from(ending.is_some())];
            if self.line.len() + text.len() > STREAM_LIMIT {
                return Err(fail("A ChatGPT stream line exceeded the local size limit."));
            }
            self.line.extend(text);
            if ending.is_none() {
                continue;
            }
            self.skip_lf = ending == Some(&b'\r');
            let line = if self.first_line_read {
                self.line.as_slice()
            } else {
                self.first_line_read = true;
                self.line.strip_prefix(UTF8_BOM).unwrap_or(&self.line)
            };
            if let Some(data) = line
                .strip_prefix(b"data:")
                .or_else(|| (line == b"data").then_some(b""))
            {
                let data = data.strip_prefix(b" ").unwrap_or(data);
                if self.data.len() + data.len() + 1 > STREAM_LIMIT {
                    return Err(fail(
                        "A ChatGPT stream event exceeded the local size limit.",
                    ));
                }
                self.data.extend(data);
                self.data.push(b'\n');
            } else if line.is_empty() && !self.data.is_empty() {
                self.data.pop();
                frames.push(std::mem::take(&mut self.data));
            }
            self.line.clear();
        }
        Ok(frames)
    }
}

#[derive(Debug)]
pub(crate) struct Completion {
    pub answer: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub(crate) items: Vec<Value>,
    pub(crate) calls: Vec<FunctionCall>,
}

#[derive(Default)]
pub(super) struct Answer {
    parts: BTreeMap<(u64, u64), String>,
    total: usize,
    calls: Option<Calls>,
}

impl Answer {
    fn events(
        &mut self,
        frames: Vec<Vec<u8>>,
        out: &mut impl Write,
        request_id: Option<&str>,
    ) -> Result<Option<Completion>> {
        // Batch only frames already received together. Never wait for another network read.
        match frames.as_slice() {
            [] => return Ok(None),
            [frame] => return self.event(frame, out, request_id),
            _ => {}
        }
        let mut text = Vec::new();
        let mut result = Ok(None);
        for frame in frames {
            result = self.event(&frame, &mut text, request_id);
            if !matches!(result, Ok(None)) {
                break;
            }
        }
        // Deliver a valid prefix even if a later frame failed.
        if !text.is_empty() {
            out.write_all(&text)?;
            out.flush()?;
        }
        result
    }

    pub fn event(
        &mut self,
        frame: &[u8],
        out: &mut impl Write,
        request_id: Option<&str>,
    ) -> Result<Option<Completion>> {
        if frame.is_empty() || frame == b"[DONE]" {
            return Ok(None);
        }
        let event: Value = serde_json::from_slice(frame)
            .map_err(|_| fail("OpenAI sent an invalid Responses stream event."))?;
        if !event.is_object() {
            return Err(fail("OpenAI sent an invalid Responses stream event."));
        }
        let kind = event["type"]
            .as_str()
            .ok_or_else(|| fail("OpenAI sent a Responses stream event without a type."))?;
        if let Some(calls) = &mut self.calls {
            calls.event(kind, &event)?;
        }
        match kind {
            "response.created" => {
                if !event["response"].is_object() {
                    return Err(fail("OpenAI returned an invalid response.created event."));
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                let key = part_id(&event)?;
                let delta = event["delta"].as_str().ok_or_else(invalid_part)?;
                self.append(key, delta, out)?;
            }
            "response.output_text.done" | "response.refusal.done" => {
                let key = part_id(&event)?;
                let text = event["text"]
                    .as_str()
                    .or_else(|| event["refusal"].as_str())
                    .ok_or_else(invalid_part)?;
                self.complete_part(key, text, out)?;
            }
            "response.output_item.done" if event["item"]["type"] == "message" => {
                let index = event["output_index"].as_u64().ok_or_else(invalid_part)?;
                self.message(index, &event["item"], out)?;
            }
            "response.completed" => {
                let response = &event["response"];
                if response["status"] != "completed" {
                    return Err(fail("OpenAI returned an invalid completion event."));
                }
                if let Some(items) = response["output"].as_array() {
                    for (index, item) in items.iter().enumerate() {
                        if item["type"] == "message" {
                            self.message(index as u64, item, out)?;
                        }
                    }
                }
                let (items, calls) = match &self.calls {
                    Some(calls) => calls.completed(response)?,
                    None => (Vec::new(), Vec::new()),
                };
                if calls.is_empty() && self.parts.values().all(|text| text.trim().is_empty()) {
                    return Err(fail(
                        "ChatGPT completed the request without returning text.",
                    ));
                }
                return Ok(Some(Completion {
                    answer: self
                        .parts
                        .values()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(""),
                    input_tokens: response["usage"]["input_tokens"].as_u64(),
                    output_tokens: response["usage"]["output_tokens"].as_u64(),
                    cached_input_tokens: response["usage"]["input_tokens_details"]["cached_tokens"]
                        .as_u64(),
                    items,
                    calls,
                }));
            }
            "response.incomplete" => {
                let reason = match event["response"]["incomplete_details"]["reason"].as_str() {
                    Some("max_output_tokens") => "the model reached its output limit",
                    Some("content_filter") => "the response was filtered",
                    _ => "the provider stopped early",
                };
                return Err(fail(format!(
                    "ChatGPT returned an incomplete response because {reason}."
                )));
            }
            "response.failed" => {
                return Err(provider_error(
                    None,
                    &event["response"]["error"],
                    request_id,
                ));
            }
            "error" => {
                return Err(provider_error(
                    None,
                    event.get("error").unwrap_or(&event),
                    request_id,
                ));
            }
            _ => {} // Reasoning and metadata do not appear in terminal output.
        }
        Ok(None)
    }

    fn message(&mut self, index: u64, item: &Value, out: &mut impl Write) -> Result<()> {
        if let Some(parts) = item["content"].as_array() {
            for (part_index, part) in parts.iter().enumerate() {
                let key = (index, part_index as u64);
                match part["type"].as_str() {
                    Some("output_text") => self.complete_part(
                        key,
                        part["text"].as_str().ok_or_else(invalid_part)?,
                        out,
                    )?,
                    Some("refusal") => self.complete_part(
                        key,
                        part["refusal"].as_str().ok_or_else(invalid_part)?,
                        out,
                    )?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn complete_part(&mut self, key: (u64, u64), full: &str, out: &mut impl Write) -> Result<()> {
        let earlier = self.parts.get(&key).map(String::as_str).unwrap_or_default();
        let rest = full.strip_prefix(earlier).ok_or_else(invalid_part)?;
        self.append(key, rest, out)
    }

    fn append(&mut self, key: (u64, u64), text: &str, out: &mut impl Write) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if self.total + text.len() > ANSWER_LIMIT {
            return Err(fail("The ChatGPT response exceeded the local text limit."));
        }
        self.total += text.len();
        self.parts.entry(key).or_default().push_str(text);
        out.write_all(safe_text(text).as_bytes())?;
        out.flush()?;
        Ok(())
    }
}

fn part_id(value: &Value) -> Result<(u64, u64)> {
    Ok((
        value["output_index"].as_u64().ok_or_else(invalid_part)?,
        value["content_index"].as_u64().ok_or_else(invalid_part)?,
    ))
}

fn invalid_part() -> crate::error::Error {
    fail("OpenAI sent inconsistent Responses text data.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn batch_stream_preserves_text_and_coalesces_adjacent_deltas() {
        #[derive(Default)]
        struct Events {
            bytes: Vec<u8>,
            writes: usize,
        }
        impl Write for Events {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.writes += 1;
                self.bytes.extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let frame = serde_json::to_vec(&json!({
            "type":"response.output_text.delta", "output_index":0, "content_index":0, "delta":"café 🌊"
        })).unwrap();
        let mut out = Events::default();
        let mut answer = Answer::default();
        let started = std::time::Instant::now();
        for _ in 0..32 {
            assert!(
                answer
                    .events(vec![frame.clone(); 32], &mut out, None)
                    .unwrap()
                    .is_none()
            );
        }
        eprintln!(
            "stream writes={} elapsed_us={}",
            out.writes,
            started.elapsed().as_micros()
        );
        assert_eq!(out.bytes, "café 🌊".repeat(1024).as_bytes());
        assert_eq!(out.writes, 32);
        assert!(
            answer
                .events(vec![frame, b"malformed".to_vec()], &mut out, None)
                .is_err()
        );
        assert_eq!(out.bytes, "café 🌊".repeat(1025).as_bytes());
    }

    #[test]
    fn mock_sse_stream_handles_utf8_chunks_text_done_and_terminal_usage() {
        let messages = [
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"café"}),
            json!({"type":"response.output_text.done","output_index":0,"content_index":0,"text":"café"}),
            json!({"type":"response.output_item.done","output_index":0,"item":{"type":"message","content":[{"type":"output_text","text":"café"}]}}),
            json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"café"}]}],"usage":{"input_tokens":12,"output_tokens":3,"input_tokens_details":{"cached_tokens":0}}}}),
        ];
        let sse = messages
            .iter()
            .map(|value| {
                format!(
                    "event: {}\r\ndata: {value}\r\n\r\n",
                    value["type"].as_str().unwrap()
                )
            })
            .collect::<String>();
        let mut frames = Frames::default();
        let mut result = Answer::default();
        let mut stdout = Vec::new();
        let mut completed = None;
        for byte in sse.as_bytes().chunks(1) {
            for frame in frames.feed(byte).unwrap() {
                if let Some(done) = result.event(&frame, &mut stdout, None).unwrap() {
                    assert!(completed.replace(done).is_none());
                }
            }
        }
        let done = completed.unwrap();
        assert_eq!(stdout, "café".as_bytes());
        assert_eq!(done.answer, "café");
        assert_eq!((done.input_tokens, done.output_tokens), (Some(12), Some(3)));
        assert_eq!(done.cached_input_tokens, Some(0));
    }

    #[test]
    fn partial_or_done_sentinel_is_not_a_successful_response() {
        let mut answer = Answer::default();
        let mut stdout = Vec::new();
        assert!(answer.event(br#"{"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"part"}"#, &mut stdout, None).unwrap().is_none());
        assert!(
            answer
                .event(b"[DONE]", &mut stdout, None)
                .unwrap()
                .is_none()
        );
        let error = answer.event(br#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"content_filter"}}}"#, &mut stdout, None).err().unwrap();
        assert!(error.to_string().contains("filtered"));
        let error = answer.event(br#"{"type":"response.failed","response":{"error":{"code":"rate_limit_exceeded","message":"private-value"}}}"#, &mut stdout, Some("req_fixture")).err().unwrap();
        assert!(error.to_string().contains("req_fixture"));
        assert!(!error.to_string().contains("private-value"));
        assert_eq!(stdout, b"part");
    }

    #[test]
    fn terminal_event_supplies_text_when_deltas_are_absent() {
        let mut answer = Answer::default();
        let mut stdout = Vec::new();
        let frame = br#"{"type":"response.completed","response":{"status":"completed","output":[{"type":"reasoning","summary":[]},{"type":"message","content":[{"type":"output_text","text":"actual answer"}]}]}}"#;
        assert_eq!(
            answer
                .event(frame, &mut stdout, None)
                .unwrap()
                .unwrap()
                .answer,
            "actual answer"
        );
        assert_eq!(stdout, b"actual answer");
        assert!(
            Answer::default()
                .event(
                    br#"{"type":"response.completed","response":{"status":"failed"}}"#,
                    &mut stdout,
                    None
                )
                .is_err()
        );
        assert!(
            Answer::default()
                .event(
                    br#"{"type":"response.completed","response":{"status":"completed"}}"#,
                    &mut stdout,
                    None
                )
                .is_err()
        );
        assert_eq!(safe_text("\u{1b}[2Jhello\u{202e}"), "[2Jhello");
    }
}

#[cfg(test)]
mod agent_tests {
    use super::*;
    use serde_json::json;

    fn agent_answer() -> Answer {
        Answer {
            calls: Some(Calls::default()),
            ..Answer::default()
        }
    }

    fn completed(items: Value) -> Value {
        json!({"type":"response.completed","response":{"status":"completed","output":items,"usage":{"input_tokens":8,"output_tokens":5}}})
    }

    fn call_item(id: &str, arguments: &str) -> Value {
        json!({"type":"function_call","id":format!("fc_{id}"),"call_id":id,"name":"calculate","namespace":"jarvis_local","arguments":arguments,"status":"completed"})
    }

    #[test]
    fn split_function_arguments_are_collected_only_after_completed_response() {
        let arguments = r#"{"operation":"multiply","left":172,"right":48}"#;
        let (head, tail) = arguments.split_at(22);
        let item = call_item("call_a", arguments);
        let reasoning =
            json!({"type":"reasoning","id":"rs_fixture","summary":[],"encrypted_content":"opaque"});
        let frames = [
            json!({"type":"response.output_item.added","output_index":1,"item":call_item("call_a", "")}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"item_id":"fc_call_a","delta":head}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"item_id":"fc_call_a","delta":tail}),
            json!({"type":"response.function_call_arguments.done","output_index":1,"item_id":"fc_call_a","arguments":arguments}),
            json!({"type":"response.output_item.done","output_index":1,"item":item}),
            completed(json!([reasoning, item])),
        ];
        let mut decoded = Frames::default();
        let mut answer = agent_answer();
        let mut output = Vec::new();
        let mut done = None;
        for (index, event) in frames.iter().enumerate() {
            let line = format!("data: {event}\r\n\r\n");
            for chunk in line.as_bytes().chunks(3) {
                for frame in decoded.feed(chunk).unwrap() {
                    let result = answer.event(&frame, &mut output, None).unwrap();
                    if index < frames.len() - 1 {
                        assert!(result.is_none());
                    } else {
                        done = result;
                    }
                }
            }
        }
        let done = done.unwrap();
        assert!(output.is_empty());
        assert_eq!(done.calls[0].arguments, arguments);
        assert_eq!(done.calls[0].id, "call_a");
        assert_eq!(done.calls[0].namespace.as_deref(), Some("jarvis_local"));
        assert_eq!(done.items[0]["encrypted_content"], "opaque");
        assert_eq!(done.output_tokens, Some(5));
    }

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn detailed_model_stream_reaches_the_view_without_raising_other_tool_limits() {
        let stages: Vec<_> = (0..4).map(|row| {
            let parts: Vec<_> = (0..64).map(|i| json!({
                "kind":"box","ink":"sky","text":"Radiator fins",
                "xy":[i*3-96,row*20,0,0,0,0,1,18,12]
            })).collect();
            json!({"label":"Cooling","caption":"Closely spaced fins release heat.","marks":parts})
        }).collect();
        let args = json!({"layout":"model","title":"Radiator","steps":stages}).to_string();
        assert!(args.len() > 16 * 1024);
        let mut item = call_item("a", &args);
        let mut out = Vec::new();
        for (name, namespace) in [
            ("calculate", "jarvis_local"),
            ("draw_explanation", "jarvis_local"),
            ("draw_explanation_extra", "jarvis_tasks"),
        ] {
            item["name"] = json!(name);
            item["namespace"] = json!(namespace);
            assert!(
                agent_answer()
                    .event(
                        completed(json!([item])).to_string().as_bytes(),
                        &mut out,
                        None
                    )
                    .is_err()
            );
        }
        item["name"] = json!("draw_explanation");
        item["namespace"] = json!("jarvis_tasks");
        let mut start = item.clone();
        start["arguments"] = json!("");
        let mut answer = agent_answer();
        let (a, b) = args.split_at(16 * 1024);
        for frame in [
            json!({"type":"response.output_item.added","output_index":0,"item":start}),
            json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_a","delta":a}),
            json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_a","delta":b}),
            json!({"type":"response.function_call_arguments.done","output_index":0,"item_id":"fc_a","arguments":args}),
            json!({"type":"response.output_item.done","output_index":0,"item":item}),
        ] {
            assert!(
                answer
                    .event(frame.to_string().as_bytes(), &mut out, None)
                    .unwrap()
                    .is_none()
            );
        }
        let result = answer
            .event(
                completed(json!([item])).to_string().as_bytes(),
                &mut out,
                None,
            )
            .unwrap()
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        crate::desktop::with_diagram_fixture(tx, async {
            assert!(crate::desktop::diagram::present(&result.calls[0].arguments).is_some());
            let drawing = rx.try_recv().unwrap();
            assert_eq!(drawing["steps"][3]["marks"][63]["xy"][0], 93.0);
        })
        .await;
        item["arguments"] = json!("x".repeat(64 * 1024 + 1));
        assert!(
            agent_answer()
                .event(
                    completed(json!([item])).to_string().as_bytes(),
                    &mut out,
                    None
                )
                .is_err()
        );
    }

    #[test]
    fn malformed_wire_calls_and_terminal_mismatches_are_rejected() {
        let mut out = Vec::new();
        for items in [
            json!([call_item("duplicate", "{}"), call_item("duplicate", "{}")]),
            json!([{"type":"function_call","id":"fc","call_id":"call","name":"calculate","arguments":42}]),
            json!([{"type":"function_call","id":"fc","call_id":"call","name":"calculate","arguments":"{}","status":"in_progress"}]),
        ] {
            assert!(
                agent_answer()
                    .event(completed(items).to_string().as_bytes(), &mut out, None)
                    .is_err()
            );
        }
        let mut answer = agent_answer();
        let delta = json!({"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_a","delta":"{a"});
        assert!(
            answer
                .event(delta.to_string().as_bytes(), &mut out, None)
                .unwrap()
                .is_none()
        );
        let terminal = completed(json!([call_item("a", "{}")]));
        assert!(
            answer
                .event(terminal.to_string().as_bytes(), &mut out, None)
                .is_err()
        );
        let mut answer = agent_answer();
        assert!(
            answer
                .event(delta.to_string().as_bytes(), &mut out, None)
                .unwrap()
                .is_none()
        );
        let wrong_id = json!({"type":"response.function_call_arguments.done","output_index":0,"item_id":"fc_b","arguments":"{abc}"});
        assert!(
            answer
                .event(wrong_id.to_string().as_bytes(), &mut out, None)
                .is_err()
        );
    }

    #[test]
    fn incomplete_response_never_releases_a_tool_call() {
        let item = call_item("a", "{}");
        let mut output = Vec::new();
        let mut answer = agent_answer();
        let event = json!({"type":"response.output_item.done","output_index":0,"item":item});
        assert!(
            answer
                .event(event.to_string().as_bytes(), &mut output, None)
                .unwrap()
                .is_none()
        );
        let event = json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}});
        assert!(
            answer
                .event(event.to_string().as_bytes(), &mut output, None)
                .is_err()
        );
    }
}
