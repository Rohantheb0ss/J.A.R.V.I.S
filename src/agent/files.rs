use super::tools::{ToolCancellation, ToolError, ToolResult};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    time::UNIX_EPOCH,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FileBasicInfo, GetDriveTypeW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
};

const MAX_FILE: usize = 32 * 1024;
const MAX_ENTRIES: usize = 64;
const MAX_GRANTS: usize = 8;

#[derive(Clone, Default)]
pub(crate) struct Grants {
    entries: Vec<Grant>,
}

#[derive(Clone)]
struct Grant {
    alias: String,
    path: PathBuf,
    canonical: PathBuf,
    directory: bool,
    identity: (u32, u64),
    created: u64,
    depth: usize,
    removable: bool,
}

impl Grants {
    pub(crate) fn narrow_trusted_scope(&self) -> bool {
        let [scope] = self.entries.as_slice() else {
            return false;
        };
        let scope_path = comparison_path(&scope.canonical);
        scope.directory
            && scope.path.parent().is_some()
            && dirs::home_dir().is_some_and(|home| !comparison_path(&home).starts_with(&scope_path))
            && std::env::current_exe().is_ok_and(|exe| {
                comparison_path(&exe)
                    .parent()
                    .is_some_and(|directory| !scope_path.starts_with(directory))
            })
            && scope_path.components().all(|part| {
                !matches!(
                    part.as_os_str()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .as_str(),
                    "program files" | "program files (x86)" | "recovery" | "startup" | ".agents"
                )
            })
    }

    pub(super) fn new(dirs: &[PathBuf], files: &[PathBuf]) -> ToolResult<Self> {
        if dirs.len() + files.len() > MAX_GRANTS {
            return Err(ToolError::Limit(
                "A task accepts at most eight explicit grants.",
            ));
        }
        let mut entries = Vec::new();
        for (name, roots, directory) in [("dir", dirs, true), ("file", files, false)] {
            for (index, path) in roots.iter().enumerate() {
                let path = std::path::absolute(path).map_err(|_| ToolError::Denied)?;
                entries.push(Grant::capture(
                    path,
                    directory,
                    false,
                    format!("{name}{}", index + 1),
                    None,
                )?);
            }
        }
        Ok(Self { entries })
    }

    pub(super) fn runtime(
        path: PathBuf,
        directory: bool,
        cancel: &ToolCancellation,
    ) -> ToolResult<Self> {
        Ok(Self {
            entries: vec![Grant::capture(
                path,
                directory,
                true,
                "scope".into(),
                Some(cancel),
            )?],
        })
    }

    pub(crate) fn daily(path: PathBuf, directory: bool) -> Option<Self> {
        Some(Self {
            entries: vec![Grant::capture(path, directory, false, "scope".into(), None).ok()?],
        })
    }

    pub(crate) fn daily_identity(&self) -> Option<(u32, u64, u64)> {
        let [root] = self.entries.as_slice() else {
            return None;
        };
        Some((root.identity.0, root.identity.1, root.created))
    }

    pub fn any(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn any_dirs(&self) -> bool {
        self.entries.iter().any(|grant| grant.directory)
    }

    pub(super) fn contains(&self, alias: &str) -> bool {
        self.entries.iter().any(|entry| entry.alias == alias)
    }

    pub fn describe(&self) -> String {
        self.entries
            .iter()
            .map(|grant| {
                let kind = if grant.directory {
                    "directory"
                } else {
                    "individual file (use path .)"
                };
                format!("{} = {kind}", grant.alias)
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(super) fn resolve(
        &self,
        alias: &str,
        path: &str,
        read: bool,
        cancel: &ToolCancellation,
    ) -> ToolResult<Opened> {
        let grant = self
            .entries
            .iter()
            .find(|grant| grant.alias == alias)
            .ok_or(ToolError::Denied)?;
        if path.is_empty() || path.len() > 512 || !grant.directory && path != "." {
            return Err(ToolError::Denied);
        }
        // Check the original components before the OS can normalize them.
        let mut relative = PathBuf::new();
        for item in Path::new(path).components() {
            match item {
                Component::CurDir => {}
                Component::Normal(name) => {
                    validate_name(name.to_str().ok_or(ToolError::Denied)?)?;
                    relative.push(name);
                }
                _ => return Err(ToolError::Denied),
            }
        }
        let opened = open(
            &grant.path.join(&relative),
            read,
            grant.removable,
            Some(cancel),
            Some((grant.depth, grant.identity)),
        )?;
        if relative.as_os_str().is_empty() && grant.directory != opened.metadata.is_dir() {
            return Err(ToolError::Denied);
        }
        Ok(opened)
    }

    pub(super) fn list(
        &self,
        alias: &str,
        path: &str,
        cancel: &ToolCancellation,
    ) -> ToolResult<Value> {
        let opened = self.resolve(alias, path, false, cancel)?;
        if !opened.metadata.is_dir() {
            return Err(ToolError::Invalid("The requested item is not a directory."));
        }
        let mut result = Vec::new();
        let mut truncated = false;
        for (index, entry) in fs::read_dir(&opened.path)
            .map_err(|_| ToolError::Io)?
            .enumerate()
        {
            check_cancel(Some(cancel))?;
            if index >= 256 || result.len() >= MAX_ENTRIES {
                truncated = true;
                break;
            }
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if validate_name(name).is_err() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if check_path_metadata(meta.file_attributes(), meta.is_dir(), true).is_ok() {
                match opened.child(name, cancel) {
                    Ok((_, meta)) => result.push(
                        json!({"name":name,"kind":if meta.is_dir() { "directory" } else { "file" },
                        "bytes":meta.is_file().then_some(meta.len())}),
                    ),
                    Err(error) if error.access_lost() => return Err(error),
                    Err(_) => {}
                }
            }
        }
        result.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        Ok(json!({"entries":result,"truncated":truncated}))
    }

    pub(super) fn read(
        &self,
        alias: &str,
        path: &str,
        cancel: &ToolCancellation,
    ) -> ToolResult<Value> {
        Ok(json!({"text":self.read_text(alias, path, cancel)?}))
    }

    pub(super) fn read_text(
        &self,
        alias: &str,
        path: &str,
        cancel: &ToolCancellation,
    ) -> ToolResult<String> {
        let opened = self.resolve(alias, path, true, cancel)?;
        if !opened.metadata.is_file() {
            return Err(ToolError::Invalid("The requested item is not a file."));
        }
        if opened.metadata.len() > MAX_FILE as u64 {
            return Err(ToolError::Limit("Text files are capped at 32 KiB."));
        }
        let mut file = opened
            .handles
            .last()
            .ok_or(ToolError::Io)?
            .take((MAX_FILE + 1) as u64);
        let mut content = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            check_cancel(Some(cancel))?;
            let count = file.read(&mut chunk).map_err(|_| ToolError::Io)?;
            if count == 0 {
                break;
            }
            content.extend_from_slice(&chunk[..count]);
        }
        if content.len() > MAX_FILE {
            return Err(ToolError::Limit("Text files are capped at 32 KiB."));
        }
        let text = decode_text(content)?;
        if text.contains('\0') || looks_sensitive(&text) {
            return Err(ToolError::Denied);
        }
        cancel.check()?;
        Ok(text)
    }

    pub(super) fn metadata(
        &self,
        alias: &str,
        path: &str,
        cancel: &ToolCancellation,
    ) -> ToolResult<Value> {
        let opened = self.resolve(alias, path, false, cancel)?;
        let modified = opened
            .metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|age| age.as_secs());
        Ok(json!({
            "name":opened.path.file_name().and_then(|name| name.to_str()),
            "kind": if opened.metadata.is_dir() { "directory" } else { "file" },
            "bytes": if opened.metadata.is_file() { Some(opened.metadata.len()) } else { None },
            "modified_unix_seconds": modified,
            "windows_attributes": opened.metadata.file_attributes(),
        }))
    }
}

pub(super) fn comparison_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase())
}

impl Grant {
    fn capture(
        path: PathBuf,
        directory: bool,
        removable: bool,
        alias: String,
        cancel: Option<&ToolCancellation>,
    ) -> ToolResult<Self> {
        validate_absolute(&path)?;
        let opened = open(&path, false, removable, cancel, None)?;
        if opened.metadata.is_dir() != directory {
            return Err(ToolError::Denied);
        }
        Ok(Self {
            alias,
            canonical: normalized_path(opened.handle())?,
            identity: identity(opened.handles.last().ok_or(ToolError::Io)?)?,
            created: opened.metadata.creation_time(),
            depth: opened.handles.len() - 1,
            path,
            directory,
            removable,
        })
    }
}

pub(crate) struct Opened {
    handles: Vec<File>,
    pub(super) path: PathBuf,
    pub(crate) metadata: fs::Metadata,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DocumentRevision {
    identity: (u32, u64),
    created: i64,
    written: i64,
    changed: i64,
    size: u64,
}

impl Opened {
    pub(crate) fn handle(&self) -> &File {
        self.handles.last().expect("opened paths retain a handle")
    }
    pub(super) fn document_revision(&self) -> ToolResult<DocumentRevision> {
        let mut info = FILE_BASIC_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                self.handle().as_raw_handle(),
                FileBasicInfo,
                (&raw mut info).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(ToolError::Io);
        }
        Ok(DocumentRevision {
            identity: identity(self.handle())?,
            created: info.CreationTime,
            written: info.LastWriteTime,
            changed: info.ChangeTime,
            size: self.metadata.len(),
        })
    }
    // The caller retains this verified parent and its ancestors while using the child.
    pub(super) fn child(
        &self,
        name: &str,
        cancel: &ToolCancellation,
    ) -> ToolResult<(File, fs::Metadata)> {
        verified_child(&self.path, name, cancel)
    }
}

pub(super) fn verified_child(
    parent: &Path,
    name: &str,
    cancel: &ToolCancellation,
) -> ToolResult<(File, fs::Metadata)> {
    validate_name(name)?;
    cancel.check()?;
    let file = open_part(&parent.join(name), false)?;
    let meta = file.metadata().map_err(|_| ToolError::Io)?;
    verify(&file, &meta, true)?;
    normalized_path(&file)?;
    Ok((file, meta))
}

pub(super) fn decode_text(bytes: Vec<u8>) -> ToolResult<String> {
    let invalid = |_| ToolError::Invalid("Use UTF-8 or BOM-marked UTF-16 text.");
    if let Some(bom) = bytes.get(..2)
        && matches!(bom, [0xff, 0xfe] | [0xfe, 0xff])
    {
        let (units, leftover) = bytes[2..].as_chunks::<2>();
        if !leftover.is_empty() {
            return Err(ToolError::Invalid("The UTF-16 file is incomplete."));
        }
        let read_unit = if bom == [0xff, 0xfe] {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let units: Vec<_> = units.iter().copied().map(read_unit).collect();
        return String::from_utf16(&units)
            .map_err(|_| ToolError::Invalid("The UTF-16 text is malformed."));
    }
    String::from_utf8(bytes)
        .map_err(invalid)
        .map(|text| text.trim_start_matches('\u{feff}').to_owned())
}

pub(crate) fn with_import_source<T>(
    path: &Path,
    read: impl FnOnce(&File, u64) -> crate::error::Result<T>,
) -> crate::error::Result<T> {
    let denied = || {
        crate::error::Error::Setup("Use an explicitly selected, regular file on a fixed local drive. Protected paths and links are excluded.".into())
    };
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(denied());
    }
    let path = std::path::absolute(path).map_err(|_| denied())?;
    validate_absolute(&path).map_err(|_| denied())?;
    let opened = open(&path, true, false, None, None).map_err(|_| denied())?;
    if !opened.metadata.is_file() {
        return Err(denied());
    }
    read(opened.handle(), opened.metadata.len())
}

pub(crate) fn open_skill_path(path: &Path, read: bool, managed: bool) -> ToolResult<Opened> {
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(ToolError::Denied);
    }
    let path = std::path::absolute(path).map_err(|_| ToolError::Denied)?;
    if path.as_os_str().len() > 512 || !(3..=34).contains(&path.components().count()) {
        return Err(ToolError::Denied);
    }
    let allow_skill_store = managed;
    let data = managed.then(dirs::data_local_dir).flatten();
    let managed = data
        .as_ref()
        .filter(|dir| {
            let store = dir.join("Jarvis").join(crate::skills::STORE_NAME);
            path.starts_with(&store) || store.starts_with(&path)
        })
        .and_then(|dir| {
            dir.ancestors().find(|part| {
                part.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("AppData"))
            })
        });
    open_with(&path, read, false, None, None, |name, built| {
        let plain = built
            .to_str()
            .and_then(|path| path.strip_prefix(r"\\?\"))
            .map_or(built, Path::new);
        if managed == Some(plain)
            || (allow_skill_store && name.eq_ignore_ascii_case(crate::skills::STORE_NAME))
        {
            Ok(())
        } else {
            validate_name(name)
        }
    })
}

pub(super) fn validate_absolute(path: &Path) -> ToolResult<()> {
    let mut parts = path.components();
    if !matches!(parts.next(), Some(Component::Prefix(drive)) if matches!(drive.kind(), Prefix::Disk(_)))
        || parts.next() != Some(Component::RootDir)
        || path.as_os_str().len() > 512
    {
        return Err(ToolError::Denied);
    }
    let mut depth = 0;
    for part in parts {
        let Component::Normal(name) = part else {
            return Err(ToolError::Denied);
        };
        validate_name(name.to_str().ok_or(ToolError::Denied)?)?;
        depth += 1;
    }
    if !(1..=32).contains(&depth) {
        return Err(ToolError::Denied);
    }
    Ok(())
}

// Hold read-only handles throughout the operation. Denying write and delete
// sharing prevents reparse changes and renames during later path resolution.
pub(super) fn open(
    path: &Path,
    read: bool,
    removable: bool,
    cancel: Option<&ToolCancellation>,
    expected_scope: Option<(usize, (u32, u64))>,
) -> ToolResult<Opened> {
    open_with(path, read, removable, cancel, expected_scope, |name, _| {
        validate_name(name)
    })
}

pub(super) fn open_with(
    path: &Path,
    read: bool,
    removable: bool,
    cancel: Option<&ToolCancellation>,
    expected_scope: Option<(usize, (u32, u64))>,
    validate: impl Fn(&str, &Path) -> ToolResult<()>,
) -> ToolResult<Opened> {
    let mut parts = path.components();
    let Some(Component::Prefix(drive)) = parts.next() else {
        return Err(ToolError::Denied);
    };
    if !matches!(drive.kind(), Prefix::Disk(_)) || parts.next() != Some(Component::RootDir) {
        return Err(ToolError::Denied);
    }
    let mut built = PathBuf::from(drive.as_os_str());
    built.push("\\");
    let wide: Vec<u16> = built
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect();
    let drive_type = unsafe { GetDriveTypeW(wide.as_ptr()) };
    if drive_type != 3 && !(removable && drive_type == 2) {
        return Err(ToolError::Denied);
    }
    let mut parts = parts.peekable();
    let mut handles = Vec::new();
    check_cancel(cancel)?;
    let root = open_part(&built, false)?;
    handles.push(root);
    let mut meta = handles[0].metadata().map_err(|_| ToolError::Io)?;
    while let Some(part) = parts.next() {
        check_cancel(cancel)?;
        let Component::Normal(name) = part else {
            return Err(ToolError::Denied);
        };
        built.push(name);
        validate(name.to_str().ok_or(ToolError::Denied)?, &built)?;
        let last = parts.peek().is_none();
        let file = open_part(&built, false)?;
        meta = file.metadata().map_err(|_| ToolError::Io)?;
        verify(&file, &meta, last)?;
        if let Some((depth, expected)) = expected_scope
            && depth == handles.len()
            && identity(&file)? != expected
        {
            return Err(ToolError::Denied);
        }
        handles.push(file);
    }
    let final_handle = handles.last().ok_or(ToolError::Io)?;
    normalized_with(final_handle, validate)?;
    if read && meta.is_file() {
        check_cancel(cancel)?;
        let file = open_part(&built, true)?;
        if identity(&file)? != identity(final_handle)?
            || file_information(&file)?.nNumberOfLinks != 1
        {
            return Err(ToolError::Denied);
        }
        handles.push(file);
    }
    Ok(Opened {
        handles,
        path: built,
        metadata: meta,
    })
}

pub(super) fn verify(file: &File, meta: &fs::Metadata, last: bool) -> ToolResult<()> {
    check_path_metadata(meta.file_attributes(), meta.is_dir(), last)?;
    if last && !meta.is_dir() && file_information(file)?.nNumberOfLinks != 1 {
        return Err(ToolError::Denied);
    }
    Ok(())
}

pub(super) fn normalized_path(file: &File) -> ToolResult<PathBuf> {
    normalized_with(file, |name, _| validate_name(name))
}

fn normalized_with(
    file: &File,
    validate: impl Fn(&str, &Path) -> ToolResult<()>,
) -> ToolResult<PathBuf> {
    let mut wide = [0u16; 2048];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            wide.as_mut_ptr(),
            wide.len() as u32,
            0,
        )
    } as usize;
    if len == 0 || len >= wide.len() {
        return Err(ToolError::Denied);
    }
    let canonical = PathBuf::from(String::from_utf16(&wide[..len]).map_err(|_| ToolError::Denied)?);
    for part in canonical.ancestors() {
        match part.components().next_back() {
            Some(Component::Normal(name)) => {
                validate(name.to_str().ok_or(ToolError::Denied)?, part)?
            }
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => {}
            Some(Component::RootDir) => {}
            _ => return Err(ToolError::Denied),
        }
    }
    Ok(canonical)
}

pub(super) fn identity(file: &File) -> ToolResult<(u32, u64)> {
    let info = file_information(file)?;
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

pub(super) fn file_information(file: &File) -> ToolResult<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(ToolError::Io);
    }
    Ok(info)
}

pub(super) fn open_part(path: &Path, read: bool) -> ToolResult<File> {
    let mut options = OpenOptions::new();
    if read {
        options.read(true);
    } else {
        options.access_mode(FILE_READ_ATTRIBUTES);
    }
    options
        .share_mode(FILE_SHARE_READ)
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
        )
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::Absent
            } else {
                ToolError::Io
            }
        })
}

fn check_path_metadata(attributes: u32, directory: bool, last: bool) -> ToolResult<()> {
    if attributes
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
        || !last && !directory
    {
        Err(ToolError::Denied)
    } else {
        Ok(())
    }
}

pub(crate) fn validate_name(name: &str) -> ToolResult<()> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default();
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|ch| {
                ch.is_control()
                    || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    || ":*?\"<>|~".contains(ch)
            })
        || matches!(stem, "con" | "nul" | "prn" | "aux" | "conin$" | "conout$")
        || ["com", "lpt"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"].contains(&suffix)
            })
        })
        || matches!(
            lower.as_str(),
            "appdata"
                | "windows"
                | "programdata"
                | "system volume information"
                | "$recycle.bin"
                | ".git"
                | crate::skills::STORE_NAME
                | ".codex"
                | ".gemini"
                | ".openai"
                | ".ssh"
                | ".aws"
                | ".azure"
                | ".gnupg"
                | ".kube"
                | ".config"
                | ".npmrc"
                | ".netrc"
                | ".pypirc"
                | "ntuser.dat"
                | "usrclass.dat"
                | "login data"
                | "login data for account"
                | "local state"
                | "web data"
                | "key4.db"
                | "logins.json"
                | "cookies"
        )
        || lower.starts_with(".env")
        || lower.starts_with("jarvis-memory.sqlite3")
        || lower.starts_with("jarvis-automation.")
        || [
            "credential",
            "secret",
            "password",
            "auth.json",
            "token",
            "id_rsa",
            "id_ed25519",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
        || [".pem", ".key", ".pfx", ".p12", ".dpapi", ".kdbx"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
    {
        Err(ToolError::Denied)
    } else {
        Ok(())
    }
}

pub(super) fn check_cancel(cancel: Option<&ToolCancellation>) -> ToolResult<()> {
    cancel.map_or(Ok(()), ToolCancellation::check)
}

pub(crate) fn looks_sensitive(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "private key-----",
        "authorization: bearer",
        "sk-proj-",
        "sk-ant-",
        "ghp_",
        "github_pat_",
        "xoxb-",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
        || text
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || "-_.".contains(ch)))
            .any(|word| {
                (word.starts_with("eyJ") && word.matches('.').count() == 2)
                    || word.strip_prefix("AIza").is_some_and(|suffix| {
                        suffix.len() == 35
                            && suffix.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
                            })
                    })
            })
        || lower.lines().any(|line| {
            line.split_once(['=', ':']).is_some_and(|(key, val)| {
                !val.trim().is_empty()
                    && [
                        "api_key",
                        "apikey",
                        "access_token",
                        "refresh_token",
                        "client_secret",
                        "password",
                        "private_key",
                        "aws_secret",
                    ]
                    .iter()
                    .any(|marker| key.contains(marker))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparse_attributes_reject_both_junctions_and_symbolic_links() {
        for directory in [true, false] {
            for last in [true, false] {
                assert!(matches!(
                    check_path_metadata(FILE_ATTRIBUTE_REPARSE_POINT, directory, last),
                    Err(ToolError::Denied)
                ));
            }
        }
        assert!(check_path_metadata(0, true, false).is_ok());
        assert!(check_path_metadata(0, false, true).is_ok());
        assert!(matches!(
            check_path_metadata(0, false, false),
            Err(ToolError::Denied)
        ));
    }
}
