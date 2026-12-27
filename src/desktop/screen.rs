//! A completed first-turn proposal can only open local review. No observation,
//! action, or previous window identifier is returned to conversation history.
use crate::agent::application_ui::guidance::Anchor;
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::RefCell;

pub(crate) const TOOL: &str = "open_window_assistant";
const MISSING: &str = "No single eligible window. Restore the app and summon Quick Ask over it, or use the drawing shortcut on that window.";

#[derive(Clone)]
pub(crate) struct Launch {
    pub anchor: Anchor,
    pub(super) intro: Intro,
}
#[derive(Clone, Serialize)]
pub(super) struct Intro {
    pub question: String,
    pub review: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    executable: String,
    review: bool,
}
fn parse(raw: &str, question: &str) -> Result<Choice> {
    let invalid = Error::Turn("Ask about one open Windows app in a short message.");
    if raw.len() > 512
        || question.trim().is_empty()
        || question.chars().count() > 600
        || question.chars().any(char::is_control)
    {
        return Err(invalid);
    }
    let choice: Choice =
        serde_json::from_str(raw).map_err(|_| Error::Turn("Invalid window request."))?;
    let app = &choice.executable;
    if !app.is_empty()
        && (!(5..=100).contains(&app.len())
            || !app.to_ascii_lowercase().ends_with(".exe")
            || !app
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
            || app.contains(".."))
    {
        return Err(invalid);
    }
    Ok(choice)
}

tokio::task_local! {
    static ROUTE: (Option<Anchor>, bool, RefCell<Option<Launch>>);
}

pub(crate) async fn route<T>(
    previous: Option<Anchor>,
    control: bool,
    turn: impl Future<Output = T>,
) -> (T, Option<Launch>) {
    ROUTE
        .scope((previous, control, RefCell::new(None)), async {
            let result = turn.await;
            (result, ROUTE.with(|s| s.2.take()))
        })
        .await
}
pub(crate) fn definition() -> Option<Value> {
    ROUTE.try_with(|_|json!({
        "type":"function","name":TOOL,"strict":true,
        "description":"Call alone first to guide or propose native actions in an open Windows app. For show me how to calculate use CalculatorApp.exe. For this window use empty executable (Quick Ask). Set review true only for explicit requests to perform actions, false for guidance. Opens local approval UI only.",
        "parameters":{"type":"object","additionalProperties":false,"required":["executable","review"],
            "properties":{"executable":{"type":"string"},"review":{"type":"boolean"}}}
    })).ok()
}

pub(crate) async fn propose(raw: &str, question: &str) -> Result<String> {
    let choice = parse(raw, question)?;
    let (previous, control) = ROUTE
        .try_with(|s| (s.0.clone(), s.1))
        .map_err(|_| Error::Turn(MISSING))?;
    if choice.review && !control {
        return Err(Error::Turn(
            "Native actions need --allow-ui-inspection and --allow-ui-control at launch. Guidance remains read-only.",
        ));
    }
    let anchor = if choice.executable.is_empty() {
        previous
    } else {
        tokio::task::spawn_blocking(move || Anchor::named(&choice.executable))
            .await
            .ok()
            .flatten()
    }
    .filter(|app| app.current().is_some())
    .ok_or(Error::Turn(MISSING))?;
    ROUTE.with(|s| {
        s.2.replace(Some(Launch {
            anchor,
            intro: Intro {
                question: question.to_owned(),
                review: choice.review,
            },
        }))
    });
    Ok(if choice.review {
        "Review the window, then choose Review action. Nothing has been executed."
    } else {
        "Check the window in the guide. Inspection requires approval and guidance is read-only."
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn screen_route_is_scoped_and_rejects_ambiguous_untrusted_input() {
        assert!(definition().is_none());
        let (_, launch) = route(None, false, async {
            assert_eq!(definition().unwrap()["name"], TOOL);
            let raw = r#"{"executable":"CalculatorApp.exe","review":false}"#;
            assert!(!parse(raw, "show me").unwrap().review);
            for app in ["..", "*.exe", "C:/bad.exe", "a.exe & b.exe", "bad"] {
                assert!(parse(&json!({"executable":app,"review":true}).to_string(), "do").is_err());
            }
            assert!(parse(r#"{"executable":"","approved":true,"review":true}"#, "do").is_err());
            assert!(
                propose(r#"{"executable":"","review":false}"#, "here")
                    .await
                    .is_err()
            );
            assert!(
                propose(r#"{"executable":"CalculatorApp.exe","review":true}"#, "do")
                    .await
                    .is_err()
            );
        })
        .await;
        assert!(launch.is_none());
        assert!(definition().is_none());
    }
}
