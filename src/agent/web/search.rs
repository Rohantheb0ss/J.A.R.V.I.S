use super::{Source, Url, date, html};
use crate::{
    agent::tools::{ToolError, ToolResult},
    config::{ExaMode, SearchProvider, WebConfig},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write as _,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

impl SearchProvider {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Exa => "Exa",
            Self::Brave => "Brave Search API",
        }
    }

    fn env_key(self) -> &'static str {
        match self {
            Self::Exa => "EXA_API_KEY",
            Self::Brave => "BRAVE_SEARCH_API_KEY",
        }
    }

    pub(super) fn credential(self) -> ToolResult<String> {
        std::env::var(self.env_key()).ok()
            .filter(|key| (12..=256).contains(&key.len()) && key.bytes().all(|byte| byte.is_ascii_graphic()))
            .ok_or(ToolError::WebProvider(match self {
                Self::Exa => "Exa credentials are unavailable. Set EXA_API_KEY in the local environment.",
                Self::Brave => "Brave Search credentials are unavailable. Set BRAVE_SEARCH_API_KEY in the local environment.",
            }))
    }

    pub(super) fn map_error(self, error: ToolError) -> ToolError {
        use SearchProvider::{Brave, Exa};
        use ToolError::{BrowserStatus, WebProvider};
        match (self, error) {
            (Exa, BrowserStatus(400)) => WebProvider("Exa rejected the search options."),
            (Exa, BrowserStatus(401)) => {
                WebProvider("Exa rejected the API key. Check EXA_API_KEY.")
            }
            (Exa, BrowserStatus(402)) => {
                WebProvider("Exa reports insufficient credits. Check the Exa account balance.")
            }
            (Exa, BrowserStatus(403)) => {
                WebProvider("Exa denied access for this API key or account.")
            }
            (Exa, BrowserStatus(429)) => {
                WebProvider("Exa's rate limit was reached. Try again later.")
            }
            (Exa, BrowserStatus(500..=599)) => WebProvider("Exa is temporarily unavailable."),
            (Brave, BrowserStatus(401 | 403)) => {
                WebProvider("Brave declined the search credentials or plan.")
            }
            (Brave, BrowserStatus(429)) => WebProvider("Brave Search rate or quota limit reached."),
            (Brave, BrowserStatus(500..=599)) => {
                WebProvider("Brave Search is temporarily unavailable.")
            }
            (_, other) => other,
        }
    }
}

pub(super) fn contains_configured_credential(text: &str) -> bool {
    [SearchProvider::Exa, SearchProvider::Brave]
        .into_iter()
        .filter_map(|provider| provider.credential().ok())
        .any(|key| text.contains(&key))
}

impl ExaMode {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Lite => "lite",
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Recency {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    query: String,
    max_results: Option<usize>,
    domain: Option<String>,
    recency: Option<Recency>,
    fresh: Option<bool>,
}

#[derive(PartialEq, Eq)]
pub(super) struct Search {
    query: String,
    count: usize,
    domain: Option<String>,
    recency: Option<Recency>,
    pub(super) fresh: bool,
}

impl Search {
    pub(super) fn parse(raw: &str, max: usize) -> ToolResult<Self> {
        let args: Arguments = serde_json::from_str(raw)
            .map_err(|_| ToolError::Invalid("Supply a query and supported search options."))?;
        let query = args.query.trim().to_owned();
        if query.is_empty()
            || query.len() > 240
            || query.split_whitespace().count() > 74
            || !query.chars().all(super::display_char)
            || crate::agent::looks_sensitive(&query)
        {
            return Err(ToolError::Invalid(
                "Use a short public search query without credentials or private data.",
            ));
        }
        let count = args.max_results.unwrap_or(max);
        if !(1..=max).contains(&count) {
            return Err(ToolError::Invalid(
                "Requested result count exceeds the configured web.max_results range.",
            ));
        }
        let domain = args
            .domain
            .map(|domain| {
                let url = Url::parse(&format!("https://{domain}/"))?;
                if !domain.eq_ignore_ascii_case(&url.host) {
                    return Err(ToolError::Invalid("Filter by a public DNS hostname only."));
                }
                Ok(url.host)
            })
            .transpose()?;
        Ok(Self {
            query,
            count,
            domain,
            recency: args.recency,
            fresh: args.fresh.unwrap_or_default(),
        })
    }

    pub(super) fn query(&self) -> &str {
        &self.query
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    pub(super) fn domain(&self) -> Option<&str> {
        self.domain.as_deref()
    }

    pub(super) fn recency(&self) -> &'static str {
        match self.recency {
            Some(Recency::Day) => "day",
            Some(Recency::Week) => "week",
            Some(Recency::Month) => "month",
            Some(Recency::Year) => "year",
            None => "any",
        }
    }

    pub(super) fn parameters(&self) -> String {
        let mut params = "q=".to_owned();
        let mut query = self.query.clone();
        if let Some(domain) = &self.domain {
            let _ = write!(query, " site:{domain}");
        }
        for byte in query.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                params.push(char::from(byte));
            } else {
                let _ = write!(params, "%{byte:02X}");
            }
        }
        let _ = write!(
            params,
            "&count={}&result_filter=web&text_decorations=false&operators_fallback=false",
            self.count
        );
        if let Some(recency) = &self.recency {
            params.push_str("&freshness=");
            params.push_str(match recency {
                Recency::Day => "pd",
                Recency::Week => "pw",
                Recency::Month => "pm",
                Recency::Year => "py",
            });
        }
        params
    }

    pub(super) fn prepare(&self, config: WebConfig, now: SystemTime) -> ToolResult<Request> {
        match config.search_provider {
            SearchProvider::Brave => Ok(Request::Brave(self.parameters())),
            SearchProvider::Exa => {
                let mut body = json!({
                    "query":self.query, "type":config.exa_mode.name(), "numResults":self.count,
                    "contents":{"highlights":{"maxCharacters":800}}
                });
                if let Some(domain) = &self.domain {
                    body["includeDomains"] = json!([domain, format!("*.{domain}")]);
                }
                if let Some(recency) = self.recency {
                    let days = match recency {
                        Recency::Day => 1,
                        Recency::Week => 7,
                        Recency::Month => 31,
                        Recency::Year => 365,
                    };
                    body["startPublishedDate"] = json!(publication_cutoff(now, days)?);
                }
                Ok(Request::Exa(body.to_string().into_bytes()))
            }
        }
    }

    fn matches(&self, url: &Url) -> bool {
        self.domain.as_ref().is_none_or(|domain| {
            url.host == *domain
                || url
                    .host
                    .strip_suffix(domain)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
    }
}

pub(super) enum Request {
    Exa(Vec<u8>),
    Brave(String),
}

pub(super) struct Results {
    pub sources: Vec<Source>,
    pub cost: Option<f64>,
    pub provider_ms: Option<f64>,
}

fn publication_cutoff(now: SystemTime, days: u64) -> ToolResult<String> {
    const FILETIME_UNIX_EPOCH: u64 = 11_644_473_600;
    let invalid = ToolError::Invalid("A valid system UTC clock is required for search recency.");
    let cutoff = now
        .checked_sub(Duration::from_secs(days * 86_400))
        .ok_or(invalid)?;
    let unix = cutoff
        .duration_since(UNIX_EPOCH)
        .map_err(|_| invalid)?
        .as_secs();
    let ticks = unix
        .checked_add(FILETIME_UNIX_EPOCH)
        .and_then(|value| value.checked_mul(10_000_000))
        .ok_or(invalid)?;
    let stamp = crate::permissions::calendar(ticks).ok_or(invalid)?;
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        stamp.wYear, stamp.wMonth, stamp.wDay, stamp.wHour, stamp.wMinute, stamp.wSecond
    ))
}

pub(super) fn results(
    provider: SearchProvider,
    body: &[u8],
    secret: &str,
    args: &Search,
) -> ToolResult<Results> {
    let invalid = ToolError::WebProvider(match provider {
        SearchProvider::Exa => "Exa returned an unreadable search response.",
        SearchProvider::Brave => "Brave returned an unreadable search response.",
    });
    let body: Value = serde_json::from_slice(body).map_err(|_| invalid)?;
    let rows = match provider {
        SearchProvider::Exa => body["results"]
            .as_array()
            .map(Vec::as_slice)
            .ok_or(invalid)?,
        SearchProvider::Brave if body["type"] != "search" => return Err(invalid),
        SearchProvider::Brave if body["web"].is_null() => &[],
        SearchProvider::Brave => body["web"]["results"]
            .as_array()
            .map(Vec::as_slice)
            .ok_or(invalid)?,
    };
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for row in rows {
        let field = |key: &str| row[key].as_str().unwrap_or_default();
        let Ok(url) = Url::parse(field("url")) else {
            continue;
        };
        let title = html::snippet(field("title"), 240);
        let mut highlights = Vec::new();
        if provider == SearchProvider::Exa {
            for excerpt in row["highlights"]
                .as_array()
                .into_iter()
                .flatten()
                .take(8)
                .filter_map(Value::as_str)
            {
                let excerpt = html::snippet(excerpt, 400);
                if !excerpt.is_empty() && !highlights.contains(&excerpt) {
                    highlights.push(excerpt);
                }
                if highlights.len() == 2 {
                    break;
                }
            }
        }
        let snippet = highlights
            .first()
            .cloned()
            .unwrap_or_else(|| html::snippet(field("description"), 480));
        let sensitive = |text: &str| text.contains(secret) || contains_configured_credential(text);
        if !args.matches(&url)
            || sensitive(field("url"))
            || sensitive(field("title"))
            || sensitive(field("description"))
            || sensitive(&url.text())
            || sensitive(&title)
            || sensitive(&snippet)
            || highlights.iter().any(|excerpt| sensitive(excerpt))
            || row["highlights"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(sensitive)
            || !seen.insert(url.text())
        {
            continue;
        }
        // Brave page_age also covers last-modified dates. Only use datePublished for attribution.
        let published = match provider {
            SearchProvider::Exa => date(field("publishedDate")),
            SearchProvider::Brave => row["schemas"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|schema| html::published(schema, &url)),
        };
        let mut source = Source::new(&url, title, snippet, published);
        if provider == SearchProvider::Brave {
            source.indexed_date = date(field("page_age"));
        }
        highlights.retain(|excerpt| excerpt != &source.description);
        source.highlights = highlights;
        sources.push(source);
        if sources.len() == args.count {
            break;
        }
    }
    let metric = |value: &Value| {
        value
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0)
    };
    let exa = provider == SearchProvider::Exa;
    Ok(Results {
        sources,
        cost: exa.then(|| metric(&body["costDollars"]["total"])).flatten(),
        provider_ms: exa.then(|| metric(&body["searchTime"])).flatten(),
    })
}
