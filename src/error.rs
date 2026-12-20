use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Setup(String),
    #[cfg(windows)]
    #[error("{0}")]
    ChatGpt(String),
    #[cfg(windows)]
    #[error("{message}")]
    ChatGptResponse { code: String, message: String },
    #[error("File or stream operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid Codex protocol data during {0}. Update the Codex CLI and retry.")]
    Protocol(&'static str),
    #[error("Codex closed its output. Check 'jarvis doctor' and the installed CLI version.")]
    Disconnected,
    #[error("Timed out during {0}. The provider session will close.")]
    Timeout(&'static str),
    #[error("Codex rejected {method} (RPC {code}). {hint}")]
    Rpc {
        method: &'static str,
        code: i64,
        hint: &'static str,
    },
    #[error("{0}")]
    Turn(&'static str),
    #[error("The request was cancelled.")]
    Cancelled,
}

pub const USAGE_HINT: &str =
    "Check your ChatGPT usage limit and try again when capacity is available.";
pub const AUTH_HINT: &str = "Run 'jarvis login' to renew your ChatGPT session.";
pub const MODEL_HINT: &str = "Run 'jarvis models' and select an available model.";

pub fn rpc_hint(code: i64, message: &str) -> &'static str {
    match code {
        429 => USAGE_HINT,
        401 => AUTH_HINT,
        _ => hint(message),
    }
}

pub fn hint(message: &str) -> &'static str {
    let value = message.to_lowercase();
    if ["quota", "usage", "limit", "429"]
        .into_iter()
        .any(|s| value.contains(s))
    {
        USAGE_HINT
    } else if [
        "auth",
        "login",
        "401",
        "credential",
        "sign in",
        "signed out",
    ]
    .into_iter()
    .any(|s| value.contains(s))
    {
        AUTH_HINT
    } else if value.contains("model") {
        MODEL_HINT
    } else if ["denied", "read-only", "readonly", "permission"]
        .into_iter()
        .any(|s| value.contains(s))
    {
        "Check local permissions and Codex workspace restrictions."
    } else if ["network", "connect", "stream", "transport"]
        .into_iter()
        .any(|s| value.contains(s))
    {
        "Check the network connection and Codex service availability."
    } else {
        "Check 'jarvis doctor' and your Codex configuration."
    }
}
