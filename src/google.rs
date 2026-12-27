//! Locally approved Google Workspace operations for typed conversations.
mod oauth;
mod workspace;
#[cfg(feature = "desktop")]
pub(crate) use workspace::timetable;

#[cfg(feature = "desktop")]
pub(crate) use oauth::{CalendarStatus, DesktopConsent, calendar_setup, connect_desktop};
pub(crate) use oauth::{Command, run};
#[cfg(test)]
pub(crate) use workspace::fixture;
pub(crate) use workspace::{GUIDE, References, Turn, is_read, is_tool, local_policy};

use crate::{chatgpt::http, error::Error, interaction::Fault};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Post,
    Put,
    Patch,
    Delete,
}

#[derive(Clone)]
pub(crate) enum Endpoint {
    Token,
    Revoke,
    UserInfo,
    Gmail(String),
    Events(String),
    FreeBusy,
    GmailWrite(Method, String),
    EventWrite(Method, String, Option<String>),
}

impl Endpoint {
    pub(crate) fn location(&self) -> (&'static str, &str) {
        match self {
            Self::Token => ("oauth2.googleapis.com", "/token"),
            Self::Revoke => ("oauth2.googleapis.com", "/revoke"),
            Self::UserInfo => ("openidconnect.googleapis.com", "/v1/userinfo"),
            Self::Gmail(path) | Self::GmailWrite(_, path) => ("gmail.googleapis.com", path),
            Self::Events(path) | Self::EventWrite(_, path, _) => ("www.googleapis.com", path),
            Self::FreeBusy => ("www.googleapis.com", "/calendar/v3/freeBusy"),
        }
    }
}

type Result<T> = std::result::Result<T, Fault>;
const REPLY_LIMIT: usize = 512 * 1024;
const NETWORK_TIMEOUT: Duration = Duration::from_secs(12);
const DENIED: Fault = Fault(
    "permission_denied",
    "Local approval for this Google operation was denied, withdrawn, or expired.",
);
const BAD_REPLY: Fault = Fault(
    "google_invalid_response",
    "Google returned invalid or oversized Workspace data.",
);

struct Reply {
    status: u32,
    bytes: Vec<u8>,
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.bytes.fill(0);
    }
}

impl Reply {
    fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.bytes).map_err(|_| BAD_REPLY)
    }

    fn workspace(&self) -> Result<Value> {
        match self.status {
            200 => {
                let value = self.json()?;
                if value.is_object() && value.get("error").is_none() {
                    Ok(value)
                } else {
                    Err(BAD_REPLY)
                }
            }
            401 => Err(Fault(
                "google_auth",
                "Google rejected authorization. Run 'jarvis google logout', then 'jarvis google login'.",
            )),
            403 if self.rate_limited() => Err(rate_error()),
            403 => Err(Fault(
                "google_access",
                "Google denied this operation. Check API activation, consent scopes, and access to the selected calendar.",
            )),
            409 | 412 => Err(Fault(
                "google_changed",
                "Resource conflict or stale version. Inspect the current resource before a new approval.",
            )),
            404 => Err(Fault(
                "google_not_found",
                "Google could not find the selected message, draft, event or calendar.",
            )),
            429 => Err(rate_error()),
            500..=599 => Err(Fault(
                "google_unavailable",
                "Google Workspace is temporarily unavailable.",
            )),
            _ => Err(Fault(
                "google_request",
                "Google rejected the Workspace request. Check the query, date range, calendar, or page token.",
            )),
        }
    }

    fn rate_limited(&self) -> bool {
        self.json().ok().is_some_and(|value| {
            value["error"]["errors"].as_array().is_some_and(|errors| {
                errors.iter().any(|error| {
                    matches!(
                        error["reason"].as_str(),
                        Some("rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded")
                    )
                })
            })
        })
    }
}

fn rate_error() -> Fault {
    Fault(
        "google_rate_limit",
        "Google's quota was reached. Try again later.",
    )
}

fn setup(fault: Fault) -> Error {
    Error::Setup(fault.1.into())
}

#[derive(Clone, Default)]
struct Transport {
    attempts: std::cell::Cell<usize>,
    #[cfg(test)]
    mock: Option<std::rc::Rc<std::cell::RefCell<Mock>>>,
}

impl Transport {
    async fn send(&self, endpoint: Endpoint, bearer: Option<&str>, body: Vec<u8>) -> Result<Reply> {
        self.attempts.set(self.attempts.get() + 1);
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            tokio::task::yield_now().await;
            let (reply, pause) = {
                let mut mock = mock.borrow_mut();
                let (host, path) = endpoint.location();
                mock.endpoints.push(endpoint.clone());
                mock.calls
                    .push((format!("{host}{path}"), bearer.map(str::to_owned), body));
                (
                    mock.replies.pop_front().expect("unexpected HTTP request"),
                    mock.pause_after_dispatch.take(),
                )
            };
            if let Some((dispatched, resume)) = pause {
                dispatched.send(()).expect("dispatch observer dropped");
                resume.await.expect("mock response release dropped");
            }
            return if reply.bytes.len() > REPLY_LIMIT {
                Err(BAD_REPLY)
            } else {
                Ok(reply)
            };
        }
        tokio::time::timeout(NETWORK_TIMEOUT, async {
            let mut response = http::request(http::Endpoint::Google(endpoint), bearer, body)
                .await
                .map_err(|_| Fault("google_network", "Could not connect to Google over HTTPS."))?;
            let status = response.status;
            let bytes = response.bytes(REPLY_LIMIT).await.map_err(|_| BAD_REPLY)?;
            Ok(Reply { status, bytes })
        })
        .await
        .map_err(|_| Fault("google_timeout", "The Google HTTPS request timed out."))?
    }
}

#[cfg(test)]
#[derive(Default)]
struct Mock {
    endpoints: Vec<Endpoint>,
    calls: Vec<(String, Option<String>, Vec<u8>)>,
    replies: std::collections::VecDeque<Reply>,
    pause_after_dispatch: Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
}

#[cfg(test)]
impl Mock {
    fn reply(&mut self, status: u32, body: Value) {
        self.replies.push_back(Reply {
            status,
            bytes: serde_json::to_vec(&body).unwrap(),
        });
    }
}
