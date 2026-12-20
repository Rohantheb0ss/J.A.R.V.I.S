use super::{
    files::{self, Grants},
    tools::{ToolCancellation, ToolError, ToolResult},
};
use crate::{
    permissions::{Capability, Lifetime, Proposal},
    task::{Progress, Reporter},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    ffi::OsString,
    fs,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::null_mut,
    time::{Duration, Instant, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
            GetLogicalDrives,
        },
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
            FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DONT_VERIFY,
            SHGetKnownFolderPath,
        },
    },
    core::GUID,
};

const MAX_ENTRIES: u32 = 12_000;
const MAX_DEPTH: u16 = 12;
const MAX_SCAN: Duration = Duration::from_secs(3);
const MAX_PAGE: u16 = 20;
const MAX_OFFSET: u16 = 256;
const MAX_FILE_TYPES: usize = 40;
const MAX_RELATIVE: usize = 512;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KnownFolder {
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Videos,
    Music,
    Profile,
    Project,
}

pub(super) const KNOWN_FOLDERS: [&str; 8] = [
    "desktop",
    "documents",
    "downloads",
    "pictures",
    "videos",
    "music",
    "profile",
    "project",
];

pub(super) fn known_directory(raw: &str) -> ToolResult<Option<PathBuf>> {
    let alias = raw.trim().to_ascii_lowercase();
    if !KNOWN_FOLDERS.contains(&alias.as_str()) {
        return Ok(None);
    }
    let folder: KnownFolder =
        serde_json::from_value(json!(alias)).map_err(|_| ToolError::Denied)?;
    folder.resolve().map(Some)
}

impl KnownFolder {
    fn resolve(self) -> ToolResult<PathBuf> {
        let id: GUID = match self {
            Self::Desktop => FOLDERID_Desktop,
            Self::Documents => FOLDERID_Documents,
            Self::Downloads => FOLDERID_Downloads,
            Self::Pictures => FOLDERID_Pictures,
            Self::Videos => FOLDERID_Videos,
            Self::Music => FOLDERID_Music,
            Self::Profile => FOLDERID_Profile,
            Self::Project => return std::env::current_dir().map_err(|_| ToolError::Io),
        };
        let mut raw = null_mut();
        let status =
            unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut raw) };
        if status < 0 || raw.is_null() {
            unsafe { CoTaskMemFree(raw.cast()) };
            return Err(ToolError::WindowsApi(
                "Could not resolve the Windows known folder.",
            ));
        }
        // SHGetKnownFolderPath returns a null-terminated CoTaskMem string.
        let mut length = 0;
        while unsafe { *raw.add(length) } != 0 {
            length += 1;
        }
        let path = PathBuf::from(OsString::from_wide(unsafe {
            std::slice::from_raw_parts(raw, length)
        }));
        unsafe { CoTaskMemFree(raw.cast()) };
        Ok(path)
    }
}

pub(super) fn locations() -> Value {
    let drives = unsafe { GetLogicalDrives() };
    let removable: Vec<_> = (0..26)
        .filter_map(|index| {
            if drives & (1 << index) == 0 {
                return None;
            }
            let letter = b'A' + index;
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            (unsafe { GetDriveTypeW(root.as_ptr()) } == 2)
                .then(|| format!("{}:", char::from(letter)))
        })
        .collect();
    json!({"known_folders":KNOWN_FOLDERS,"removable_drive_letters":removable,
        "note":"Known folder selectors resolve locally. Removable drives require approval for a specific folder or file."})
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum TargetType {
    Directory,
    File,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PermissionArgs {
    capability: Capability,
    pub(super) related: Option<Vec<Capability>>,
    pub(super) session_routine: Option<bool>,
    known_folder: Option<KnownFolder>,
    path: Option<String>,
    relative_path: Option<String>,
    target_type: TargetType,
    duration: Lifetime,
    seconds: Option<u64>,
    purpose: String,
}

impl PermissionArgs {
    pub(super) fn validate(self) -> ToolResult<Proposal> {
        let (path, label) = match (self.known_folder, self.path, self.relative_path) {
            (Some(folder), None, relative) => {
                let mut path = folder.resolve()?;
                let mut label = KNOWN_FOLDERS[folder as usize].to_owned();
                if let Some(relative) = relative {
                    if relative.is_empty() || relative.len() > 256 {
                        return Err(ToolError::Denied);
                    }
                    for part in Path::new(&relative).components() {
                        let std::path::Component::Normal(name) = part else {
                            return Err(ToolError::Denied);
                        };
                        files::validate_name(name.to_str().ok_or(ToolError::Denied)?)?;
                        path.push(name);
                    }
                    label = format!("{label}/{relative}");
                }
                (path, label)
            }
            (None, Some(path), None) => {
                let path = PathBuf::from(path);
                let label = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or(ToolError::Denied)?
                    .to_owned();
                (path, label)
            }
            _ => {
                return Err(ToolError::Invalid(
                    "Choose one Windows known folder or absolute local path. A relative path can narrow a known folder.",
                ));
            }
        };
        files::validate_absolute(&path)?;
        let purpose = self.purpose.trim();
        if purpose.is_empty() || purpose.len() > 240 || purpose.chars().any(|ch| ch.is_control()) {
            return Err(ToolError::Invalid(
                "Describe the purpose in one short line of at most 240 bytes.",
            ));
        }
        let proposal = Proposal {
            capability: self.capability,
            directory: matches!(self.target_type, TargetType::Directory),
            path,
            label,
            lifetime: self.duration,
            seconds: self.seconds,
            purpose: purpose.to_owned(),
        };
        if !proposal.valid_duration() {
            return Err(ToolError::Invalid(
                "Temporary grants require 5 to 1800 seconds. Use null for other lifetimes.",
            ));
        }
        Ok(proposal)
    }
}

pub(super) fn permission_schema(mutations: bool, daily: bool) -> Value {
    let mut capabilities = vec![
        Capability::FilesystemMetadata,
        Capability::FilesystemContent,
    ];
    if mutations {
        capabilities.extend(Capability::FILE_CHANGES);
    }
    let mut durations = vec!["task", "temporary", "session"];
    if daily {
        durations.push("today");
    }
    json!({
        "capability":{"type":"string","enum":capabilities},
        "related":{"type":["array","null"],"items":{"type":"string","enum":capabilities},"description":"Same scope and lifetime, or null."},
        "session_routine":{"type":["boolean","null"],"description":"True only on explicit request for a routine session policy, else null."},
        "known_folder":{"type":["string","null"],"enum":["desktop","documents","downloads","pictures","videos","music","profile","project",null]},
        "path":{"type":["string","null"],"description":"Explicit absolute local path if no known_folder was selected."},
        "relative_path":{"type":["string","null"],"description":"Optional relative scope inside known_folder."},
        "target_type":{"type":"string","enum":["directory","file"]},
        "duration":{"type":"string","enum":durations,"description":"Default task. Use today only when the user wants access until local midnight."},
        "seconds":{"type":["integer","null"],"description":"Temporary grants only, 5 to 1800 seconds."},
        "purpose":{"type":"string"}
    })
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sort {
    Largest,
    Newest,
    Name,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Files,
    Directories,
    Both,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Search {
    pub(super) grant: String,
    pub(super) path: String,
    pub(super) depth: u16,
    limit: u16,
    offset: u16,
    sort: Sort,
    kind: Kind,
    name_contains: Option<String>,
    extension: Option<String>,
    min_bytes: Option<u64>,
    max_bytes: Option<u64>,
    modified_after: Option<u64>,
    modified_before: Option<u64>,
}

impl Search {
    pub(super) fn schema() -> Value {
        json!({"grant":{"type":"string"},"path":{"type":"string"},"depth":{"type":"integer","description":"0 lists direct entries, maximum 12."},
            "limit":{"type":"integer","description":"1 to 20."},"offset":{"type":"integer","description":"0 to 256, using the same filters and sorting for each page."},
            "sort":{"type":"string","enum":["largest","newest","name"]},"kind":{"type":"string","enum":["files","directories","both"]},
            "name_contains":{"type":["string","null"]},"extension":{"type":["string","null"]},
            "min_bytes":{"type":["integer","null"]},"max_bytes":{"type":["integer","null"]},
            "modified_after":{"type":["integer","null"],"description":"Inclusive Unix timestamp in seconds."},
            "modified_before":{"type":["integer","null"],"description":"Inclusive Unix timestamp in seconds."}})
    }

    fn validate(&mut self) -> ToolResult<()> {
        if self.depth > MAX_DEPTH
            || !(1..=MAX_PAGE).contains(&self.limit)
            || self.offset > MAX_OFFSET
            || matches!((self.min_bytes, self.max_bytes), (Some(min),Some(max)) if min > max)
            || matches!((self.modified_after, self.modified_before), (Some(min),Some(max)) if min > max)
        {
            return Err(ToolError::Invalid(
                "Invalid filesystem scan limits or filter range.",
            ));
        }
        for query in [&mut self.name_contains, &mut self.extension]
            .into_iter()
            .flatten()
        {
            if query.is_empty() || query.len() > 96 || query.chars().any(char::is_control) {
                return Err(ToolError::Invalid(
                    "File filters must contain 1 to 96 bytes.",
                ));
            }
            *query = query.to_lowercase();
        }
        Ok(())
    }

    fn matches(
        &self,
        name: &str,
        extension: &str,
        meta: &fs::Metadata,
        modified: Option<u64>,
    ) -> bool {
        let file = meta.is_file();
        match self.kind {
            Kind::Files if !file => return false,
            Kind::Directories if file => return false,
            _ => {}
        }
        self.name_contains
            .as_ref()
            .is_none_or(|query| name.contains(query))
            && self
                .extension
                .as_ref()
                .is_none_or(|ext| file && extension == ext.trim_start_matches('.'))
            && self.min_bytes.is_none_or(|min| file && meta.len() >= min)
            && self.max_bytes.is_none_or(|max| file && meta.len() <= max)
            && self
                .modified_after
                .is_none_or(|min| modified.is_some_and(|value| value >= min))
            && self
                .modified_before
                .is_none_or(|max| modified.is_some_and(|value| value <= max))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SizeArgs {
    pub(super) grant: String,
    pub(super) path: String,
    pub(super) depth: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SectionArgs {
    pub(super) grant: String,
    pub(super) path: String,
    pub(super) first_line: u32,
    pub(super) line_count: u32,
}

pub(super) fn section(
    grants: &Grants,
    alias: &str,
    args: &SectionArgs,
    cancel: &ToolCancellation,
) -> ToolResult<Value> {
    if !(1..=32_768).contains(&args.first_line) || !(1..=128).contains(&args.line_count) {
        return Err(ToolError::Invalid(
            "Use first_line 1 to 32768 and line_count 1 to 128.",
        ));
    }
    let text = grants.read_text(alias, &args.path, cancel)?;
    let mut lines = text.lines().skip(args.first_line as usize - 1);
    let excerpt = lines
        .by_ref()
        .take(args.line_count as usize)
        .collect::<Vec<_>>()
        .join("\n");
    let limit = excerpt.floor_char_boundary(4096);
    cancel.check()?;
    Ok(
        json!({"text":&excerpt[..limit],"first_line":args.first_line,
        "more": limit < excerpt.len() || lines.next().is_some()}),
    )
}

#[derive(Default, Serialize)]
struct Totals {
    entries_examined: u32,
    files: u32,
    directories: u32,
    logical_bytes: u64,
    inaccessible: u32,
    links_or_placeholders: u32,
    security_skipped: u32,
    depth_boundaries: u32,
}

#[derive(Default, Serialize)]
struct TypeTotal {
    files: u32,
    logical_bytes: u64,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Row {
    #[serde(skip)]
    descending: Reverse<u64>,
    #[serde(skip)]
    lower: String,
    path: String,
    kind: &'static str,
    bytes: Option<u64>,
    modified_unix_seconds: Option<u64>,
}

struct Scan<'a> {
    query: Option<Search>,
    depth: u16,
    cancel: &'a ToolCancellation,
    reporter: Option<&'a Reporter>,
    started: Instant,
    totals: Totals,
    stop: Option<&'static str>,
    rows: BinaryHeap<Row>,
    matches: u32,
    types: BTreeMap<String, TypeTotal>,
    largest_directories: BinaryHeap<(Reverse<u64>, String)>,
}

impl Scan<'_> {
    fn check(&mut self) -> bool {
        if self.stop.is_none() {
            self.stop = match self.cancel.check() {
                Err(error) => Some(error.code()),
                Ok(()) if self.totals.entries_examined >= MAX_ENTRIES => Some("entry_limit"),
                Ok(()) if self.started.elapsed() >= MAX_SCAN => Some("time_limit"),
                Ok(()) => None,
            };
        }
        self.stop.is_none()
    }

    fn progress(&self) {
        if let Some(reporter) = self.reporter {
            reporter.progress(Progress::FilesystemScan {
                files: self.totals.files,
                directories: self.totals.directories,
                bytes: self.totals.logical_bytes,
                skipped: self.totals.inaccessible
                    + self.totals.security_skipped
                    + self.totals.links_or_placeholders,
            });
        }
    }

    fn gather(&mut self, directory: &Path, relative: &Path, depth: u16) -> u64 {
        if !self.check() {
            return 0;
        }
        self.totals.directories += 1;
        let Ok(entries) = fs::read_dir(directory) else {
            self.totals.inaccessible += 1;
            return 0;
        };
        let mut subtotal: u64 = 0;
        for entry in entries {
            if !self.check() {
                break;
            }
            self.totals.entries_examined += 1;
            if self.totals.entries_examined.is_multiple_of(1024) {
                self.progress();
            }
            let Ok(entry) = entry else {
                self.totals.inaccessible += 1;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                self.totals.security_skipped += 1;
                continue;
            };
            let rel = relative.join(name);
            let Some(path) = rel.to_str().filter(|path| path.len() <= MAX_RELATIVE) else {
                self.totals.security_skipped += 1;
                continue;
            };
            if files::validate_name(name).is_err() {
                self.totals.security_skipped += 1;
                continue;
            }
            if entry.metadata().is_ok_and(|meta| {
                meta.file_attributes()
                    & (FILE_ATTRIBUTE_REPARSE_POINT
                        | FILE_ATTRIBUTE_OFFLINE
                        | FILE_ATTRIBUTE_RECALL_ON_OPEN
                        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
                    != 0
            }) {
                self.totals.links_or_placeholders += 1;
                continue;
            }
            let (_pin, meta) = match files::verified_child(directory, name, self.cancel) {
                Ok(value) => value,
                Err(error) if error.access_lost() => {
                    self.stop = Some(error.code());
                    break;
                }
                Err(ToolError::Denied) => {
                    self.totals.security_skipped += 1;
                    continue;
                }
                Err(_) => {
                    self.totals.inaccessible += 1;
                    continue;
                }
            };
            let extension = Path::new(name)
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if meta.is_file() {
                self.totals.files += 1;
                self.totals.logical_bytes = self.totals.logical_bytes.saturating_add(meta.len());
                subtotal = subtotal.saturating_add(meta.len());
                if self.query.is_none() {
                    let bucket = if self.types.contains_key(&extension)
                        || (self.types.len() < MAX_FILE_TYPES && extension.len() <= 24)
                    {
                        extension.as_str()
                    } else {
                        "(other)"
                    };
                    let stats = self.types.entry(bucket.to_owned()).or_default();
                    stats.files += 1;
                    stats.logical_bytes = stats.logical_bytes.saturating_add(meta.len());
                }
            }
            self.collect(path, name, &extension, &meta);
            if meta.is_dir() {
                if depth < self.depth {
                    let bytes = self.gather(&directory.join(name), &rel, depth + 1);
                    subtotal = subtotal.saturating_add(bytes);
                    if self.query.is_none() {
                        retain_top(
                            &mut self.largest_directories,
                            (Reverse(bytes), path.to_owned()),
                            8,
                        );
                    }
                } else {
                    self.totals.depth_boundaries += 1;
                }
            }
        }
        subtotal
    }

    fn collect(&mut self, path: &str, name: &str, extension: &str, meta: &fs::Metadata) {
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|age| age.as_secs());
        let (sort, keep) = if let Some(query) = &self.query {
            if !query.matches(&name.to_lowercase(), extension, meta, modified) {
                return;
            }
            (query.sort, usize::from(query.limit + query.offset))
        } else if meta.is_file() {
            (Sort::Largest, 8)
        } else {
            return;
        };
        self.matches += 1;
        let size = meta.is_file().then_some(meta.len());
        let descending = match sort {
            Sort::Largest => size.unwrap_or(0),
            Sort::Newest => modified.unwrap_or(0),
            Sort::Name => 0,
        };
        retain_top(
            &mut self.rows,
            Row {
                descending: Reverse(descending),
                lower: path.to_lowercase(),
                path: path.to_owned(),
                kind: if meta.is_dir() { "directory" } else { "file" },
                bytes: size,
                modified_unix_seconds: modified,
            },
            keep,
        );
    }
}

fn retain_top<T: Ord>(heap: &mut BinaryHeap<T>, item: T, limit: usize) {
    if heap.len() < limit {
        heap.push(item);
    } else if let Some(mut worst) = heap.peek_mut()
        && item < *worst
    {
        *worst = item;
    }
}

pub(super) fn scan(
    grants: &Grants,
    alias: &str,
    path: &str,
    mut query: Option<Search>,
    depth: u16,
    cancel: &ToolCancellation,
    reporter: Option<&Reporter>,
) -> ToolResult<Value> {
    if depth > MAX_DEPTH {
        return Err(ToolError::Invalid("Scan depth is limited to 12."));
    }
    if let Some(query) = &mut query {
        query.validate()?;
    }
    let root = grants.resolve(alias, path, false, cancel)?;
    if !root.metadata.is_dir() {
        return Err(ToolError::Invalid(
            "Choose a directory within a metadata grant.",
        ));
    }
    let mut scan = Scan {
        query,
        depth,
        cancel,
        reporter,
        started: Instant::now(),
        totals: Totals::default(),
        stop: None,
        rows: BinaryHeap::new(),
        matches: 0,
        types: BTreeMap::new(),
        largest_directories: BinaryHeap::new(),
    };
    scan.gather(&root.path, Path::new(""), 0);
    scan.check();
    scan.progress();
    let partial = scan.stop.is_some()
        || scan.totals.inaccessible > 0
        || scan.totals.security_skipped > 0
        || scan.totals.links_or_placeholders > 0
        || scan.totals.depth_boundaries > 0;
    let mut output = json!({"partial":partial,"stopped_reason":scan.stop,"counts":scan.totals,"max_depth":depth});
    if let Some(query) = scan.query {
        let entries: Vec<_> = scan
            .rows
            .into_sorted_vec()
            .into_iter()
            .skip(usize::from(query.offset))
            .collect();
        output["matches_seen"] = json!(scan.matches);
        output["next_offset"] = json!(
            (u32::from(query.offset + query.limit) < scan.matches
                && query.offset + query.limit <= MAX_OFFSET)
                .then_some(query.offset + query.limit)
        );
        output["entries"] = json!(entries);
    } else {
        output["allocated_bytes"] = Value::Null;
        output["file_types"] = json!(scan.types);
        output["largest_files"] = json!(scan.rows.into_sorted_vec());
        output["largest_directories"] = json!(
            scan.largest_directories
                .into_sorted_vec()
                .into_iter()
                .map(|(Reverse(bytes), path)| json!({"path":path,"logical_bytes_seen":bytes}))
                .collect::<Vec<_>>()
        );
    }
    if let Err(error) = cancel.check() {
        return Ok(
            json!({"partial":true,"stopped_reason":error.code(),"counts":scan.totals,"max_depth":depth}),
        );
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(offset: u16) -> Search {
        Search {
            grant: "scope".into(),
            path: ".".into(),
            depth: 1,
            limit: 1,
            offset,
            sort: Sort::Largest,
            kind: Kind::Files,
            name_contains: Some("report".into()),
            extension: Some(".PDF".into()),
            min_bytes: Some(3),
            max_bytes: Some(250),
            modified_after: Some(1),
            modified_before: None,
        }
    }

    #[test]
    fn windows_scan_filters_sorts_pages_and_reports_partial_logical_sizes() {
        let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = directory.path();
        fs::write(root.join("REPORT-small.pdf"), [0; 3]).unwrap();
        fs::write(root.join("report-excluded.pdf"), [0; 300]).unwrap();
        fs::write(root.join("photo.jpg"), [0; 7]).unwrap();
        fs::write(root.join(".env"), [0; 5]).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub").join("report-large.PDF"), [0; 200]).unwrap();
        let cancel = ToolCancellation::default();
        let grants = Grants::runtime(root.to_owned(), true, &cancel).unwrap();
        let first = scan(&grants, "scope", ".", Some(query(0)), 1, &cancel, None).unwrap();
        assert_eq!(first["entries"][0]["bytes"], 200);
        assert_eq!(first["next_offset"], 1);
        assert_eq!(first["matches_seen"], 2);
        let second = scan(&grants, "scope", ".", Some(query(1)), 1, &cancel, None).unwrap();
        assert_eq!(second["entries"][0]["path"], "REPORT-small.pdf");
        assert_eq!(second["next_offset"], Value::Null);
        let totals = scan(&grants, "scope", ".", None, 1, &cancel, None).unwrap();
        assert_eq!(totals["counts"]["logical_bytes"], 510);
        assert_eq!(totals["counts"]["security_skipped"], 1);
        assert_eq!(totals["file_types"]["pdf"]["logical_bytes"], 503);
        assert_eq!(totals["largest_directories"][0]["logical_bytes_seen"], 200);
        assert_eq!(totals["allocated_bytes"], Value::Null);
        assert_eq!(totals["partial"], true);
        assert!(!totals.to_string().contains(".env"));
        let shallow = scan(&grants, "scope", ".", None, 0, &cancel, None).unwrap();
        assert_eq!(shallow["counts"]["depth_boundaries"], 1);
        assert_eq!(shallow["counts"]["logical_bytes"], 310);
        assert!(scan(&grants, "scope", ".", None, MAX_DEPTH + 1, &cancel, None).is_err());
    }

    #[test]
    fn windows_scope_rejects_replaced_roots_and_content_excludes_credentials() {
        let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = directory.path().join("scope");
        fs::create_dir(&root).unwrap();
        let cancel = ToolCancellation::default();
        let grants = Grants::runtime(root.clone(), true, &cancel).unwrap();
        fs::write(
            root.join("notes.md"),
            [0xff, 0xfe, b'A', 0, b'\n', 0, b'B', 0],
        )
        .unwrap();
        let excerpt = section(
            &grants,
            "scope",
            &SectionArgs {
                grant: "scope".into(),
                path: "notes.md".into(),
                first_line: 2,
                line_count: 1,
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(excerpt["text"], "B");
        fs::write(root.join("memo.txt"), format!("AIza{}", "x".repeat(35))).unwrap();
        assert!(matches!(
            grants.read_text("scope", "memo.txt", &cancel),
            Err(ToolError::Denied)
        ));
        fs::rename(&root, directory.path().join("original")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join("notes.md"), "replacement").unwrap();
        assert!(matches!(
            grants.metadata("scope", "notes.md", &cancel),
            Err(ToolError::Denied)
        ));
    }

    #[test]
    fn metadata_arguments_reject_windows_path_aliases_and_protected_components() {
        for path in [
            r"C:\Fixture\..\Other",
            r"C:\Fixture\readme.md:stream",
            r"\\.\C:\Fixture",
            r"\\?\C:\Fixture",
            r"\\server\share\Fixture",
            r"C:\Fixture\COM1.txt",
            r"C:\Fixture\shortn~1",
            r"C:\Fixture\trailing.",
            r"C:\Fixture\trailing ",
            r"C:\Fixture\aPPdATa",
            r"C:\Fixture\Login Data",
            "C:\\Fixture\\a\u{202e}b",
        ] {
            assert!(files::validate_absolute(Path::new(path)).is_err(), "{path}");
        }
        assert!(files::validate_absolute(Path::new(r"c:/Fixture/readme.MD")).is_ok());
    }
}
