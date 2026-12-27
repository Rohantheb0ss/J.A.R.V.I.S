use super::{
    crypto, fail,
    http::{self, Endpoint, ISSUER, JWKS_URL, RESOURCE, REVOKE_URL},
    vault::{Identity, Profile, State, Tokens, Vault, VaultLock},
};
use crate::error::Result;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    ptr::null,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{sleep, timeout};
use windows_sys::Win32::UI::Shell::ShellExecuteW;

const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const ENTRY_CLIENT: &str = "dynamic_agent_client";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const CALLBACK: &str = "/auth/callback";
const REFRESH_WINDOW: u64 = 60;
static REFRESH_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) struct Auth {
    vault: Vault,
    network_timeout: Duration,
}

#[cfg(feature = "desktop")]
pub(super) fn profile_key(profile: &Profile) -> Result<[u8; 32]> {
    crypto::sha256(
        &serde_json::to_vec(&(
            profile.number,
            &profile.identity.issuer,
            &profile.identity.subject,
            &profile.client_id,
        ))
        .map_err(|_| fail("Profile identity unavailable."))?,
    )
}

pub(super) struct Authorization {
    #[cfg(feature = "desktop")]
    pub profile_key: Option<[u8; 32]>,
    pub profile: u32,
    pub token: String,
}

impl Auth {
    pub fn open(network_timeout: Duration) -> Result<Self> {
        Ok(Self {
            vault: Vault::open()?,
            network_timeout,
        })
    }

    pub fn state(&self) -> Result<State> {
        self.vault.load()
    }

    pub fn select(&self, number: u32) -> Result<()> {
        let locked = self.vault.lock()?;
        let mut state = locked.load()?;
        state.profile_mut(number)?;
        state.active = Some(number);
        locked.save(&state)
    }

    pub async fn login(&self, number: Option<u32>, new: bool, consent: bool) -> Result<()> {
        let locked = self.vault.lock()?;
        let mut state = locked.load()?;
        locked.ensure_host(&mut state)?;
        let selected = if new { None } else { number.or(state.active) };
        let (existing, id_hint) = match selected {
            Some(number) => {
                let profile = state.profile_mut(number)?;
                (
                    Some(profile.client_id.clone()),
                    profile.tokens.as_ref().map(|tokens| tokens.id.clone()),
                )
            }
            None => (state.pending_client.clone(), None),
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| {
            fail("Cannot start the 127.0.0.1 sign-in listener. Use normal Windows PowerShell.")
        })?;
        listener.set_nonblocking(true)?;
        let attempt = Attempt::new(listener.local_addr()?.port())?;
        let authorize = attempt.url(
            &state.host_id,
            existing.as_deref(),
            id_hint.as_deref(),
            consent,
        )?;
        println!(
            "Continue with ChatGPT in your browser. Select the intended account and review plan usage permission."
        );
        open_browser(&authorize)?;
        let callback = timeout(
            Duration::from_secs(180),
            receive_callback(&listener, &attempt, existing.as_deref()),
        )
        .await
        .map_err(|_| {
            fail("ChatGPT sign-in expired. Launch 'jarvis chatgpt login' to try again.")
        })??;
        if selected.is_none() {
            // Preserve a completed registration even if the one-time code cannot be exchanged.
            state.pending_client = Some(callback.client.clone());
            locked.save(&state)?;
        }

        let reply = self
            .grant(&[
                ("grant_type", "authorization_code"),
                ("client_id", &callback.client),
                ("code", &callback.code),
                ("code_verifier", &attempt.verifier),
                ("redirect_uri", &attempt.redirect),
                ("resource", RESOURCE),
            ])
            .await
            .map_err(|e| e.report(false))?;
        let keys = self.keys().await?;
        let identity = check_id(
            reply.id_token.as_deref().ok_or_else(invalid_identity)?,
            &keys,
            &callback.client,
            Some(&attempt.nonce),
            now(),
        )?;
        let tokens = reply.into_tokens(None, now())?;
        let enabled = tokens.permits_plan();
        let number = if let Some(number) = selected {
            let profile = state.profile_mut(number)?;
            if !same_identity(&identity, &profile.identity) {
                return Err(fail(
                    "The browser authorized a different ChatGPT identity. The selected profile was kept.",
                ));
            }
            profile.identity = identity;
            profile.tokens = Some(tokens);
            number
        } else {
            if state
                .profiles
                .iter()
                .any(|p| p.client_id == callback.client)
            {
                return Err(fail(
                    "This ChatGPT registration already belongs to a saved profile.",
                ));
            }
            let number = state
                .profiles
                .iter()
                .map(|p| p.number)
                .max()
                .unwrap_or_default()
                .checked_add(1)
                .ok_or_else(|| fail("Too many ChatGPT profiles."))?;
            state.profiles.push(Profile {
                number,
                client_id: callback.client,
                identity,
                tokens: Some(tokens),
            });
            state.pending_client = None;
            number
        };
        state.active = Some(number);
        locked.save(&state)?;
        if enabled {
            println!(
                "ChatGPT profile {number} connected. Using ChatGPT plan for eligible requests."
            );
            println!("Manage usage at https://chatgpt.com/settings/usage");
        } else {
            println!("ChatGPT profile {number} connected. Plan usage permission was not granted.");
            println!("To grant access, run 'jarvis chatgpt login --consent'.");
        }
        Ok(())
    }

    pub async fn access(&self, selected: Option<u32>) -> Result<Authorization> {
        let state = self.vault.load()?;
        let number = selected.or(state.active).ok_or_else(signed_out)?;
        let profile = find_profile(&state, number)?;
        let tokens = permitted(profile)?;
        match expiry(tokens, now())? {
            Expiry::Usable => {
                return Ok(Authorization {
                    #[cfg(feature = "desktop")]
                    profile_key: profile_key(profile).ok(),
                    profile: number,
                    token: tokens.access.clone(),
                });
            }
            Expiry::Refresh => {}
        }
        // A typed conversation and its independent worker can request a token at once.
        let _refresh = REFRESH_GATE.lock().await;
        let locked = self.vault.lock_for_refresh().await?;
        let mut state = locked.load()?;
        let profile = state.profile_mut(number)?;
        // Another process may have rotated the token between the snapshot and locking.
        let tokens = permitted(profile)?;
        if matches!(expiry(tokens, now())?, Expiry::Refresh) {
            self.refresh(&locked, &mut state, number).await?;
        }
        let profile = find_profile(&state, number)?;
        let tokens = permitted(profile)?;
        Ok(Authorization {
            #[cfg(feature = "desktop")]
            profile_key: profile_key(profile).ok(),
            profile: number,
            token: tokens.access.clone(),
        })
    }

    async fn refresh(&self, locked: &VaultLock<'_>, state: &mut State, number: u32) -> Result<()> {
        let profile = find_profile(state, number)?;
        let old = permitted(profile)?;
        let refresh = old.refresh.as_deref().ok_or_else(|| fail("The ChatGPT authorization expired and has no refresh token. Run 'jarvis chatgpt login'."))?;
        let reply = self
            .grant(&[
                ("grant_type", "refresh_token"),
                ("client_id", &profile.client_id),
                ("refresh_token", refresh),
                ("resource", RESOURCE),
            ])
            .await;
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                if error.unusable_refresh() {
                    state.profile_mut(number)?.tokens = None;
                    locked.save(state)?;
                }
                return Err(error.report(true));
            }
        };
        if let Some(id) = &reply.id_token {
            let identity = check_id(id, &self.keys().await?, &profile.client_id, None, now())?;
            if !same_identity(&identity, &profile.identity) {
                return Err(invalid_identity());
            }
        }
        let tokens = reply.into_tokens(Some(old), now())?;
        state.profile_mut(number)?.tokens = Some(tokens);
        locked.save(state)?;
        Ok(())
    }

    pub async fn logout(&self) -> Result<()> {
        let locked = self.vault.lock()?;
        let mut state = locked.load()?;
        let Some(number) = state.active else {
            println!("Native ChatGPT is signed out.");
            return Ok(());
        };
        let profile = find_profile(&state, number)?;
        let revoked = match profile.tokens.as_ref().and_then(|t| t.refresh.as_deref()) {
            Some(refresh) => self.revoke(&profile.client_id, refresh).await,
            None => profile.tokens.is_none(),
        };
        state.profile_mut(number)?.tokens = None;
        locked.save(&state)?;
        println!("Signed out locally. The registration is saved for reauthorization.");
        if revoked {
            println!("The renewable session is closed. Manage app access in ChatGPT Settings.");
        } else {
            println!(
                "Remote revocation was not confirmed. Disconnect J.A.R.V.I.S. in ChatGPT Settings to revoke access."
            );
        }
        Ok(())
    }

    async fn revoke(&self, client: &str, refresh: &str) -> bool {
        let operation = || async {
            let metadata = self.discovery().await?;
            if metadata["revocation_endpoint"] != REVOKE_URL {
                return Err(fail("OpenAI's revocation endpoint could not be verified."));
            }
            let response = http::request(
                Endpoint::Revoke,
                None,
                form(&[
                    ("token", refresh),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", client),
                ])
                .into_bytes(),
            )
            .await?;
            Ok(response.status)
        };
        for attempt in 0..2 {
            match timeout(self.network_timeout, operation()).await {
                Ok(Ok(200)) => return true,
                Ok(Ok(status)) if status < 500 => return false,
                _ if attempt == 0 => sleep(Duration::from_millis(400)).await,
                _ => {}
            }
        }
        false
    }

    async fn discovery(&self) -> Result<Value> {
        let metadata = self.public_json(Endpoint::Discovery).await?;
        if metadata["issuer"] != ISSUER {
            return Err(fail("OpenAI's issuer metadata could not be verified."));
        }
        Ok(metadata)
    }

    async fn keys(&self) -> Result<Value> {
        if self.discovery().await?["jwks_uri"] != JWKS_URL {
            return Err(fail("OpenAI's signing-key endpoint could not be verified."));
        }
        self.public_json(Endpoint::Keys).await
    }

    async fn public_json(&self, endpoint: Endpoint) -> Result<Value> {
        timeout(self.network_timeout, async {
            let mut response = http::request(endpoint, None, Vec::new()).await?;
            if response.status != 200 {
                return Err(fail("OpenAI's identity metadata is unavailable."));
            }
            serde_json::from_slice(&response.bytes(512 * 1024).await?)
                .map_err(|_| fail("OpenAI returned invalid identity metadata."))
        })
        .await
        .map_err(|_| fail("OpenAI's identity metadata request timed out."))?
    }

    async fn grant(&self, fields: &[(&str, &str)]) -> std::result::Result<TokenReply, GrantError> {
        timeout(self.network_timeout, async {
            let mut response =
                http::request(Endpoint::Token, None, form(fields).into_bytes()).await?;
            let bytes = response.bytes(512 * 1024).await?;
            decode_grant(response.status, &bytes)
        })
        .await
        .map_err(|_| GrantError::Local(fail("The ChatGPT token request timed out.")))?
    }
}

fn decode_grant(status: u32, bytes: &[u8]) -> std::result::Result<TokenReply, GrantError> {
    if status == 200 {
        return serde_json::from_slice(bytes)
            .map_err(|_| GrantError::Local(fail("OpenAI returned an invalid token response.")));
    }
    let error = serde_json::from_slice::<Value>(bytes).unwrap_or(Value::Null);
    let code = error["error"]
        .as_str()
        .or(error["error"]["code"].as_str())
        .unwrap_or_default();
    Err(GrantError::Rejected(OAuthCode::parse(code), status))
}

fn signed_out() -> crate::error::Error {
    fail("Native ChatGPT is signed out. Run 'jarvis chatgpt login'.")
}

fn find_profile(state: &State, number: u32) -> Result<&Profile> {
    state
        .profiles
        .iter()
        .find(|profile| profile.number == number)
        .ok_or_else(signed_out)
}

fn permitted(profile: &Profile) -> Result<&Tokens> {
    let tokens = profile.tokens.as_ref().ok_or_else(signed_out)?;
    if !tokens.permits_plan() {
        return Err(fail(
            "ChatGPT plan usage permission is missing. Run 'jarvis chatgpt login --consent'.",
        ));
    }
    Ok(tokens)
}

#[derive(PartialEq, Eq, Debug)]
enum Expiry {
    Usable,
    Refresh,
}

fn expiry(tokens: &Tokens, time: u64) -> Result<Expiry> {
    if tokens.expires_at > time.saturating_add(REFRESH_WINDOW) {
        return Ok(Expiry::Usable);
    }
    if tokens.refresh.is_none() || tokens.earliest_refresh_at.is_some_and(|at| at > time) {
        return if tokens.expires_at > time {
            Ok(Expiry::Usable)
        } else {
            Err(fail(
                "The ChatGPT authorization expired and cannot yet be renewed. Run 'jarvis chatgpt login'.",
            ))
        };
    }
    Ok(Expiry::Refresh)
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    token_type: String,
    expires_in: u64,
    scope: Option<String>,
    earliest_refresh_at: Option<Value>,
}

impl TokenReply {
    fn into_tokens(mut self, old: Option<&Tokens>, time: u64) -> Result<Tokens> {
        let invalid = || fail("OpenAI returned invalid or incomplete ChatGPT credentials.");
        if !self.token_type.eq_ignore_ascii_case("bearer")
            || !http::valid_bearer(&self.access_token)
            || self.expires_in == 0
            || self
                .refresh_token
                .as_deref()
                .is_some_and(|token| !http::valid_bearer(token))
            || old.is_some() && self.refresh_token.is_none()
        {
            return Err(invalid());
        }
        Ok(Tokens {
            access: self.access_token,
            refresh: self.refresh_token,
            id: self
                .id_token
                .take()
                .or_else(|| old.map(|tokens| tokens.id.clone()))
                .ok_or_else(invalid)?,
            scopes: self
                .scope
                .or_else(|| old.map(|tokens| tokens.scopes.clone()))
                .unwrap_or_default(),
            expires_at: time.checked_add(self.expires_in).ok_or_else(invalid)?,
            earliest_refresh_at: self.earliest_refresh_at.and_then(|at| {
                at.as_u64()
                    .or_else(|| at.as_str().and_then(|s| s.parse().ok()))
            }),
        })
    }
}

#[derive(PartialEq, Eq)]
enum OAuthCode {
    Denied,
    InvalidGrant,
    ExpiredRefresh,
    InvalidClient,
    InvalidScope,
    Other,
}

impl OAuthCode {
    fn parse(value: &str) -> Self {
        match value {
            "access_denied" => Self::Denied,
            "invalid_grant" => Self::InvalidGrant,
            "invalid_refresh_token"
            | "token_expired"
            | "refresh_token_expired"
            | "refresh_token_invalidated"
            | "refresh_token_reused" => Self::ExpiredRefresh,
            "invalid_client" => Self::InvalidClient,
            "invalid_scope" => Self::InvalidScope,
            _ => Self::Other,
        }
    }
}

enum GrantError {
    Local(crate::error::Error),
    Rejected(OAuthCode, u32),
}

impl From<crate::error::Error> for GrantError {
    fn from(error: crate::error::Error) -> Self {
        Self::Local(error)
    }
}

impl GrantError {
    fn unusable_refresh(&self) -> bool {
        matches!(
            self,
            Self::Rejected(OAuthCode::InvalidGrant | OAuthCode::ExpiredRefresh, _)
        )
    }
    fn report(self, refreshing: bool) -> crate::error::Error {
        match self {
            Self::Local(error) => error,
            Self::Rejected(code, status) => {
                let guidance = match code {
                    OAuthCode::Denied => "The ChatGPT account declined authorization.",
                    OAuthCode::InvalidGrant if !refreshing => {
                        "The authorization code expired or was rejected. Repeat sign-in with the saved registration."
                    }
                    OAuthCode::InvalidGrant | OAuthCode::ExpiredRefresh => {
                        "The ChatGPT session expired or was revoked. Run 'jarvis chatgpt login'."
                    }
                    OAuthCode::InvalidClient => {
                        "OpenAI rejected this ChatGPT client registration. Check the app connection in ChatGPT Settings."
                    }
                    OAuthCode::InvalidScope => "OpenAI rejected the requested ChatGPT plan scopes.",
                    OAuthCode::Other => {
                        "OpenAI rejected the ChatGPT token request. Check service availability and the selected profile."
                    }
                };
                fail(format!("{guidance} HTTP {status}."))
            }
        }
    }
}

struct Attempt {
    state: String,
    nonce: String,
    verifier: String,
    redirect: String,
}

impl Attempt {
    fn new(port: u16) -> Result<Self> {
        Ok(Self {
            state: crypto::encode(&crypto::random::<32>()?)?,
            nonce: crypto::encode(&crypto::random::<32>()?)?,
            verifier: crypto::encode(&crypto::random::<32>()?)?,
            redirect: format!("http://127.0.0.1:{port}{CALLBACK}"),
        })
    }

    fn url(
        &self,
        host: &str,
        client: Option<&str>,
        id_token: Option<&str>,
        consent: bool,
    ) -> Result<String> {
        let challenge = crypto::encode(&crypto::sha256(self.verifier.as_bytes())?)?;
        let mut query = vec![
            ("client_id", client.unwrap_or(ENTRY_CLIENT)),
            ("ext_agent_host_id", host),
            ("response_type", "code"),
            ("redirect_uri", &self.redirect),
            ("scope", SCOPES),
            ("resource", RESOURCE),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ];
        if client.is_none() {
            query.push(("agent_name_hint", "J.A.R.V.I.S."));
        }
        if let Some(id) = id_token {
            query.push(("id_token_hint", id));
        }
        if consent {
            query.push(("prompt", "consent"));
        }
        Ok(format!("{AUTHORIZE}?{}", form(&query)))
    }
}

pub(crate) fn open_browser(url: &str) -> Result<()> {
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::core::w!("open"),
            target.as_ptr(),
            null(),
            null(),
            1,
        )
    } as usize;
    if code <= 32 {
        return Err(fail(
            "Windows could not open the system browser for sign-in.",
        ));
    }
    Ok(())
}

struct Code {
    code: String,
    client: String,
}
pub(crate) enum Callback<T> {
    Invalid,
    Denied,
    Rejected,
    Granted(T),
}

async fn receive_callback(
    listener: &TcpListener,
    attempt: &Attempt,
    client: Option<&str>,
) -> Result<Code> {
    loopback(listener, |header| {
        parse_callback(header, &attempt.redirect, &attempt.state, client)
    }, [
        "ChatGPT sign-in or plan consent was declined.",
        "OpenAI could not authorize J.A.R.V.I.S. Check the selected account and app access in ChatGPT Settings.",
    ]).await
}

pub(crate) async fn loopback<T>(
    listener: &TcpListener,
    parse: impl Fn(&str) -> Callback<T>,
    errors: [&str; 2],
) -> Result<T> {
    loop {
        match listener.accept() {
            Ok((mut connection, peer)) if peer.ip().is_loopback() => {
                connection.set_nonblocking(true)?;
                let headers = timeout(Duration::from_secs(2), read_callback(&mut connection)).await;
                let result = if let Ok(Some(header)) = headers {
                    parse(&header)
                } else {
                    Callback::Invalid
                };
                let (status, text) = match &result {
                    Callback::Granted(_) => {
                        ("200 OK", "Return to J.A.R.V.I.S. to complete sign-in.")
                    }
                    Callback::Denied | Callback::Rejected => (
                        "200 OK",
                        "Sign-in was not authorized. Return to the terminal.",
                    ),
                    Callback::Invalid => ("400 Bad Request", "This sign-in callback was invalid."),
                };
                let _ = connection.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len()).as_bytes());
                match result {
                    Callback::Granted(code) => return Ok(code),
                    Callback::Denied => {
                        return Err(fail(errors[0]));
                    }
                    Callback::Rejected => {
                        return Err(fail(errors[1]));
                    }
                    Callback::Invalid => {}
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                sleep(Duration::from_millis(20)).await
            }
            Err(_) => return Err(fail("The local sign-in listener closed.")),
        }
    }
}

async fn read_callback(connection: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 2048];
    while bytes.len() <= 16 * 1024 {
        match connection.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => {
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                    return String::from_utf8(bytes[..end].to_vec()).ok();
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                sleep(Duration::from_millis(10)).await
            }
            Err(_) => return None,
        }
    }
    None
}

pub(crate) fn callback_fields(
    headers: &str,
    redirect: &str,
    state: &str,
) -> Option<HashMap<String, String>> {
    let mut lines = headers.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (Some("GET"), Some(target), Some("HTTP/1.1"), None) = (
        request.next(),
        request.next(),
        request.next(),
        request.next(),
    ) else {
        return None;
    };
    let (host, path) = redirect.strip_prefix("http://")?.split_once('/')?;
    let mut hosts = lines.filter_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("host").then_some(value.trim())
    });
    if hosts.next() != Some(host) || hosts.next().is_some() {
        return None;
    }
    let (target_path, query) = target.split_once('?')?;
    if target_path.strip_prefix('/') != Some(path) {
        return None;
    }
    let fields = parse_query(query)?;
    if !fields
        .get("state")
        .is_some_and(|value| secure_eq(state, value))
    {
        return None;
    }
    Some(fields)
}

fn parse_callback(
    headers: &str,
    redirect: &str,
    state: &str,
    issued: Option<&str>,
) -> Callback<Code> {
    let Some(fields) = callback_fields(headers, redirect, state) else {
        return Callback::Invalid;
    };
    if let Some(error) = fields.get("error") {
        return if error == "access_denied" {
            Callback::Denied
        } else {
            Callback::Rejected
        };
    }
    let Some(code) = fields
        .get("code")
        .filter(|s| !s.is_empty() && s.len() <= 4096 && s.bytes().all(|b| b.is_ascii_graphic()))
    else {
        return Callback::Invalid;
    };
    let returned = fields.get("client_id").map(String::as_str);
    let client = match (issued, returned) {
        (Some(expected), Some(got)) if expected != got => return Callback::Invalid,
        (Some(expected), _) => expected,
        (None, Some(got)) => got,
        (None, None) => return Callback::Invalid,
    };
    if client == ENTRY_CLIENT
        || client.is_empty()
        || client.len() > 256
        || !client
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Callback::Invalid;
    }
    Callback::Granted(Code {
        code: code.clone(),
        client: client.into(),
    })
}

fn secure_eq(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

fn parse_query(query: &str) -> Option<HashMap<String, String>> {
    let mut fields = HashMap::new();
    for item in query.split('&') {
        let (key, value) = item.split_once('=')?;
        if fields.insert(unescape(key)?, unescape(value)?).is_some() {
            return None;
        }
    }
    Some(fields)
}

fn unescape(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                (bytes.next().and_then(|b| char::from(b).to_digit(16))? * 16
                    + bytes.next().and_then(|b| char::from(b).to_digit(16))?) as u8
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

pub(crate) fn form(fields: &[(&str, &str)]) -> String {
    fn escape(s: &str) -> String {
        use std::fmt::Write as _;
        let mut output = String::new();
        for b in s.bytes() {
            match b {
                b if b.is_ascii_alphanumeric() || b"-._~".contains(&b) => {
                    output.push(char::from(b))
                }
                b' ' => output.push('+'),
                b => {
                    let _ = write!(output, "%{b:02X}");
                }
            }
        }
        output
    }
    fields
        .iter()
        .map(|(key, value)| format!("{}={}", escape(key), escape(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn check_id(
    jwt: &str,
    keys: &Value,
    client: &str,
    nonce: Option<&str>,
    time: u64,
) -> Result<Identity> {
    if jwt.len() > 64 * 1024 {
        return Err(invalid_identity());
    }
    let (signed, signature) = jwt.rsplit_once('.').ok_or_else(invalid_identity)?;
    let (header, claims) = signed.split_once('.').ok_or_else(invalid_identity)?;
    let header: Value =
        serde_json::from_slice(&crypto::decode(header)?).map_err(|_| invalid_identity())?;
    let kid = header["kid"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(invalid_identity)?;
    if header["alg"] != "RS256" || header.get("crit").is_some() {
        return Err(invalid_identity());
    }
    let mut matches = keys["keys"]
        .as_array()
        .ok_or_else(invalid_identity)?
        .iter()
        .filter(|key| {
            key["kid"] == kid
                && key["kty"] == "RSA"
                && (key["use"].is_null() || key["use"] == "sig")
                && (key["alg"].is_null() || key["alg"] == "RS256")
        });
    let key = matches.next().ok_or_else(invalid_identity)?;
    if matches.next().is_some() {
        return Err(invalid_identity());
    }
    let modulus = crypto::decode(key["n"].as_str().ok_or_else(invalid_identity)?)?;
    let exponent = crypto::decode(key["e"].as_str().ok_or_else(invalid_identity)?)?;
    crypto::verify_rs256(
        &modulus,
        &exponent,
        signed.as_bytes(),
        &crypto::decode(signature)?,
    )?;
    let claims: Value =
        serde_json::from_slice(&crypto::decode(claims)?).map_err(|_| invalid_identity())?;
    validate_claims(&claims, client, nonce, time)
}

fn validate_claims(
    claims: &Value,
    client: &str,
    nonce: Option<&str>,
    time: u64,
) -> Result<Identity> {
    let aud = &claims["aud"];
    let audience = aud == client
        || aud.as_array().is_some_and(|values| {
            values.iter().all(Value::is_string)
                && values.iter().any(|v| v == client)
                && (values.len() == 1 || claims["azp"] == client)
        });
    let skew = time.saturating_add(60);
    if claims["iss"] != ISSUER
        || !audience
        || claims.get("azp").is_some_and(|azp| azp != client)
        || claims["exp"].as_u64().is_none_or(|exp| exp <= time)
        || claims["iat"].as_u64().is_none_or(|iat| iat > skew)
        || claims
            .get("nbf")
            .is_some_and(|nbf| nbf.as_u64().is_none_or(|nbf| nbf > skew))
        || nonce.is_some_and(|expected| {
            !claims["nonce"]
                .as_str()
                .is_some_and(|v| secure_eq(v, expected))
        })
    {
        return Err(invalid_identity());
    }
    let subject = claims["sub"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024)
        .ok_or_else(invalid_identity)?;
    let email = claims["email"]
        .as_str()
        .filter(|email| email.len() <= 320 && !email.chars().any(char::is_control));
    Ok(Identity {
        issuer: ISSUER.into(),
        subject: subject.into(),
        email: email.map(str::to_owned),
    })
}

fn invalid_identity() -> crate::error::Error {
    fail("OpenAI's ChatGPT identity could not be validated.")
}
fn same_identity(left: &Identity, right: &Identity) -> bool {
    left.subject == right.subject && left.issuer == right.issuer
}
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const REDIRECT: &str = "http://127.0.0.1:54321/auth/callback";
    const GRANT: &[u8] = br#"{"access_token":"test-access","refresh_token":"test-refresh","id_token":"test-id","token_type":"Bearer","expires_in":420,"scope":"openid resource.invoke chatgpt.tokens.use.direct"}"#;

    #[test]
    fn oidc_attempt_generates_independent_state_nonce_and_pkce() {
        let mut attempt = Attempt::new(54321).unwrap();
        let other = Attempt::new(54321).unwrap();
        for (a, b) in [
            (&attempt.state, &other.state),
            (&attempt.nonce, &other.nonce),
            (&attempt.verifier, &other.verifier),
        ] {
            assert_eq!(a.len(), 43);
            assert_ne!(a, b);
        }
        assert_ne!(attempt.state, attempt.nonce);
        assert_eq!(attempt.redirect, REDIRECT);
        attempt.verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into();
        let host = crypto::host_id().unwrap();
        assert_eq!(host.as_bytes()[23], b'4');
        assert_eq!(host.len(), 45);
        let url = attempt.url(&host, None, None, false).unwrap();
        let fields = parse_query(
            url.strip_prefix(AUTHORIZE)
                .unwrap()
                .strip_prefix('?')
                .unwrap(),
        )
        .unwrap();
        assert_eq!(fields["client_id"], ENTRY_CLIENT);
        assert_eq!(fields["agent_name_hint"], "J.A.R.V.I.S.");
        assert_eq!(fields["ext_agent_host_id"], host);
        assert_eq!(fields["resource"], RESOURCE);
        assert_eq!(fields["scope"], SCOPES);
        assert_eq!(fields["code_challenge_method"], "S256");
        assert_eq!(
            fields["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(!fields.contains_key("code_verifier"));
        assert!(!fields.contains_key("prompt"));
        let url = attempt
            .url(&host, Some("issued-client"), Some("test-id"), true)
            .unwrap();
        let fields = parse_query(url.split_once('?').unwrap().1).unwrap();
        assert_eq!(fields["client_id"], "issued-client");
        assert_eq!(fields["id_token_hint"], "test-id");
        assert_eq!(fields["prompt"], "consent");
        assert!(!fields.contains_key("agent_name_hint"));
    }

    fn callback(query: &str, client: Option<&str>) -> Callback<Code> {
        parse_callback(
            &format!("GET /auth/callback?{query} HTTP/1.1\r\nHost: 127.0.0.1:54321"),
            REDIRECT,
            "pending",
            client,
        )
    }

    #[test]
    fn callback_requires_state_and_binds_issued_client() {
        let Callback::Granted(grant) = callback(
            "code=one%2Btime&state=pending&client_id=issued-client&scope=openid",
            None,
        ) else {
            panic!("expected dynamic registration")
        };
        assert_eq!(grant.code, "one+time");
        assert_eq!(grant.client, "issued-client");
        assert!(matches!(
            callback("code=one&state=pending", Some("issued-client")),
            Callback::Granted(_)
        ));
        for query in [
            "state=wrong&code=one&client_id=issued-client",
            "state=pending&code=one&state=pending&client_id=issued-client",
            "state=pending&code=%XX&client_id=issued-client",
            "state=pending&code=one",
            "state=pending&code=one&client_id=dynamic_agent_client",
        ] {
            assert!(
                matches!(callback(query, None), Callback::Invalid),
                "{query}"
            );
        }
        assert!(matches!(
            callback(
                "state=pending&code=one&client_id=other",
                Some("issued-client")
            ),
            Callback::Invalid
        ));
        assert!(matches!(
            parse_callback(
                "GET /auth/callback?code=one&state=pending HTTP/1.1\r\nHost: localhost:54321",
                REDIRECT,
                "pending",
                Some("issued-client")
            ),
            Callback::Invalid
        ));
    }

    #[test]
    fn declined_callback_requires_valid_state() {
        assert!(matches!(
            callback("state=pending&error=access_denied", None),
            Callback::Denied
        ));
        assert!(matches!(
            callback("state=other&error=access_denied", None),
            Callback::Invalid
        ));
    }

    #[test]
    fn signed_identity_verifies_signature_claims_and_nonce() {
        // An offline test RSA key signed these fixed claims. The fixture has only the public key.
        let fixture: Value = serde_json::from_str(include_str!("testdata/identity.json")).unwrap();
        let jwt = fixture["jwt"].as_str().unwrap();
        let keys = &fixture["jwks"];
        let identity = check_id(jwt, keys, "fixture-client", Some("fixture-nonce"), 150).unwrap();
        assert_eq!(identity.subject, "fixture-user");
        assert!(check_id(jwt, keys, "fixture-client", Some("wrong"), 150).is_err());
        assert!(check_id(jwt, keys, "other-client", Some("fixture-nonce"), 150).is_err());
        assert!(check_id(jwt, keys, "fixture-client", Some("fixture-nonce"), 200).is_err());
        let (signed, signature) = jwt.rsplit_once('.').unwrap();
        let mut bytes = crypto::decode(signature).unwrap();
        bytes[0] ^= 1;
        let tampered = format!("{signed}.{}", crypto::encode(&bytes).unwrap());
        assert!(
            check_id(
                &tampered,
                keys,
                "fixture-client",
                Some("fixture-nonce"),
                150
            )
            .is_err()
        );
        let claims = json!({"iss":"https://other.example","aud":"fixture-client","sub":"fixture-user","iat":100,"exp":200,"nonce":"fixture-nonce"});
        assert!(validate_claims(&claims, "fixture-client", Some("fixture-nonce"), 150).is_err());
    }

    fn grant(body: &[u8]) -> TokenReply {
        decode_grant(200, body).unwrap_or_else(|e| panic!("{}", e.report(false)))
    }

    #[test]
    fn granted_plan_scope_is_explicit_and_required() {
        let mut tokens = grant(GRANT).into_tokens(None, 100).unwrap();
        assert!(tokens.permits_plan());
        for scope in [
            "openid profile email",
            "openid chatgpt.tokens.use.direct",
            "resource.invoke chatgpt.tokens.use.direct.extra",
        ] {
            tokens.scopes = scope.into();
            assert!(!tokens.permits_plan());
        }
        let profile = Profile {
            number: 1,
            client_id: "test-client".into(),
            identity: Identity {
                issuer: ISSUER.into(),
                subject: "fixture-user".into(),
                email: None,
            },
            tokens: Some(tokens),
        };
        assert!(
            permitted(&profile)
                .err()
                .unwrap()
                .to_string()
                .contains("permission is missing")
        );
        assert!(decode_grant(200, br#"{"access_token":"test-access"}"#).is_err());
        let mut bad = grant(GRANT);
        bad.access_token = "test-access\r\nX-Other: value".into();
        assert!(bad.into_tokens(None, 100).is_err());
    }

    #[test]
    fn token_expiry_honors_renewal_window_and_rotation() {
        let mut old = grant(GRANT).into_tokens(None, 100).unwrap();
        assert_eq!(expiry(&old, 300).unwrap(), Expiry::Usable);
        assert_eq!(expiry(&old, 480).unwrap(), Expiry::Refresh);
        old.earliest_refresh_at = Some(500);
        assert_eq!(expiry(&old, 480).unwrap(), Expiry::Usable);
        assert_eq!(expiry(&old, 520).unwrap(), Expiry::Refresh);
        let refresh = br#"{"access_token":"new-access","refresh_token":"new-refresh","token_type":"Bearer","expires_in":430,"earliest_refresh_at":600}"#;
        let rotated = grant(refresh).into_tokens(Some(&old), 520).unwrap();
        assert_eq!(rotated.refresh.as_deref(), Some("new-refresh"));
        assert_eq!(rotated.expires_at, 950);
        assert_eq!(rotated.earliest_refresh_at, Some(600));
        assert!(rotated.permits_plan());
        let mut limited = grant(refresh);
        limited.scope = Some("openid".into());
        assert!(!limited.into_tokens(Some(&old), 520).unwrap().permits_plan());
        old.refresh = None;
        assert!(expiry(&old, 520).is_err());
    }

    #[test]
    fn distinct_refresh_failures_redact_provider_details() {
        for (status, body, clear, expected) in [
            (
                400,
                br#"{"error":"invalid_grant","error_description":"private-value"}"#.as_slice(),
                true,
                "expired or was revoked",
            ),
            (
                401,
                br#"{"error":{"code":"invalid_client","message":"private-value"}}"#,
                false,
                "client registration",
            ),
            (
                503,
                br#"{"error":{"code":"private-value"}}"#,
                false,
                "service availability",
            ),
        ] {
            let error = decode_grant(status, body).err().unwrap();
            assert_eq!(error.unusable_refresh(), clear);
            let message = error.report(true).to_string();
            assert!(message.contains(expected));
            assert!(!message.contains("private-value"));
        }
        assert!(!GrantError::from(fail("Network disconnected")).unusable_refresh());
    }
}
