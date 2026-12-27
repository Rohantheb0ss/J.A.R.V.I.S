use super::{BAD_REPLY, Endpoint, Reply, Result as GoogleResult, Transport, setup};
use crate::{
    chatgpt::{
        auth::{Callback, callback_fields, form, loopback, now, open_browser},
        crypto,
        http::valid_bearer,
        vault::{Vault, VaultLock},
    },
    error::{Error, Result},
    interaction::Fault,
};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::Read,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    time::Duration,
};

const AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const SCOPES: [&str; 5] = [
    "openid",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/gmail.readonly",
    "https://www.googleapis.com/auth/calendar.events.readonly",
    "https://www.googleapis.com/auth/calendar.events.freebusy",
];
const COMPOSE: &str = "https://www.googleapis.com/auth/gmail.compose";
const OWNED: &str = "https://www.googleapis.com/auth/calendar.events.owned";
#[cfg(feature = "desktop")]
const DESKTOP_WAIT: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Writes {
    pub gmail: bool,
    pub calendar: bool,
}

impl Writes {
    fn scopes(self) -> String {
        SCOPES
            .into_iter()
            .chain(self.gmail.then_some(COMPOSE))
            .chain(self.calendar.then_some(OWNED))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Receipt {
    pub id: String,
    pub operation: String,
    pub event_id: Option<String>,
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified: Vec<String>,
}

pub(super) const SIGN_IN: Fault = Fault(
    "google_auth",
    "Google is signed out or authorization has expired. Run 'jarvis google login'.",
);
pub(super) const STORE: Fault = Fault(
    "google_credentials",
    "The protected Google credential store is unavailable. Check for another J.A.R.V.I.S. process or run 'jarvis google status'.",
);

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Connect to Google using a Desktop OAuth client and the system browser
    Login {
        /// Path to the Desktop OAuth client JSON downloaded from Google Cloud
        #[arg(long)]
        client: Option<PathBuf>,
        /// Request gmail.compose in addition to read scopes
        #[arg(long)]
        gmail_write: bool,
        /// Request event writes for owned calendars only
        #[arg(long)]
        calendar_write: bool,
    },
    /// Acknowledge an uncertain operation after checking Gmail or Calendar manually
    Reviewed { receipt: String },
    /// Show the locally saved Google account and credential status
    Status,
    /// Clear local credentials and revoke the Google grant
    Logout,
}

#[derive(Clone, Deserialize, Serialize)]
struct Client {
    client_id: String,
    client_secret: String,
}

impl Client {
    fn load(path: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct Desktop {
            installed: Client,
        }
        let bad_file = || {
            Error::Setup("Supply a Google Cloud Desktop app OAuth client JSON using 'jarvis google login --client PATH'.".into())
        };
        let mut bytes = Vec::new();
        File::open(path)
            .map_err(|_| bad_file())?
            .take(32769)
            .read_to_end(&mut bytes)
            .map_err(|_| bad_file())?;
        let desktop = (bytes.len() <= 32768)
            .then(|| serde_json::from_slice::<Desktop>(&bytes).ok())
            .flatten();
        bytes.fill(0);
        let client = desktop.ok_or_else(bad_file)?.installed;
        if client.client_id.ends_with(".apps.googleusercontent.com")
            && valid_bearer(&client.client_id)
            && valid_bearer(&client.client_secret)
        {
            Ok(client)
        } else {
            Err(bad_file())
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        std::mem::take(&mut self.client_secret).into_bytes().fill(0);
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Account {
    subject: String,
    pub email: String,
    pub(super) connection_id: String,
}

#[derive(Deserialize, Serialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
    #[serde(default)]
    writes: Writes,
}

impl Drop for Tokens {
    fn drop(&mut self) {
        std::mem::take(&mut self.access_token).into_bytes().fill(0);
        std::mem::take(&mut self.refresh_token).into_bytes().fill(0);
    }
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct State {
    client: Option<Client>,
    connection: Option<Connection>,
    #[serde(default)]
    pub receipt: Option<Receipt>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Connection {
    pub account: Account,
    tokens: Tokens,
}

#[cfg(feature = "desktop")]
#[derive(Clone, Copy, Serialize)]
pub(crate) struct CalendarStatus {
    pub reads: bool,
    pub writes: bool,
    pub gmail_writes: bool,
    pub can_enable_gmail: bool,
    pub message: &'static str,
    pub action: Option<&'static str>,
}

#[cfg(feature = "desktop")]
pub(crate) fn calendar_setup(enabled: bool, writes_enabled: bool) -> CalendarStatus {
    if !enabled {
        return CalendarStatus {
            reads: false,
            writes: false,
            gmail_writes: false,
            can_enable_gmail: false,
            message: "Google access is off for this session. Enable Google access at launch to connect.",
            action: None,
        };
    }
    match Vault::open_google().and_then(|vault| vault.load_value::<State>()) {
        Ok(state) => state.calendar_status(writes_enabled),
        Err(_) => CalendarStatus {
            reads: false,
            writes: false,
            gmail_writes: false,
            can_enable_gmail: false,
            message: "The protected Google credential store is unavailable. Close other sessions and try again.",
            action: None,
        },
    }
}

impl State {
    #[cfg(feature = "desktop")]
    fn calendar_status(&self, writes_enabled: bool) -> CalendarStatus {
        let (message, action) = match (
            self.connection.is_some(),
            writes_enabled,
            self.writes().calendar,
        ) {
            (false, true, _) => (
                "Sign in with Google to allow Gmail and Calendar reads and changes to events you own. Each change requires approval.",
                Some("Connect Google"),
            ),
            (false, false, _) => (
                "Sign in with Google for Gmail and Calendar reads. Event changes are disabled for this session.",
                Some("Connect Google"),
            ),
            (true, false, _) => ("Google is connected. This session allows reads only.", None),
            (true, true, false) => (
                "Google is connected. Authorize event changes with the same Google account. Existing Gmail permissions will be preserved.",
                Some("Enable Calendar writes"),
            ),
            (true, true, true) => (
                "Google is connected. Calendar write consent is on file. Each event change requires approval here.",
                None,
            ),
        };
        let reads = self.connection.is_some();
        CalendarStatus {
            message,
            action,
            reads,
            writes: reads && writes_enabled && self.writes().calendar,
            gmail_writes: reads && writes_enabled && self.writes().gmail,
            can_enable_gmail: reads && writes_enabled && !self.writes().gmail,
        }
    }
    pub(super) fn writes(&self) -> Writes {
        self.connection
            .as_ref()
            .map(|c| c.tokens.writes)
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn change_fixture_connection(&mut self, logout: bool) {
        if logout {
            self.connection = None;
        } else {
            let account = &mut self.connection.as_mut().unwrap().account;
            account.email = "another@example.com".into();
            account.connection_id = "replacement-connection".into();
        }
    }

    #[cfg(test)]
    pub(super) fn allow_fixture_writes(&mut self) {
        self.connection.as_mut().unwrap().tokens.writes = Writes {
            gmail: true,
            calendar: true,
        };
    }

    pub(super) fn account(&self) -> GoogleResult<&Account> {
        Ok(&self.connection.as_ref().ok_or(SIGN_IN)?.account)
    }

    pub(super) fn access_token(&self) -> GoogleResult<&str> {
        Ok(&self.connection.as_ref().ok_or(SIGN_IN)?.tokens.access_token)
    }

    pub(super) fn contains_credential(&self, text: &str) -> bool {
        let client = self.client.as_ref().is_some_and(|client| {
            !client.client_secret.is_empty() && text.contains(&client.client_secret)
        });
        client
            || self.connection.as_ref().is_some_and(|connection| {
                [
                    &connection.tokens.access_token,
                    &connection.tokens.refresh_token,
                ]
                .into_iter()
                .any(|credential| !credential.is_empty() && text.contains(credential))
            })
    }

    /// The caller holds the vault lock and an active local approval for the same account.
    pub(super) async fn access(
        &mut self,
        lock: &VaultLock<'_>,
        transport: &Transport,
        account: &Account,
    ) -> GoogleResult<()> {
        if self.account()? != account {
            return Err(super::DENIED);
        }
        let connection = self.connection.as_mut().ok_or(SIGN_IN)?;
        if connection.tokens.expires_at <= now().saturating_add(60) {
            match refresh(
                transport,
                self.client.as_ref().ok_or(SIGN_IN)?,
                &connection.tokens,
            )
            .await
            {
                Ok(tokens) => connection.tokens = tokens,
                Err(RefreshError::Invalid) => {
                    self.connection = None;
                    lock.save_value(self).map_err(|_| STORE)?;
                    return Err(SIGN_IN);
                }
                Err(RefreshError::Failed(fault)) => return Err(fault),
            }
            lock.save_value(self).map_err(|_| Fault("google_refresh_persistence","Renewal succeeded but could not be saved. No Workspace operation was started. Check Google status and reconnect."))?;
        }
        Ok(())
    }
}

enum RefreshError {
    Invalid,
    Failed(Fault),
}

async fn refresh(
    transport: &Transport,
    client: &Client,
    current: &Tokens,
) -> std::result::Result<Tokens, RefreshError> {
    if !valid_bearer(&current.refresh_token) {
        return Err(RefreshError::Invalid);
    }
    let reply = token_request(
        transport,
        client,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &current.refresh_token),
        ],
    )
    .await
    .map_err(RefreshError::Failed)?;
    if reply.status == 400
        && reply
            .json()
            .ok()
            .is_some_and(|body| body["error"] == "invalid_grant")
    {
        return Err(RefreshError::Invalid);
    }
    token_reply(&reply, Some(current)).map_err(RefreshError::Failed)
}

async fn token_request(
    transport: &Transport,
    client: &Client,
    fields: &[(&str, &str)],
) -> GoogleResult<Reply> {
    let mut form_fields = vec![
        ("client_id", client.client_id.as_str()),
        ("client_secret", client.client_secret.as_str()),
    ];
    form_fields.extend_from_slice(fields);
    transport
        .send(Endpoint::Token, None, form(&form_fields).into_bytes())
        .await
}

fn token_reply(reply: &Reply, old: Option<&Tokens>) -> GoogleResult<Tokens> {
    if reply.status != 200 {
        return match reply.status {
            429 => Err(super::rate_error()),
            500..=599 => Err(Fault(
                "google_unavailable",
                "Google authorization is temporarily unavailable.",
            )),
            _ => Err(Fault(
                "google_auth",
                "Google rejected the OAuth grant. Check the Desktop client, consent settings, and account, then run 'jarvis google login'.",
            )),
        };
    }
    let body = reply.json()?;
    let mut writes = old.map(|tokens| tokens.writes).unwrap_or_default();
    if let Some(scope) = body["scope"].as_str() {
        let has = |name| scope.split_ascii_whitespace().any(|s| s == name);
        writes = Writes {
            gmail: has(COMPOSE),
            calendar: has(OWNED),
        };
        if let Some(previous) = old {
            writes.gmail &= previous.writes.gmail;
            writes.calendar &= previous.writes.calendar;
        }
        if !SCOPES.iter().all(|name| {
            scope
                .split_ascii_whitespace()
                .any(|actual| *name == actual || (*name == SCOPES[1] && actual == "email"))
        }) {
            return Err(Fault(
                "google_scope",
                "Grant all requested read-only Google scopes, then sign in again.",
            ));
        }
    } else if old.is_none() || !body["scope"].is_null() {
        return Err(BAD_REPLY);
    }
    if !body["token_type"]
        .as_str()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("Bearer"))
    {
        return Err(BAD_REPLY);
    }
    let access = body["access_token"]
        .as_str()
        .filter(|s| valid_bearer(s))
        .ok_or(BAD_REPLY)?;
    let renewable = body["refresh_token"]
        .as_str()
        .or_else(|| {
            body["refresh_token"]
                .is_null()
                .then_some(old?.refresh_token.as_str())
        })
        .filter(|s| valid_bearer(s))
        .ok_or(Fault(
            "google_refresh_token",
            "Google did not return a usable refresh token. Sign in again and grant offline access.",
        ))?;
    let lifetime = body["expires_in"]
        .as_u64()
        .filter(|n| (1..=86400).contains(n))
        .ok_or(BAD_REPLY)?;
    Ok(Tokens {
        writes,
        access_token: access.into(),
        refresh_token: renewable.into(),
        expires_at: now().saturating_add(lifetime),
    })
}

struct Attempt {
    redirect: String,
    state: String,
    verifier: String,
}

impl Attempt {
    fn new(port: u16) -> Result<Self> {
        Ok(Self {
            redirect: format!("http://127.0.0.1:{port}/oauth2/google"),
            state: crypto::encode(&crypto::random::<32>()?)?,
            verifier: crypto::encode(&crypto::random::<32>()?)?,
        })
    }

    fn url(&self, client: &Client, writes: Writes) -> Result<String> {
        let challenge = crypto::encode(&crypto::sha256(self.verifier.as_bytes())?)?;
        Ok(format!(
            "{AUTHORIZE}?{}",
            form(&[
                ("client_id", &client.client_id),
                ("redirect_uri", &self.redirect),
                ("response_type", "code"),
                ("scope", &writes.scopes()),
                ("state", &self.state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("access_type", "offline"),
                ("prompt", "consent"),
            ])
        ))
    }

    fn callback(&self, headers: &str) -> Callback<String> {
        let Some(fields) = callback_fields(headers, &self.redirect, &self.state) else {
            return Callback::Invalid;
        };
        if let Some(error) = fields.get("error") {
            return if error == "access_denied" {
                Callback::Denied
            } else {
                Callback::Rejected
            };
        }
        match fields.get("code") {
            Some(code)
                if !code.is_empty()
                    && code.len() <= 4096
                    && code.bytes().all(|b| b.is_ascii_graphic()) =>
            {
                Callback::Granted(code.clone())
            }
            _ => Callback::Invalid,
        }
    }
}

fn identity(body: &serde_json::Value) -> GoogleResult<Account> {
    let subject = body["sub"]
        .as_str()
        .filter(|value| valid_bearer(value))
        .ok_or(BAD_REPLY)?;
    let email = body["email"]
        .as_str()
        .filter(|email| {
            email.len() <= 254 && email.contains('@') && email.bytes().all(|b| b.is_ascii_graphic())
        })
        .ok_or(BAD_REPLY)?;
    if body["email_verified"].as_bool() != Some(true) {
        return Err(Fault(
            "google_identity",
            "Google did not confirm a verified email address for this account.",
        ));
    }
    let connection_id = crypto::random::<24>()
        .and_then(|bytes| crypto::encode(&bytes))
        .map_err(|_| STORE)?;
    Ok(Account {
        subject: subject.into(),
        email: email.into(),
        connection_id,
    })
}

pub(crate) async fn run(command: Command) -> Result<()> {
    let vault = Vault::open_google()?;
    let transport = Transport::default();
    match command {
        Command::Login {
            client,
            gmail_write,
            calendar_write,
        } => {
            login(
                &vault,
                &transport,
                client.as_deref(),
                Writes {
                    gmail: gmail_write,
                    calendar: calendar_write,
                },
            )
            .await
        }
        Command::Reviewed { receipt } => {
            let lock = vault.lock()?;
            let mut state: State = lock.load_value()?;
            let pending = state
                .receipt
                .as_mut()
                .filter(|r| r.id == receipt && r.outcome.is_none())
                .ok_or_else(|| Error::Setup("No matching uncertain Google receipt.".into()))?;
            pending.outcome = Some("manually reviewed".into());
            lock.save_value(&state)?;
            println!("Receipt marked reviewed locally. No action retried.");
            Ok(())
        }
        Command::Status => {
            let state: State = vault.load_value()?;
            if let Some(r) = &state.receipt {
                println!(
                    "Last Google action {} / {} / {} / event ID {}",
                    r.operation,
                    r.id,
                    r.outcome
                        .as_deref()
                        .unwrap_or("UNCERTAIN - check Google before using google reviewed ID"),
                    r.event_id.as_deref().unwrap_or("-")
                );
                if !r.verified.is_empty() {
                    println!(
                        "Earlier verified series in this batch: {}",
                        r.verified.join(", ")
                    );
                }
            }
            let writes = state.writes();
            if let Some(connection) = state.connection {
                let status = if connection.tokens.expires_at <= now() {
                    "access token expired, renewal required on next approved read"
                } else {
                    "access token recorded locally"
                };
                println!("Google Workspace: {} ({status}).", connection.account.email);
                println!(
                    "Granted scopes (local record) {}. Writes also require --allow-google-writes and exact approval.",
                    writes.scopes()
                );
            } else {
                println!("Google Workspace: signed out. Run 'jarvis google login --client PATH'.");
            }
            Ok(())
        }
        Command::Logout => logout(&vault, &transport).await,
    }
}

async fn login(
    vault: &Vault,
    transport: &Transport,
    path: Option<&Path>,
    writes: Writes,
) -> Result<()> {
    let lock = vault.lock()?;
    let mut saved: State = lock.load_value()?;
    if saved.connection.is_some() {
        return Err(Error::Setup("A Google account is already connected. Run 'jarvis google logout' before reconnecting or switching accounts.".into()));
    }
    let client = match path {
        Some(path) => Client::load(path)?,
        None => saved.client.take().ok_or_else(|| {
            Error::Setup(
                "First-time Google setup requires 'jarvis google login --client PATH'.".into(),
            )
        })?,
    };
    let connection = authorize(
        transport,
        &client,
        writes,
        Duration::from_secs(180),
        open_browser,
        async {
            tokio::signal::ctrl_c().await?;
            Ok(())
        },
    )
    .await?;
    saved.client = Some(client);
    saved.connection = Some(connection);
    persist_login(&lock, &saved)?;
    println!(
        "Google Workspace authorized for {}.",
        saved.account().map_err(setup)?.email
    );
    Ok(())
}

#[cfg(feature = "desktop")]
#[derive(Clone, Copy)]
pub(crate) enum DesktopConsent {
    Google,
    GmailCompose,
}

#[cfg(feature = "desktop")]
pub(crate) async fn connect_desktop(
    writes_enabled: bool,
    consent: DesktopConsent,
    stop: &mut tokio::sync::watch::Receiver<u64>,
) -> Result<()> {
    let vault = Vault::open_google()?;
    connect(
        &vault,
        &Transport::default(),
        writes_enabled,
        consent,
        stop,
        |url| {
            open_browser(url)?;
            crate::desktop::google_waiting(DESKTOP_WAIT.as_secs());
            Ok(())
        },
    )
    .await
}

#[cfg(feature = "desktop")]
async fn connect(
    vault: &Vault,
    transport: &Transport,
    writes_enabled: bool,
    consent: DesktopConsent,
    stop: &mut tokio::sync::watch::Receiver<u64>,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let lock = vault.lock()?;
    let mut saved: State = lock.load_value()?;
    let status = saved.calendar_status(writes_enabled);
    let mut writes = saved.writes();
    match consent {
        DesktopConsent::Google if status.action.is_some() => writes.calendar = writes_enabled,
        DesktopConsent::GmailCompose if status.can_enable_gmail => writes.gmail = true,
        _ => {
            return Err(Error::Setup(
                "This Google authorization is unavailable or already enabled.".into(),
            ));
        }
    }
    let client = match saved.client.take() {
        Some(client) => client,
        None => {
            let path = crate::desktop::select_google_client().await?;
            Client::load(&path).map_err(|_| {
                Error::Setup("Select a valid Google Cloud Desktop OAuth client JSON file.".into())
            })?
        }
    };
    if stop.has_changed().unwrap_or(true) {
        return Err(Error::Cancelled);
    }
    let connection = authorize(transport, &client, writes, DESKTOP_WAIT, open, async {
        let _ = stop.changed().await;
        Ok(())
    })
    .await?;
    if stop.has_changed().unwrap_or(true) {
        return Err(Error::Cancelled);
    }
    if saved
        .connection
        .as_ref()
        .is_some_and(|old| old.account.subject != connection.account.subject)
    {
        return Err(Error::Setup(
            "Choose the same Google account to update Google permissions.".into(),
        ));
    }
    saved.client = Some(client);
    saved.connection = Some(connection);
    persist_login(&lock, &saved)
}

async fn authorize(
    transport: &Transport,
    client: &Client,
    writes: Writes,
    wait: Duration,
    open: impl FnOnce(&str) -> Result<()>,
    cancel: impl std::future::Future<Output = Result<()>>,
) -> Result<Connection> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let attempt = Attempt::new(listener.local_addr()?.port())?;
    open(&attempt.url(client, writes)?)?;
    let callback = loopback(
        &listener,
        |header| attempt.callback(header),
        [
            "Google consent was declined.",
            "Google sign-in failed. Check the OAuth consent screen and test-user configuration.",
        ],
    );
    let code = tokio::select! {
        biased;
        signal = cancel => { signal?; return Err(Error::Cancelled); }
        result = tokio::time::timeout(wait, callback) => {
            result.map_err(|_| Error::Setup("Google sign-in timed out. Close the old browser tab and start a new sign-in in J.A.R.V.I.S.".into()))??
        }
    };
    drop(listener);
    let reply = token_request(
        transport,
        client,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &attempt.verifier),
            ("redirect_uri", &attempt.redirect),
        ],
    )
    .await
    .map_err(setup)?;
    let tokens = login_tokens(&reply, writes)?;
    let profile = transport
        .send(Endpoint::UserInfo, Some(&tokens.access_token), Vec::new())
        .await
        .and_then(|reply| reply.workspace())
        .and_then(|body| identity(&body));
    let account = match profile {
        Ok(account) => account,
        Err(fault) => {
            let _ = revoke(transport, &tokens.refresh_token).await;
            return Err(setup(fault));
        }
    };
    Ok(Connection { account, tokens })
}

fn login_tokens(reply: &Reply, requested: Writes) -> Result<Tokens> {
    let tokens = token_reply(reply, None).map_err(setup)?;
    if tokens.writes != requested {
        return Err(Error::Setup("Granted Workspace scopes do not match the requested capabilities. No new credentials saved. Check Google app permissions, then grant all selected scopes or choose read-only login.".into()));
    }
    Ok(tokens)
}

fn persist_login(lock: &VaultLock<'_>, state: &State) -> Result<()> {
    lock.save_value(state).map_err(|_|Error::Setup("Google granted authorization but the connection could not be saved. Check google status and remove the remote grant in Google Account permissions before reconnecting.".into()))
}

async fn revoke(transport: &Transport, token: &str) -> GoogleResult<()> {
    let reply = transport
        .send(
            Endpoint::Revoke,
            None,
            form(&[("token", token)]).into_bytes(),
        )
        .await?;
    if reply.status == 200 {
        Ok(())
    } else {
        Err(Fault(
            "google_revoke",
            "Google did not confirm revocation. Remove J.A.R.V.I.S. from https://myaccount.google.com/connections.",
        ))
    }
}

async fn logout(vault: &Vault, transport: &Transport) -> Result<()> {
    let lock = vault.lock()?;
    let mut state: State = lock.load_value()?;
    let previous = state.connection.take();
    lock.save_value(&state)?;
    println!("Google credentials cleared locally.");
    if let Some(previous) = previous {
        revoke(transport, &previous.tokens.refresh_token).await.map_err(|_| Error::Setup(
            "Google did not confirm remote revocation. Remove J.A.R.V.I.S. from https://myaccount.google.com/connections.".into()
        ))?;
        println!("Google confirmed grant revocation.");
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn fixture_state(expires_at: u64) -> State {
    State {
        receipt: None,
        client: Some(Client {
            client_id: "id.apps.googleusercontent.com".into(),
            client_secret: "fixture-client-secret".into(),
        }),
        connection: Some(Connection {
            account: Account {
                subject: "subject".into(),
                email: "fixture@example.com".into(),
                connection_id: "fixture-connection".into(),
            },
            tokens: Tokens {
                writes: Writes::default(),
                access_token: "fixture-access".into(),
                refresh_token: "fixture-refresh".into(),
                expires_at,
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::google::Mock;
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc};

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn desktop_google_login_refreshes_calendar_without_switching_accounts() {
        use DesktopConsent::{GmailCompose, Google};
        use std::io::Write;
        for (signed_in, writes_enabled, subject, consent, previous_calendar) in [
            (false, true, "subject", Google, false),
            (false, false, "subject", Google, false),
            (true, true, "subject", Google, false),
            (true, true, "different-account", Google, false),
            (true, true, "subject", GmailCompose, false),
            (true, true, "subject", GmailCompose, true),
            (true, true, "different-account", GmailCompose, true),
        ] {
            let (_tmp, vault) = temp_vault();
            let mut saved = fixture_state(0);
            if !signed_in {
                saved.connection = None;
            }
            let gmail = matches!(consent, GmailCompose);
            if previous_calendar {
                saved.connection.as_mut().unwrap().tokens.writes.calendar = true;
            }
            if gmail {
                assert!(saved.calendar_status(writes_enabled).can_enable_gmail);
                assert!(!saved.calendar_status(false).can_enable_gmail);
            } else {
                assert!(saved.calendar_status(writes_enabled).action.is_some());
            }
            vault.lock().unwrap().save_value(&saved).unwrap();
            let mock = Rc::new(RefCell::new(Mock::default()));
            let transport = Transport {
                mock: Some(mock.clone()),
                ..Default::default()
            };
            let writes = Writes {
                gmail,
                calendar: if gmail {
                    previous_calendar
                } else {
                    writes_enabled
                },
            };
            mock.borrow_mut().reply(
                200,
                json!({
                    "scope":writes.scopes(), "token_type":"Bearer", "expires_in":3600,
                    "access_token":"mock-access", "refresh_token":"mock-refresh"
                }),
            );
            mock.borrow_mut().reply(
                200,
                json!({
                    "sub":subject, "email":"fixture@example.com", "email_verified":true
                }),
            );
            let (_tx, mut stop) = tokio::sync::watch::channel(0);
            let result = connect(&vault, &transport, writes_enabled, consent, &mut stop, |url| {
                assert!(url.contains(&form(&[("scope", &writes.scopes())])));
                assert_eq!(url.contains("calendar.events.owned"), writes.calendar);
                assert_eq!(url.contains("gmail.compose"), gmail);
                let state = url.split("state=").nth(1).unwrap().split('&').next().unwrap();
                let port = url.split("127.0.0.1%3A").nth(1).unwrap().split('%').next().unwrap().parse::<u16>().unwrap();
                let mut socket = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
                write!(socket, "GET /oauth2/google?state={state}&code=fixture HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n")?;
                Ok(())
            }).await;
            let current: State = vault.load_value().unwrap();
            if subject == "different-account" {
                assert!(result.is_err());
                assert!(current.account().unwrap() == saved.account().unwrap());
                assert!(current.writes() == saved.writes());
            } else {
                result.unwrap();
                assert!(current.writes() == writes);
                let status = current.calendar_status(writes_enabled);
                if gmail {
                    assert!(status.gmail_writes && !status.can_enable_gmail);
                    assert_eq!(status.writes, previous_calendar);
                } else {
                    assert!(status.action.is_none());
                    assert!(!status.gmail_writes);
                }
            }
            assert!(matches!(
                mock.borrow().endpoints.as_slice(),
                [Endpoint::Token, Endpoint::UserInfo]
            ));
        }
    }

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn desktop_google_timeout_closes_listener_without_exchanging_credentials() {
        let state = fixture_state(0);
        let transport = Transport::default();
        let result = authorize(
            &transport,
            state.client.as_ref().unwrap(),
            Writes::default(),
            Duration::ZERO,
            |_| Ok(()),
            std::future::pending(),
        )
        .await;
        assert!(matches!(result, Err(Error::Setup(message)) if message.contains("new sign-in")));
        assert_eq!(transport.attempts.get(), 0);
    }

    #[cfg(feature = "desktop")]
    #[tokio::test]
    async fn desktop_google_cancel_releases_vault_without_saving() {
        let (_tmp, vault) = temp_vault();
        let mut saved = fixture_state(0);
        saved.connection = None;
        vault.lock().unwrap().save_value(&saved).unwrap();
        let (tx, mut stop) = tokio::sync::watch::channel(0);
        let transport = Transport::default();
        let result = connect(
            &vault,
            &transport,
            true,
            DesktopConsent::Google,
            &mut stop,
            |_| {
                tx.send_replace(1);
                Ok(())
            },
        )
        .await;
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(transport.attempts.get(), 0);
        assert!(
            vault
                .lock()
                .unwrap()
                .load_value::<State>()
                .unwrap()
                .connection
                .is_none()
        );
    }

    #[test]
    fn google_oauth_pkce_and_state_bind_to_loopback_host_and_path() {
        let attempt = Attempt {
            redirect: "http://127.0.0.1:12345/oauth2/google".into(),
            state: "state-value".into(),
            verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
        };
        let current = fixture_state(0);
        let url = attempt
            .url(current.client.as_ref().unwrap(), Writes::default())
            .unwrap();
        assert!(url.starts_with(AUTHORIZE));
        assert!(url.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("access_type=offline"));
        assert!(!url.contains("fixture-client-secret"));
        assert!(!url.contains(&attempt.verifier));
        let callback = |path, query, host| {
            attempt.callback(&format!("GET {path}?{query} HTTP/1.1\r\nHost: {host}"))
        };
        let path = "/oauth2/google";
        let host = "127.0.0.1:12345";
        assert!(
            matches!(callback(path,"code=one&state=state-value",host), Callback::Granted(code) if code=="one")
        );
        assert!(matches!(
            callback(path, "error=access_denied&state=state-value", host),
            Callback::Denied
        ));
        for result in [
            callback(path, "code=one&state=wrong", host),
            callback(path, "code=one&state=wrong&state=state-value", host),
            callback(path, "code=one&state=state-value", "attacker.invalid"),
            callback("/different", "code=one&state=state-value", host),
        ] {
            assert!(matches!(result, Callback::Invalid));
        }
        assert!(
            identity(&json!({"sub":"1","email":"one@example.com","email_verified":true})).is_ok()
        );
        assert!(
            identity(&json!({"sub":"1","email":"one@example.com","email_verified":false})).is_err()
        );
    }

    fn temp_vault() -> (tempfile::TempDir, Vault) {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&target).unwrap();
        let tmp = tempfile::tempdir_in(target).unwrap();
        let vault = Vault::at(tmp.path().into());
        (tmp, vault)
    }

    #[tokio::test]
    async fn expired_google_credentials_refresh_and_persist_without_disclosing_secrets() {
        let (_tmp, vault) = temp_vault();
        let mock = Rc::new(RefCell::new(Mock::default()));
        let transport = Transport {
            mock: Some(mock.clone()),
            ..Default::default()
        };
        mock.borrow_mut().reply(
            200,
            json!({
                "token_type":"Bearer","access_token":"rotated-access","expires_in":3600,
                "scope":SCOPES.join(" ")
            }),
        );
        mock.borrow_mut().reply(
            400,
            json!({"error":"invalid_grant","error_description":"raw provider secret"}),
        );
        let lock = vault.lock().unwrap();
        let mut state = fixture_state(0);
        lock.save_value(&state).unwrap();
        let account = state.account().ok().unwrap().clone();
        assert!(state.access(&lock, &transport, &account).await.is_ok());
        assert_eq!(state.access_token().ok(), Some("rotated-access"));
        let mut reloaded: State = lock.load_value().unwrap();
        assert_eq!(reloaded.access_token().ok(), Some("rotated-access"));
        assert!(reloaded.access(&lock, &transport, &account).await.is_ok());
        assert_eq!(mock.borrow().calls.len(), 1);
        reloaded.connection.as_mut().unwrap().tokens.expires_at = 0;
        let fault = reloaded
            .access(&lock, &transport, &account)
            .await
            .err()
            .unwrap();
        assert_eq!(fault.0, "google_auth");
        assert!(!fault.1.contains("secret"));
        assert!(lock.load_value::<State>().unwrap().connection.is_none());
        let calls = &mock.borrow().calls;
        assert_eq!(calls[0].0, "oauth2.googleapis.com/token");
        assert!(calls[0].1.is_none());
        assert!(String::from_utf8_lossy(&calls[0].2).contains("grant_type=refresh_token"));
        assert!(String::from_utf8_lossy(&calls[1].2).contains("refresh_token=fixture-refresh"));
    }

    #[tokio::test]
    async fn google_logout_clears_the_vault_even_when_remote_revocation_fails() {
        let (tmp, vault) = temp_vault();
        let mock = Rc::new(RefCell::new(Mock::default()));
        let transport = Transport {
            mock: Some(mock.clone()),
            ..Default::default()
        };
        vault.lock().unwrap().save_value(&fixture_state(0)).unwrap();
        let raw = std::fs::read(tmp.path().join("credentials.dpapi")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("fixture-client-secret"));
        mock.borrow_mut()
            .reply(503, json!({"error":"private failure"}));
        let error = logout(&vault, &transport).await.unwrap_err().to_string();
        assert!(error.contains("remote revocation"));
        assert!(!error.contains("private failure"));
        let state: State = vault.load_value().unwrap();
        assert!(state.connection.is_none());
        assert!(state.client.is_some());
        assert_eq!(mock.borrow().calls[0].0, "oauth2.googleapis.com/revoke");
        vault.lock().unwrap().save_value(&fixture_state(0)).unwrap();
        mock.borrow_mut().reply(200, json!({}));
        logout(&vault, &transport).await.unwrap();
        assert!(vault.load_value::<State>().unwrap().connection.is_none());
    }

    #[test]
    fn google_write_consent_is_explicit_and_refresh_cannot_elevate() {
        let gmail = Writes {
            gmail: true,
            calendar: false,
        };
        let both = Writes {
            gmail: true,
            calendar: true,
        };
        let response = |scopes: Writes| Reply {
            status: 200,
            bytes: serde_json::to_vec(&json!({
            "scope":scopes.scopes(),"access_token":"test-access","refresh_token":"test-refresh",
            "token_type":"Bearer","expires_in":3600}))
            .unwrap(),
        };
        assert!(!Writes::default().scopes().contains(COMPOSE));
        assert!(gmail.scopes().contains(COMPOSE) && !gmail.scopes().contains(OWNED));
        assert!(login_tokens(&response(gmail), both).is_err());
        assert!(login_tokens(&response(both), Writes::default()).is_err());
        let old = login_tokens(&response(gmail), gmail).unwrap();
        assert!(token_reply(&response(both), Some(&old)).unwrap().writes == gmail);
        assert!(
            token_reply(&response(Writes::default()), Some(&old))
                .unwrap()
                .writes
                == Writes::default()
        );
        assert!(login_tokens(&response(both), both).unwrap().writes == both);
    }

    #[test]
    fn google_persistence_failure_is_not_a_successful_login() {
        let (dir, vault) = temp_vault();
        let lock = vault.lock().unwrap();
        std::fs::create_dir(dir.path().join("credentials.dpapi")).unwrap();
        let message = persist_login(&lock, &fixture_state(now() + 3600))
            .unwrap_err()
            .to_string();
        assert!(message.contains("could not be saved") && !message.contains("fixture-access"));
    }

    #[test]
    fn google_tokens_require_all_scopes_and_a_valid_refresh_token() {
        let parse = |body| {
            token_reply(
                &Reply {
                    status: 200,
                    bytes: serde_json::to_vec(&body).unwrap(),
                },
                None,
            )
        };
        let mut reply = json!({
            "scope":SCOPES.join(" "),"access_token":"read","refresh_token":"refresh",
            "token_type":"Bearer","expires_in":3600
        });
        assert!(parse(reply.clone()).is_ok());
        reply["refresh_token"] = json!(null);
        assert_eq!(
            parse(reply.clone()).err().unwrap().0,
            "google_refresh_token"
        );
        reply["scope"] = json!("openid");
        assert_eq!(parse(reply).err().unwrap().0, "google_scope");
    }
}
