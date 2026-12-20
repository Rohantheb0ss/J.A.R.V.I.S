//! Two one-way combinations. Neither workflow can reopen a public egress path.
use super::*;
use crate::permissions::Permissions;

pub(super) const PUBLIC: &str = "workspace_public_search";
pub(super) const DRAFT: &str = "begin_document_draft";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Path {
    Research,
    Draft,
}

pub(super) fn advertise(tools: &mut Vec<Value>, web: bool, docs: bool, google: &[Value]) {
    if web {
        tools.push(json!({"type":"function","name":PUBLIC,"strict":true,
            "description":"For combined public research and Workspace reads, call alone BEFORE private reads. One public search using a non-sensitive public topic copied verbatim from this user message. Ask for the company name if missing. No subsequent web requests or writes.",
            "parameters":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"],"additionalProperties":false}}));
    }
    if docs && google.iter().any(|t| t["name"] == "gmail_create_draft") {
        tools.push(json!({"type":"function","name":DRAFT,"strict":true,
            "description":"Only when explicitly asked to summarize an approved local document into a Gmail draft. Call alone before reading documents. Each access and exact draft still require approval. No sending.",
            "parameters":{"type":"object","properties":{},"required":[],"additionalProperties":false}}));
    }
}

impl Path {
    pub(super) fn allows(self, name: &str) -> bool {
        match self {
            Self::Research => google::is_read(name),
            Self::Draft => name == "gmail_create_draft",
        }
    }
}

pub(super) fn public_query(raw: &str, user: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Topic {
        query: String,
    }
    let Topic { query } = serde_json::from_str(raw).ok()?;
    let query = query.trim();
    if !(2..=120).contains(&query.len())
        || !user.contains(query)
        || crate::agent::looks_sensitive(query)
        || !query
            .chars()
            .all(|c| c.is_alphanumeric() || " .-&+".contains(c))
    {
        return None;
    }
    Some(json!({"query":query,"max_results":null,"domain":null,"recency":null}).to_string())
}

pub(super) async fn document_draft(permissions: &Permissions, args: &str) -> bool {
    if serde_json::from_str::<Value>(args).ok() != Some(json!({})) {
        return false;
    }
    permissions.approve_google("Combine separately approved local documents with one proposed Gmail draft? Selected content may reach authenticated ChatGPT and, only after exact draft approval, Gmail. No sending or other tools.".into())
        .await.is_ok_and(|grant|grant.lease.loss().is_none())
}
