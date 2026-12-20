//! Bounded public HTTPS GETs with a single-origin, IP-pinned CONNECT tunnel.
use super::super::{
    files::looks_sensitive,
    tools::{ToolCancellation, ToolError, ToolResult},
};
use std::{
    ffi::c_void,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{Foundation::GetLastError, Networking::WinHttp::*},
    core::w,
};

const BODY_MAX: usize = 384 * 1024;
const TUNNEL_LIMIT: usize = 1024 * 1024;
const IO_WAIT: Duration = Duration::from_millis(100);
pub(super) const FIXTURE: &str = "fixture.jarvis.invalid";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Url {
    host: String,
    path: String,
}

impl Url {
    pub(super) fn parse(raw: &str) -> ToolResult<Self> {
        let invalid = ToolError::Invalid(
            "Use a public HTTPS URL without credentials, a custom port, or a fragment.",
        );
        let url = raw.strip_prefix("https://").ok_or(invalid)?;
        if raw.len() > 1024
            || !raw.bytes().all(|b| b.is_ascii_graphic())
            || raw.contains(['\\', '#', '"', '<', '>'])
        {
            return Err(invalid);
        }
        let split = url.find(['/', '?']).unwrap_or(url.len());
        let (host, path) = url.split_at(split);
        let host = host.to_ascii_lowercase();
        let labels: Vec<_> = host.split('.').collect();
        if labels.len() < 2
            || host.len() > 253
            || !labels
                .last()
                .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_alphabetic()))
            || labels.iter().any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            || (host != FIXTURE
                && matches!(
                    *labels.last().unwrap(),
                    "localhost" | "local" | "internal" | "home" | "test" | "invalid" | "onion"
                ))
        {
            return Err(invalid);
        }
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        if path.as_bytes().iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && !path
                    .as_bytes()
                    .get(index + 1..index + 3)
                    .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        }) {
            return Err(invalid);
        }
        let decoded = percent_decode(&path).to_ascii_lowercase();
        if decoded.chars().any(char::is_control)
            || decoded
                .split(['/', '?'])
                .any(|part| matches!(part, "." | ".."))
            || decoded.contains('\\')
            || looks_sensitive(&decoded)
            || decoded.split(['?', '&']).skip(1).any(|field| {
                let name = field.split('=').next().unwrap_or_default();
                [
                    "token",
                    "password",
                    "passwd",
                    "secret",
                    "signature",
                    "session",
                    "api_key",
                    "apikey",
                    "auth",
                    "code",
                ]
                .iter()
                .any(|term| name.contains(term))
            })
        {
            return Err(invalid);
        }
        Ok(Self { host, path })
    }

    pub(super) fn origin(&self) -> String {
        format!("https://{}", self.host)
    }

    pub(super) fn same_origin(&self, other: &Self) -> bool {
        self.host == other.host
    }

    pub(super) fn canonical_alias(&self, other: &Self) -> bool {
        let matches = |www: &str, bare: &str| {
            !bare.starts_with("www.") && www.strip_prefix("www.") == Some(bare)
        };
        self.path == other.path
            && (matches(&self.host, &other.host) || matches(&other.host, &self.host))
    }
    pub(super) fn canonical(&self) -> String {
        format!("{}{}", self.origin(), self.path)
    }
    pub(super) fn fixture(&self) -> bool {
        self.host == FIXTURE
    }
    pub(super) fn sanitized(&self) -> String {
        format!(
            "{}{}",
            self.origin(),
            self.path.split('?').next().unwrap_or("/")
        )
    }

    pub(super) fn research_kind(&self) -> &'static str {
        if self.fixture() {
            "fixture"
        } else if (self.host == "html.duckduckgo.com" && self.path.starts_with("/html"))
            || (self.host == "www.bing.com" && self.path.starts_with("/search"))
        {
            "search_discovery"
        } else {
            "inspected_page"
        }
    }

    pub(super) fn scope(raw: &str) -> ToolResult<String> {
        let page = Self::parse(raw)?;
        if page.path != "/" {
            return Err(ToolError::Invalid(
                "Approve an HTTPS origin without a path or query.",
            ));
        }
        Ok(page.origin())
    }

    pub(super) fn search(provider: &str, query: &str) -> ToolResult<Self> {
        let base = match provider {
            "duckduckgo" => "https://html.duckduckgo.com/html/?q=",
            "bing" => "https://www.bing.com/search?q=",
            _ => {
                return Err(ToolError::Invalid(
                    "Use duckduckgo or bing as the search provider.",
                ));
            }
        };
        if query.trim().is_empty()
            || query.len() > 200
            || query.chars().any(char::is_control)
            || looks_sensitive(query)
        {
            return Err(ToolError::Invalid(
                "Search requires a short, non-sensitive query.",
            ));
        }
        let mut raw = base.to_owned();
        for byte in query.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                raw.push(char::from(byte));
            } else {
                use std::fmt::Write as _;
                let _ = write!(raw, "%{byte:02X}");
            }
        }
        Self::parse(&raw)
    }
}

fn percent_decode(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut raw = path.bytes();
    while let Some(byte) = raw.next() {
        if byte == b'%' {
            let first = char::from(raw.next().unwrap_or_default())
                .to_digit(16)
                .unwrap_or(0);
            let second = char::from(raw.next().unwrap_or_default())
                .to_digit(16)
                .unwrap_or(0);
            bytes.push((first * 16 + second) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(in crate::agent) fn public_parts(raw: &str) -> ToolResult<(String, String)> {
    let url = Url::parse(raw)?;
    if url.fixture() || url.host.ends_with(".arpa") || url.host.ends_with(".example") {
        return Err(ToolError::Invalid("Use a public DNS hostname."));
    }
    Ok((url.host, url.path))
}

fn public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(matches!(a, 0 | 10 | 127 | 224..=255)
        || a == 100 && (64..=127).contains(&b)
        || a == 169 && b == 254
        || a == 172 && (16..=31).contains(&b)
        || a == 192 && (b == 168 || b == 0 && matches!(c, 0 | 2) || b == 88 && c == 99)
        || a == 198 && (matches!(b, 18 | 19) || b == 51 && c == 100)
        || a == 203 && b == 0 && c == 113)
}

fn resolve(
    host: String,
    port: u16,
    strict: bool,
    cancel: &ToolCancellation,
) -> ToolResult<SocketAddr> {
    // A delayed system resolver can outlive the call, but it cannot connect or
    // admit another resolver until it finishes.
    static RESOLVING: AtomicBool = AtomicBool::new(false);
    cancel.check()?;
    if RESOLVING.swap(true, Ordering::AcqRel) {
        return Err(ToolError::Timeout);
    }
    let resolver_cancel = cancel.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("jarvis-web-dns".into())
        .spawn(move || {
            let result = resolver_cancel.check().and_then(|()| {
                (host.as_str(), port)
                    .to_socket_addrs()
                    .map(|addresses| addresses.collect::<Vec<_>>())
                    .map_err(|_| ToolError::BrowserNetwork)
            });
            RESOLVING.store(false, Ordering::Release);
            let _ = tx.send(result);
        })
        .is_err()
    {
        RESOLVING.store(false, Ordering::Release);
        return Err(ToolError::Io);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    let addresses = loop {
        cancel.check()?;
        if Instant::now() >= deadline {
            return Err(ToolError::Timeout);
        }
        match rx.recv_timeout(IO_WAIT) {
            Ok(addresses) => break addresses?,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(ToolError::BrowserNetwork);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    checked_address(&addresses, strict)
}

fn checked_address(addresses: &[SocketAddr], strict: bool) -> ToolResult<SocketAddr> {
    let denied = if strict {
        ToolError::UnsafeWebDestination
    } else {
        ToolError::Denied
    };
    if addresses.iter().any(|address| match address.ip() {
        IpAddr::V4(ip) => !public(ip),
        IpAddr::V6(ip) => {
            // Only global unicast DNS answers can accompany an eligible IPv4 address.
            let [a, b, ..] = ip.segments();
            strict
                && (a & 0xe000 != 0x2000
                    || a == 0x2002
                    || a == 0x2001 && (b < 0x0200 || b == 0x0db8)
                    || a == 0x3fff)
        }
    }) {
        return Err(denied);
    }
    addresses
        .iter()
        .copied()
        .find(SocketAddr::is_ipv4)
        .ok_or(denied)
}

fn relay(mut read: TcpStream, mut write: TcpStream, stop: &AtomicBool, deadline: Instant) {
    let mut buffer = [0u8; 8192];
    let mut total = 0;
    let _ = read.set_read_timeout(Some(IO_WAIT));
    let _ = write.set_write_timeout(Some(IO_WAIT));
    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
        match read.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => {
                total += size;
                if total > TUNNEL_LIMIT || write.write_all(&buffer[..size]).is_err() {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(_) => break,
        }
    }
    let _ = write.shutdown(Shutdown::Write);
}

fn proxy(
    listener: TcpListener,
    address: SocketAddr,
    host: &str,
    stop: &AtomicBool,
    cancel: &ToolCancellation,
) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(7);
    listener.set_nonblocking(true)?;
    let mut client = loop {
        if stop.load(Ordering::Acquire) || cancel.check().is_err() || Instant::now() >= deadline {
            return Ok(());
        }
        match listener.accept() {
            Ok((client, peer)) if peer.ip().is_loopback() => break client,
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(error) => return Err(error),
        }
    };
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(IO_WAIT))?;
    client.set_write_timeout(Some(IO_WAIT))?;
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 4096 || stop.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Ok(());
        }
        let mut byte = [0];
        client.read_exact(&mut byte)?;
        header.push(byte[0]);
    }
    let connect = format!("CONNECT {host}:443 HTTP/1.1\r\n");
    if !header.starts_with(connect.as_bytes())
        || stop.load(Ordering::Acquire)
        || cancel.check().is_err()
    {
        return Ok(());
    }
    let server = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    let client_copy = client.try_clone()?;
    let server_copy = server.try_clone()?;
    std::thread::scope(|scope| {
        scope.spawn(|| relay(client, server_copy, stop, deadline));
        relay(server, client_copy, stop, deadline);
    });
    Ok(())
}

struct Http(*mut c_void);
impl Http {
    fn checked(handle: *mut c_void) -> ToolResult<Self> {
        if handle.is_null() {
            Err(ToolError::BrowserNetwork)
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub(super) enum PageResponse {
    Body(Vec<u8>, &'static str),
    Redirect(Url),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Resource {
    Document,
    Stylesheet,
    Image,
    Font,
    NativePage,
    SearchJson,
}

impl Resource {
    pub(super) fn asset(kind: &str) -> Option<Self> {
        Some(match kind {
            "Stylesheet" => Self::Stylesheet,
            "Image" => Self::Image,
            "Font" => Self::Font,
            _ => return None,
        })
    }

    fn mime(self, content_type: &str) -> ToolResult<&'static str> {
        let mime = content_type.split(';').next().unwrap_or_default().trim();
        Ok(match (self, mime) {
            (Self::Document, "text/html") => "text/html; charset=utf-8",
            (Self::Document, "text/plain") => "text/plain; charset=utf-8",
            (Self::NativePage, "text/html") => "text/html",
            (Self::NativePage, "application/xhtml+xml") => "application/xhtml+xml",
            (Self::NativePage, "text/plain") => "text/plain",
            (Self::SearchJson, "application/json") => "application/json",
            (Self::Stylesheet, "text/css") => "text/css",
            (Self::Image, "image/png") => "image/png",
            (Self::Image, "image/jpeg") => "image/jpeg",
            (Self::Image, "image/gif") => "image/gif",
            (Self::Image, "image/webp") => "image/webp",
            (Self::Image, "image/avif") => "image/avif",
            (Self::Image, "image/svg+xml") => "image/svg+xml",
            (Self::Image, "image/x-icon" | "image/vnd.microsoft.icon") => "image/x-icon",
            (Self::Font, "font/woff" | "application/font-woff") => "font/woff",
            (Self::Font, "font/woff2") => "font/woff2",
            (Self::Font, "font/ttf") => "font/ttf",
            (Self::Font, "font/otf") => "font/otf",
            _ => {
                return Err(ToolError::Unsupported(
                    "Unexpected MIME type for the browser resource.",
                ));
            }
        })
    }
}

pub(super) fn fetch(
    url: &Url,
    resource: Resource,
    cancel: &ToolCancellation,
) -> ToolResult<PageResponse> {
    let address = resolve(url.host.clone(), 443, false, cancel)?;
    let request = Request {
        host: &url.host,
        path: &url.path,
        resource,
        payload: Payload::Get,
    };
    match request.pinned(address, cancel)? {
        Response::Body(body, content_type) => {
            let mime = resource.mime(&content_type)?;
            if resource == Resource::Document {
                std::str::from_utf8(&body)
                    .map_err(|_| ToolError::Unsupported("The webpage is not supported UTF-8."))?;
            }
            Ok(PageResponse::Body(body, mime))
        }
        Response::Redirect(location) => {
            let location = if location.starts_with('/') && !location.starts_with("//") {
                format!("{}{location}", url.origin())
            } else {
                location
            };
            Ok(PageResponse::Redirect(Url::parse(&location)?))
        }
    }
}

pub(in crate::agent) enum Response {
    Body(Vec<u8>, String),
    Redirect(String),
}

const BRAVE_HOST: &str = "api.search.brave.com";
const EXA_HOST: &str = "api.exa.ai";

pub(in crate::agent) fn open_page(
    host: &str,
    path: &str,
    secure: bool,
    cancel: &ToolCancellation,
) -> ToolResult<Response> {
    let port = if secure { 443 } else { 80 };
    let address = resolve(format!("{host}."), port, true, cancel)?;
    Request {
        host,
        path,
        resource: Resource::NativePage,
        payload: Payload::Get,
    }
    .pinned(address, cancel)
}

pub(in crate::agent) fn brave_search(
    query: &str,
    key: &str,
    cancel: &ToolCancellation,
) -> ToolResult<Response> {
    let address = resolve(format!("{BRAVE_HOST}."), 443, true, cancel)?;
    let path = format!("/res/v1/web/search?{query}");
    Request {
        host: BRAVE_HOST,
        path: &path,
        resource: Resource::SearchJson,
        payload: Payload::Brave(key),
    }
    .pinned(address, cancel)
}

pub(in crate::agent) fn exa_search(
    body: &[u8],
    key: &str,
    cancel: &ToolCancellation,
) -> ToolResult<Response> {
    let address = resolve(format!("{EXA_HOST}."), 443, true, cancel)?;
    Request {
        host: EXA_HOST,
        path: "/search",
        resource: Resource::SearchJson,
        payload: Payload::Exa { key, body },
    }
    .pinned(address, cancel)
}

#[derive(Clone, Copy)]
enum Payload<'a> {
    Get,
    Brave(&'a str),
    Exa { key: &'a str, body: &'a [u8] },
}

impl<'a> Payload<'a> {
    fn wire(self, secure: bool, headers: &mut String) -> ToolResult<(&'static str, &'a [u8])> {
        match self {
            Self::Get => Ok(("GET", &[])),
            Self::Brave(key) if secure => {
                headers.push_str(&format!("X-Subscription-Token: {key}\r\n"));
                Ok(("GET", &[]))
            }
            Self::Exa { key, body } if secure => {
                headers.push_str(&format!(
                    "Content-Type: application/json\r\nx-api-key: {key}\r\n"
                ));
                Ok(("POST", body))
            }
            _ => Err(ToolError::DeniedWeb),
        }
    }
}

struct Request<'a> {
    host: &'a str,
    path: &'a str,
    resource: Resource,
    payload: Payload<'a>,
}

impl Request<'_> {
    fn pinned(&self, address: SocketAddr, cancel: &ToolCancellation) -> ToolResult<Response> {
        cancel.check()?;
        if address.port() == 80 {
            return self.send(&address.ip().to_string(), address.port(), None, cancel);
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| ToolError::Io)?;
        let endpoint = wide(&format!(
            "127.0.0.1:{}",
            listener.local_addr().map_err(|_| ToolError::Io)?.port()
        ));
        let stop = Arc::new(AtomicBool::new(false));
        std::thread::scope(|scope| {
            let signal = stop.clone();
            let tunnel = scope.spawn(move || proxy(listener, address, self.host, &signal, cancel));
            let result = self.send(self.host, address.port(), Some(&endpoint), cancel);
            stop.store(true, Ordering::Release);
            if result.is_err()
                && !matches!(result, Err(error) if error.access_lost())
                && let Ok(Err(error)) = tunnel.join()
                && let Some(code) = error.raw_os_error()
            {
                return Err(ToolError::BrowserSocket(code));
            }
            result
        })
    }

    fn send(
        &self,
        connect_host: &str,
        connect_port: u16,
        endpoint: Option<&[u16]>,
        cancel: &ToolCancellation,
    ) -> ToolResult<Response> {
        cancel.check()?;
        let secure = endpoint.is_some();
        let native = matches!(self.resource, Resource::NativePage | Resource::SearchJson);
        let accept = match self.resource {
            Resource::Document => "text/html, text/plain",
            Resource::NativePage => "text/html, application/xhtml+xml, text/plain",
            Resource::SearchJson => "application/json",
            Resource::Stylesheet => "text/css",
            Resource::Image => "image/*",
            Resource::Font => "font/*",
        };
        let mut headers = format!("Accept: {accept}\r\nAccept-Encoding: identity\r\n");
        if !secure {
            headers.push_str(&format!("Host: {}\r\n", self.host));
        }
        let (method, body) = self.payload.wire(secure, &mut headers)?;
        let body_len = u32::try_from(body.len()).map_err(|_| ToolError::BrowserNetwork)?;
        let session = Http::checked(unsafe {
            WinHttpOpen(
                w!("J.A.R.V.I.S. Read-only Research"),
                if secure {
                    WINHTTP_ACCESS_TYPE_NAMED_PROXY
                } else {
                    WINHTTP_ACCESS_TYPE_NO_PROXY
                },
                endpoint.map_or(null(), |value| value.as_ptr()),
                null(),
                0,
            )
        })?;
        let timeout = if native || self.resource == Resource::Document {
            2000
        } else {
            900
        };
        if unsafe { WinHttpSetTimeouts(session.0, 1500, timeout, timeout, timeout) } == 0 {
            return Err(http_error("Could not configure public HTTPS timeouts"));
        }
        let connection = Http::checked(unsafe {
            WinHttpConnect(session.0, wide(connect_host).as_ptr(), connect_port, 0)
        })?;
        let request = Http::checked(unsafe {
            WinHttpOpenRequest(
                connection.0,
                wide(method).as_ptr(),
                wide(self.path).as_ptr(),
                null(),
                null(),
                null(),
                if secure { WINHTTP_FLAG_SECURE } else { 0 },
            )
        })?;
        let set = |option, value: u32| unsafe {
        WinHttpSetOption(request.0, option, (&raw const value).cast(), size_of::<u32>() as u32)
    } != 0;
        if !set(
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        ) || !set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION,
        ) || native
            && (!set(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 16 * 1024)
                || !set(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 4_000))
        {
            return Err(http_error(
                "Could not enforce the public HTTPS request policy",
            ));
        }
        cancel.check()?;
        if unsafe {
            WinHttpSendRequest(
                request.0,
                wide(&headers).as_ptr(),
                u32::MAX,
                if body.is_empty() {
                    null()
                } else {
                    body.as_ptr().cast()
                },
                body_len,
                body_len,
                0,
            )
        } == 0
            || unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0
        {
            return Err(http_error("The approved public request did not complete"));
        }
        cancel.check()?;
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
            return Err(ToolError::BrowserNetwork);
        }
        let header = |key| -> ToolResult<Option<String>> {
            let mut out = [0u16; 8192];
            let mut size = size_of_val(&out) as u32;
            if unsafe {
                WinHttpQueryHeaders(
                    request.0,
                    key,
                    null(),
                    out.as_mut_ptr().cast(),
                    &mut size,
                    null_mut(),
                )
            } == 0
            {
                if unsafe { GetLastError() } == ERROR_WINHTTP_HEADER_NOT_FOUND {
                    Ok(None)
                } else {
                    Err(ToolError::BrowserNetwork)
                }
            } else {
                String::from_utf16(&out[..size as usize / 2])
                    .map(Some)
                    .map_err(|_| ToolError::BrowserNetwork)
            }
        };
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = header(WINHTTP_QUERY_LOCATION)?.ok_or(ToolError::BrowserNetwork)?;
            return Ok(Response::Redirect(location));
        }
        if status != 200 {
            return Err(ToolError::BrowserStatus(status));
        }
        if header(WINHTTP_QUERY_CONTENT_DISPOSITION)?.is_some_and(|value| {
            !value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("inline")
        }) {
            return Err(ToolError::Unsupported("Attachment downloads are disabled."));
        }
        let content_type = header(WINHTTP_QUERY_CONTENT_TYPE)?
            .unwrap_or_default()
            .to_ascii_lowercase();
        self.resource.mime(&content_type)?;
        if native
            && header(WINHTTP_QUERY_CONTENT_ENCODING)?
                .is_some_and(|value| !value.eq_ignore_ascii_case("identity"))
        {
            return Err(ToolError::Unsupported(
                "The server sent an unsupported content encoding.",
            ));
        }
        if native
            && header(WINHTTP_QUERY_CONTENT_LENGTH)?
                .and_then(|value| value.parse::<u64>().ok())
                .is_some_and(|size| size > BODY_MAX as u64)
        {
            return Err(body_limit());
        }
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            cancel.check()?;
            let mut read = 0;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(http_error("The approved public response could not be read"));
            }
            if read == 0 {
                break;
            }
            append_body(&mut bytes, &chunk[..read as usize])?;
        }
        cancel.check()?;
        Ok(Response::Body(bytes, content_type))
    }
}

fn append_body(bytes: &mut Vec<u8>, chunk: &[u8]) -> ToolResult<()> {
    if chunk.len() > BODY_MAX - bytes.len() {
        return Err(body_limit());
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn body_limit() -> ToolError {
    ToolError::Limit("The response exceeds the 384 KiB limit.")
}

fn http_error(operation: &'static str) -> ToolError {
    ToolError::BrowserHttp(operation, unsafe { GetLastError() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_web_pins_only_public_ipv4_from_completely_public_answers() {
        let public = "93.184.216.34:443".parse::<SocketAddr>().unwrap();
        let public_v6 = "[2606:4700::6810:84e5]:443".parse::<SocketAddr>().unwrap();
        assert_eq!(checked_address(&[public_v6, public], true).unwrap(), public);
        assert!(checked_address(&[public_v6], true).is_err());
        for blocked in [
            "127.0.0.1:443",
            "10.0.0.1:443",
            "192.168.0.1:443",
            "172.31.255.1:443",
            "169.254.169.254:443",
            "100.64.0.1:443",
            "[::1]:443",
            "[fe80::1]:443",
            "[fd00::1]:443",
            "[::ffff:192.168.0.1]:443",
            "[64:ff9b::a00:1]:443",
        ] {
            let blocked = blocked.parse::<SocketAddr>().unwrap();
            assert!(
                checked_address(&[public, blocked], true).is_err(),
                "{blocked}"
            );
        }
    }

    #[test]
    fn native_web_body_limit_rejects_oversized_chunks_without_retaining_partial_chunk() {
        let mut body = Vec::new();
        append_body(&mut body, &vec![b'a'; BODY_MAX - 1]).unwrap();
        assert!(matches!(
            append_body(&mut body, b"bc"),
            Err(ToolError::Limit(_))
        ));
        assert_eq!(body.len(), BODY_MAX - 1);
        append_body(&mut body, b"b").unwrap();
        assert!(append_body(&mut body, b"x").is_err());
    }
    #[test]
    fn browser_canonical_redirects_and_asset_mime_are_narrow() {
        let www = Url::parse("https://www.example.org/page").unwrap();
        let bare = Url::parse("https://example.org/page").unwrap();
        assert!(www.canonical_alias(&bare) && bare.canonical_alias(&www));
        for url in [
            "https://example.org/other",
            "https://example.org/page?change=yes",
            "https://blog.example.org/page",
            "https://www.example.org.attacker.net/page",
            "https://www.www.example.org/page",
        ] {
            assert!(!www.canonical_alias(&Url::parse(url).unwrap()), "{url}");
        }
        assert_eq!(
            Resource::Stylesheet
                .mime("text/css; charset=utf-8")
                .unwrap(),
            "text/css"
        );
        assert_eq!(
            Resource::Image.mime("image/svg+xml").unwrap(),
            "image/svg+xml"
        );
        assert_eq!(Resource::Font.mime("font/woff2").unwrap(), "font/woff2");
        for kind in [Resource::Stylesheet, Resource::Image, Resource::Font] {
            assert!(kind.mime("text/html").is_err());
        }
        assert!(Resource::asset("Script").is_none());
        assert!(Resource::asset("Fetch").is_none());
    }

    #[test]
    fn browser_urls_and_tunnels_reject_unsafe_destinations() {
        for raw in [
            "file:///C:/a",
            "javascript:alert(1)",
            "chrome://settings",
            "https://localhost/a",
            "https://127.0.0.1/a",
            "https://[::1]",
            "https://foo.local/a",
            "https://user@docs.rs/",
            "https://docs.rs:443/",
            "https://docs.rs/a?access%5ftoken=value",
            "https://docs.rs/a/../b",
            "https://docs.rs/a%0d%0a",
            "https://local.test/",
            "https://docs.rs/a#frag",
        ] {
            assert!(Url::parse(raw).is_err(), "{raw}");
        }
        for ip in [
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.0.1",
            "198.18.0.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("8.8.8.8".parse().unwrap()));
        assert_eq!(Url::scope("https://DOCS.RS").unwrap(), "https://docs.rs");
        assert_eq!(
            Url::search("bing", "Rust & maps").unwrap().canonical(),
            "https://www.bing.com/search?q=Rust%20%26%20maps"
        );
    }

    #[test]
    fn browser_winhttp_uses_the_exact_named_proxy_for_https() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = wide(&format!(
            "127.0.0.1:{}",
            listener.local_addr().unwrap().port()
        ));
        let mut seen = false;
        std::thread::scope(|scope| {
            let capture = scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok((mut client, peer)) = listener.accept() {
                        assert!(peer.ip().is_loopback());
                        client.set_nonblocking(false).unwrap();
                        client.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                        let mut request = String::new();
                        let mut reader = std::io::BufReader::new(&mut client);
                        std::io::BufRead::read_line(&mut reader, &mut request).unwrap();
                        client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                        return request;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                String::new()
            });
            let url = Url::parse("https://example.com/research").unwrap();
            let result = Request {
                host: &url.host,
                path: &url.path,
                resource: Resource::Document,
                payload: Payload::Get,
            }
            .send(
                &url.host,
                443,
                Some(&endpoint),
                &ToolCancellation::default(),
            );
            assert!(result.is_err());
            seen = capture.join().unwrap() == "CONNECT example.com:443 HTTP/1.1\r\n";
        });
        assert!(seen);
    }

    #[test]
    fn exa_post_payload_uses_only_its_tls_auth_header() {
        let body = br#"{"query":"public"}"#;
        let payload = Payload::Exa {
            key: "fixture-exa",
            body,
        };
        let mut headers = String::new();
        assert!(payload.wire(false, &mut headers).is_err());
        assert!(headers.is_empty());
        let (method, request_body) = payload.wire(true, &mut headers).unwrap();
        assert_eq!(method, "POST");
        assert_eq!(request_body, body);
        assert_eq!(
            headers,
            "Content-Type: application/json\r\nx-api-key: fixture-exa\r\n"
        );
    }

    #[test]
    fn native_web_http_uses_the_pinned_address_and_preserves_the_host_header() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut client = loop {
                    if let Ok((client, _)) = listener.accept() {
                        break client;
                    }
                    assert!(Instant::now() < deadline, "mock HTTP request did not connect");
                    std::thread::sleep(Duration::from_millis(10));
                };
                client.set_nonblocking(false).unwrap();
                client.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    assert!(header.len() < 4096);
                    let mut byte = [0];
                    client.read_exact(&mut byte).unwrap();
                    header.push(byte[0]);
                }
                let header = String::from_utf8(header).unwrap().to_ascii_lowercase();
                assert!(header.starts_with("get /approved?page=2 http/1.1\r\n"));
                assert!(header.contains("\r\nhost: example.org\r\n"), "{header}");
                for name in ["authorization:", "cookie:", "x-subscription-token:", "x-api-key:"] {
                    assert!(!header.contains(name));
                }
                client.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 8\r\nConnection: close\r\n\r\nEvidence").unwrap();
            });
            // Supply the fixture socket directly to exercise the wire layer without public DNS.
            let response = Request {
                host: "example.org",
                path: "/approved?page=2",
                resource: Resource::NativePage,
                payload: Payload::Get,
            }
            .send("127.0.0.1", port, None, &ToolCancellation::default())
            .unwrap();
            let Response::Body(body, mime) = response else {
                panic!("expected text");
            };
            assert_eq!(mime, "text/plain");
            assert_eq!(body, b"Evidence");
            server.join().unwrap();
        });
    }
}
