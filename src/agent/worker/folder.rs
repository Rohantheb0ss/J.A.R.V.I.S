//! A local metadata inventory and its deterministic summary.
use crate::{
    agent::{
        files, storage,
        tools::{Registry, Tool, ToolError, ToolResult},
    },
    permissions::{Access, Capability},
    task::Reporter,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const PATH_ERROR: &str = "Choose one absolute, nonsensitive local folder below a drive root.";

pub(super) fn path(input: &str) -> Result<PathBuf, &'static str> {
    let input = input.trim();
    let input = match input.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"').ok_or(PATH_ERROR)?,
        None => input,
    };
    if input.contains('"')
        || input.chars().any(char::is_control)
        || input
            .split(['\\', '/'])
            .any(|part| matches!(part, "." | ".."))
        || files::looks_sensitive(input)
    {
        return Err(PATH_ERROR);
    }
    let path = PathBuf::from(input.replace('/', "\\"));
    files::validate_absolute(&path).map_err(|_| PATH_ERROR)?;
    Ok(path.components().collect())
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    path_digest: [u8; 32],
    windows_identity: (u32, u64, u64),
}

impl Binding {
    pub(super) fn path_matches(self, path: &Path) -> bool {
        digest(path).is_ok_and(|digest| digest == self.path_digest)
    }
}

fn digest(path: &Path) -> ToolResult<[u8; 32]> {
    crate::chatgpt::crypto::sha256(path.to_str().ok_or(ToolError::Denied)?.as_bytes())
        .map_err(|_| ToolError::Io)
}

pub(super) async fn authorize(
    registry: &Registry,
    reporter: &Reporter,
    path: &Path,
) -> ToolResult<(Access, Binding)> {
    registry.check_permission(Tool::AnalyzeStorage)?;
    let approved = registry
        .execute(
            Tool::RequestPermission,
            json!({
                "capability":"filesystem_metadata", "path":path, "target_type":"directory",
                "duration":"task",
                "purpose":"Summarize metadata in this folder locally. No file contents or changes. Recovery uses only saved aggregate evidence."
            })
            .to_string(),
        )
        .await?;
    let (broker, task) = reporter.permission_scope();
    let id = match approved["status"].as_str() {
        Some("granted" | "already_granted") => {
            approved["grant_id"].as_str().ok_or(ToolError::Denied)?
        }
        Some("denied") => return Err(ToolError::ConfirmationDenied),
        Some("approval_expired") => return Err(ToolError::ConfirmationExpired),
        Some("request_cancelled") => return Err(ToolError::Cancelled),
        _ => return Err(ToolError::Denied),
    };
    let access = broker
        .access(task, id, Capability::FilesystemMetadata)
        .ok_or(ToolError::Revoked)?;
    let grants = access.files.clone();
    let identity = registry
        .blocking(Some(access.lease.clone()), move |cancel| {
            let pinned = grants.resolve("scope", ".", false, &cancel)?;
            cancel.check()?;
            if !pinned.metadata.is_dir() {
                return Err(ToolError::Denied);
            }
            grants.daily_identity().ok_or(ToolError::Denied)
        })
        .await?;
    Ok((
        access,
        Binding {
            path_digest: digest(path)?,
            windows_identity: identity,
        },
    ))
}

pub(super) async fn inspect(
    registry: &Registry,
    reporter: Reporter,
    access: Access,
) -> ToolResult<Value> {
    #[cfg(test)]
    let transfer = super::checkpoint::crash::transfer_stop("folder_entry");
    registry
        .blocking(Some(access.lease), move |cancel| {
            #[cfg(test)]
            transfer();
            let pinned = access.files.resolve("scope", ".", false, &cancel)?;
            storage::folder_inventory(&pinned, &cancel, &reporter)
        })
        .await
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observation {
    pub(super) logical_bytes: u64,
    pub(super) coverage: Coverage,
    categories: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) largest_files: Option<Vec<FileSize>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileSize {
    pub(crate) path: String,
    pub(crate) logical: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Coverage {
    entries: u32,
    pub(super) files: u32,
    directories: u32,
    inaccessible_directories: u32,
    unreadable_entries: u32,
    excluded: u32,
    links_or_placeholders: u32,
    hardlink_names_skipped: u32,
    depth_skipped: u32,
    stop: Option<Limit>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Limit {
    EntryLimit,
    TimeLimit,
}

impl Coverage {
    fn skipped(&self) -> u32 {
        self.inaccessible_directories
            .saturating_add(self.unreadable_entries)
            .saturating_add(self.excluded)
            .saturating_add(self.links_or_placeholders)
            .saturating_add(self.hardlink_names_skipped)
            .saturating_add(self.depth_skipped)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Summary {
    pub(super) logical_bytes: u64,
    pub(super) files: u32,
    pub(super) partial: bool,
    skipped: u32,
    limit: Option<Limit>,
    pub(super) largest_category: Option<(String, u64)>,
    read_only: bool,
}

impl Observation {
    pub(super) fn partial(&self) -> bool {
        self.coverage.stop.is_some() || self.coverage.skipped() > 0
    }

    pub(super) fn valid(&self) -> bool {
        let coverage = &self.coverage;
        coverage.entries <= 2_000_000
            && coverage.directories > 0
            && coverage.directories <= coverage.entries + 1
            && coverage.files <= coverage.entries
            && coverage.skipped() <= coverage.entries
            && self.categories.len() <= 12
            && self.categories.keys().all(|key| {
                !key.is_empty()
                    && key.len() <= 24
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
            })
            && self
                .categories
                .values()
                .copied()
                .fold(0, u64::saturating_add)
                == self.logical_bytes
            && self.largest_files.as_ref().is_none_or(|rows| {
                rows.len() == (coverage.files as usize).min(8)
                    && rows
                        .windows(2)
                        .all(|pair| pair[0].logical >= pair[1].logical)
                    && rows.iter().all(|row| {
                        !row.path.is_empty()
                            && row.path.len() <= 512
                            && !row.path.chars().any(char::is_control)
                            && Path::new(&row.path)
                                .components()
                                .all(|part| matches!(part, std::path::Component::Normal(_)))
                            && row.logical <= self.logical_bytes
                    })
            })
    }

    pub(super) fn summarize(&self) -> Summary {
        Summary {
            logical_bytes: self.logical_bytes,
            files: self.coverage.files,
            partial: self.partial(),
            skipped: self.coverage.skipped(),
            limit: self.coverage.stop,
            largest_category: self
                .categories
                .iter()
                .max_by_key(|(_, bytes)| *bytes)
                .map(|(category, bytes)| (category.clone(), *bytes)),
            read_only: true,
        }
    }
}
