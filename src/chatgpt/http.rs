use super::fail;
use crate::error::Result;
use std::{
    ffi::c_void,
    fmt,
    mem::size_of,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, GetLastError},
    Networking::WinHttp::*,
};

pub(super) const ISSUER: &str = "https://auth.openai.com";
pub(super) const RESOURCE: &str = "https://api.openai.com/v1";
pub(super) const REVOKE_URL: &str = "https://auth.openai.com/api/accounts/oauth/revoke";
pub(super) const JWKS_URL: &str = "https://auth.openai.com/.well-known/jwks.json";

pub(crate) enum Endpoint {
    Discovery,
    Keys,
    Token,
    Revoke,
    Models,
    Responses,
    Google(crate::google::Endpoint),
    #[cfg(feature = "desktop")]
    GeminiVideo,
}

impl Endpoint {
    fn location(&self) -> (&'static str, &str) {
        match self {
            Self::Discovery => ("auth.openai.com", "/.well-known/openid-configuration"),
            Self::Keys => ("auth.openai.com", "/.well-known/jwks.json"),
            Self::Token => ("auth.openai.com", "/api/accounts/oauth/token"),
            Self::Revoke => ("auth.openai.com", "/api/accounts/oauth/revoke"),
            Self::Models => ("api.openai.com", "/v1/models"),
            Self::Responses => ("api.openai.com", "/v1/responses"),
            Self::Google(endpoint) => endpoint.location(),
            #[cfg(feature = "desktop")]
            Self::GeminiVideo => ("generativelanguage.googleapis.com", "/v1beta/interactions"),
        }
    }
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void, stage: &'static str) -> Result<Self> {
        if raw.is_null() {
            return Err(native_error(stage, last_code()));
        }
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Context {
    events: mpsc::Sender<std::result::Result<(u32, u32), u32>>,
    data: Mutex<Vec<u8>>,
    // Native code may retain these buffers after sending starts.
    body: Vec<u8>,
    headers: Vec<u16>,
}

impl Drop for Context {
    fn drop(&mut self) {
        self.body.fill(0);
        self.headers.fill(0);
    }
}

unsafe extern "system" fn callback(
    _request: *mut c_void,
    context: usize,
    status: u32,
    info: *mut c_void,
    size: u32,
) {
    if context == 0 {
        return;
    }
    let pointer = context as *const Context;
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // WinHTTP guarantees this is the final callback for the request.
        drop(unsafe { Arc::from_raw(pointer) });
        return;
    }
    let result = if status == WINHTTP_CALLBACK_STATUS_REQUEST_ERROR {
        let code = if !info.is_null() && size as usize >= size_of::<WINHTTP_ASYNC_RESULT>() {
            unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError }
        } else {
            ERROR_WINHTTP_INVALID_SERVER_RESPONSE
        };
        Err(code)
    } else if status == WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE {
        if info.is_null() || size as usize != size_of::<u32>() {
            Err(ERROR_WINHTTP_INVALID_SERVER_RESPONSE)
        } else {
            Ok((status, unsafe { info.cast::<u32>().read_unaligned() }))
        }
    } else {
        Ok((status, size))
    };
    let _ = unsafe { &*pointer }.events.try_send(result);
}

pub(crate) struct Response {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    context: Arc<Context>,
    events: mpsc::Receiver<std::result::Result<(u32, u32), u32>>,
    eof: bool,
    pub status: u32,
    pub request_id: Option<String>,
}

pub(crate) async fn request(
    endpoint: Endpoint,
    bearer: Option<&str>,
    body: Vec<u8>,
) -> Result<Response> {
    let (host, path) = endpoint.location();
    request_at(
        &endpoint,
        bearer,
        body,
        host,
        path,
        443,
        WINHTTP_FLAG_SECURE,
    )
    .await
}

async fn request_at(
    endpoint: &Endpoint,
    bearer: Option<&str>,
    body: Vec<u8>,
    host: &str,
    path: &str,
    port: u16,
    flags: u32,
) -> Result<Response> {
    use crate::google::Endpoint as Google;
    use crate::google::Method;
    let write = match endpoint {
        Endpoint::Google(Google::GmailWrite(method, _) | Google::EventWrite(method, _, _)) => {
            Some(*method)
        }
        _ => None,
    };
    #[cfg(feature = "desktop")]
    let video = matches!(endpoint, Endpoint::GeminiVideo);
    #[cfg(not(feature = "desktop"))]
    let video = false;
    let post = video
        || matches!(
            endpoint,
            Endpoint::Token
                | Endpoint::Revoke
                | Endpoint::Responses
                | Endpoint::Google(Google::Token | Google::Revoke | Google::FreeBusy)
        );
    let content_type = if video
        || write.is_some()
        || matches!(
            endpoint,
            Endpoint::Responses | Endpoint::Google(Google::FreeBusy)
        ) {
        "application/json"
    } else {
        "application/x-www-form-urlencoded"
    };
    let accept = if matches!(endpoint, Endpoint::Responses) {
        "text/event-stream"
    } else {
        "application/json"
    };
    let mut headers = format!("Accept: {accept}\r\nCache-Control: no-store\r\n");
    if let Endpoint::Google(Google::EventWrite(_, _, Some(tag))) = endpoint {
        if tag.len() > 256
            || !tag.starts_with('"')
            || !tag.ends_with('"')
            || !tag.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err(fail("Invalid Calendar version."));
        }
        headers.push_str(&format!("If-Match: {tag}\r\n"));
    }
    if post || write.is_some() {
        headers.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    if video {
        let key = bearer
            .filter(|k| !k.is_empty() && k.len() <= 512 && k.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or_else(|| fail("Invalid Gemini credential."))?;
        headers.push_str("x-goog-api-key: ");
        headers.push_str(key);
        headers.push_str("\r\n");
    } else if let Some(token) = bearer {
        if !matches!(
            endpoint,
            Endpoint::Models
                | Endpoint::Responses
                | Endpoint::Google(
                    Google::UserInfo
                        | Google::Gmail(_)
                        | Google::Events(_)
                        | Google::FreeBusy
                        | Google::GmailWrite(..)
                        | Google::EventWrite(..)
                )
        ) || !valid_bearer(token)
        {
            return Err(fail("Invalid ChatGPT bearer credential. Sign in again."));
        }
        headers.push_str("Authorization: Bearer ");
        headers.push_str(token);
        headers.push_str("\r\n");
    }

    let (tx, events) = mpsc::channel(4);
    let context = Arc::new(Context {
        events: tx,
        data: Mutex::new(vec![0; 16 * 1024]),
        body,
        headers: wide(&headers),
    });
    if video {
        headers.into_bytes().fill(0);
    }
    let session = Handle::new(
        unsafe {
            WinHttpOpen(
                windows_sys::core::w!("J.A.R.V.I.S. ChatGPT"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                WINHTTP_FLAG_ASYNC,
            )
        },
        "open the HTTPS session",
    )?;
    // WinHTTP uses the Windows TLS trust store. No certificate overrides are installed.
    check(
        unsafe {
            WinHttpSetTimeouts(
                session.0,
                10_000,
                10_000,
                if video { 60_000 } else { 15_000 },
                if video { 120_000 } else { 30_000 },
            )
        },
        "set HTTPS timeouts",
    )?;
    let connection = Handle::new(
        unsafe { WinHttpConnect(session.0, wide(host).as_ptr(), port, 0) },
        "connect to the HTTPS provider",
    )?;
    let method = match write {
        Some(Method::Delete) => windows_sys::core::w!("DELETE"),
        Some(Method::Patch) => windows_sys::core::w!("PATCH"),
        Some(Method::Put) => windows_sys::core::w!("PUT"),
        _ if post || write.is_some() => windows_sys::core::w!("POST"),
        _ => windows_sys::core::w!("GET"),
    };
    let request = Handle::new(
        unsafe {
            WinHttpOpenRequest(
                connection.0,
                method,
                wide(path).as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        },
        "open the HTTPS request",
    )?;
    let mut response = Response {
        request,
        _connection: connection,
        _session: session,
        context,
        events,
        eof: false,
        status: 0,
        request_id: None,
    };
    let handle = response.request.0;
    let redirects = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let disabled = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
    check(
        unsafe {
            WinHttpSetOption(
                handle,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw const redirects).cast(),
                size_of::<u32>() as u32,
            )
        },
        "disable HTTPS redirects",
    )?;
    check(
        unsafe {
            WinHttpSetOption(
                handle,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disabled).cast(),
                size_of::<u32>() as u32,
            )
        },
        "disable implicit HTTP authentication and cookies",
    )?;
    let previous = unsafe {
        WinHttpSetStatusCallback(
            handle,
            Some(callback),
            WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING
                | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
                | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
                | WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE
                | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
                | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,
            0,
        )
    };
    if previous.is_some_and(|previous| previous as usize == usize::MAX) {
        return Err(native_error("register HTTPS callbacks", last_code()));
    }
    let pointer = Arc::into_raw(Arc::clone(&response.context));
    let context_value = pointer as usize;
    if unsafe {
        WinHttpSetOption(
            handle,
            WINHTTP_OPTION_CONTEXT_VALUE,
            (&raw const context_value).cast(),
            size_of::<usize>() as u32,
        )
    } == 0
    {
        let code = last_code();
        drop(unsafe { Arc::from_raw(pointer) });
        return Err(native_error("configure the HTTPS request", code));
    }
    let body = &response.context.body;
    let body_pointer = if body.is_empty() {
        null()
    } else {
        body.as_ptr().cast()
    };
    started(
        unsafe {
            WinHttpSendRequest(
                handle,
                response.context.headers.as_ptr(),
                u32::MAX,
                body_pointer,
                body.len() as u32,
                body.len() as u32,
                context_value,
            )
        },
        "send to OpenAI",
    )?;
    response
        .wait(
            WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
            "send to OpenAI",
        )
        .await?;
    started(
        unsafe { WinHttpReceiveResponse(handle, null_mut()) },
        "receive OpenAI response headers",
    )?;
    response
        .wait(
            WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE,
            "receive OpenAI response headers",
        )
        .await?;
    let mut size = size_of::<u32>() as u32;
    check(
        unsafe {
            WinHttpQueryHeaders(
                handle,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut response.status).cast(),
                &mut size,
                null_mut(),
            )
        },
        "read the OpenAI HTTP status",
    )?;
    response.request_id = response
        .header(WINHTTP_QUERY_CUSTOM, windows_sys::core::w!("x-request-id"))
        .ok()
        .flatten()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        });
    Ok(response)
}

impl Response {
    async fn wait(&mut self, stage: u32, label: &'static str) -> Result<u32> {
        match self.events.recv().await {
            Some(Ok((notice, size))) if notice == stage => Ok(size),
            Some(Err(code)) => Err(native_error(label, code)),
            _ => Err(fail(
                "Windows closed an OpenAI HTTPS operation before completion.",
            )),
        }
    }

    fn header(&self, query: u32, name: *const u16) -> TextHeader {
        query_header(self.request.0, query, name)
    }

    pub(super) fn content_type(&self) -> TextHeader {
        self.header(WINHTTP_QUERY_CONTENT_TYPE, null())
    }

    pub async fn chunk(&mut self) -> Result<Vec<u8>> {
        self.chunk_up_to(usize::MAX).await
    }

    pub async fn chunk_up_to(&mut self, limit: usize) -> Result<Vec<u8>> {
        if self.eof || limit == 0 {
            return Ok(Vec::new());
        }
        // Ask WinHTTP for readable bytes so a small SSE event is delivered before the next event.
        started(
            unsafe { WinHttpQueryDataAvailable(self.request.0, null_mut()) },
            "wait for OpenAI response data",
        )?;
        let available = self
            .wait(
                WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE,
                "wait for OpenAI response data",
            )
            .await?;
        // A read completion of zero bytes is the authoritative EOF signal.
        self.read_chunk(limit.min(available.max(1) as usize)).await
    }

    async fn read_chunk(&mut self, limit: usize) -> Result<Vec<u8>> {
        if self.eof || limit == 0 {
            return Ok(Vec::new());
        }
        let (buf, len) = {
            let mut guard = self.context.data.lock().unwrap();
            (guard.as_mut_ptr(), guard.len().min(limit) as u32)
        };
        // The request retains the buffer even when this future is cancelled. Only one read is active.
        started(
            unsafe { WinHttpReadData(self.request.0, buf.cast(), len, null_mut()) },
            "stream the OpenAI response",
        )?;
        let size = self
            .wait(
                WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
                "stream the OpenAI response",
            )
            .await?;
        if size > len {
            return Err(fail("Windows returned an invalid HTTPS read length."));
        }
        self.eof = size == 0;
        Ok(self.context.data.lock().unwrap()[..size as usize].to_vec())
    }

    pub async fn bytes(&mut self, limit: usize) -> Result<Vec<u8>> {
        self.bytes_with_prefix(limit, Vec::new()).await
    }

    pub async fn bytes_with_prefix(
        &mut self,
        limit: usize,
        mut result: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let expected = self
            .header(WINHTTP_QUERY_CONTENT_LENGTH, null())
            .ok()
            .flatten()
            .and_then(|s| s.parse::<usize>().ok());
        if result.len() > limit || expected.is_some_and(|length| length > limit) {
            return Err(fail("OpenAI response exceeded the local size limit."));
        }
        loop {
            let chunk = self.read_chunk(usize::MAX).await?;
            if chunk.is_empty() {
                if expected.is_some_and(|length| length != result.len()) {
                    return Err(fail(
                        "The OpenAI HTTPS response ended before its advertised length.",
                    ));
                }
                return Ok(result);
            }
            if result.len() + chunk.len() > limit {
                return Err(fail("OpenAI response exceeded the local size limit."));
            }
            result.extend(chunk);
        }
    }
}

pub(super) type TextHeader = std::result::Result<Option<String>, HeaderError>;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HeaderError {
    Windows(u32),
    TooLarge,
    InvalidLength,
    InvalidUtf16,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows(code) => write!(f, "WinHTTP error {code}"),
            Self::TooLarge => f.write_str("header exceeds the local size limit"),
            Self::InvalidLength => f.write_str("WinHTTP returned an invalid UTF-16 byte length"),
            Self::InvalidUtf16 => f.write_str("WinHTTP returned invalid UTF-16"),
        }
    }
}

fn query_header(handle: *mut c_void, query: u32, name: *const u16) -> TextHeader {
    const MAX_HEADER_BYTES: u32 = 8192;
    let read = |buffer: &mut [u16], bytes: &mut u32| {
        // A null index always requests the first occurrence. The request has received its headers.
        let ok = unsafe {
            WinHttpQueryHeaders(
                handle,
                query,
                name,
                buffer.as_mut_ptr().cast(),
                bytes,
                null_mut(),
            )
        };
        if ok == 0 { Err(last_code()) } else { Ok(()) }
    };
    let mut short = [0u16; 256];
    let mut bytes = size_of_val(&short) as u32;
    match read(&mut short, &mut bytes) {
        Ok(()) => decode_header(&short, bytes).map(Some),
        Err(ERROR_WINHTTP_HEADER_NOT_FOUND) => Ok(None),
        Err(ERROR_INSUFFICIENT_BUFFER) => {
            // Required size includes the UTF-16 terminator. Success excludes it.
            if bytes > MAX_HEADER_BYTES {
                return Err(HeaderError::TooLarge);
            }
            if bytes <= size_of_val(&short) as u32 || !bytes.is_multiple_of(2) {
                return Err(HeaderError::InvalidLength);
            }
            let mut full = vec![0u16; bytes as usize / 2];
            read(&mut full, &mut bytes).map_err(HeaderError::Windows)?;
            decode_header(&full, bytes).map(Some)
        }
        Err(code) => Err(HeaderError::Windows(code)),
    }
}

fn decode_header(buffer: &[u16], bytes: u32) -> std::result::Result<String, HeaderError> {
    let units = bytes as usize / 2;
    if !bytes.is_multiple_of(2) || buffer.get(units) != Some(&0) {
        return Err(HeaderError::InvalidLength);
    }
    String::from_utf16(&buffer[..units]).map_err(|_| HeaderError::InvalidUtf16)
}

pub(super) fn media_type(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or_default().trim()
}

pub(crate) fn valid_bearer(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64 * 1024
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
}

fn check(ok: i32, stage: &'static str) -> Result<()> {
    if ok == 0 {
        return Err(native_error(stage, last_code()));
    }
    Ok(())
}

fn started(ok: i32, stage: &'static str) -> Result<()> {
    if ok == 0 {
        let code = last_code();
        if code != ERROR_IO_PENDING {
            return Err(native_error(stage, code));
        }
    }
    Ok(())
}

fn last_code() -> u32 {
    unsafe { GetLastError() }
}

fn native_error(stage: &str, code: u32) -> crate::error::Error {
    fail(format!("Could not {stage} (Windows HTTPS error {code})."))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
pub(super) async fn responses_fixture(bearer: &str, body: Vec<u8>, port: u16) -> Result<Response> {
    let (host, path) = Endpoint::Responses.location();
    assert_eq!(host, "api.openai.com");
    request_at(
        &Endpoint::Responses,
        Some(bearer),
        body,
        "127.0.0.1",
        path,
        port,
        0,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Ipv4Addr, TcpListener},
        time::Duration,
    };

    #[test]
    fn failed_winhttp_header_query_is_distinct_from_absence() {
        let session = Handle::new(
            unsafe {
                WinHttpOpen(
                    windows_sys::core::w!("Jarvis header fixture"),
                    WINHTTP_ACCESS_TYPE_NO_PROXY,
                    null(),
                    null(),
                    0,
                )
            },
            "open the header fixture",
        )
        .unwrap();
        assert_eq!(
            query_header(session.0, WINHTTP_QUERY_CONTENT_TYPE, null()),
            Err(HeaderError::Windows(ERROR_WINHTTP_INCORRECT_HANDLE_TYPE)),
        );
    }

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn gemini_video_uses_only_the_api_key_header_and_disallows_redirects() {
        let endpoint = Endpoint::GeminiVideo;
        let (host, path) = endpoint.location();
        assert_eq!(
            (host, path),
            ("generativelanguage.googleapis.com", "/v1beta/interactions")
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut read = BufReader::new(socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(read.read_line(&mut headers).unwrap(), 0);
            }
            let headers = headers.to_ascii_lowercase();
            assert!(headers.starts_with("post /v1beta/interactions http/1.1\r\n"));
            assert!(headers.contains("x-goog-api-key: test-only\r\n"));
            assert!(!headers.contains("authorization:"));
            assert!(headers.contains("content-type: application/json"));
            let mut received = [0; 2];
            read.read_exact(&mut received).unwrap();
            assert_eq!(&received, b"{}");
            write!(read.get_mut(),"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{port}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        for bad in [None, Some("bad\r\nHeader: value")] {
            assert!(
                request_at(&endpoint, bad, vec![], "127.0.0.1", path, port, 0)
                    .await
                    .is_err()
            );
        }
        let response = request_at(
            &endpoint,
            Some("test-only"),
            b"{}".to_vec(),
            "127.0.0.1",
            path,
            port,
            0,
        )
        .await
        .unwrap();
        assert_eq!(response.status, 307);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn winhttp_streams_a_mock_response_and_closes_a_truncated_body() {
        const JSON: &[u8] = br#"{"stream":true,"store":false}"#;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for (length, body) in [(12, "data: mock\n\n"), (30, "partial")] {
                let (socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut read = BufReader::new(socket);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    assert_ne!(read.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                assert!(request.starts_with("POST /fixture HTTP/1.1\r\n"));
                assert!(
                    request
                        .to_ascii_lowercase()
                        .contains("authorization: bearer fixture-access")
                );
                let mut received = [0; JSON.len()];
                read.read_exact(&mut received).unwrap();
                assert_eq!(received, JSON);
                write!(read.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nX-Request-Id: req_fixture\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        let result = tokio::time::timeout(Duration::from_secs(8), async {
            let make_request = || {
                request_at(
                    &Endpoint::Responses,
                    Some("fixture-access"),
                    JSON.to_vec(),
                    "127.0.0.1",
                    "/fixture",
                    port,
                    0,
                )
            };
            let mut response = make_request().await.unwrap();
            assert_eq!(response.status, 200);
            assert_eq!(
                response.content_type().unwrap().as_deref(),
                Some("text/event-stream")
            );
            assert_eq!(response.request_id.as_deref(), Some("req_fixture"));
            assert_eq!(response.bytes(1024).await.unwrap(), b"data: mock\n\n");
            let mut dropped = make_request().await.unwrap();
            assert!(dropped.bytes(1024).await.is_err());
        })
        .await;
        assert!(result.is_ok(), "mock WinHTTP exchange timed out");
        server.join().unwrap();
    }
}
