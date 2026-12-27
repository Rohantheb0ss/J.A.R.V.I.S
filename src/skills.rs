//! Local, data-only skill packages.
mod cli;
mod context;
#[cfg(feature = "desktop")]
pub(crate) mod desktop;
#[cfg(feature = "desktop")]
mod procedure;
mod store;
#[cfg(test)]
mod tests;

pub(crate) use cli::{Command, run};
pub(crate) use context::{DESCRIPTION, GUIDE, SkillTurn, TOOL, definition, properties};
#[cfg(test)]
pub(crate) use tests::installed_fixture;

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Read},
    path::{Path, PathBuf},
};

const MANIFEST: &str = "SKILL.md";
pub(crate) const STORE_NAME: &str = ".jarvis-skills";
const MAX_HEADER: usize = 1024;
const MAX_TEXT: usize = 6 * 1024;
const MAX_ENTRIES: usize = 24;
const MAX_PACKAGE: usize = 64 * 1024;
const MAX_INSTALLED: usize = 32;

fn invalid(reason: &str) -> Error {
    Error::Setup(reason.into())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    name: String,
    description: String,
    version: String,
}

fn name(value: &str) -> bool {
    (1..=48).contains(&value.len())
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
        && crate::agent::validate_skill_name(value).is_ok()
}

fn ordinary_text(text: &str) -> bool {
    !text.chars().any(|ch| {
        ch.is_control() && !matches!(ch, '\t' | '\n' | '\r')
            || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) && !crate::agent::looks_sensitive(text)
}

fn metadata(reader: &mut impl BufRead) -> Result<Metadata> {
    let mut header = String::new();
    let mut line = String::new();
    let mut reader = reader.take((MAX_HEADER + 1) as u64);
    if reader.read_line(&mut line)? == 0 || line.trim_end_matches(['\r', '\n']) != "+++" {
        return Err(invalid(
            "SKILL.md must start with a +++ TOML metadata block.",
        ));
    }
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(invalid("Skill metadata is unclosed or exceeds 1 KiB."));
        }
        if line.trim_end_matches(['\r', '\n']) == "+++" {
            break;
        }
        header.push_str(&line);
    }
    if reader.limit() == 0 {
        return Err(invalid("Skill metadata exceeds 1 KiB."));
    }
    let data: Metadata =
        toml::from_str(&header).map_err(|_| invalid("Invalid skill TOML metadata."))?;
    if !name(&data.name)
        || !(1..=160).contains(&data.description.trim().len())
        || data.description.chars().any(char::is_control)
        || !ordinary_text(&data.description)
        || data.version.split('.').count() != 3
        || !data
            .version
            .split('.')
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u32>().is_ok())
    {
        return Err(invalid(
            "Use a lowercase skill name, a one-line description up to 160 bytes, and a numeric major.minor.patch version.",
        ));
    }
    Ok(data)
}

fn resource_path(value: &str) -> Option<PathBuf> {
    let parts: Vec<_> = value.split('/').collect();
    if !(2..=4).contains(&parts.len()) || !matches!(parts[0], "references" | "templates") {
        return None;
    }
    if parts.iter().any(|part| !resource_component(part))
        || !matches!(
            parts.last()?.rsplit_once('.')?.1,
            "md" | "txt" | "json" | "csv" | "toml"
        )
    {
        return None;
    }
    Some(parts.iter().collect())
}

fn resource_component(part: &str) -> bool {
    (1..=64).contains(&part.len())
        && !part.starts_with('.')
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && crate::agent::validate_skill_name(part).is_ok()
}

fn manifest(path: &Path, managed: bool) -> Result<(Metadata, String, String)> {
    let text = store::read_text(path, managed)?;
    parse_manifest(text)
}

fn parse_manifest(text: String) -> Result<(Metadata, String, String)> {
    let mut bytes = text.as_bytes();
    let data = metadata(&mut bytes)?;
    let body = std::str::from_utf8(bytes).expect("metadata consumed whole UTF-8 lines");
    if body.trim().is_empty() {
        return Err(invalid(
            "SKILL.md must include Markdown instructions after the metadata.",
        ));
    }
    Ok((data, body.to_owned(), text))
}
