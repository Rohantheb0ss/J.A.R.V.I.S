use super::{http, provider_guidance, response_error};
use crate::{error::Error, terminal::safe_text};
use serde_json::{Map, Value};
use std::time::Duration;
use tokio::time::timeout;

const BODY_LIMIT: usize = 16 * 1024;
const MESSAGE_LIMIT: usize = 500;

pub(super) async fn http_failure(
    response: &mut http::Response,
    content_type: &http::TextHeader,
    summary: &str,
    bearer: &str,
    prefix: Vec<u8>,
) -> Error {
    let body = match timeout(
        Duration::from_secs(3),
        response.bytes_with_prefix(BODY_LIMIT, prefix),
    )
    .await
    {
        Ok(Ok(body)) => Ok(body),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("Reading the response body timed out.".into()),
    };
    report(
        response.status,
        content_type,
        response.request_id.as_deref(),
        body.as_deref().map_err(String::as_str),
        summary,
        bearer,
    )
}

fn report(
    status: u32,
    content_type: &http::TextHeader,
    request_id: Option<&str>,
    body: Result<&[u8], &str>,
    summary: &str,
    bearer: &str,
) -> Error {
    let content_label = match content_type {
        Ok(Some(value)) => scrub(value, bearer),
        Ok(None) => "(missing)".into(),
        Err(error) => format!("(query failed: {error})"),
    };
    let mut message = format!("{summary} HTTP {status}. Content-Type: {content_label}.");
    if let Some(id) = request_id {
        message.push_str(&format!(" OpenAI request ID: {}.", scrub(id, bearer)));
    }
    let json = body
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .filter(Value::is_object);
    let code = if !(200..300).contains(&status)
        || json
            .as_ref()
            .is_some_and(|value| value.get("error").is_some())
    {
        let error = json
            .as_ref()
            .map_or(&Value::Null, |value| value.get("error").unwrap_or(value));
        let (code, guidance) = provider_guidance(Some(status), error);
        message.push_str(&format!(" {guidance}"));
        code
    } else {
        "invalid_stream"
    };
    if let Some(value) = &json {
        let fields = json_diagnostic(value, bearer);
        message.push_str(&format!(" Response body (sanitized): {fields}"));
    } else {
        let preview = match body {
            Err(reason) => reason.to_owned(),
            Ok([]) => "(empty)".into(),
            Ok(raw) => match std::str::from_utf8(raw) {
                Ok(text)
                    if text.lines().take(8).any(|line| {
                        line.starts_with("event: response.")
                            || line.starts_with("data: {\"type\":\"response.")
                    }) =>
                {
                    "(Responses event framing found in a non-SSE reply)".into()
                }
                Ok(text)
                    if content_type
                        .as_ref()
                        .is_ok_and(|value| plain_diagnostic(value.as_deref(), text)) =>
                {
                    scrub(text, bearer)
                }
                _ => "(non-JSON payload omitted)".into(),
            },
        };
        message.push_str(&format!(" Response body (sanitized): {preview}"));
    }
    response_error(code, message)
}

fn json_diagnostic(value: &Value, bearer: &str) -> Value {
    let mut fields = selected_fields(
        value,
        &["object", "status", "detail", "code", "message", "param"],
        bearer,
    );
    if let Some(detail @ Value::Object(_)) = value.get("detail") {
        fields.insert(
            "detail".into(),
            Value::Object(selected_fields(
                detail,
                &["code", "message", "param"],
                bearer,
            )),
        );
    }
    if let Some(error) = value.get("error") {
        if let Some(message) = error.as_str() {
            fields.insert("error".into(), Value::String(scrub(message, bearer)));
        } else {
            fields.insert(
                "error".into(),
                Value::Object(selected_fields(
                    error,
                    &["code", "message", "param", "type"],
                    bearer,
                )),
            );
        }
    }
    Value::Object(fields)
}

fn selected_fields(value: &Value, names: &[&str], bearer: &str) -> Map<String, Value> {
    names
        .iter()
        .filter_map(|key| {
            let text = value.get(*key)?.as_str()?;
            Some(((*key).into(), Value::String(scrub(text, bearer))))
        })
        .collect()
}

fn plain_diagnostic(content_type: Option<&str>, text: &str) -> bool {
    content_type.is_none_or(|ty| http::media_type(ty).eq_ignore_ascii_case("text/plain"))
        && !text.trim_start().starts_with(['<', '{', '['])
}

fn scrub(text: &str, bearer: &str) -> String {
    let safe = safe_text(text);
    let lower = safe.to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '\'' | '"' | '`'))
        .collect();
    if lower
        .split_whitespace()
        .any(|word| word == "bearer" || word == "basic")
        || [
            "cookie",
            "authorization",
            "proxy-authorization",
            "bearer",
            "token",
            "access_token",
            "refresh_token",
            "id_token",
            "client_secret",
            "code_verifier",
            "api_key",
            "api-key",
            "apikey",
            "password",
        ]
        .iter()
        .any(|key| {
            compact
                .match_indices(key)
                .any(|(at, _)| compact[at + key.len()..].starts_with([':', '=']))
        })
    {
        return "[redacted credential text]".into();
    }
    let mut text = if bearer.is_empty() {
        safe.into_owned()
    } else {
        safe.replace(bearer, "[redacted]")
    };
    text = text
        .split_whitespace()
        .map(|word| {
            let token =
                word.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && !"-_.".contains(ch));
            let secret = token.starts_with("eyJ")
                || (token.len() >= 16
                    && ["sk-", "sess-", "rt_", "at_"]
                        .iter()
                        .any(|prefix| token.starts_with(prefix)))
                || (token.len() >= 48
                    && token.bytes().any(|b| b.is_ascii_uppercase())
                    && token.bytes().any(|b| b.is_ascii_digit()));
            if secret || word.contains("://") {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((limit, _)) = text.char_indices().nth(MESSAGE_LIMIT) {
        text.truncate(limit);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::{History, stream};
    use super::*;
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Ipv4Addr, TcpListener},
        sync::mpsc,
    };
    use tokio::time::timeout;

    const BEARER: &str = "fixture-oauth-access";
    const PROMPT: &str = "Return exactly JARVIS_NATIVE_OK.";
    const DELTA: &str = "event: response.output_text.delta\r\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"JARVIS_NATIVE_OK\"}\r\n\r\n";
    const COMPLETE: &str =
        "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n";
    const CREATED: &str = "event: response.created\r\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_fixture\",\"status\":\"in_progress\"}}\r\n\r\n";

    struct Output {
        bytes: Vec<u8>,
        first_write: Option<mpsc::Sender<()>>,
    }

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes.extend_from_slice(bytes);
            if !bytes.is_empty()
                && let Some(tx) = self.first_write.take()
            {
                let _ = tx.send(());
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    async fn reply(
        status: u16,
        content_type: Option<&str>,
        body: &str,
    ) -> (crate::error::Result<stream::Completion>, Vec<u8>) {
        reply_parts(status, content_type, &[body], false).await
    }

    async fn reply_parts(
        status: u16,
        content_type: Option<&str>,
        parts: &[&str],
        await_delta_before_last_part: bool,
    ) -> (crate::error::Result<stream::Completion>, Vec<u8>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let content_header =
            content_type.map_or_else(String::new, |ct| format!("Content-Type: {ct}\r\n"));
        let chunked = parts.len() > 1;
        let framing = if chunked {
            "Transfer-Encoding: chunked".into()
        } else {
            format!(
                "Content-Length: {}",
                parts.iter().map(|part| part.len()).sum::<usize>()
            )
        };
        let head = format!(
            "HTTP/1.1 {status} Fixture\r\n{content_header}X-Request-Id: edge-fixture-01\r\n{framing}\r\nConnection: close\r\n\r\n"
        );
        let parts = parts
            .iter()
            .map(|part| (*part).to_owned())
            .collect::<Vec<_>>();
        let (first_write, delta) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut socket = BufReader::new(socket);
            let mut request_line = String::new();
            socket.read_line(&mut request_line).unwrap();
            assert_eq!(request_line, "POST /v1/responses HTTP/1.1\r\n");
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                assert_ne!(socket.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line.to_ascii_lowercase());
            }
            assert!(headers.contains("authorization: bearer fixture-oauth-access\r\n"));
            assert!(headers.contains("content-type: application/json\r\n"));
            assert!(headers.contains("accept: text/event-stream\r\n"));
            let len = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; len];
            socket.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                request,
                json!({"model":"gpt-6.2-sol","input":[{"role":"user","content":PROMPT}],"store":false,"stream":true})
            );
            let socket = socket.get_mut();
            socket.write_all(head.as_bytes()).unwrap();
            for (idx, part) in parts.iter().enumerate() {
                if await_delta_before_last_part && idx + 1 == parts.len() {
                    delta
                        .recv_timeout(Duration::from_secs(3))
                        .expect("delta must be streamed before completion arrives");
                }
                if chunked {
                    write!(socket, "{:X}\r\n{part}\r\n", part.len()).unwrap();
                } else {
                    socket.write_all(part.as_bytes()).unwrap();
                }
            }
            if chunked {
                socket.write_all(b"0\r\n\r\n").unwrap();
            }
        });
        let result = timeout(Duration::from_secs(8), async {
            let request = History::new(0)
                .request(PROMPT, "gpt-6.2-sol", None)
                .unwrap();
            let response = http::responses_fixture(BEARER, request, port)
                .await
                .unwrap();
            let mut out = Output {
                bytes: Vec::new(),
                first_write: Some(first_write),
            };
            let result = stream::receive(response, &mut out, BEARER, false).await;
            (result, out.bytes)
        })
        .await
        .expect("local response fixture timed out");
        server.join().unwrap();
        result
    }

    async fn rejected(status: u16, content_type: Option<&str>, body: &str) -> String {
        let (result, out) = reply(status, content_type, body).await;
        assert!(
            out.is_empty(),
            "an HTTP error must stay off the answer stream"
        );
        let error = result.err().unwrap().to_string();
        assert!(error.contains(&format!("HTTP {status}.")), "{error}");
        assert!(error.contains("edge-fixture-01"), "{error}");
        error
    }

    #[tokio::test]
    async fn documented_minimal_request_accepts_parameterized_sse_and_completion() {
        // A legal header beyond the old fixed WinHTTP query buffer.
        let ct = format!(
            "Text/Event-Stream; charset=utf-8; comment={}",
            "a".repeat(320)
        );
        let (result, out) = reply(200, Some(&ct), &format!("{DELTA}{COMPLETE}")).await;
        assert_eq!(result.unwrap().answer, "JARVIS_NATIVE_OK");
        assert_eq!(out, b"JARVIS_NATIVE_OK");
    }

    #[tokio::test]
    async fn missing_content_type_preserves_first_delta_and_streams_before_completion() {
        let (delta_start, delta_end) = DELTA.split_at(DELTA.len() / 2);
        let (result, out) = reply_parts(200, None, &[delta_start, delta_end, COMPLETE], true).await;
        assert_eq!(result.unwrap().answer, "JARVIS_NATIVE_OK");
        assert_eq!(out, b"JARVIS_NATIVE_OK");
    }

    #[tokio::test]
    async fn absent_header_accepts_created_and_replays_part_of_next_event() {
        let (delta_start, delta_end) = DELTA.split_at(DELTA.len() / 2);
        let prefix = format!("\u{feff}: keepalive\r\n{CREATED}{delta_start}");
        let (result, out) = reply_parts(200, None, &[&prefix, delta_end, COMPLETE], true).await;
        assert_eq!(result.unwrap().answer, "JARVIS_NATIVE_OK");
        assert_eq!(out, b"JARVIS_NATIVE_OK");
    }

    #[tokio::test]
    async fn absent_header_accepts_created_with_large_workspace_metadata() {
        let functions: Vec<_> = (0..19).map(|index| {
            json!({"type":"function", "name":format!("workspace_fixture_{index}"), "strict":true,
                "description":"Synthetic Gmail and Calendar instructions. ".repeat(20),
                "parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false}})
        }).collect();
        let created = json!({
            "type":"response.created",
            "response":{
                "id":"resp_fixture", "status":"in_progress",
                "instructions":"Use Workspace tools only for the current request.",
                "tools":[{"type":"namespace","name":"jarvis_tasks","tools":functions}]
            }
        });
        let start = format!("event: response.created\r\ndata: {created}\r\n\r\n");
        assert!(start.len() > BODY_LIMIT);
        let (first, last) = start.split_at(BODY_LIMIT - 7);
        let (result, out) = reply_parts(200, None, &[first, last, DELTA, COMPLETE], true).await;
        assert_eq!(result.unwrap().answer, "JARVIS_NATIVE_OK");
        assert_eq!(out, b"JARVIS_NATIVE_OK");
    }

    #[tokio::test]
    async fn absent_header_rejects_a_large_unrecognized_opening_event() {
        let unknown = json!({"type":"unrecognized","response":{"padding":"x".repeat(BODY_LIMIT)}});
        let error = rejected(200, None, &format!("data: {unknown}\n\n{DELTA}{COMPLETE}")).await;
        assert!(error.contains("OpenAI did not return a Responses event stream"));
    }

    #[tokio::test]
    async fn unreadable_content_type_is_not_treated_as_absent() {
        let ct = format!("text/event-stream; padding={}", "x".repeat(4600));
        let error = rejected(200, Some(&ct), &format!("{DELTA}{COMPLETE}")).await;
        assert!(
            error.contains("Content-Type: (query failed: header exceeds the local size limit)")
        );
        assert!(error.contains("Responses event framing found"));
    }

    #[tokio::test]
    async fn unexpected_nonstream_success_prints_shape_without_returning_output() {
        let error = rejected(
            200,
            Some("application/json; charset=utf-8"),
            r#"{"object":"response","status":"completed","output":[{"text":"private result"}]}"#,
        )
        .await;
        assert!(error.contains("application/json; charset=utf-8"));
        assert!(error.contains(r#""status":"completed""#));
        assert!(!error.contains("private result"));
    }

    #[tokio::test]
    async fn direct_admission_detail_is_reported_at_any_status() {
        for status in [200, 401, 403, 503] {
            let error = rejected(
                status,
                Some("application/json"),
                r#"{"detail":"Direct ChatGPT serving is disabled for this route."}"#,
            )
            .await;
            assert!(error.contains("Direct ChatGPT serving is disabled"));
        }
    }

    #[tokio::test]
    async fn unsupported_options_report_exact_code_parameter_and_clean_message() {
        let error = rejected(400, Some("application/json"), r#"{"error":{"code":"subscription_sharing_unsupported_capability","param":"input[0].content","message":"Unsupported payload field.","access_token":"other-secret"}} "#).await;
        for field in [
            "subscription_sharing_unsupported_capability",
            "input[0].content",
            "Unsupported payload field.",
        ] {
            assert!(error.contains(field));
        }
        assert!(!error.contains("other-secret"));
        let error = rejected(400, Some("application/problem+json"), r#"{"error":{"code":"new_provider_code","param":"reasoning.effort","message":"Only the default is available."}}"#).await;
        assert!(error.contains("new_provider_code"));
        assert!(error.contains("reasoning.effort"));
    }

    #[tokio::test]
    async fn schema_rejection_preserves_the_parameter_path_and_redacts_credentials() {
        let body = json!({
            "error": {
                "code": "invalid_json_schema",
                "param": "tools[0].tools[1].parameters",
                "message": format!("enum must be an array. Request credential was {BEARER}.")
            },
            "refresh_token": "fixture-private-refresh"
        });
        let error = rejected(400, None, &body.to_string()).await;
        assert!(error.contains("invalid_json_schema"));
        assert!(error.contains("tools[0].tools[1].parameters"));
        assert!(error.contains("enum must be an array"));
        assert!(error.contains("[redacted]"));
        assert!(!error.contains(BEARER));
        assert!(!error.contains("fixture-private-refresh"));
    }

    #[tokio::test]
    async fn usage_limits_and_credential_redaction_survive_a_json_error() {
        let error = rejected(429, Some("application/json"), r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded","message":"Limit exceeded for fixture-oauth-access."},"refresh_token":"never-report"}"#).await;
        assert!(error.contains("Limit exceeded for [redacted]."));
        assert!(error.contains("https://chatgpt.com/settings/usage"));
        assert!(!error.contains(BEARER));
        assert!(!error.contains("never-report"));
        let error = rejected(
            401,
            Some("application/json"),
            r#"{"detail":"Missing permission. Authorization: Basic user-private"}"#,
        )
        .await;
        assert!(error.contains("[redacted credential text]"));
        assert!(!error.contains("user-private"));
    }

    #[tokio::test]
    async fn unexpected_and_missing_content_types_report_a_bounded_body() {
        let html = rejected(200, Some("text/html"), "<html>private markup</html>").await;
        assert!(html.contains("Content-Type: text/html"));
        assert!(!html.contains("private markup"));
        let plain = rejected(200, None, "Gateway returned a text response.").await;
        assert!(plain.contains("Content-Type: (missing)"));
        assert!(plain.contains("Gateway returned a text response."));
        let sse = rejected(200, Some("application/octet-stream"), DELTA).await;
        assert!(sse.contains("Responses event framing found"));
        let large = rejected(502, Some("text/plain"), &"x".repeat(BODY_LIMIT + 1)).await;
        assert!(large.contains("exceeded the local size limit"));
    }

    #[tokio::test]
    async fn absent_header_rejects_html_json_errors_and_malformed_sse() {
        let html = rejected(
            200,
            None,
            &format!("<html>private markup\r\n{DELTA}{COMPLETE}</html>"),
        )
        .await;
        assert!(html.contains("Content-Type: (missing)"));
        assert!(!html.contains("private markup"));
        let json = rejected(
            200,
            None,
            r#"{"error":{"code":"invalid_request_error","message":"Invalid request."}}"#,
        )
        .await;
        assert!(json.contains("invalid_request_error"));
        assert!(json.contains("Invalid request."));
        let malformed = rejected(
            200,
            None,
            &format!("data: {{unparseable\r\n\r\n{DELTA}{COMPLETE}"),
        )
        .await;
        assert!(malformed.contains("OpenAI did not return a Responses event stream"));
    }

    #[tokio::test]
    async fn absent_header_requires_a_responses_event_inside_the_probe_limit() {
        let long_prelude = ": keepalive\r\n".repeat(BODY_LIMIT / 8);
        let error = rejected(200, None, &format!("{long_prelude}{DELTA}{COMPLETE}")).await;
        assert!(error.contains("Content-Type: (missing)"));
        assert!(error.contains("exceeded the local size limit"));
    }

    #[tokio::test]
    async fn absent_header_still_distinguishes_failed_incomplete_and_error_events() {
        for (event, expected) in [
            (
                r#"{"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}}"#,
                "subscription_sharing_usage_limit_exceeded",
            ),
            (
                r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#,
                "the model reached its output limit",
            ),
            (
                r#"{"type":"error","code":"rate_limit_exceeded","message":"Wait and try again."}"#,
                "rate_limit_exceeded",
            ),
        ] {
            let (result, out) = reply(200, None, &format!("{CREATED}data: {event}\r\n\r\n")).await;
            assert!(out.is_empty());
            let error = result.err().unwrap().to_string();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[tokio::test]
    async fn interrupted_sse_with_output_still_requires_completed_event() {
        for content_type in [Some("text/event-stream"), None] {
            let (result, out) = reply(200, content_type, DELTA).await;
            assert_eq!(out, b"JARVIS_NATIVE_OK");
            assert!(
                result
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("before response.completed")
            );
        }
    }
}
