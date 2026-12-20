use crate::error::Error;
use std::{
    ffi::c_void,
    fmt::Write,
    mem::size_of,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, oneshot};
use windows_sys::Win32::{Foundation::ERROR_IO_PENDING, Networking::WinHttp::*};

const HOST: &str = "generativelanguage.googleapis.com";
const PATH: &str = "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const MAX_MESSAGE: usize = 2 * 1024 * 1024;
const CHUNK_SIZE: usize = 8192;

pub(super) type LiveResult<T> = std::result::Result<T, Failure>;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FailureKind {
    Retry,
    Session,
    Quota,
    Fatal,
}

#[derive(Debug)]
pub(super) struct Failure {
    pub(super) kind: FailureKind,
    pub(super) error: Error,
}

impl Failure {
    pub(super) fn retry(message: &'static str) -> Self {
        Self {
            kind: FailureKind::Retry,
            error: Error::Turn(message),
        }
    }

    pub(super) fn status(source: &str, code: u32, status: &str) -> Self {
        let (kind, hint) = match (code, status) {
            (429, _) | (_, "RESOURCE_EXHAUSTED") => (
                FailureKind::Quota,
                "Gemini quota or rate limit reached. Check your AI Studio usage and try again later.",
            ),
            (401 | 403, _) | (_, "UNAUTHENTICATED" | "PERMISSION_DENIED") => (
                FailureKind::Fatal,
                "Check the Gemini API key and project access.",
            ),
            (404, _) | (_, "NOT_FOUND") => (
                FailureKind::Session,
                "Check that the model or session is available.",
            ),
            (400 | 409 | 410 | 412, _)
            | (_, "INVALID_ARGUMENT" | "FAILED_PRECONDITION" | "ABORTED") => (
                FailureKind::Session,
                "Gemini rejected the model configuration or session state.",
            ),
            (408 | 500..=599, _) | (_, "DEADLINE_EXCEEDED" | "INTERNAL" | "UNAVAILABLE") => {
                (FailureKind::Retry, "Check the connection to Gemini.")
            }
            _ => (
                FailureKind::Fatal,
                "Check the Gemini API project and model configuration.",
            ),
        };
        Self {
            kind,
            error: Error::Setup(format!("Gemini {source} ({code}). {hint}")),
        }
    }

    fn network(operation: &'static str, code: u32) -> Self {
        let kind = match code {
            ERROR_WINHTTP_LOGIN_FAILURE
            | ERROR_WINHTTP_SECURE_FAILURE
            | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
            | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
            | ERROR_WINHTTP_SECURE_INVALID_CA
            | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
            | ERROR_WINHTTP_SECURE_INVALID_CERT
            | ERROR_WINHTTP_SECURE_CERT_REVOKED
            | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
            | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE => FailureKind::Fatal,
            _ => FailureKind::Retry,
        };
        Self {
            kind,
            error: Error::Setup(format!(
                "Could not {operation} (WinHTTP error {code}). Check the connection to Gemini."
            )),
        }
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void, operation: &'static str) -> LiveResult<Self> {
        if raw.is_null() {
            Err(last_error(operation))
        } else {
            Ok(Self(raw))
        }
    }

    fn callbacks(&self) -> LiveResult<()> {
        let previous = unsafe {
            WinHttpSetStatusCallback(
                self.0,
                Some(callback),
                WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING
                    | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
                    | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
                    | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
                    | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
                    | WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE,
                0,
            )
        };
        // WinHTTP returns (WINHTTP_STATUS_CALLBACK)-1 on failure.
        if previous.is_some_and(|function| function as usize == usize::MAX) {
            return Err(last_error("set the WinHTTP callback"));
        }
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Async WinHTTP allows pending operations to be cancelled on close.
        // WinHTTP owns a reference to the callback context until HANDLE_CLOSING.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct ReadChunk {
    bytes: Vec<u8>,
    kind: WINHTTP_WEB_SOCKET_BUFFER_TYPE,
}

struct Operation<T> {
    buffer: Vec<u8>,
    completion: oneshot::Sender<Result<T, u32>>,
}

#[derive(Default)]
struct Pending {
    read: Option<Operation<ReadChunk>>,
    write: Option<Operation<()>>,
}

enum Callbacks {
    Upgrade(mpsc::UnboundedSender<Result<u32, u32>>),
    WebSocket(Mutex<Pending>),
}

unsafe extern "system" fn callback(
    _handle: *mut c_void,
    context: usize,
    status: u32,
    info: *mut c_void,
    info_len: u32,
) {
    if context == 0 {
        return;
    }
    let pointer = context as *const Callbacks;
    // HANDLE_CLOSING is the final callback and cannot overlap another callback for this handle.
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        drop(unsafe { Arc::from_raw(pointer) });
        return;
    }
    match unsafe { &*pointer } {
        Callbacks::Upgrade(events) => {
            let notice = if status == WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
                && info_len as usize >= size_of::<WINHTTP_ASYNC_RESULT>()
                && !info.is_null()
            {
                Err(unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError })
            } else {
                Ok(status)
            };
            let _ = events.send(notice);
        }
        Callbacks::WebSocket(pending) => {
            let Ok(mut pending) = pending.lock() else {
                return;
            };
            match status {
                WINHTTP_CALLBACK_STATUS_READ_COMPLETE
                    if info_len as usize >= size_of::<WINHTTP_WEB_SOCKET_STATUS>()
                        && !info.is_null() =>
                {
                    if let Some(mut read) = pending.read.take() {
                        let received = unsafe { &*info.cast::<WINHTTP_WEB_SOCKET_STATUS>() };
                        let count = received.dwBytesTransferred as usize;
                        let result = if count <= read.buffer.len() {
                            read.buffer.truncate(count);
                            Ok(ReadChunk {
                                bytes: read.buffer,
                                kind: received.eBufferType,
                            })
                        } else {
                            Err(ERROR_WINHTTP_INVALID_SERVER_RESPONSE)
                        };
                        let _ = read.completion.send(result);
                    }
                }
                WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE => {
                    if let Some(write) = pending.write.take() {
                        let _ = write.completion.send(Ok(()));
                    }
                }
                WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
                    if info_len as usize >= size_of::<WINHTTP_WEB_SOCKET_ASYNC_RESULT>()
                        && !info.is_null() =>
                {
                    let failure = unsafe { &*info.cast::<WINHTTP_WEB_SOCKET_ASYNC_RESULT>() };
                    match failure.Operation {
                        WINHTTP_WEB_SOCKET_RECEIVE_OPERATION => {
                            if let Some(read) = pending.read.take() {
                                let _ = read.completion.send(Err(failure.AsyncResult.dwError));
                            }
                        }
                        WINHTTP_WEB_SOCKET_SEND_OPERATION => {
                            if let Some(write) = pending.write.take() {
                                let _ = write.completion.send(Err(failure.AsyncResult.dwError));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) struct Socket {
    websocket: Handle,
    callbacks: Arc<Callbacks>,
    _connection: Handle,
    _session: Handle,
}

impl Socket {
    pub(super) async fn connect(key: &str) -> LiveResult<Self> {
        let key = query_key(key).map_err(|error| Failure {
            kind: FailureKind::Fatal,
            error,
        })?;
        Self::upgrade(
            HOST,
            443,
            &format!("{PATH}?key={key}"),
            WINHTTP_FLAG_SECURE,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        )
        .await
    }

    async fn upgrade(
        host: &str,
        port: u16,
        target: &str,
        flags: u32,
        proxy: u32,
    ) -> LiveResult<Self> {
        let agent = wide("Jarvis Voice");
        let host = wide(host);
        let method = wide("GET");
        let target = wide(target);
        let (notices, mut events) = mpsc::unbounded_channel();
        let request_callbacks = Arc::new(Callbacks::Upgrade(notices));
        // Windows performs certificate verification. Redirects are disabled before the key is sent.
        let session = Handle::new(
            unsafe { WinHttpOpen(agent.as_ptr(), proxy, null(), null(), WINHTTP_FLAG_ASYNC) },
            "open session",
        )?;
        if unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000) } == 0 {
            return Err(last_error("set network timeouts"));
        }
        let connection = Handle::new(
            unsafe { WinHttpConnect(session.0, host.as_ptr(), port, 0) },
            "connect to Gemini",
        )?;
        let request = Handle::new(
            unsafe {
                WinHttpOpenRequest(
                    connection.0,
                    method.as_ptr(),
                    target.as_ptr(),
                    null(),
                    null(),
                    null(),
                    flags,
                )
            },
            "open WebSocket request",
        )?;
        request.callbacks()?;
        let redirects = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        if unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw const redirects).cast(),
                size_of::<u32>() as u32,
            ) == 0
                || WinHttpSetOption(request.0, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0) == 0
        } {
            return Err(last_error("configure Gemini WebSocket upgrade"));
        }
        let context = Arc::into_raw(request_callbacks) as usize;
        if unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_CONTEXT_VALUE,
                (&raw const context).cast(),
                size_of::<usize>() as u32,
            )
        } == 0
        {
            let error = last_error("set Gemini WebSocket request context");
            drop(unsafe { Arc::from_raw(context as *const Callbacks) });
            return Err(error);
        }
        if unsafe { WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, context) } == 0 {
            let error = last_code();
            start_operation(error, "send Gemini WebSocket upgrade")?;
        }
        wait_for(&mut events, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE).await?;
        if unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0 {
            start_operation(last_code(), "receive Gemini WebSocket upgrade")?;
        }
        wait_for(&mut events, WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE).await?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        if unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut size,
                null_mut(),
            )
        } == 0
        {
            return Err(last_error("read Gemini HTTP status"));
        }
        if status != 101 {
            return Err(Failure::status(
                "refused the WebSocket upgrade with HTTP status",
                status,
                "",
            ));
        }
        let callbacks = Arc::new(Callbacks::WebSocket(Mutex::new(Pending::default())));
        let context = Arc::into_raw(Arc::clone(&callbacks));
        // The upgraded handle inherits the request's callback with its own context.
        let websocket = match Handle::new(
            unsafe { WinHttpWebSocketCompleteUpgrade(request.0, context as usize) },
            "complete Gemini WebSocket upgrade",
        ) {
            Ok(handle) => handle,
            Err(error) => {
                drop(unsafe { Arc::from_raw(context) });
                return Err(error);
            }
        };
        websocket.callbacks()?;
        Ok(Self {
            websocket,
            callbacks,
            _connection: connection,
            _session: session,
        })
    }

    fn pending(&self) -> &Mutex<Pending> {
        let Callbacks::WebSocket(pending) = self.callbacks.as_ref() else {
            unreachable!()
        };
        pending
    }

    pub(super) async fn send(&self, message: String) -> LiveResult<()> {
        let (completion, result) = oneshot::channel();
        let buffer = message.into_bytes();
        let (bytes, len) = (buffer.as_ptr(), buffer.len() as u32);
        self.pending().lock().unwrap().write = Some(Operation { buffer, completion });
        // The context retains the allocation until native completion, even if this future is dropped.
        let code = unsafe {
            WinHttpWebSocketSend(
                self.websocket.0,
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                bytes.cast(),
                len,
            )
        };
        start_operation(code, "send Gemini message")?;
        wait_operation(result, "send Gemini message").await
    }

    pub(super) async fn receive(&self) -> LiveResult<Vec<u8>> {
        let mut body = Vec::new();
        loop {
            let (completion, result) = oneshot::channel();
            let mut buffer = vec![0; CHUNK_SIZE];
            let bytes = buffer.as_mut_ptr();
            self.pending().lock().unwrap().read = Some(Operation { buffer, completion });
            let mut received = 0;
            let mut kind = 0;
            // In async mode the result arrives through the callback, not these output parameters.
            let code = unsafe {
                WinHttpWebSocketReceive(
                    self.websocket.0,
                    bytes.cast(),
                    CHUNK_SIZE as u32,
                    &mut received,
                    &mut kind,
                )
            };
            start_operation(code, "receive Gemini message")?;
            let ReadChunk { bytes, kind } =
                wait_operation(result, "receive Gemini message").await?;
            if body.len() + bytes.len() > MAX_MESSAGE {
                return Err(Failure::retry(
                    "Gemini sent an oversized WebSocket message.",
                ));
            }
            match kind {
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE
                | WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE => {
                    body.extend(bytes);
                    return Ok(body);
                }
                WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE
                | WINHTTP_WEB_SOCKET_BINARY_FRAGMENT_BUFFER_TYPE => body.extend(bytes),
                WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE => return Err(self.closed()),
                _ => {
                    return Err(Failure::retry(
                        "Gemini sent an unsupported WebSocket frame.",
                    ));
                }
            }
        }
    }

    fn closed(&self) -> Failure {
        let mut status = 0u16;
        let mut consumed = 0u32;
        let mut reason = [0u8; 123];
        let result = unsafe {
            WinHttpWebSocketQueryCloseStatus(
                self.websocket.0,
                &mut status,
                reason.as_mut_ptr().cast(),
                reason.len() as u32,
                &mut consumed,
            )
        };
        if result != 0 {
            return Failure::retry("Gemini ended the WebSocket session.");
        }
        close_failure(
            status,
            &String::from_utf8_lossy(&reason[..(consumed as usize).min(reason.len())]),
        )
    }
}

fn close_failure(status: u16, reason: &str) -> Failure {
    // Inspect only to classify; never display the provider's free-form reason.
    let reason = reason.to_ascii_lowercase();
    let (kind, hint) = if [
        "quota",
        "rate limit",
        "resource_exhausted",
        "resource exhausted",
        "too many requests",
        "429",
    ]
    .iter()
    .any(|term| reason.contains(term))
    {
        (
            FailureKind::Quota,
            "Gemini quota or rate limit reached. Check your AI Studio usage and try again later.",
        )
    } else if [
        "api key",
        "api_key",
        "authentication",
        "unauthenticated",
        "permission denied",
    ]
    .iter()
    .any(|term| reason.contains(term))
    {
        (
            FailureKind::Fatal,
            "Check the Gemini API key and project access.",
        )
    } else if matches!(status, 1002 | 1003 | 1007 | 1008 | 1009) {
        (
            FailureKind::Session,
            "Check model access and session configuration if this continues.",
        )
    } else {
        (FailureKind::Retry, "The connection ended.")
    };
    Failure {
        kind,
        error: Error::Setup(format!("Gemini closed the WebSocket ({status}). {hint}")),
    }
}

async fn wait_for(
    events: &mut mpsc::UnboundedReceiver<Result<u32, u32>>,
    expected: u32,
) -> LiveResult<()> {
    match events.recv().await {
        Some(Ok(status)) if status == expected => Ok(()),
        Some(Err(code)) => Err(Failure::network("complete Gemini WebSocket upgrade", code)),
        _ => Err(Failure::retry(
            "WinHTTP did not complete the Gemini WebSocket upgrade.",
        )),
    }
}

async fn wait_operation<T>(
    result: oneshot::Receiver<Result<T, u32>>,
    operation: &'static str,
) -> LiveResult<T> {
    result
        .await
        .map_err(|_| Failure::retry("WinHTTP closed a pending Gemini operation."))?
        .map_err(|code| Failure::network(operation, code))
}

fn start_operation(code: u32, operation: &'static str) -> LiveResult<()> {
    match code {
        0 | ERROR_IO_PENDING => Ok(()),
        _ => Err(Failure::network(operation, code)),
    }
}

fn last_code() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or_default() as u32
}

fn last_error(operation: &'static str) -> Failure {
    Failure::network(operation, last_code())
}

fn query_key(raw: &str) -> crate::error::Result<String> {
    let key = raw.trim();
    if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Error::Setup(
            "Copy only the API key value from Google AI Studio. The value contains whitespace or non-ASCII characters.".into(),
        ));
    }
    let mut encoded = String::with_capacity(key.len());
    for byte in key.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    Ok(encoded)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write as _},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    use windows_sys::Win32::Security::Cryptography::{CALG_SHA1, CryptHashCertificate};

    #[test]
    fn trims_pasted_keys_and_escapes_query_delimiters() {
        assert!(query_key("  sample-KEY_ /\r\n").is_err());
        assert_eq!(
            query_key("  sample.KEY-_+&=\r\n").unwrap(),
            "sample.KEY-_%2B%26%3D"
        );
    }

    #[test]
    fn classifies_quota_and_session_failures_without_printing_close_reason() {
        let quota = close_failure(1008, "Quota exceeded for private-project");
        assert_eq!(quota.kind, FailureKind::Quota);
        assert!(!quota.error.to_string().contains("private-project"));
        assert_eq!(
            close_failure(1008, "session expired").kind,
            FailureKind::Session
        );
        assert_eq!(close_failure(1011, "disconnected").kind, FailureKind::Retry);
        assert_eq!(Failure::status("error", 403, "").kind, FailureKind::Fatal);
    }

    #[tokio::test]
    #[ignore = "requires Windows permission for loopback TCP connections"]
    async fn loopback_sends_while_receiving_and_releases_a_pending_read_on_drop() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut peer = upgrade_peer(stream);
            let mut frame = [0; 8];
            peer.read_exact(&mut frame).unwrap();
            assert_eq!(frame[..2], [0x81, 0x82]);
            assert_eq!([frame[6] ^ frame[2], frame[7] ^ frame[3]], *b"hi");
            // Two WebSocket fragments and a final message, with no per-message reconnection.
            peer.get_mut()
                .write_all(b"\x01\x03one\x80\x03two\x81\x05three")
                .unwrap();
            let mut tail = [0; 32];
            match peer.read(&mut tail) {
                Ok(0) => {}
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
                result => {
                    panic!("expected the dropped socket to close the connection, got {result:?}")
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(6), async {
            let socket = Socket::upgrade("127.0.0.1", port, "/", 0, WINHTTP_ACCESS_TYPE_NO_PROXY)
                .await
                .unwrap();
            let (received, sent) = tokio::join!(socket.receive(), socket.send("hi".into()));
            sent.unwrap();
            assert_eq!(received.unwrap(), b"onetwo");
            assert_eq!(socket.receive().await.unwrap(), b"three");
            let context = Arc::downgrade(&socket.callbacks);
            let mut pending = Box::pin(socket.receive());
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(pending.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            drop(pending);
            drop(socket);
            while context.strong_count() != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("WinHTTP upgrade, transfer and shutdown must finish promptly");
        peer.join().unwrap();
    }

    #[test]
    fn callback_releases_pending_buffers_only_after_native_completion_or_close() {
        let (read_done, mut read) = oneshot::channel();
        let (write_done, mut write) = oneshot::channel();
        let callbacks = Arc::new(Callbacks::WebSocket(Mutex::new(Pending {
            read: Some(Operation {
                buffer: b"data-unused".to_vec(),
                completion: read_done,
            }),
            write: Some(Operation {
                buffer: b"outbound".to_vec(),
                completion: write_done,
            }),
        })));
        let weak = Arc::downgrade(&callbacks);
        let context = Arc::into_raw(callbacks) as usize;
        let mut received = WINHTTP_WEB_SOCKET_STATUS {
            dwBytesTransferred: 4,
            eBufferType: WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
        };
        unsafe {
            callback(
                null_mut(),
                context,
                WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
                (&raw mut received).cast(),
                size_of::<WINHTTP_WEB_SOCKET_STATUS>() as u32,
            );
        }
        assert_eq!(read.try_recv().unwrap().unwrap().bytes, b"data");
        assert!(matches!(
            write.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert_eq!(weak.strong_count(), 1);
        unsafe {
            callback(
                null_mut(),
                context,
                WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING,
                null_mut(),
                0,
            );
        }
        assert_eq!(weak.strong_count(), 0);
        assert!(matches!(
            write.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
    }

    fn upgrade_peer(stream: TcpStream) -> BufReader<TcpStream> {
        stream
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let mut peer = BufReader::new(stream);
        let mut nonce = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(peer.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("sec-websocket-key")
            {
                nonce = value.trim().to_owned();
            }
        }
        assert!(!nonce.is_empty());
        nonce.push_str("258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let mut digest = [0; 20];
        let mut size = digest.len() as u32;
        assert_ne!(
            unsafe {
                CryptHashCertificate(
                    0,
                    CALG_SHA1,
                    0,
                    nonce.as_ptr(),
                    nonce.len() as u32,
                    digest.as_mut_ptr(),
                    &mut size,
                )
            },
            0
        );
        let accept = super::super::gemini::encode(&digest).unwrap();
        write!(peer.get_mut(),
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        ).unwrap();
        peer
    }
}
