//! Single-task metadata surveys. No content handles, file plans or persistent inventories.
mod everything;
#[cfg(test)]
mod tests;
use super::{
    files,
    tools::{Registry, ToolCancellation, ToolError, ToolResult, arguments},
};
use crate::{
    permissions::{Capability, Decision, Lifetime, Proposal},
    task::{Progress, Reporter},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};
use windows_sys::Win32::Storage::FileSystem::*;

const MAX: u32 = 2_000_000;
const TOP: usize = 8;
const TIME: Duration = Duration::from_secs(45);

pub(super) fn schema(search: bool) -> Value {
    let mut p = json!({"root":{"type":"string","description":"Absolute local directory, drive root, or Windows known-folder alias such as downloads."}});
    if search {
        p["filter"] = json!({"type":"object","additionalProperties":false,
        "required":["name","path_contains","extension","min_bytes","modified_since","kind","sort"],
        "properties":{
            "name":{"type":["string","null"],"description":"Literal name substring"},
            "path_contains":{"type":["string","null"],"description":"Literal relative path substring"},
            "extension":{"type":["string","null"],"description":"One suffix without dot, e.g. exe or pdf"},
            "min_bytes":{"type":["integer","null"]},"modified_since":{"type":["integer","null"],"description":"Unix seconds"},
            "kind":{"type":"string","enum":["file","folder","both"]},"sort":{"type":"string","enum":["largest","newest","name"]}
        }});
    }
    p
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    root: String,
    filter: Option<Filter>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    name: Option<String>,
    path_contains: Option<String>,
    extension: Option<String>,
    min_bytes: Option<u64>,
    modified_since: Option<u64>,
    kind: String,
    sort: String,
}
impl Filter {
    fn validate(&mut self) -> ToolResult<()> {
        if !matches!(self.kind.as_str(), "file" | "folder" | "both")
            || !matches!(self.sort.as_str(), "largest" | "newest" | "name")
            || self
                .extension
                .as_ref()
                .is_some_and(|s| !s.bytes().all(|x| x.is_ascii_alphanumeric()))
            || [&self.name, &self.path_contains, &self.extension]
                .into_iter()
                .flatten()
                .any(|s| {
                    s.trim().is_empty()
                        || s.len() > 100
                        || s.chars().any(char::is_control)
                        || files::looks_sensitive(s)
                })
        {
            return Err(ToolError::Invalid(
                "Use bounded literal filters and a single alphanumeric extension.",
            ));
        }
        for term in [&mut self.name, &mut self.path_contains]
            .into_iter()
            .flatten()
        {
            *term = term.to_lowercase();
        }
        Ok(())
    }
    fn matches_path(&self, path: &Path, kind: &str) -> bool {
        (self.kind == "both" || self.kind == kind)
            && self.name.as_ref().is_none_or(|n| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(n)
            })
            && self
                .path_contains
                .as_ref()
                .is_none_or(|s| path.to_string_lossy().to_lowercase().contains(s))
            && self.extension.as_ref().is_none_or(|s| {
                kind == "file" && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(s))
            })
    }
    fn matches(&self, row: &Row) -> bool {
        self.matches_path(Path::new(&row.path), row.kind)
            && self
                .min_bytes
                .is_none_or(|n| row.kind == "file" && row.logical >= n)
            && self
                .modified_since
                .is_none_or(|n| row.modified.is_some_and(|m| m >= n))
    }
}

fn root(raw: &str) -> ToolResult<PathBuf> {
    let path = super::filesystem::known_directory(raw)?
        .unwrap_or_else(|| PathBuf::from(raw.replace('/', "\\")));
    let s = path.to_str().ok_or(ToolError::Denied)?;
    if !(s.len() == 3 && s.as_bytes()[0].is_ascii_alphabetic() && s.ends_with(":\\")) {
        files::validate_absolute(&path)?;
    }
    if s.contains("\\\\")
        || s.split('\\').any(|p| p == "." || p == "..")
        || files::looks_sensitive(s)
    {
        return Err(ToolError::Denied);
    }
    Ok(path.components().collect())
}

pub(super) async fn execute(
    reg: &Registry,
    reporter: &Reporter,
    raw: &str,
    search: bool,
) -> ToolResult<Value> {
    let Args {
        root: raw,
        mut filter,
    } = arguments(raw)?;
    if filter.is_some() != search {
        return Err(ToolError::Invalid("Supply filter only for search_storage."));
    }
    if let Some(f) = &mut filter {
        f.validate()?;
    }
    let path = root(&raw)?;
    let (broker, task) = reporter.permission_scope();
    let capability = if search {
        Capability::StorageSearch
    } else {
        Capability::StorageAnalysis
    };
    let purpose = if let Some(f) = &filter {
        format!(
            "One metadata search. The root and filters may go to local Everything CLI. Native fallback if unavailable. Proposed filters (untrusted data) {}",
            json!(f)
        )
    } else {
        "One bounded metadata scan for space usage and review candidates. No hashing or cleanup."
            .to_owned()
    };
    let proposal = Proposal {
        capability,
        path: path.clone(),
        label: "storage".into(),
        directory: true,
        lifetime: Lifetime::Task,
        seconds: None,
        purpose,
    };
    // A directory metadata grant already covers native enumeration of this exact
    // pinned root. Sending a query to another local process requires its own disclosure.
    let metadata = search
        .then(|| broker.matching(task, &proposal, Capability::FilesystemMetadata))
        .flatten()
        .and_then(|id| broker.access(task, &id, Capability::FilesystemMetadata));
    let reused_metadata = metadata.is_some();
    let access = if let Some(access) = metadata {
        access
    } else {
        let _waiting = reporter.awaiting_permission();
        let mut request = broker.request(task, proposal).ok_or(ToolError::Limit(
            "Scope unavailable or already requested. Reuse the earlier result.",
        ))?;
        let id = match request.wait().await {
            Decision::Approved => request
                .install(files::Grants::default())
                .ok_or(ToolError::Revoked)?,
            Decision::Denied => return Err(ToolError::ConfirmationDenied),
            Decision::Expired => return Err(ToolError::ConfirmationExpired),
            Decision::Cancelled => return Err(ToolError::Cancelled),
        };
        broker
            .access(task, &id, capability)
            .ok_or(ToolError::Revoked)?
    };
    let lease = access.lease;
    let reporter = reporter.clone();
    let result = reg
        .blocking(Some(lease.clone()), move |cancel| {
            if reused_metadata {
                let pinned = access.files.resolve("scope", ".", false, &cancel)?;
                survey(
                    &pinned.path,
                    filter.as_ref(),
                    &cancel,
                    Some(&reporter),
                    TIME,
                    &everything::NativeOnly,
                )
            } else {
                survey(
                    &path,
                    filter.as_ref(),
                    &cancel,
                    Some(&reporter),
                    TIME,
                    &everything::Local,
                )
            }
        })
        .await?;
    reg.check_cancelled()?;
    if lease.loss().is_some() {
        return Err(ToolError::Revoked);
    }
    Ok(result)
}

#[derive(Default, Serialize, Clone)]
struct Size {
    logical: u64,
    allocated: u64,
    allocation_unknown: u32,
}
impl Size {
    fn add(&mut self, other: &Self) {
        self.logical = self.logical.saturating_add(other.logical);
        self.allocated = self.allocated.saturating_add(other.allocated);
        self.allocation_unknown += other.allocation_unknown;
    }
}
#[derive(Serialize, Clone)]
struct Row {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    indexed_logical: Option<u64>,
    kind: &'static str,
    logical: u64,
    allocated: Option<u64>,
    modified: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<&'static str>,
}
fn rank(rows: &mut Vec<Row>, row: Row, order: &str) {
    let i = rows.partition_point(|a| {
        let key = match order {
            "newest" => a.modified.cmp(&row.modified),
            "name" => std::cmp::Ordering::Equal,
            _ => a.logical.cmp(&row.logical),
        };
        key.then_with(|| row.path.cmp(&a.path)).is_gt()
    });
    if i < TOP {
        rows.insert(i, row);
        rows.truncate(TOP);
    }
}

#[derive(Default, Serialize)]
struct Coverage {
    entries: u32,
    files: u32,
    directories: u32,
    inaccessible_directories: u32,
    unreadable_entries: u32,
    excluded: u32,
    links_or_placeholders: u32,
    hardlink_names_skipped: u32,
    depth_skipped: u32,
    examples: Vec<String>,
    stop: Option<&'static str>,
}
impl Coverage {
    fn count_file(&mut self, links: u32) -> bool {
        if links != 1 {
            self.hardlink_names_skipped += 1;
            return false;
        }
        self.files += 1;
        true
    }
    fn skipped(&self) -> u32 {
        self.inaccessible_directories
            + self.unreadable_entries
            + self.excluded
            + self.links_or_placeholders
            + self.hardlink_names_skipped
            + self.depth_skipped
    }
    fn inaccessible(&mut self, path: &Path) {
        self.inaccessible_directories += 1;
        if self.examples.len() < 3 {
            self.examples
                .push(path.to_string_lossy().chars().take(120).collect())
        }
    }
}
#[derive(Default)]
struct Summary {
    coverage: Coverage,
    filtered_files: u32,
    top: Vec<Row>,
    nested: Vec<Row>,
    largest: Vec<Row>,
    review: Vec<Row>,
    hits: Vec<Row>,
    categories: BTreeMap<&'static str, Size>,
    extensions: BTreeMap<String, Size>,
    review_size: Size,
    possible: BTreeMap<(u64, String), String>,
    pairs: Vec<[String; 2]>,
    duplicate_limit: bool,
    builds: Vec<Row>,
}
fn category(path: &Path, ext: &str, len: u64, age: u64) -> (&'static str, bool) {
    let part = |names: &[&str]| {
        path.iter()
            .any(|v| names.iter().any(|n| v.eq_ignore_ascii_case(n)))
    };
    if part(&["target"]) && part(&["debug", "release", "incremental", "build"]) {
        return ("possible_cargo_build", age >= 30 * 86400);
    }
    if part(&["temp", "tmp"]) || ext == "tmp" {
        return ("temporary", true);
    }
    if part(&["cache", "caches", ".cache", "code cache"]) {
        return ("possible_cache", true);
    }
    match ext {
        "msi" | "msix" | "appx" | "msu" | "cab" => ("installation_package", true),
        "exe" if part(&["downloads"]) => ("downloaded_executable", true),
        "zip" | "7z" | "rar" | "tar" | "gz" => ("archives", len >= 100 * 1024 * 1024),
        "mp4" | "mkv" | "mov" | "avi" | "mp3" => ("media", false),
        "exe" | "dll" => ("program_files", false),
        _ if part(&["steamapps", "xboxgames", "epic games"]) => ("possible_game_data", false),
        _ => ("other", false),
    }
}
fn allocation(file: &fs::File) -> Option<u64> {
    let mut info = FILE_STANDARD_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&raw mut info).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    } == 0
    {
        return None;
    }
    info.AllocationSize.try_into().ok()
}
fn modified(meta: &fs::Metadata) -> Option<u64> {
    Some(
        meta.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs(),
    )
}
fn row(path: &Path, meta: &fs::Metadata, allocated: Option<u64>) -> Row {
    Row {
        path: path.to_string_lossy().into_owned(),
        indexed_logical: None,
        kind: if meta.is_dir() { "folder" } else { "file" },
        logical: meta.len(),
        allocated,
        modified: modified(meta),
        review: None,
    }
}
impl Summary {
    fn file(
        &mut self,
        path: &Path,
        meta: &fs::Metadata,
        allocated: Option<u64>,
        inventory_only: bool,
    ) -> Size {
        let size = Size {
            logical: meta.len(),
            allocated: allocated.unwrap_or(0),
            allocation_unknown: u32::from(allocated.is_none()),
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        // Age affects cleanup suggestions only, never inventory categories.
        let age = (!inventory_only)
            .then(|| meta.modified().ok())
            .flatten()
            .and_then(|v| v.elapsed().ok())
            .unwrap_or_default()
            .as_secs();
        let (kind, candidate) = category(path, &ext, size.logical, age);
        self.categories.entry(kind).or_default().add(&size);
        if inventory_only {
            // Ties still need the path comparison. Smaller files need no owned row.
            if self.largest.len() < TOP || size.logical >= self.largest[TOP - 1].logical {
                rank(&mut self.largest, row(path, meta, allocated), "largest");
            }
            return size;
        }
        let mut item = row(path, meta, allocated);
        let key = if ext.len() > 16
            || (self.extensions.len() >= 128 && !self.extensions.contains_key(&ext))
        {
            "<other>".into()
        } else {
            ext
        };
        self.extensions.entry(key).or_default().add(&size);
        if candidate {
            self.review_size.add(&size);
            item.review = Some(kind);
            rank(&mut self.review, item.clone(), "largest");
        }
        if item.logical > 0 && self.pairs.len() < 4 {
            let key = (
                item.logical,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            );
            if let Some(first) = self.possible.get(&key) {
                self.pairs.push([first.clone(), item.path.clone()]);
            } else if self.possible.len() < 20000 {
                self.possible.insert(key, item.path.clone());
            } else {
                self.duplicate_limit = true;
            }
        }
        rank(&mut self.largest, item, "largest");
        size
    }
}

fn skip_attributes(attributes: u32) -> bool {
    attributes
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}
struct Walk<'a> {
    stats: Summary,
    root: &'a Path,
    cancel: &'a ToolCancellation,
    reporter: Option<&'a Reporter>,
    filter: Option<&'a Filter>,
    deadline: Instant,
    inventory_only: bool,
}
impl Walk<'_> {
    fn progress(&self, total: u64) {
        let c = &self.stats.coverage;
        if let Some(r) = self.reporter {
            r.progress(Progress::FilesystemScan {
                files: c.files,
                directories: c.directories,
                bytes: total,
                skipped: c.skipped(),
            });
        }
    }
    fn visit(&mut self, rel: &Path, depth: usize) -> ToolResult<Size> {
        self.cancel.check()?;
        let mut total = Size::default();
        let dir = self.root.join(rel);
        let Ok(entries) = fs::read_dir(&dir) else {
            self.stats.coverage.inaccessible(rel);
            return Ok(total);
        };
        self.stats.coverage.directories += 1;
        for entry in entries {
            self.cancel.check()?;
            let c = &mut self.stats.coverage;
            if c.stop.is_some() {
                break;
            }
            if c.entries >= MAX || Instant::now() >= self.deadline {
                c.stop = Some(if c.entries >= MAX {
                    "entry_limit"
                } else {
                    "time_limit"
                });
                break;
            }
            c.entries += 1;
            #[cfg(test)]
            if self.inventory_only {
                super::worker::checkpoint::crash::boundary("folder_entry");
                self.cancel.check()?;
            }
            if c.entries.is_multiple_of(2048) {
                self.progress(
                    self.stats
                        .categories
                        .values()
                        .map(|s| s.logical)
                        .fold(0, u64::saturating_add),
                );
            }
            let c = &mut self.stats.coverage;
            let Ok(entry) = entry else {
                c.unreadable_entries += 1;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                c.excluded += 1;
                continue;
            };
            let child = rel.join(name);
            if child.as_os_str().len() > 512
                || files::validate_name(name).is_err()
                || files::looks_sensitive(name)
            {
                c.excluded += 1;
                continue;
            }
            let Ok(hint) = entry.metadata() else {
                c.unreadable_entries += 1;
                continue;
            };
            if skip_attributes(hint.file_attributes()) {
                c.links_or_placeholders += 1;
                continue;
            }
            // Reject obvious nonmatches only. Descend into every eligible directory
            // and still pin and verify every candidate before returning metadata.
            if !hint.is_dir() && self.filter.is_some_and(|f| !f.matches_path(&child, "file")) {
                self.stats.filtered_files += 1;
                continue;
            }
            // Each ancestor stays pinned (no write/delete sharing) through recursion.
            let Ok(handle) = files::open_part(&dir.join(name), false) else {
                if hint.is_dir() {
                    c.inaccessible(&child)
                } else {
                    c.unreadable_entries += 1
                }
                continue;
            };
            let Ok(meta) = handle.metadata() else {
                c.unreadable_entries += 1;
                continue;
            };
            if skip_attributes(meta.file_attributes()) {
                c.links_or_placeholders += 1;
                continue;
            }
            if !meta.is_dir() {
                let Ok(info) = files::file_information(&handle) else {
                    c.unreadable_entries += 1;
                    continue;
                };
                if !c.count_file(info.nNumberOfLinks) {
                    continue;
                }
            }
            if let Some(f) = self.filter {
                let r = row(&child, &meta, None);
                if f.matches(&r) {
                    rank(&mut self.stats.hits, r, &f.sort);
                }
            }
            if meta.is_dir() {
                if depth >= 48 {
                    c.depth_skipped += 1;
                    continue;
                }
                let size = self.visit(&child, depth + 1)?;
                if self.filter.is_some() {
                    continue;
                }
                if self.inventory_only {
                    total.add(&size);
                    continue;
                }
                let mut folder = row(
                    &child,
                    &meta,
                    (size.allocation_unknown == 0).then_some(size.allocated),
                );
                folder.logical = size.logical;
                if name.eq_ignore_ascii_case("target") {
                    rank(&mut self.stats.builds, folder.clone(), "largest")
                }
                rank(
                    if depth == 0 {
                        &mut self.stats.top
                    } else {
                        &mut self.stats.nested
                    },
                    folder,
                    "largest",
                );
                total.add(&size);
            } else if self.filter.is_none() {
                let allocated = (!self.inventory_only)
                    .then(|| allocation(&handle))
                    .flatten();
                total.add(
                    &self
                        .stats
                        .file(&child, &meta, allocated, self.inventory_only),
                );
            }
        }
        Ok(total)
    }
}

pub(super) fn folder_inventory(
    pinned: &files::Opened,
    cancel: &ToolCancellation,
    reporter: &Reporter,
) -> ToolResult<Value> {
    #[cfg(test)]
    super::worker::checkpoint::crash::boundary("folder_scanning");
    let mut walk = Walk {
        stats: Summary::default(),
        root: &pinned.path,
        cancel,
        reporter: Some(reporter),
        filter: None,
        deadline: Instant::now() + TIME,
        inventory_only: true,
    };
    let size = walk.visit(Path::new(""), 0)?;
    cancel.check()?;
    if walk.stats.coverage.directories == 0 {
        return Err(ToolError::Io);
    }
    walk.progress(size.logical);
    let s = walk.stats;
    let mut coverage = serde_json::to_value(s.coverage).map_err(|_| ToolError::Io)?;
    coverage
        .as_object_mut()
        .ok_or(ToolError::Io)?
        .remove("examples");
    Ok(json!({
        "logical_bytes":size.logical,
        "coverage":coverage,
        "categories":s.categories.into_iter().map(|(key, bytes)| (key, bytes.logical)).collect::<BTreeMap<_, _>>(),
        "largest_files":s.largest.into_iter().map(|row| json!({"path":row.path,"logical":row.logical})).collect::<Vec<_>>(),
    }))
}

fn indexed_relative(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let mut components = candidate.components();
    for expected in root.components() {
        if !components
            .next()?
            .as_os_str()
            .eq_ignore_ascii_case(expected.as_os_str())
        {
            return None;
        }
    }
    // Reopen under the pinned spelling of the approved root even when the
    // index reports different case. Never open an absolute index result.
    Some(components.collect())
}

fn survey(
    path: &Path,
    filter: Option<&Filter>,
    cancel: &ToolCancellation,
    reporter: Option<&Reporter>,
    time: Duration,
    index: &impl everything::Index,
) -> ToolResult<Value> {
    let start = Instant::now();
    let pinned = files::open(path, false, true, Some(cancel), None)?;
    if !pinned.metadata.is_dir() {
        return Err(ToolError::Denied);
    }
    let mut walk = Walk {
        stats: Summary::default(),
        root: &pinned.path,
        cancel,
        reporter,
        filter,
        deadline: start + time,
        inventory_only: false,
    };
    let mut status = "native";
    if let Some(f) = filter {
        let result = index.query(path, f, cancel)?;
        status = result.status;
        if let Some(paths) = result.paths {
            for (candidate, indexed) in paths {
                cancel.check()?;
                let Some(relative) = indexed_relative(path, &candidate) else {
                    continue;
                };
                if relative.as_os_str().is_empty()
                    || files::validate_absolute(&candidate).is_err()
                    || candidate
                        .iter()
                        .any(|part| files::looks_sensitive(&part.to_string_lossy()))
                {
                    continue;
                }
                let Ok(verified) = files::open(
                    &pinned.path.join(&relative),
                    false,
                    true,
                    Some(cancel),
                    None,
                ) else {
                    continue;
                };
                let mut item = row(&relative, &verified.metadata, None);
                item.indexed_logical = indexed;
                if f.matches(&item) {
                    rank(&mut walk.stats.hits, item, &f.sort);
                }
            }
            cancel.check()?;
            if !walk.stats.hits.is_empty() {
                return Ok(compact(
                    json!({"source":"Everything CLI","version":result.version,"elapsed_ms":start.elapsed().as_millis(),"partial":true,"coverage":"Unknown coverage. Top eight verified matches from up to 128 candidates. logical is live, indexed_logical can be stale. No allocation measurement.","matches":walk.stats.hits}),
                ));
            }
            status = if status == "ES query completed" {
                "no verified index hits"
            } else {
                status
            };
        }
    }
    let size = walk.visit(Path::new(""), 0)?;
    cancel.check()?;
    walk.progress(size.logical);
    let s = walk.stats;
    let partial = s.coverage.skipped() > 0 || s.coverage.stop.is_some();
    let mut out = json!({"source":"native","index_status":status,"elapsed_ms":start.elapsed().as_millis(),"partial":partial,"coverage":s.coverage});
    if filter.is_some() {
        out["coverage"]["filtered_files"] = json!(s.filtered_files);
        out["fallback_reason"] = json!(status);
        out["matches"] = json!(s.hits);
        out["note"] = json!(
            "Top eight. Logical file bytes only, no folder totals. filtered_files counts nonmatching paths skipped before verification."
        );
    } else {
        let mut extensions: Vec<_> = s.extensions.into_iter().collect();
        extensions.sort_by_key(|(_, v)| std::cmp::Reverse(v.logical));
        extensions.truncate(12);
        out["summary"] = json!({"bytes":size,"top_level":s.top,"nested":s.nested,"largest_files":s.largest,"categories":s.categories,"top_extensions":extensions,"possible_cargo_targets":s.builds,
            "review_examples":s.review,"review_pool_bytes":s.review_size,"same_name_size_samples":s.pairs,"duplicate_sample_capped":s.duplicate_limit||s.pairs.len()==4,
            "note":"Measured subset only. Rankings by logical bytes. Allocated excludes unknowns. Directories overlap. Review pool is a conditional upper estimate for observed candidates only. Guaranteed savings zero. No usage or duplicate proof. Never sum overlapping lists."});
    }
    Ok(compact(out))
}
fn compact(mut result: Value) -> Value {
    while result.to_string().len() > 14000 {
        result["output_trimmed"] = json!(true);
        let mut removed = false;
        for key in [
            "nested",
            "largest_files",
            "top_level",
            "possible_cargo_targets",
            "review_examples",
            "same_name_size_samples",
            "top_extensions",
        ] {
            if let Some(list) = result["summary"][key].as_array_mut()
                && list.len() > 1
            {
                list.pop();
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
    result
}
