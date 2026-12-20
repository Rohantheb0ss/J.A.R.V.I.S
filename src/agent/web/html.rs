//! Bounded text and metadata extraction. HTML is never rendered or executed.
use super::{Url, date, display_char};
use crate::agent::tools::{ToolError, ToolResult};
use serde_json::Value;

const TEXT_LIMIT: usize = 7_200;

#[derive(Default)]
pub(super) struct Page {
    pub title: String,
    pub description: String,
    pub published_date: Option<String>,
    pub canonical: Option<String>,
    pub content: String,
    pub truncated: bool,
}

#[derive(Default)]
struct Text {
    value: String,
    space: bool,
    line_break: bool,
    truncated: bool,
}

impl Text {
    fn add(&mut self, text: &str, limit: usize) {
        for ch in text.chars() {
            if ch.is_whitespace() {
                self.space = true;
            } else if display_char(ch) {
                let space = self.space && !self.value.is_empty();
                if self.value.len() + ch.len_utf8() + usize::from(space) > limit {
                    self.truncated = true;
                    return;
                }
                if space {
                    self.value.push(if self.line_break { '\n' } else { ' ' });
                }
                self.value.push(ch);
                self.space = false;
                self.line_break = false;
            }
        }
    }

    fn html(&mut self, text: &str, limit: usize) {
        if !self.truncated {
            self.add(&decode(text), limit);
        }
    }
}

pub(super) fn snippet(raw: &str, limit: usize) -> String {
    html_text(raw, limit, false).value
}

pub(crate) fn email_text(raw: &str, limit: usize) -> (String, bool) {
    let result = html_text(raw, limit, true);
    (result.value, result.truncated)
}

fn html_text(raw: &str, limit: usize, email: bool) -> Text {
    let mut out = Text::default();
    let mut tokens = Tokens(raw);
    while let Some(token) = tokens.next() {
        match token {
            Token::Text(text) => out.html(text, limit),
            Token::Tag(tag)
                if !tag.end
                    && (matches!(tag.name.as_str(), "script" | "style")
                        || (email
                            && matches!(
                                tag.name.as_str(),
                                "head" | "template" | "iframe" | "textarea"
                            ))) =>
            {
                tokens.raw(&tag.name);
            }
            Token::Tag(tag) if block(&tag.name) => {
                out.space = true;
                out.line_break |= email;
            }
            _ => {}
        }
    }
    out
}

pub(super) fn extract(bytes: &[u8], content_type: &str, url: &Url) -> ToolResult<Page> {
    let mime = content_type.split(';').next().unwrap_or_default().trim();
    let invalid = ToolError::Unsupported("The webpage must contain readable UTF-8 text or HTML.");
    if !matches!(mime, "text/plain" | "text/html" | "application/xhtml+xml") {
        return Err(invalid);
    }
    let body = std::str::from_utf8(bytes)
        .map_err(|_| invalid)?
        .trim_start_matches('\u{feff}');
    if mime == "text/plain" {
        let mut text = Text::default();
        text.add(body, TEXT_LIMIT);
        return finish(Page {
            content: text.value,
            truncated: text.truncated,
            ..Page::default()
        });
    }
    let mut page = Page::default();
    let mut content = Text::default();
    let mut primary = Text::default();
    let mut title = Text::default();
    let mut tokens = Tokens(body);
    let mut in_title = false;
    let mut preferred: usize = 0;
    let mut hidden: Vec<String> = Vec::new();
    let mut structured_date = None;
    while let Some(token) = tokens.next() {
        match token {
            Token::Text(text) if in_title => title.html(text, 240),
            Token::Text(text) if hidden.is_empty() => {
                content.html(text, TEXT_LIMIT);
                if preferred > 0 {
                    primary.html(text, TEXT_LIMIT);
                }
            }
            Token::Text(_) => {}
            Token::Tag(tag) => {
                let name = tag.name.as_str();
                if !tag.end && matches!(name, "script" | "style" | "textarea") {
                    let data = tokens.raw(name);
                    if name == "script"
                        && data.len() <= 48 * 1024
                        && structured_date.is_none()
                        && page.published_date.is_none()
                        && tag
                            .attr("type")
                            .is_some_and(|kind| kind.eq_ignore_ascii_case("application/ld+json"))
                        && let Ok(schema) = serde_json::from_str::<Value>(data)
                    {
                        let canonical = page
                            .canonical
                            .as_deref()
                            .and_then(|href| url.join(href).ok())
                            .filter(|canonical| {
                                canonical.secure == url.secure && canonical.host == url.host
                            });
                        structured_date = publication_schema(&schema, url).or_else(|| {
                            canonical
                                .as_ref()
                                .and_then(|canonical| publication_schema(&schema, canonical))
                        });
                    }
                    continue;
                }
                if name == "title" {
                    in_title = !tag.end;
                    continue;
                }
                if !tag.end {
                    metadata(&tag, &mut page);
                }
                if matches!(
                    name,
                    "head"
                        | "nav"
                        | "footer"
                        | "aside"
                        | "template"
                        | "noscript"
                        | "svg"
                        | "iframe"
                        | "form"
                ) {
                    if tag.end {
                        if let Some(index) = hidden.iter().rposition(|item| item == name) {
                            hidden.truncate(index);
                        }
                    } else if !tag.self_closing && hidden.len() < 64 {
                        hidden.push(tag.name);
                    }
                    continue;
                }
                if !hidden.is_empty() {
                    continue;
                }
                if matches!(name, "main" | "article") {
                    preferred = if tag.end {
                        preferred.saturating_sub(1)
                    } else {
                        preferred + 1
                    };
                }
                if block(name) {
                    content.space = true;
                    primary.space = true;
                }
            }
            Token::Ignore => {}
        }
    }
    if !title.value.is_empty() {
        page.title = title.value;
    }
    page.published_date = page.published_date.or(structured_date);
    let text = if primary.value.len() > 80 {
        primary
    } else {
        content
    };
    page.content = text.value;
    page.truncated = text.truncated;
    finish(page)
}

fn finish(page: Page) -> ToolResult<Page> {
    if page.content.is_empty() {
        Err(ToolError::Unsupported(
            "The webpage contained no readable text.",
        ))
    } else {
        Ok(page)
    }
}

fn metadata(tag: &Tag<'_>, page: &mut Page) {
    match tag.name.as_str() {
        "meta" => {
            let Some(key) = tag
                .attr("property")
                .or_else(|| tag.attr("name"))
                .or_else(|| tag.attr("itemprop"))
            else {
                return;
            };
            let Some(value) = tag.attr("content") else {
                return;
            };
            match key.to_ascii_lowercase().as_str() {
                "og:title" if page.title.is_empty() => page.title = snippet(&value, 240),
                "description" | "og:description" if page.description.is_empty() => {
                    page.description = snippet(&value, 480)
                }
                "article:published_time" | "datepublished" if page.published_date.is_none() => {
                    page.published_date = date(&value)
                }
                _ => {}
            }
        }
        "link"
            if page.canonical.is_none()
                && tag.attr("rel").is_some_and(|rels| {
                    rels.split_ascii_whitespace()
                        .any(|rel| rel.eq_ignore_ascii_case("canonical"))
                }) =>
        {
            page.canonical = tag.attr("href")
        }
        "time"
            if page.published_date.is_none()
                && tag
                    .attr("itemprop")
                    .is_some_and(|prop| prop.eq_ignore_ascii_case("datePublished")) =>
        {
            page.published_date = tag.attr("datetime").as_deref().and_then(date);
        }
        _ => {}
    }
}

pub(super) fn published(schema: &Value, page: &Url) -> Option<String> {
    let raw = schema["url"]
        .as_str()
        .or_else(|| schema["mainEntityOfPage"].as_str())
        .or_else(|| schema["mainEntityOfPage"]["@id"].as_str())?;
    if Url::parse(raw).ok().as_ref() != Some(page) {
        return None;
    }
    date(schema["datePublished"].as_str()?)
}

fn publication_schema(schema: &Value, url: &Url) -> Option<String> {
    published(schema, url).or_else(|| {
        schema
            .as_array()
            .or_else(|| schema["@graph"].as_array())?
            .iter()
            .find_map(|entry| published(entry, url))
    })
}

fn block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "blockquote"
            | "br"
            | "div"
            | "dl"
            | "dt"
            | "dd"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "td"
            | "th"
            | "tr"
            | "ul"
    )
}

struct Tokens<'a>(&'a str);

enum Token<'a> {
    Text(&'a str),
    Tag(Tag<'a>),
    Ignore,
}

struct Tag<'a> {
    name: String,
    attrs: &'a str,
    end: bool,
    self_closing: bool,
}

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Option<Token<'a>> {
        if self.0.is_empty() {
            return None;
        }
        if !self.0.starts_with('<') {
            let (text, rest) = self.0.split_at(self.0.find('<').unwrap_or(self.0.len()));
            self.0 = rest;
            return Some(Token::Text(text));
        }
        if let Some(comment) = self.0.strip_prefix("<!--") {
            self.0 = comment.split_once("-->").map_or("", |(_, rest)| rest);
            return Some(Token::Ignore);
        }
        let markup = &self.0[1..];
        let declaration = markup.starts_with(['!', '?']);
        let end = markup.starts_with('/');
        let tag = markup.strip_prefix('/').unwrap_or(markup);
        if !declaration && !tag.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
            self.0 = markup;
            return Some(Token::Text("<"));
        }
        let mut quote = None;
        let close = markup.bytes().position(|byte| match quote {
            Some(delimiter) if byte == delimiter => {
                quote = None;
                false
            }
            Some(_) => false,
            None if matches!(byte, b'\'' | b'"') => {
                quote = Some(byte);
                false
            }
            None => byte == b'>',
        });
        let Some(close) = close else {
            self.0 = "";
            return Some(Token::Ignore);
        };
        self.0 = &markup[close + 1..];
        if declaration {
            return Some(Token::Ignore);
        }
        let tag = &tag[..close - usize::from(end)];
        let boundary = tag
            .find(|ch: char| ch.is_ascii_whitespace() || ch == '/')
            .unwrap_or(tag.len());
        let (name, body) = tag.split_at(boundary);
        Some(Token::Tag(Tag {
            name: name.to_ascii_lowercase(),
            attrs: body,
            end,
            self_closing: body.trim_end().ends_with('/'),
        }))
    }

    fn raw(&mut self, name: &str) -> &'a str {
        let raw = self.0;
        for (offset, _) in self.0.match_indices("</") {
            let after = &self.0[offset + 2..];
            if after
                .get(..name.len())
                .is_some_and(|value| value.eq_ignore_ascii_case(name))
                && after
                    .as_bytes()
                    .get(name.len())
                    .is_some_and(|b| b.is_ascii_whitespace() || b">/".contains(b))
            {
                self.0 = &self.0[offset..];
                let _ = self.next();
                return &raw[..offset];
            }
        }
        self.0 = "";
        raw
    }
}

impl Tag<'_> {
    fn attr(&self, sought: &str) -> Option<String> {
        let mut attrs = self.attrs.trim_start();
        while !attrs.is_empty() {
            let len = attrs
                .find(|ch: char| ch.is_ascii_whitespace() || ch == '=')
                .unwrap_or(attrs.len());
            let (name, suffix) = attrs.split_at(len);
            attrs = suffix.trim_start();
            let Some(suffix) = attrs.strip_prefix('=') else {
                continue;
            };
            attrs = suffix.trim_start();
            let (value, suffix) = if let Some(delimiter @ ('\'' | '"')) = attrs.chars().next() {
                attrs[1..].split_once(delimiter)?
            } else {
                attrs.split_at(attrs.find(char::is_whitespace).unwrap_or(attrs.len()))
            };
            if name.eq_ignore_ascii_case(sought) {
                return Some(decode(value));
            }
            attrs = suffix.trim_start();
        }
        None
    }
}

fn decode(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((plain, after)) = rest.split_once('&') {
        decoded.push_str(plain);
        rest = after;
        if let Some((entity, suffix)) = after
            .get(..after.floor_char_boundary(after.len().min(16)))
            .and_then(|prefix| prefix.find(';'))
            .map(|i| (&after[..i], &after[i + 1..]))
            && let Some(ch) = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "hellip" => Some('…'),
                "rsquo" => Some('’'),
                "lsquo" => Some('‘'),
                "rdquo" => Some('”'),
                "ldquo" => Some('“'),
                "copy" => Some('©'),
                "reg" => Some('®'),
                _ => entity.strip_prefix('#').and_then(|number| {
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => number.parse::<u32>().ok(),
                    }?;
                    char::from_u32(code)
                }),
            }
        {
            decoded.push(ch);
            rest = suffix;
        } else {
            decoded.push('&');
        }
    }
    decoded.push_str(rest);
    decoded
}
