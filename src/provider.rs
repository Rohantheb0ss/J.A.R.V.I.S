use crate::error::{Error, Result};
use serde::Deserialize;
use std::{future::Future, io::Write};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub model: String,
    #[cfg(windows)]
    #[serde(skip)]
    pub image_input: Option<bool>,
    pub display_name: Option<String>,
    pub is_default: bool,
    pub supported_reasoning_efforts: Vec<Effort>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Effort {
    pub reasoning_effort: String,
}

pub fn select<'a>(
    catalog: &'a [Model],
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<&'a Model> {
    let selected = match model {
        Some(id) => catalog.iter().find(|m| m.model == id),
        None => catalog.iter().find(|m| m.is_default),
    }.ok_or_else(|| Error::Setup("Model unavailable or catalog has no default. Run 'jarvis models' and select a listed ID.".into()))?;
    if let Some(level) = effort
        && !selected
            .supported_reasoning_efforts
            .iter()
            .any(|e| e.reasoning_effort == level)
    {
        return Err(Error::Setup(
            "Unsupported reasoning effort for this model. See 'jarvis models'.".into(),
        ));
    }
    Ok(selected)
}

pub enum Account {
    ChatGpt(String),
    SignedOut,
    Other,
}

impl Account {
    pub fn label(&self) -> String {
        match self {
            Self::ChatGpt(plan) => format!("signed in with ChatGPT ({plan})"),
            Self::SignedOut => "signed out; run jarvis login".into(),
            Self::Other => "non-ChatGPT credentials; run jarvis login to use ChatGPT".into(),
        }
    }
    pub fn require_chatgpt(&self) -> Result<()> {
        match self {
            Self::ChatGpt(_) => Ok(()),
            _ => Err(Error::Setup(self.label())),
        }
    }
}

/// Construction checks availability. One provider instance owns one active conversation.
pub trait Provider {
    fn name(&self) -> &'static str;
    async fn account(&mut self) -> Result<Account>;
    async fn models(&mut self) -> Result<Vec<Model>>;
    async fn new_conversation(&mut self) -> Result<()>;
    async fn send(
        &mut self,
        prompt: &str,
        model: &str,
        effort: Option<&str>,
        output: &mut impl Write,
        cancel: impl Future<Output = ()>,
    ) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_selection_before_use_or_save() {
        let catalog = vec![Model {
            model: "test".into(),
            #[cfg(windows)]
            image_input: None,
            display_name: None,
            is_default: true,
            supported_reasoning_efforts: vec![Effort {
                reasoning_effort: "low".into(),
            }],
        }];
        assert_eq!(select(&catalog, None, Some("low")).unwrap().model, "test");
        assert!(select(&catalog, Some("gone"), None).is_err());
        assert!(select(&catalog, Some("test"), Some("high")).is_err());
        assert!(select(&[], None, None).is_err());
    }
}
