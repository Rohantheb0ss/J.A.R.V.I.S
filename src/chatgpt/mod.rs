pub(crate) mod auth;
mod calls;
pub(crate) mod crypto;
mod diagnostics;
pub(crate) mod http;
#[cfg(test)]
pub(crate) mod schema_tests;
mod stream;
pub(crate) mod vault;

use crate::terminal::safe_text;
use crate::{
    config::{ChatGptConfig, Config},
    error::{Error, Result},
    provider::{Account, Effort, Model, Provider},
};
use auth::{Auth, Authorization};
pub(crate) use calls::{FunctionCall, NAMESPACE};
use clap::Subcommand;
pub(crate) use crypto::sha256_reader;
use http::Endpoint;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    future::Future,
    io::Write,
    time::Duration,
};
pub(crate) use stream::Completion;
use tokio::time::timeout;
use vault::Profile;

const BODY_LIMIT: usize = 4 * 1024 * 1024;
const HISTORY_BYTES: usize = 512 * 1024;
const PROMPT_LIMIT: usize = 64 * 1024;
const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Continue with ChatGPT in the system browser
    Login {
        #[arg(long, conflicts_with = "profile")]
        new: bool,
        #[arg(long)]
        profile: Option<u32>,
        #[arg(long)]
        consent: bool,
    },
    /// Show local sign-in and plan permission
    Status,
    /// List saved ChatGPT profiles
    Profiles,
    /// Select a saved ChatGPT profile
    Select { profile: u32 },
    /// List models for the authorized ChatGPT plan
    Models,
    /// Save a model slug and optional reasoning effort
    Model { id: String, effort: Option<String> },
    /// Stream one response using the selected ChatGPT plan
    Ask { prompt: String },
    /// Start interactive ChatGPT Plan chat
    Chat,
    /// Revoke the renewable session and clear local credentials
    Logout,
}

pub(crate) struct Client {
    auth: Auth,
    profile: Option<u32>,
    history: History,
    request_timeout: Duration,
    turn_timeout: Duration,
}

impl Client {
    #[cfg(feature = "desktop")]
    pub(crate) fn notebook_profile(&self) -> Result<(u32, [u8; 32])> {
        let state = self.auth.state()?;
        let profile = state
            .active()
            .filter(|p| p.tokens.as_ref().is_some_and(|t| t.permits_plan()))
            .ok_or_else(|| fail("Sign in with ChatGPT before opening a notebook."))?;
        Ok((profile.number, auth::profile_key(profile)?))
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_profiles(&self) -> Result<serde_json::Value> {
        let state = self.auth.state()?;
        let profiles: Vec<_> = state
            .profiles
            .iter()
            .map(|profile| {
                serde_json::json!({
                    "number":profile.number,"active":state.active==Some(profile.number),
                    "label":profile_label(profile)
                })
            })
            .collect();
        Ok(serde_json::json!(profiles))
    }
    pub fn new(cfg: &Config) -> Result<Self> {
        let request_timeout = Duration::from_secs(cfg.request_timeout_secs);
        Ok(Self {
            auth: Auth::open(request_timeout)?,
            profile: None,
            history: History::new(cfg.chatgpt.history_turns),
            request_timeout,
            turn_timeout: Duration::from_secs(cfg.turn_timeout_secs),
        })
    }

    pub async fn login(&self, profile: Option<u32>, new: bool, consent: bool) -> Result<()> {
        tokio::select! {
            result = self.auth.login(profile, new, consent) => result,
            signal = tokio::signal::ctrl_c() => { signal?; Err(Error::Cancelled) }
        }
    }

    pub async fn logout(&self) -> Result<()> {
        self.auth.logout().await
    }

    pub fn select_profile(&self, number: u32) -> Result<()> {
        self.auth.select(number)?;
        println!("Selected ChatGPT profile {number}.");
        Ok(())
    }

    pub fn profiles(&self) -> Result<()> {
        let state = self.auth.state()?;
        if state.profiles.is_empty() {
            println!("No saved ChatGPT profiles. Run 'jarvis chatgpt login'.");
        }
        for profile in &state.profiles {
            let active = if Some(profile.number) == state.active {
                " (active)"
            } else {
                ""
            };
            println!(
                "Profile {}{} | {}",
                profile.number,
                active,
                profile_label(profile)
            );
        }
        Ok(())
    }

    pub fn display_status(&self, cfg: &ChatGptConfig) -> Result<()> {
        let state = self.auth.state()?;
        let label = state.active().map_or_else(
            || "Signed out. Run 'jarvis chatgpt login'.".into(),
            profile_label,
        );
        println!("Native ChatGPT: {label}");
        println!(
            "Model: {}",
            cfg.model.as_deref().unwrap_or(crate::config::NATIVE_MODEL)
        );
        println!(
            "Reasoning: {}",
            cfg.reasoning_effort
                .as_deref()
                .unwrap_or(crate::config::NATIVE_EFFORT)
        );
        println!("Manage usage at {USAGE_URL}");
        Ok(())
    }

    async fn authorization(&mut self) -> Result<Authorization> {
        let access = self.auth.access(self.profile).await?;
        self.profile = Some(access.profile);
        Ok(access)
    }

    async fn inference(
        &self,
        access: &Authorization,
        body: Vec<u8>,
        out: &mut impl Write,
        agent: bool,
    ) -> Result<Completion> {
        let response = timeout(
            self.request_timeout,
            http::request(Endpoint::Responses, Some(&access.token), body),
        )
        .await
        .map_err(|_| {
            response_error("timeout", "Opening the ChatGPT response stream timed out.")
        })??;
        stream::receive(response, out, &access.token, agent).await
    }

    pub(crate) async fn agent_session(&mut self) -> Result<AgentSession<'_>> {
        let access = self.authorization().await?;
        Ok(AgentSession {
            client: self,
            access,
        })
    }

    async fn fetch_models(&self, access: &Authorization) -> Result<Vec<Model>> {
        timeout(self.request_timeout, async {
            let mut response =
                http::request(Endpoint::Models, Some(&access.token), Vec::new()).await?;
            if response.status != 200 {
                let content_type = response.content_type();
                return Err(diagnostics::http_failure(
                    &mut response,
                    &content_type,
                    "OpenAI rejected the ChatGPT model catalog request.",
                    &access.token,
                    Vec::new(),
                )
                .await);
            }
            let raw = response.bytes(BODY_LIMIT).await?;
            let json = serde_json::from_slice(&raw)
                .map_err(|_| fail("OpenAI returned an invalid ChatGPT model catalog."))?;
            model_catalog(&json)
        })
        .await
        .map_err(|_| response_error("timeout", "The ChatGPT model catalog request timed out."))?
    }
}

pub(crate) struct AgentSession<'a> {
    client: &'a Client,
    access: Authorization,
}

impl AgentSession<'_> {
    #[cfg(feature = "desktop")]
    pub(crate) fn profile_key(&self) -> Option<[u8; 32]> {
        self.access.profile_key
    }

    pub(crate) async fn models(&self) -> Result<Vec<Model>> {
        self.client.fetch_models(&self.access).await
    }

    pub(crate) async fn round(&self, body: Vec<u8>, output: &mut impl Write) -> Result<Completion> {
        timeout(
            self.client.turn_timeout,
            self.client.inference(&self.access, body, output, true),
        )
        .await
        .map_err(|_| response_error("timeout", "The ChatGPT response timed out."))?
    }
}

impl Provider for Client {
    fn name(&self) -> &'static str {
        "Native ChatGPT"
    }

    async fn account(&mut self) -> Result<Account> {
        let state = self.auth.state()?;
        let profile = match self.profile {
            Some(number) => state
                .profiles
                .iter()
                .find(|profile| profile.number == number),
            None => state.active(),
        };
        Ok(match profile {
            Some(profile) if profile.tokens.is_some() => Account::ChatGpt(profile_label(profile)),
            _ => Account::SignedOut,
        })
    }

    async fn models(&mut self) -> Result<Vec<Model>> {
        let access = self.authorization().await?;
        self.fetch_models(&access).await
    }

    async fn new_conversation(&mut self) -> Result<()> {
        self.history.turns.clear();
        Ok(())
    }

    async fn send(
        &mut self,
        prompt: &str,
        model: &str,
        effort: Option<&str>,
        out: &mut impl Write,
        cancel: impl Future<Output = ()>,
    ) -> Result<()> {
        let body = self.history.request(prompt, model, effort)?;
        // Finish token rotation and its atomic write even if Ctrl+C arrives during refresh.
        let access = self.authorization().await?;
        let done = interruptible(cancel, async {
            timeout(self.turn_timeout, self.inference(&access, body, out, false))
                .await
                .map_err(|_| fail("The ChatGPT response timed out."))?
        })
        .await?;
        writeln!(out)?;
        out.flush()?;
        if let (Some(input), Some(output)) = (done.input_tokens, done.output_tokens) {
            eprintln!("ChatGPT usage: {input} input tokens, {output} output tokens.");
        }
        self.history.keep(prompt.to_owned(), done.answer);
        Ok(())
    }
}

async fn interruptible<T>(
    cancel: impl Future<Output = ()>,
    operation: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = cancel => Err(Error::Cancelled),
        result = operation => result,
    }
}

fn profile_label(profile: &Profile) -> String {
    let auth = match &profile.tokens {
        None => "signed out",
        Some(tokens) if !tokens.permits_plan() => {
            "identity verified, plan usage permission missing"
        }
        Some(tokens) if tokens.expires_at <= auth::now() && tokens.refresh.is_none() => {
            "expired, sign in again"
        }
        Some(tokens) if tokens.expires_at <= auth::now() => {
            "plan permission saved, token refresh required"
        }
        Some(_) => "plan permission granted, live admission checked on request",
    };
    let account = profile
        .identity
        .email
        .as_deref()
        .and_then(|email| {
            let (local, domain) = email.split_once('@')?;
            let first = local.chars().next().filter(|c| c.is_ascii_alphanumeric())?;
            if !domain
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            {
                return None;
            }
            Some(format!(" ({first}***@{domain})"))
        })
        .unwrap_or_default();
    format!("profile {}{account}, {auth}", profile.number)
}

pub(crate) fn diagnostic() -> String {
    let state = Auth::open(Duration::from_secs(5)).and_then(|auth| auth.state());
    match state {
        Ok(state) => state.active().map_or_else(
            || "Signed out".into(),
            |profile| match &profile.tokens {
                None => "Signed out".into(),
                Some(t) if !t.permits_plan() => "Identity verified, plan permission missing".into(),
                Some(t) if t.expires_at <= auth::now() && t.refresh.is_none() => {
                    "Expired, sign in again".into()
                }
                Some(t) if t.expires_at <= auth::now() => "Token refresh required".into(),
                Some(_) => "Plan permission granted. Local status only.".into(),
            },
        ),
        Err(e) => e.to_string(),
    }
}

pub(crate) fn selection<'a>(
    catalog: &'a [Model],
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<&'a Model> {
    let slug = model.unwrap_or(crate::config::NATIVE_MODEL);
    let selected = catalog.iter().find(|entry| entry.model == slug).ok_or_else(|| {
        fail(format!("Native ChatGPT model {} is unavailable for this profile. Run 'jarvis chatgpt models' and explicitly select an available model.", safe_text(slug)))
    })?;
    if let Some(effort) = effort
        && (!EFFORTS.contains(&effort)
            || !selected.supported_reasoning_efforts.is_empty()
                && !selected
                    .supported_reasoning_efforts
                    .iter()
                    .any(|level| level.reasoning_effort == effort))
    {
        return Err(fail(format!(
            "Native ChatGPT model {} does not support reasoning effort {}. Run 'jarvis chatgpt models' and explicitly choose a supported effort.",
            selected.model,
            safe_text(effort)
        )));
    }
    Ok(selected)
}

fn model_catalog(json: &Value) -> Result<Vec<Model>> {
    let models = json["models"]
        .as_array()
        .ok_or_else(|| fail("ChatGPT returned an unexpected account model catalog."))?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for model in models.iter().filter(|m| m["visibility"] == "list") {
        let Some(slug) = model["slug"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 200
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
        }) else {
            continue;
        };
        if !seen.insert(slug) {
            continue;
        }
        // The documented list guarantees slugs and display names. Honor advertised effort levels if present.
        let efforts = model["supported_reasoning_levels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value["effort"].as_str())
            .filter(|effort| EFFORTS.contains(effort))
            .map(|effort| Effort {
                reasoning_effort: effort.into(),
            })
            .collect();
        let display_name = model["display_name"]
            .as_str()
            .filter(|name| !name.trim().is_empty() && name.len() <= 200)
            .map(|name| safe_text(name).replace(['\n', '\t'], " "));
        result.push(Model {
            model: slug.into(),
            image_input: model["input_modalities"]
                .as_array()
                .map(|types| types.iter().any(|value| value == "image")),
            display_name,
            is_default: result.is_empty(),
            supported_reasoning_efforts: efforts,
        });
    }
    if result.is_empty() {
        return Err(fail(
            "OpenAI returned no listed models for the authorized ChatGPT profile.",
        ));
    }
    Ok(result)
}

fn provider_guidance(status: Option<u32>, error: &Value) -> (&str, &'static str) {
    match error["code"].as_str().unwrap_or_default() {
        "subscription_sharing_user_not_eligible" => (
            "subscription_sharing_user_not_eligible",
            "ChatGPT plan usage is unavailable for this account, workspace, or policy.",
        ),
        "subscription_sharing_usage_limit_exceeded" => (
            "subscription_sharing_usage_limit_exceeded",
            "ChatGPT usage limit reached. Manage usage at https://chatgpt.com/settings/usage.",
        ),
        "rate_limit_exceeded" => (
            "rate_limit_exceeded",
            "OpenAI rate limited this request. Wait before trying again.",
        ),
        "subscription_sharing_usage_unavailable" => (
            "subscription_sharing_usage_unavailable",
            "ChatGPT usage could not be checked. Try again later.",
        ),
        "subscription_sharing_unsupported_capability" => (
            "subscription_sharing_unsupported_capability",
            "This model or request option is unavailable for direct ChatGPT plan usage. Check your selected model and reasoning effort.",
        ),
        "subscription_sharing_route_not_supported" => (
            "subscription_sharing_route_not_supported",
            "OpenAI did not admit this request on the direct ChatGPT plan route.",
        ),
        "subscription_sharing_invalid_user" => (
            "subscription_sharing_invalid_user",
            "OpenAI could not validate the subscriber. Check the profile and whether app access was revoked in ChatGPT Settings.",
        ),
        code @ ("chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context") => (
            code,
            "The ChatGPT grant does not authorize this operation. Check plan consent and app access.",
        ),
        "subscription_sharing_user_unavailable" => (
            "subscription_sharing_user_unavailable",
            "OpenAI could not load the selected ChatGPT account or workspace. Try again later.",
        ),
        "model_not_found" | "unsupported_model" => (
            "model_unavailable",
            "The model is unavailable. See 'jarvis chatgpt models'.",
        ),
        "unsupported_image_input" => (
            "image_input_unsupported",
            "The requested image input is unsupported.",
        ),
        _ if error["param"] == "reasoning.effort" => (
            "reasoning.effort",
            "This model rejected the configured reasoning effort. Explicitly select a supported effort.",
        ),
        _ => match status {
            Some(401) => (
                "unauthorized",
                "OpenAI rejected the signed identity or plan permission. Check the profile and sign in again if needed.",
            ),
            Some(403) => (
                "forbidden",
                "OpenAI blocked direct ChatGPT use under an account, workspace, or serving policy.",
            ),
            Some(429) => (
                "usage_limit",
                "ChatGPT usage or request limit reached. Manage usage at https://chatgpt.com/settings/usage.",
            ),
            Some(503) => (
                "direct_route_unavailable",
                "The direct ChatGPT plan route is unavailable or is disabled. Try again later.",
            ),
            _ => ("provider_error", "The OpenAI request failed."),
        },
    }
}

fn provider_error(status: Option<u32>, error: &Value, request_id: Option<&str>) -> Error {
    let (code, detail) = provider_guidance(status, error);
    let http = status.map_or_else(String::new, |status| format!(" HTTP {status}."));
    let param = match error["param"].as_str() {
        Some("model") => " Parameter model.",
        Some("reasoning") | Some("reasoning.effort") => " Parameter reasoning effort.",
        Some("service_tier") => " Parameter service tier.",
        _ => "",
    };
    let request = request_id.map_or_else(String::new, |id| format!(" Request {id}."));
    response_error(code, format!("{detail} ({code}).{http}{param}{request}"))
}

fn missing_terminal() -> Error {
    response_error(
        "disconnected",
        "The ChatGPT stream ended before response.completed.",
    )
}

fn response_error(code: &str, message: impl Into<String>) -> Error {
    Error::ChatGptResponse {
        code: code.into(),
        message: message.into(),
    }
}

struct History {
    max_turns: usize,
    turns: VecDeque<(String, String)>,
}

impl History {
    fn new(max_turns: usize) -> Self {
        Self {
            max_turns,
            turns: VecDeque::new(),
        }
    }

    fn request(&self, prompt: &str, model: &str, effort: Option<&str>) -> Result<Vec<u8>> {
        if prompt.trim().is_empty() || prompt.len() > PROMPT_LIMIT {
            return Err(fail("Enter a non-empty ChatGPT prompt of at most 64 KiB."));
        }
        let mut input = Vec::new();
        for (user, assistant) in &self.turns {
            input.push(json!({"role":"user","content":user}));
            input.push(json!({"role":"assistant","content":assistant}));
        }
        input.push(json!({"role":"user","content":prompt}));
        let body = request_body(model, effort, &input);
        serde_json::to_vec(&body).map_err(|_| fail("Cannot encode the ChatGPT inference request."))
    }

    fn keep(&mut self, prompt: String, answer: String) {
        self.turns.push_back((prompt, answer));
        while self.turns.len() > self.max_turns
            || self
                .turns
                .iter()
                .map(|(p, a)| p.len() + a.len())
                .sum::<usize>()
                > HISTORY_BYTES
        {
            self.turns.pop_front();
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct RequestBody<'a> {
    model: &'a str,
    input: &'a [Value],
    store: bool,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Reasoning<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<&'a Value>,
}

#[derive(serde::Serialize)]
struct Reasoning<'a> {
    effort: &'a str,
}

pub(crate) fn request_body<'a>(
    model: &'a str,
    effort: Option<&'a str>,
    input: &'a [Value],
) -> RequestBody<'a> {
    RequestBody {
        model,
        input,
        store: false,
        stream: true,
        reasoning: effort.map(|effort| Reasoning { effort }),
        instructions: None,
        tools: None,
    }
}

pub(super) fn fail(message: impl Into<String>) -> Error {
    Error::ChatGpt(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vision_catalog_distinguishes_supported_unsupported_and_unreported_input() {
        let catalog = model_catalog(&json!({"models":[
            {"slug":"test-a","visibility":"list","input_modalities":["text","image"]},
            {"slug":"test-b","visibility":"list","input_modalities":["text"]},
            {"slug":"test-c","visibility":"list"}
        ]}))
        .unwrap();
        assert_eq!(
            catalog
                .iter()
                .map(|model| model.image_input)
                .collect::<Vec<_>>(),
            [Some(true), Some(false), None]
        );
    }

    #[test]
    fn account_catalog_filters_hidden_slugs_and_keeps_server_order() {
        let catalog = model_catalog(&json!({"models":[
            {"slug":"hidden","visibility":"hidden"},
            {"slug":"example-1","display_name":"General","visibility":"list"},
            {"slug":"example-1","display_name":"Duplicate","visibility":"list"},
            {"slug":"example-2","visibility":"list","supported_reasoning_levels":[{"effort":"low"}]},
            {"slug":"fake\naccount","visibility":"list"}
        ]})).unwrap();
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog[0].display_name.as_deref(), Some("General"));
        let error = selection(&catalog, None, Some("medium")).unwrap_err();
        assert!(error.to_string().contains("gpt-6.2-sol is unavailable"));
        assert_eq!(
            selection(&catalog, Some("example-2"), Some("low"))
                .unwrap()
                .model,
            "example-2"
        );
        assert!(selection(&catalog, Some("example-2"), Some("high")).is_err());
        assert!(selection(&catalog, Some("example-2"), Some("invalid")).is_err());
        assert!(selection(&catalog, Some("unavailable"), None).is_err());
        assert!(model_catalog(&json!({"data":[]})).is_err());
    }

    #[test]
    fn native_selection_uses_sol_even_when_astra_is_listed_first() {
        use crate::config::{ChatGptConfig, NATIVE_EFFORT, NATIVE_MODEL};
        let catalog = model_catalog(&json!({"models":[
            {"slug":"gpt-6.3-astra","visibility":"list"},
            {"slug":NATIVE_MODEL,"visibility":"list","supported_reasoning_levels":[{"effort":NATIVE_EFFORT}]}
        ]})).unwrap();
        let config = ChatGptConfig::default();
        let select = |catalog| {
            selection(
                catalog,
                config.model.as_deref(),
                config.reasoning_effort.as_deref(),
            )
        };
        assert_eq!(select(&catalog).unwrap().model, NATIVE_MODEL);
        assert!(
            select(&catalog[..1])
                .unwrap_err()
                .to_string()
                .contains("gpt-6.2-sol is unavailable")
        );
        assert!(
            selection(&catalog, Some(NATIVE_MODEL), Some("high"))
                .unwrap_err()
                .to_string()
                .contains("does not support reasoning effort high")
        );
        assert_eq!(
            selection(&catalog, Some("gpt-6.3-astra"), Some("medium"))
                .unwrap()
                .model,
            "gpt-6.3-astra"
        );
    }

    #[test]
    fn request_uses_bounded_local_history_and_preview_fields() {
        let mut history = History::new(1);
        history.keep("dropped".into(), "earlier response".into());
        history.keep("My name is Alice.".into(), "Hello Alice.".into());
        let request: Value = serde_json::from_slice(
            &history
                .request("What is my name?", "example-1", Some("low"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            request,
            json!({"model":"example-1","stream":true,"store":false,"reasoning":{"effort":"low"},"input":[{"role":"user","content":"My name is Alice."},{"role":"assistant","content":"Hello Alice."},{"role":"user","content":"What is my name?"}]})
        );
        let request: Value =
            serde_json::from_slice(&history.request("Another turn", "example-1", None).unwrap())
                .unwrap();
        assert!(request.get("reasoning").is_none());
        history.keep("a".into(), "b".repeat(HISTORY_BYTES));
        assert!(history.turns.is_empty());
        assert!(history.request(" ", "example-1", None).is_err());
        assert!(
            history
                .request(&"a".repeat(PROMPT_LIMIT + 1), "example-1", None)
                .is_err()
        );
    }

    #[tokio::test]
    async fn cancellation_drops_active_request_and_next_request_can_complete() {
        struct ObserveDrop(tokio::sync::oneshot::Sender<()>);
        let (closed, receive_closed) = tokio::sync::oneshot::channel();
        let (active, receive_active) = tokio::sync::oneshot::channel();
        let guard = ObserveDrop(closed);
        let result: Result<()> = interruptible(
            async {
                receive_active.await.unwrap();
            },
            async {
                let ObserveDrop(_guard) = guard;
                active.send(()).unwrap();
                std::future::pending().await
            },
        )
        .await;
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(receive_closed.await.is_err());
        assert_eq!(
            interruptible(std::future::pending(), async { Ok(42) })
                .await
                .unwrap(),
            42
        );
    }

    #[test]
    fn provider_errors_separate_usage_eligibility_and_disconnect() {
        let usage = provider_error(
            Some(429),
            &json!({"code":"subscription_sharing_usage_limit_exceeded","message":"private-value"}),
            Some("req_fixture"),
        )
        .to_string();
        assert!(usage.contains("subscription_sharing_usage_limit_exceeded"));
        assert!(usage.contains(USAGE_URL));
        assert!(usage.contains("req_fixture"));
        assert!(!usage.contains("private-value"));
        assert!(
            provider_error(
                Some(403),
                &json!({"code":"subscription_sharing_user_not_eligible"}),
                None
            )
            .to_string()
            .contains("account, workspace, or policy")
        );
        assert!(
            missing_terminal()
                .to_string()
                .contains("ended before response.completed")
        );
    }
}
