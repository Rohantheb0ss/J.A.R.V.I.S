//! Experimental filesystem plans with handle-relative Windows mutations.
mod deletion;
use super::{
    files::{self, Opened},
    tools::{ToolCancellation, ToolError, ToolResult},
    windows::control::ActionLog,
};
use crate::permissions::{Access, Capability, Lease, next_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN,
            FILE_OPEN_NO_RECALL, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION,
            FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
        },
    },
    Win32::{
        Foundation::{GetLastError, OBJ_CASE_INSENSITIVE, UNICODE_STRING},
        Storage::FileSystem::{
            DELETE, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO,
            FILE_DISPOSITION_INFO, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ,
            FILE_WRITE_DATA, FileBasicInfo, FileDispositionInfo, FileRenameInfo,
            GetFileInformationByHandleEx, GetFinalPathNameByHandleW, SYNCHRONIZE,
            SetFileInformationByHandle, VOLUME_NAME_GUID,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

const MAX_OPERATIONS: usize = 48;
const MAX_TEXT: usize = 32 * 1024;
const TEXT_PREVIEW_BYTES: usize = 200;
const MAX_COPY: usize = 1024 * 1024;
const NOT_FOUND: u32 = 0xc000_0034;
const COLLISION: u32 = 0xc000_0035;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    CreateFile,
    CreateDirectory,
    AppendText,
    CopyFile,
    MoveFile,
    RenameFile,
    Recycle,
    DeletePermanently,
}

impl Operation {
    fn name(self) -> &'static str {
        match self {
            Self::CreateFile => "create_file",
            Self::CreateDirectory => "create_directory",
            Self::AppendText => "append_text",
            Self::CopyFile => "copy_file",
            Self::MoveFile => "move_file",
            Self::RenameFile => "rename_file",
            Self::Recycle => "recycle",
            Self::DeletePermanently => "delete_permanently",
        }
    }

    fn capability(self) -> Capability {
        match self {
            Self::CreateFile | Self::CopyFile => Capability::FileCreate,
            Self::CreateDirectory => Capability::DirectoryCreate,
            Self::AppendText => Capability::FileModify,
            Self::MoveFile | Self::RenameFile => Capability::FileMove,
            Self::Recycle => Capability::FileRecycle,
            Self::DeletePermanently => Capability::FilePermanentDelete,
        }
    }

    fn deletion(self) -> bool {
        matches!(self, Self::Recycle | Self::DeletePermanently)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preview {
    operations: Vec<Proposal>,
    pub(super) execute: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    operation: Operation,
    grant: String,
    path: String,
    source_grant: Option<String>,
    source_path: Option<String>,
    read_grant: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Apply {
    pub(super) plan_id: String,
}

pub(super) fn schema() -> Value {
    json!({"execute":{"type":["boolean","null"],"description":"True only for requested execution. False/null previews only."},"operations":{"type":"array","items":{
        "type":"object","additionalProperties":false,
        "required":["operation","grant","path","source_grant","source_path","read_grant","text"],
        "properties":{
            "operation":{"type":"string","enum":["create_file","create_directory","append_text","copy_file","move_file","rename_file","recycle","delete_permanently"]},
            "grant":{"type":"string","description":"Target grant ID."},
            "path":{"type":"string","description":"Relative target including filename. Move/copy to . keeps source name at grant root."},
            "source_grant":{"type":["string","null"],"description":"Copy/move source grant only."},
            "source_path":{"type":["string","null"],"description":"Relative copy/move/rename source only."},
            "read_grant":{"type":["string","null"],"description":"Content grant for copy source or append target only."},
            "text":{"type":["string","null"],"description":"UTF-8 for create_file or append only."}
        }
    }}})
}

struct Target {
    access: Access,
    path: String,
}

impl Target {
    fn check(&self, cancel: &ToolCancellation) -> ToolResult<()> {
        cancel.check()?;
        self.check_lease()
    }

    fn check_lease(&self) -> ToolResult<()> {
        match self.access.lease.loss() {
            Some("expired") => Err(ToolError::Expired),
            Some(_) => Err(ToolError::Revoked),
            None => Ok(()),
        }
    }

    fn parent(&self, cancel: &ToolCancellation) -> ToolResult<Parent> {
        self.check(cancel)?;
        if self.path.len() > 512 {
            return Err(ToolError::Denied);
        }
        let relative = Path::new(&self.path);
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(ToolError::Denied);
            };
            files::validate_name(name.to_str().ok_or(ToolError::Denied)?)?;
        }
        let name = relative
            .file_name()
            .and_then(|p| p.to_str())
            .ok_or(ToolError::Denied)?;
        let parent = relative
            .parent()
            .and_then(Path::to_str)
            .ok_or(ToolError::Denied)?;
        let opened = self.access.files.resolve(
            "scope",
            if parent.is_empty() { "." } else { parent },
            false,
            cancel,
        )?;
        if !opened.metadata.is_dir() {
            return Err(ToolError::Denied);
        }
        let canonical = files::normalized_path(opened.handle())?;
        for part in canonical.components() {
            if let Component::Normal(name) = part
                && matches!(
                    name.to_string_lossy().to_ascii_lowercase().as_str(),
                    "program files" | "program files (x86)" | "recovery" | "startup" | ".agents"
                )
            {
                return Err(ToolError::Denied);
            }
        }
        let drive: Vec<_> = opened
            .path
            .to_string_lossy()
            .encode_utf16()
            .take(3)
            .chain([0])
            .collect();
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(drive.as_ptr()) } != 3 {
            return Err(ToolError::Unsupported(
                "File changes require a fixed local volume.",
            ));
        }
        Ok(Parent {
            opened,
            name: name.to_owned(),
        })
    }
}

struct Parent {
    opened: Opened,
    name: String,
}

impl Parent {
    fn probe(&self) -> ToolResult<Option<Snapshot>> {
        match native_open(
            self,
            false,
            false,
            false,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ,
        ) {
            Ok(file) => Snapshot::read(&file).map(Some),
            Err(NOT_FOUND) => Ok(None),
            Err(status) => Err(native_error(status)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Snapshot {
    identity: (u32, u64),
    bytes: u64,
    modified: u64,
    changed: i64,
    directory: bool,
}

impl Snapshot {
    fn read(file: &File) -> ToolResult<Self> {
        let meta = file.metadata().map_err(|_| ToolError::Io)?;
        files::verify(file, &meta, true)?;
        files::normalized_path(file)?;
        let mut basic = FILE_BASIC_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                std::ptr::from_mut(&mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(ToolError::Io);
        }
        Ok(Self {
            identity: files::identity(file)?,
            bytes: meta.len(),
            modified: meta.last_write_time(),
            changed: basic.ChangeTime,
            directory: meta.is_dir(),
        })
    }
}

struct Step {
    operation: Operation,
    target: Target,
    source: Option<Target>,
    read: Option<Target>,
    text: Option<String>,
}

#[derive(PartialEq, Eq)]
struct State {
    target_parent: (u32, u64),
    target: Option<Snapshot>,
    source_parent: Option<(u32, u64)>,
    source: Option<Snapshot>,
    destination_name: String,
    source_name: Option<String>,
    deletion: Option<deletion::Node>,
}

struct Prepared {
    data: State,
    target: Parent,
    source: Option<Parent>,
}

impl Step {
    fn check(&self, cancel: &ToolCancellation) -> ToolResult<()> {
        // One durable stop read covers this boundary, including each copy chunk.
        cancel.check()?;
        for target in std::iter::once(&self.target)
            .chain(&self.source)
            .chain(&self.read)
        {
            target.check_lease()?;
        }
        Ok(())
    }

    fn prepare(&self, cancel: &ToolCancellation) -> ToolResult<Prepared> {
        self.check(cancel)?;
        let target = self.target.parent(cancel)?;
        let source = self
            .source
            .as_ref()
            .map(|source| source.parent(cancel))
            .transpose()?;
        let target_parent = files::identity(target.opened.handle())?;
        let source_parent = source
            .as_ref()
            .map(|p| files::identity(p.opened.handle()))
            .transpose()?;
        let current = target.probe()?;
        let from = match &source {
            Some(parent) => Some(
                parent
                    .probe()?
                    .filter(|file| !file.directory)
                    .ok_or(ToolError::Denied)?,
            ),
            None => None,
        };
        if let Some(read) = &self.read {
            let expected = from.or(current).ok_or(ToolError::Denied)?;
            read.check(cancel)?;
            let actual = if read.access.files.any_dirs() {
                read.parent(cancel)?.probe()?
            } else {
                let file = read.access.files.resolve("scope", ".", false, cancel)?;
                Some(Snapshot::read(file.handle())?)
            };
            if actual != Some(expected) {
                return Err(ToolError::Denied);
            }
        }
        let deletion = if self.operation.deletion() {
            let existing = current.ok_or(ToolError::Absent)?;
            Some(deletion::snapshot(&target, existing, || {
                self.check(cancel)
            })?)
        } else {
            None
        };
        match self.operation {
            Operation::Recycle | Operation::DeletePermanently => {}
            Operation::AppendText => {
                let snapshot = current
                    .filter(|file| !file.directory)
                    .ok_or(ToolError::Denied)?;
                if snapshot.bytes + self.text.as_ref().map_or(0, |s| s.len() as u64)
                    > MAX_TEXT as u64
                {
                    return Err(ToolError::Limit(
                        "Appended text files are limited to 32 KiB.",
                    ));
                }
            }
            Operation::MoveFile | Operation::RenameFile => {
                let original = source.as_ref().ok_or(ToolError::Denied)?;
                let original_parent = source_parent.ok_or(ToolError::Denied)?;
                if original_parent.0 != target_parent.0 {
                    return Err(ToolError::Unsupported(
                        "Cross-volume movement is unavailable.",
                    ));
                }
                if self.operation == Operation::RenameFile && original_parent != target_parent {
                    return Err(ToolError::Invalid("Use move_file across directories."));
                }
                let case_only = original_parent == target_parent
                    && original.name != target.name
                    && original.name.eq_ignore_ascii_case(&target.name);
                if current.is_some() && !(case_only && current == from) {
                    return Err(ToolError::Conflict);
                }
            }
            _ if current.is_some() => return Err(ToolError::Conflict),
            Operation::CopyFile if from.is_some_and(|file| file.bytes > MAX_COPY as u64) => {
                return Err(ToolError::Limit(
                    "Experimental local copies are limited to 1 MiB.",
                ));
            }
            _ => {}
        }
        let data = State {
            target_parent,
            target: current,
            source_parent,
            source: from,
            destination_name: target
                .opened
                .path
                .join(&target.name)
                .to_string_lossy()
                .into_owned(),
            source_name: source
                .as_ref()
                .map(|p| p.opened.path.join(&p.name).to_string_lossy().into_owned()),
            deletion,
        };
        self.check(cancel)?;
        Ok(Prepared {
            data,
            target,
            source,
        })
    }

    fn run(
        &self,
        expected: &State,
        cancel: &ToolCancellation,
        report: &mut deletion::Report,
    ) -> ToolResult<&'static str> {
        let prepared = self.prepare(cancel)?;
        if prepared.data != *expected {
            return Err(ToolError::StaleFileTarget);
        }
        let target = &prepared.target;
        match self.operation {
            Operation::Recycle | Operation::DeletePermanently => deletion::apply(
                target,
                expected.deletion.as_ref().ok_or(ToolError::Denied)?,
                self.operation == Operation::Recycle,
                || self.check(cancel),
                report,
            ),
            Operation::MoveFile | Operation::RenameFile => {
                let source = prepared.source.as_ref().ok_or(ToolError::Denied)?;
                let file = native_open(
                    source,
                    false,
                    false,
                    true,
                    DELETE | FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ,
                )
                .map_err(native_error)?;
                if Some(Snapshot::read(&file)?) != expected.source {
                    return Err(ToolError::StaleFileTarget);
                }
                self.check(cancel)?;
                rename(&file, target, || self.check(cancel))?;
                let expected_id = expected.source.map(|snapshot| snapshot.identity);
                let name = files::normalized_path(&file).ok();
                let destination = Path::new(&expected.destination_name);
                let verified_name = name
                    .as_ref()
                    .is_some_and(|path| path.file_name() == destination.file_name());
                drop(file);
                let verified_target =
                    target.probe().ok().flatten().map(|file| file.identity) == expected_id;
                let case_only = expected.source_parent == Some(expected.target_parent)
                    && source.name.eq_ignore_ascii_case(&target.name);
                let source_clear = case_only || matches!(source.probe(), Ok(None));
                Ok(if verified_name && verified_target && source_clear {
                    "verified"
                } else {
                    "unknown"
                })
            }
            Operation::AppendText => {
                let mut file = native_open(
                    target,
                    false,
                    false,
                    true,
                    FILE_READ_DATA | FILE_APPEND_DATA | FILE_READ_ATTRIBUTES,
                    0,
                )
                .map_err(native_error)?;
                if Some(Snapshot::read(&file)?) != expected.target {
                    return Err(ToolError::StaleFileTarget);
                }
                let mut original = Vec::new();
                (&file)
                    .take(MAX_TEXT as u64 + 1)
                    .read_to_end(&mut original)
                    .map_err(|_| ToolError::Io)?;
                let data = std::str::from_utf8(&original)
                    .map_err(|_| ToolError::Invalid("Append supports UTF-8 text only."))?;
                if !safe_text(data) {
                    return Err(ToolError::Denied);
                }
                let text = self.text.as_deref().ok_or(ToolError::Denied)?;
                file.seek(SeekFrom::End(0)).map_err(|_| ToolError::Io)?;
                self.check(cancel)?;
                if file.write_all(text.as_bytes()).is_err() {
                    return Ok("partial");
                }
                original.extend_from_slice(text.as_bytes());
                Ok(verify_bytes(&mut file, &original))
            }
            _ => {
                let mut bytes = self.text.as_deref().unwrap_or_default().as_bytes().to_vec();
                if let Some(source) = &prepared.source {
                    let file = native_open(
                        source,
                        false,
                        false,
                        true,
                        FILE_READ_DATA | FILE_READ_ATTRIBUTES,
                        FILE_SHARE_READ,
                    )
                    .map_err(native_error)?;
                    if Some(Snapshot::read(&file)?) != expected.source {
                        return Err(ToolError::StaleFileTarget);
                    }
                    let mut buffer = [0; 8192];
                    let mut file = file.take(MAX_COPY as u64 + 1);
                    while bytes.len() <= MAX_COPY {
                        self.check(cancel)?;
                        let read = file.read(&mut buffer).map_err(|_| ToolError::Io)?;
                        if read == 0 {
                            break;
                        }
                        bytes.extend_from_slice(&buffer[..read]);
                    }
                    if expected
                        .source
                        .is_none_or(|snapshot| snapshot.bytes != bytes.len() as u64)
                        || bytes.len() > MAX_COPY
                    {
                        return Err(ToolError::StaleFileTarget);
                    }
                }
                self.check(cancel)?;
                let directory = self.operation == Operation::CreateDirectory;
                if directory {
                    let created = native_open(target, true, true, false, FILE_READ_ATTRIBUTES, 0)
                        .map_err(native_error)?;
                    return Ok(
                        if Snapshot::read(&created).is_ok_and(|file| file.directory) {
                            "verified"
                        } else {
                            "unknown"
                        },
                    );
                }
                let stage_name = format!(".jarvis-stage-{}", next_id());
                let mut created = open_relative(
                    &target.opened,
                    &stage_name,
                    true,
                    false,
                    true,
                    FILE_READ_ATTRIBUTES | FILE_READ_DATA | FILE_WRITE_DATA | DELETE,
                    0,
                )
                .map_err(native_error)?;
                let publish = (|| {
                    for chunk in bytes.chunks(8192) {
                        self.check(cancel)?;
                        created.write_all(chunk).map_err(|_| ToolError::Io)?;
                    }
                    if verify_bytes(&mut created, &bytes) != "verified" {
                        return Err(ToolError::Io);
                    }
                    self.check(cancel)?;
                    rename(&created, target, || self.check(cancel))
                })();
                if let Err(error) = publish {
                    return if discard_stage(&created, &stage_name) {
                        Err(error)
                    } else {
                        Ok("unknown")
                    };
                }
                let created_id = files::identity(&created).ok();
                drop(created);
                Ok(
                    if created_id.is_some()
                        && target.probe().ok().flatten().map(|file| file.identity) == created_id
                    {
                        "verified"
                    } else {
                        "unknown"
                    },
                )
            }
        }
    }
}

pub(super) struct Plan {
    pub(super) id: String,
    created: Instant,
    steps: Vec<(Step, State)>,
}

impl Plan {
    pub(super) fn batch_authorized(&self) -> bool {
        self.steps.iter().all(|(step, _)| {
            step.operation != Operation::DeletePermanently
                && step.text.as_ref().is_none_or(|text| text.len() <= 4096)
                && std::iter::once(&step.target)
                    .chain(&step.source)
                    .all(|target| target.access.routine && !target.access.lease.is_daily())
        })
    }

    pub(super) fn routine(&self) -> bool {
        let [(step, state)] = self.steps.as_slice() else {
            return false;
        };
        let root = step.target.access.files.daily_identity();
        !step.operation.deletion()
            && step.target.access.lease.is_daily()
            && root.is_some()
            && step.target.access.routine
            && step.source.as_ref().is_none_or(|source| {
                source.access.routine && source.access.files.daily_identity() == root
            })
            && step
                .read
                .as_ref()
                .is_none_or(|read| read.access.files.daily_identity() == root)
            && step.text.as_ref().is_none_or(|text| text.len() <= 4096)
            && state
                .source
                .is_none_or(|source| source.bytes <= MAX_COPY as u64)
    }

    pub(super) fn leases(&self) -> Vec<Lease> {
        self.steps
            .iter()
            .flat_map(|(step, _)| {
                std::iter::once(&step.target)
                    .chain(&step.source)
                    .chain(&step.read)
                    .map(|target| target.access.lease.clone())
            })
            .collect()
    }

    pub(super) fn prepare(
        preview: Preview,
        access: impl Fn(&str, Capability) -> ToolResult<Access>,
        cancel: &ToolCancellation,
    ) -> ToolResult<Self> {
        if !(1..=MAX_OPERATIONS).contains(&preview.operations.len()) {
            return Err(ToolError::Limit(
                "A file plan must contain one to 48 operations.",
            ));
        }
        let mut steps = Vec::new();
        for entry in preview.operations {
            let operation = entry.operation;
            let source_capability = match operation {
                Operation::CopyFile => Some(Capability::FileCopy),
                Operation::MoveFile | Operation::RenameFile => Some(Capability::FileMove),
                _ => None,
            };
            let source = match (source_capability, entry.source_grant, entry.source_path) {
                (Some(capability), Some(grant), Some(path)) => Some(Target {
                    access: access(&grant, capability)?,
                    path,
                }),
                (None, None, None) => None,
                _ => {
                    return Err(ToolError::Invalid(
                        "Provide the matching source grant and relative source path.",
                    ));
                }
            };
            let read = match (
                matches!(operation, Operation::CopyFile | Operation::AppendText),
                entry.read_grant,
            ) {
                (true, Some(grant)) => Some(Target {
                    access: access(&grant, Capability::FilesystemContent)?,
                    path: source
                        .as_ref()
                        .map_or(&entry.path, |target| &target.path)
                        .clone(),
                }),
                (false, None) => None,
                _ => {
                    return Err(ToolError::Invalid(
                        "Copy and append require a separate content grant.",
                    ));
                }
            };
            match (
                matches!(operation, Operation::CreateFile | Operation::AppendText),
                &entry.text,
            ) {
                (true, Some(text)) if text.len() <= MAX_TEXT && safe_text(text) => {}
                (false, None) => {}
                _ => {
                    return Err(ToolError::Invalid(
                        "Provide at most 32 KiB of ordinary UTF-8 text for creation or append.",
                    ));
                }
            }
            let path = if entry.path == "."
                && matches!(operation, Operation::MoveFile | Operation::CopyFile)
            {
                source
                    .as_ref()
                    .and_then(|source| Path::new(&source.path).file_name())
                    .and_then(|name| name.to_str())
                    .ok_or(ToolError::Denied)?
                    .to_owned()
            } else {
                entry.path
            };
            let step = Step {
                operation,
                target: Target {
                    access: access(&entry.grant, operation.capability())?,
                    path,
                },
                source,
                read,
                text: entry.text,
            };
            let state = step.prepare(cancel)?.data;
            steps.push((step, state));
        }
        // Avoid overlapping destructive operations with each other or with any
        // source/destination whose identity would be changed by the earlier step.
        let within = |candidate: &str, root: &str| {
            std::path::PathBuf::from(candidate.to_lowercase()).starts_with(root.to_lowercase())
        };
        for (index, (_, destructive)) in steps
            .iter()
            .enumerate()
            .filter(|(_, (_, state))| state.deletion.is_some())
        {
            if steps.iter().enumerate().any(|(other, (_, state))| {
                other != index
                    && std::iter::once(state.destination_name.as_str())
                        .chain(state.source_name.as_deref())
                        .any(|path| {
                            within(path, &destructive.destination_name)
                                || within(&destructive.destination_name, path)
                        })
            }) {
                return Err(ToolError::Conflict);
            }
        }
        let plan = Self {
            id: format!("file-plan-{}", next_id()),
            created: Instant::now(),
            steps,
        };
        if plan.preview().to_string().len() > 11_000 || plan.approval(cancel)?.len() > 16_000 {
            return Err(ToolError::Limit(
                "The immutable file plan is too large to review. Narrow the batch.",
            ));
        }
        Ok(plan)
    }

    pub(super) fn preview(&self) -> Value {
        let operations: Vec<_> = self
            .steps
            .iter()
            .map(|(step, state)| {
                json!({
                    "operation":step.operation.name(), "path":step.target.path,
                    "source":step.source.as_ref().map(|target| &target.path),
                    "source_bytes":state.source.map(|file| file.bytes),
                    "destination_exists":state.target.is_some(),
                    "text_bytes":step.text.as_ref().map(|text| text.len()),
                    "delete_items":state.deletion.as_ref().map(deletion::Node::count),
                    "recoverable":state.deletion.as_ref().map(|_| step.operation == Operation::Recycle)
                })
            })
            .collect();
        json!({"status":"preview_only","plan_id":self.id,"operations":operations,"conflict_policy":"reject","routine_eligible":self.batch_authorized() || self.routine()})
    }

    pub(super) fn approval(&self, cancel: &ToolCancellation) -> ToolResult<String> {
        if self.created.elapsed() >= Duration::from_secs(120) {
            return Err(ToolError::Invalid(
                "The file plan expired. Prepare a fresh preview.",
            ));
        }
        let operations: Vec<_> = self
            .steps
            .iter()
            .map(|(step, state)| {
                step.check(cancel)?;
                let source = state
                    .source_name
                    .as_ref()
                    .map_or(String::new(), |path| format!("[{path}] -> "));
                let text = step
                    .text
                    .as_deref()
                    .map_or_else(String::new, confirmation_text);
                Ok(format!(
                    "{} {source}[{}]{text}{}",
                    step.operation.name(),
                    state.destination_name,
                    state
                        .deletion
                        .as_ref()
                        .map_or(String::new(), |tree| format!(
                            " ({} item(s), {})",
                            tree.count(),
                            if step.operation == Operation::Recycle {
                                "Recycle Bin"
                            } else {
                                "permanent, cannot be undone"
                            }
                        ))
                ))
            })
            .collect::<ToolResult<_>>()?;
        Ok(format!(
            "Filesystem plan {} | {} item(s) | conflicts stop the batch | {} seconds to decide\n  {}",
            self.id,
            operations.len(),
            crate::permissions::REQUEST_SECONDS,
            operations.join("\n  ")
        ))
    }

    pub(super) fn apply(
        self,
        cancel: &ToolCancellation,
        log: &ActionLog,
        mut audit: impl FnMut(Capability, &'static str),
    ) -> Value {
        let mut stopped = false;
        let mut verified = 0;
        let mut uncertain = false;
        let mut operations = Vec::new();
        for (step, expected) in self.steps {
            let mut deletion = deletion::Report::default();
            let (status, error) = if stopped {
                ("not_attempted", None)
            } else {
                let mut signature = DefaultHasher::new();
                expected
                    .destination_name
                    .to_lowercase()
                    .hash(&mut signature);
                expected
                    .source_name
                    .as_ref()
                    .map(|name| name.to_lowercase())
                    .hash(&mut signature);
                step.text.hash(&mut signature);
                let attempt = step
                    .check(cancel)
                    .and_then(|()| {
                        log.admit(step.operation.name(), &json!(signature.finish()), cancel)
                    })
                    .and_then(|()| step.run(&expected, cancel, &mut deletion));
                match attempt {
                    Ok(status) => (status, None),
                    Err(error) => ("failed", Some(error)),
                }
            };
            if status == "verified" {
                verified += 1;
            } else {
                stopped = true;
                uncertain |= matches!(status, "unknown" | "partial");
            }
            audit(step.operation.capability(), status);
            let verified_bytes = (status == "verified")
                .then(|| match step.operation {
                    Operation::CreateDirectory => None,
                    Operation::CreateFile => step.text.as_ref().map(|text| text.len() as u64),
                    Operation::AppendText => expected.target.map(|file| {
                        file.bytes + step.text.as_ref().map_or(0, |text| text.len() as u64)
                    }),
                    _ => expected.source.map(|file| file.bytes),
                })
                .flatten();
            let mut receipt = json!({
                "operation":step.operation.name(),"path":step.target.path,"source":step.source.as_ref().map(|target| &target.path),"status":status,
                "verified_bytes":verified_bytes,
                "error":error.map(ToolError::code),
                "windows_status":error.and_then(|error| match error {
                    ToolError::WindowsStatus(_, status) => Some(format!("0x{:08X}", status as u32)),
                    _ => None,
                })
            });
            if let Some(tree) = &expected.deletion {
                receipt["delete_items"] = json!(tree.count());
                receipt["verified_removed_items"] = json!(deletion.removed);
                receipt["recoverable"] = if status == "verified" {
                    json!(step.operation == Operation::Recycle)
                } else {
                    Value::Null
                };
                if let Some(error) = deletion.error {
                    receipt["error"] = json!(error.code());
                }
                if status == "partial" {
                    receipt["verified_removed_examples"] = json!(deletion.examples);
                    receipt["examples_truncated"] =
                        json!(deletion.removed > deletion.examples.len());
                }
            }
            receipt
                .as_object_mut()
                .expect("operation receipt")
                .retain(|_, value| !value.is_null());
            operations.push(receipt);
        }
        let outcome = if verified == operations.len() {
            "verified"
        } else if verified > 0 {
            "partial"
        } else if uncertain {
            "unknown"
        } else {
            "failed"
        };
        json!({"plan_id":self.id,"outcome":outcome,"operations":operations})
    }
}

fn confirmation_text(text: &str) -> String {
    let mut preview = String::new();
    let mut truncated = false;
    for ch in text.chars() {
        let escaped = ch.escape_default();
        if preview.len() + escaped.len() > TEXT_PREVIEW_BYTES {
            truncated = true;
            break;
        }
        preview.extend(escaped);
    }
    let suffix = if truncated { " [truncated]" } else { "" };
    format!(
        " ({} text bytes, preview \"{preview}\"{suffix})",
        text.len()
    )
}

fn safe_text(text: &str) -> bool {
    !text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        && !files::looks_sensitive(text)
}

fn verify_bytes(file: &mut File, expected: &[u8]) -> &'static str {
    let mut actual = Vec::new();
    if file.sync_all().is_ok()
        && file.seek(SeekFrom::Start(0)).is_ok()
        && file
            .take(expected.len() as u64 + 1)
            .read_to_end(&mut actual)
            .is_ok()
        && actual == expected
    {
        "verified"
    } else {
        "unknown"
    }
}

fn native_error(status: u32) -> ToolError {
    if status == COLLISION {
        ToolError::Conflict
    } else {
        ToolError::WindowsStatus("Filesystem operation failed", status as i32)
    }
}

fn native_open(
    parent: &Parent,
    create: bool,
    directory: bool,
    regular_only: bool,
    access: u32,
    share: u32,
) -> Result<File, u32> {
    open_relative(
        &parent.opened,
        &parent.name,
        create,
        directory,
        regular_only,
        access,
        share,
    )
}

fn open_relative(
    parent: &Opened,
    name: &str,
    create: bool,
    directory: bool,
    regular_only: bool,
    access: u32,
    share: u32,
) -> Result<File, u32> {
    open_relative_handle(
        parent.handle(),
        name,
        create,
        directory,
        regular_only,
        access,
        share,
    )
}

fn open_relative_handle(
    parent: &File,
    name: &str,
    create: bool,
    directory: bool,
    regular_only: bool,
    access: u32,
    share: u32,
) -> Result<File, u32> {
    let mut name: Vec<_> = name.encode_utf16().collect();
    let length = (name.len() * 2) as u16;
    let name = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: name.as_mut_ptr(),
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = null_mut();
    let mut io = IO_STATUS_BLOCK::default();
    let kind = if directory {
        FILE_DIRECTORY_FILE
    } else if regular_only {
        FILE_NON_DIRECTORY_FILE
    } else {
        0
    };
    // A single validated basename is resolved by the kernel relative to the pinned parent.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attrs,
            &mut io,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            share,
            if create { FILE_CREATE } else { FILE_OPEN },
            kind | FILE_OPEN_REPARSE_POINT
                | if directory { 0 } else { FILE_OPEN_NO_RECALL }
                | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    if status >= 0 && !handle.is_null() {
        Ok(unsafe { File::from_raw_handle(handle) })
    } else {
        Err(status as u32)
    }
}

fn discard_stage(file: &File, stage_name: &str) -> bool {
    let valid = files::normalized_path(file)
        .is_ok_and(|path| path.file_name() == Some(std::ffi::OsStr::new(stage_name)));
    if !valid {
        return false;
    }
    // Called only with our exclusive FILE_CREATE handle. Never delete a published destination.
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        ) != 0
    }
}

fn rename(file: &File, target: &Parent, check: impl FnOnce() -> ToolResult<()>) -> ToolResult<()> {
    // Resolve the pinned directory to its volume GUID so drive-letter aliases
    // cannot retarget the destination. All ancestors remain pinned.
    let mut path = [0u16; 2048];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            target.opened.handle().as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            VOLUME_NAME_GUID,
        )
    } as usize;
    if len == 0 || len >= path.len() {
        return Err(ToolError::Denied);
    }
    let name: Vec<_> = path[..len]
        .iter()
        .copied()
        .chain([b'\\' as u16])
        .chain(target.name.encode_utf16())
        .collect();
    let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = offset + (name.len() + 1) * 2;
    // The native variable-length structure contains a pointer and must be pointer-aligned.
    let mut buffer = vec![
        0usize;
        bytes
            .max(size_of::<FILE_RENAME_INFORMATION>())
            .div_ceil(size_of::<usize>())
    ];
    let data = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    check()?;
    let status = unsafe {
        (*data).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            buffer.as_mut_ptr().cast::<u8>().add(offset).cast(),
            name.len(),
        );
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            data.cast(),
            bytes as u32,
        )
    };
    if status != 0 {
        Ok(())
    } else {
        match unsafe { GetLastError() } {
            80 | 183 => Err(ToolError::Conflict),
            code => Err(ToolError::WindowsStatus(
                "Rename operation failed",
                code as i32,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agent::files::Grants, permissions::Lease};
    use std::fs;

    fn item(operation: &str, path: &str) -> Value {
        json!({"operation":operation, "grant":"target", "path":path,
            "source_grant":null,"source_path":null,"read_grant":null,"text":null})
    }

    fn plan(
        root: &Path,
        rows: Vec<Value>,
        authorize: impl Fn(&str, Capability) -> bool,
    ) -> ToolResult<Plan> {
        let cancel = ToolCancellation::default();
        let grants = Grants::runtime(root.to_owned(), true, &cancel)?;
        Plan::prepare(
            serde_json::from_value(json!({"operations":rows})).unwrap(),
            |id, capability| {
                if !authorize(id, capability) {
                    return Err(ToolError::Denied);
                }
                Ok(Access {
                    files: grants.clone(),
                    lease: Lease::fixture(),
                    routine: false,
                })
            },
            &cancel,
        )
    }

    fn run(plan: Plan) -> Value {
        plan.apply(
            &ToolCancellation::default(),
            &ActionLog::default(),
            |_, _| {},
        )
    }

    #[test]
    fn daily_routine_plan_still_checks_scope_and_deduplicates_an_append() {
        let fixture = fixture();
        let root = fixture.path();
        fs::write(root.join("note.txt"), b"sample").unwrap();
        let mut append = item("append_text", "note.txt");
        append["text"] = json!(" extra");
        append["read_grant"] = json!("read");
        let build = || {
            let mut plan = plan(root, vec![append.clone()], |_, _| true).unwrap();
            assert!(!plan.routine());
            plan.steps[0].0.target.access.routine = true;
            plan.steps[0].0.target.access.lease = Lease::fixture_daily();
            assert!(plan.routine());
            plan
        };
        let cancel = ToolCancellation::default();
        let log = ActionLog::default();
        let first = build().apply(&cancel, &log, |_, _| {});
        assert_eq!(first["operations"][0]["verified_bytes"], 12);
        let second = build().apply(&cancel, &log, |_, _| {});
        assert_eq!(second["operations"][0]["error"], "duplicate_action");
        assert_eq!(fs::read(root.join("note.txt")).unwrap(), b"sample extra");
        let mut scope_mismatch = build();
        let other = fixture.path().join("note.txt");
        scope_mismatch.steps[0]
            .0
            .read
            .as_mut()
            .unwrap()
            .access
            .files = Grants::daily(other, false).unwrap();
        assert!(!scope_mismatch.routine());
        let mut multiple = build();
        multiple.steps.push(build().steps.pop().unwrap());
        assert!(!multiple.routine());
    }

    fn fixture() -> tempfile::TempDir {
        tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap()
    }

    #[test]
    fn permanent_deletion_verifies_tree_and_stops_after_cancel_or_conflict() {
        let fixture = fixture();
        let root = fixture.path();
        fs::create_dir_all(root.join("tree/sub")).unwrap();
        fs::write(root.join("tree/sub/note.txt"), b"fixture").unwrap();
        fs::write(root.join("keep.txt"), b"fixture").unwrap();
        let rows = vec![
            item("delete_permanently", "tree"),
            item("delete_permanently", "keep.txt"),
        ];
        assert!(plan(root, rows.clone(), |_, cap| cap == Capability::FileRecycle).is_err());
        let batch = plan(root, rows.clone(), |_, _| true).unwrap();
        assert_eq!(batch.preview()["operations"][0]["delete_items"], 3);
        assert!(root.join("tree/sub/note.txt").is_file());
        let (stop, signal) = tokio::sync::watch::channel(false);
        let cancel = ToolCancellation::for_task(signal);
        let result = batch.apply(&cancel, &ActionLog::default(), |_, status| {
            if status == "verified" {
                stop.send_replace(true);
            }
        });
        assert_eq!(result["outcome"], "partial", "{result}");
        assert_eq!(result["operations"][0]["verified_removed_items"], 3);
        assert_eq!(result["operations"][0]["recoverable"], false);
        assert_eq!(result["operations"][1]["status"], "failed");
        assert!(!root.join("tree").exists());
        assert!(root.join("keep.txt").exists());
        let before = plan(
            root,
            vec![item("delete_permanently", "keep.txt")],
            |_, _| true,
        )
        .unwrap();
        fs::write(root.join("keep.txt"), b"changed after preview").unwrap();
        assert_eq!(run(before)["outcome"], "failed");
        assert!(root.join("keep.txt").exists());
    }

    #[test]
    fn deletion_rejects_protected_descendants_and_session_routine_never_covers_permanent() {
        let fixture = fixture();
        let root = fixture.path();
        fs::create_dir(root.join("tree")).unwrap();
        fs::write(root.join("tree/.env"), b"synthetic").unwrap();
        assert!(plan(root, vec![item("recycle", "tree")], |_, _| true).is_err());
        fs::write(root.join("a.txt"), b"x").unwrap();
        fs::write(root.join("b.txt"), b"x").unwrap();
        assert!(matches!(
            plan(
                root,
                vec![item("recycle", "a.txt"), item("recycle", "a.txt")],
                |_, _| true
            ),
            Err(ToolError::Conflict)
        ));
        let mut batch = plan(
            root,
            vec![item("recycle", "a.txt"), item("recycle", "b.txt")],
            |_, _| true,
        )
        .unwrap();
        for (step, _) in &mut batch.steps {
            step.target.access.routine = true;
        }
        assert!(batch.batch_authorized());
        batch.steps[0].0.operation = Operation::DeletePermanently;
        assert!(!batch.batch_authorized());
    }

    #[test]
    #[ignore = "moves exactly two owned disposable fixtures to the Windows Recycle Bin"]
    fn owned_file_plan_recycles_file_and_directory() {
        let fixture = fixture();
        let root = fixture.path();
        fs::create_dir(root.join("jarvis-owned-recycle-folder")).unwrap();
        fs::write(
            root.join("jarvis-owned-recycle-folder/fixture.txt"),
            b"owned",
        )
        .unwrap();
        fs::write(root.join("jarvis-owned-recycle-file.txt"), b"owned").unwrap();
        let deletion = plan(
            root,
            vec![
                item("recycle", "jarvis-owned-recycle-file.txt"),
                item("recycle", "jarvis-owned-recycle-folder"),
            ],
            |_, cap| cap == Capability::FileRecycle,
        )
        .unwrap();
        let result = run(deletion);
        assert_eq!(result["outcome"], "verified", "{result}");
        for item in result["operations"].as_array().unwrap() {
            assert_eq!(item["recoverable"], true);
            assert!(!root.join(item["path"].as_str().unwrap()).exists());
        }
    }

    #[test]
    fn file_confirmation_escapes_control_and_direction_characters() {
        assert_eq!(
            confirmation_text("one\n\r\t\"\\\u{202e}"),
            r#" (11 text bytes, preview "one\n\r\t\"\\\u{202e}")"#,
        );
        let exact = "x".repeat(TEXT_PREVIEW_BYTES);
        assert!(!confirmation_text(&exact).contains("[truncated]"));
        let long = confirmation_text(&(exact.clone() + "suffix"));
        assert!(long.contains(&format!("\"{exact}\" [truncated]")));
        assert!(!long.contains("suffix"));
        let unicode = confirmation_text(&("x".repeat(TEXT_PREVIEW_BYTES - 1) + "é"));
        assert!(unicode.ends_with("\" [truncated])"));
        assert!(!unicode.contains(r"\u{"));
    }

    #[test]
    fn file_confirmation_previews_the_immutable_create_and_append_text() {
        let fixture = fixture();
        let root = fixture.path();
        let existing = root.join("existing.txt");
        fs::write(&existing, "original").unwrap();
        let mut create = item("create_file", "new.txt");
        let full_text = "a".repeat(TEXT_PREVIEW_BYTES + 1) + "tail";
        create["text"] = json!(full_text);
        let mut append = item("append_text", "existing.txt");
        append["text"] = json!("\nnext");
        append["read_grant"] = json!("read");
        let plan = plan(root, vec![create, append], |_, _| true).unwrap();
        let summary = plan.approval(&ToolCancellation::default()).unwrap();
        assert!(summary.contains(&plan.id));
        assert!(summary.contains("[truncated]"));
        assert!(summary.contains(r#"preview "\nnext""#));
        assert!(!summary.contains("tail"));
        assert!(!root.join("new.txt").exists());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "original");
        assert!(
            serde_json::from_value::<Apply>(json!({"plan_id":plan.id,"text":"replacement"}))
                .is_err()
        );
        assert_eq!(run(plan)["outcome"], "verified");
        assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), full_text);
        assert_eq!(fs::read_to_string(existing).unwrap(), "original\nnext");
    }

    #[test]
    fn windows_file_plan_creates_only_after_preview_and_rejects_conflicts() {
        let fixture = fixture();
        let root = fixture.path();
        let mut file = item("create_file", "sample.txt");
        file["text"] = json!("fixture");
        let create = plan(
            root,
            vec![item("create_directory", "nested"), file.clone()],
            |_, _| true,
        )
        .unwrap();
        assert!(!root.join("nested").exists());
        assert!(!root.join("sample.txt").exists());
        let result = run(create);
        assert_eq!(result["outcome"], "verified", "{result}");
        assert_eq!(fs::read(root.join("sample.txt")).unwrap(), b"fixture");
        let nested = run(plan(
            root,
            vec![item("create_directory", "nested/sub")],
            |_, _| true,
        )
        .unwrap());
        assert_eq!(nested["outcome"], "verified", "{nested}");
        assert!(matches!(
            plan(root, vec![file], |_, _| true),
            Err(ToolError::Conflict)
        ));
        assert!(matches!(
            plan(
                root,
                vec![item("create_directory", "../outside")],
                |_, _| true
            ),
            Err(ToolError::Denied)
        ));
        assert!(matches!(
            plan(root, vec![item("create_directory", "NUL.txt")], |_, _| true),
            Err(ToolError::Denied)
        ));
    }

    #[test]
    fn windows_file_plan_validates_content_and_separates_grants() {
        let fixture = fixture();
        let root = fixture.path();
        fs::write(root.join("note.txt"), b"before").unwrap();
        let mut append = item("append_text", "note.txt");
        append["text"] = json!(" after");
        append["read_grant"] = json!("content");
        assert!(matches!(
            plan(root, vec![append.clone()], |_, cap| cap
                == Capability::FileModify),
            Err(ToolError::Denied)
        ));
        let change = plan(root, vec![append.clone()], |_, _| true).unwrap();
        let result = run(change);
        assert_eq!(result["outcome"], "verified", "{result}");
        assert_eq!(fs::read(root.join("note.txt")).unwrap(), b"before after");
        let stale = plan(root, vec![append.clone()], |_, _| true).unwrap();
        fs::write(
            root.join("note.txt"),
            b"updated between preview and execution",
        )
        .unwrap();
        let result = run(stale);
        assert_eq!(result["operations"][0]["error"], "stale_target", "{result}");
        assert_eq!(
            fs::read(root.join("note.txt")).unwrap(),
            b"updated between preview and execution"
        );
        fs::write(root.join("note.txt"), [0, 255]).unwrap();
        let result = run(plan(root, vec![append], |_, _| true).unwrap());
        assert_eq!(
            result["operations"][0]["error"], "invalid_arguments",
            "{result}"
        );
        assert_eq!(fs::read(root.join("note.txt")).unwrap(), [0, 255]);
    }

    #[test]
    fn windows_file_plan_copies_moves_and_renames_by_handle() {
        let fixture = fixture();
        let root = fixture.path();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("original.txt"), b"sample").unwrap();
        let mut copy = item("copy_file", "sub/copy.txt");
        copy["source_grant"] = json!("source");
        copy["source_path"] = json!("original.txt");
        copy["read_grant"] = json!("content");
        assert!(matches!(
            plan(root, vec![copy.clone()], |_, cap| cap
                != Capability::FileCopy),
            Err(ToolError::Denied)
        ));
        let result = run(plan(root, vec![copy], |_, _| true).unwrap());
        assert_eq!(result["outcome"], "verified", "{result}");
        assert_eq!(fs::read(root.join("sub/copy.txt")).unwrap(), b"sample");

        let mut move_file = item("move_file", "sub/moved.txt");
        move_file["source_grant"] = json!("source");
        move_file["source_path"] = json!("original.txt");
        let result = run(plan(root, vec![move_file], |_, _| true).unwrap());
        assert_eq!(result["outcome"], "verified", "{result}");
        assert!(!root.join("original.txt").exists());
        let mut rename = item("rename_file", "sub/Moved.txt");
        rename["source_grant"] = json!("source");
        rename["source_path"] = json!("sub/moved.txt");
        let result = run(plan(root, vec![rename], |_, _| true).unwrap());
        assert_eq!(result["outcome"], "verified", "{result}");
        assert_eq!(fs::read(root.join("sub/Moved.txt")).unwrap(), b"sample");
        assert!(
            fs::read_dir(root.join("sub"))
                .unwrap()
                .any(|entry| entry.unwrap().file_name() == "Moved.txt")
        );
    }

    fn checkpoint_copy(root: &Path, bytes: usize) -> Plan {
        fs::write(root.join("original.txt"), vec![0x5a; bytes]).unwrap();
        let mut copy = item("copy_file", "copy.txt");
        copy["source_grant"] = json!("source");
        copy["source_path"] = json!("original.txt");
        copy["read_grant"] = json!("content");
        plan(root, vec![copy], |_, _| true).unwrap()
    }

    #[test]
    fn multi_chunk_copy_keeps_all_grants_and_stops_before_publication() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        let mut last_check: usize = 0;
        for interruption in ["none", "target", "source", "content", "cancel", "emergency"] {
            let fixture = fixture();
            let root = fixture.path();
            let plan = checkpoint_copy(root, 4 * 8192);
            let step = &plan.steps[0].0;
            let revoked = match interruption {
                "target" => Some(step.target.access.lease.clone()),
                "source" => Some(step.source.as_ref().unwrap().access.lease.clone()),
                "content" => Some(step.read.as_ref().unwrap().access.lease.clone()),
                _ => None,
            };
            let mut config = crate::config::Config::default();
            config.automation.directory = Some(root.join("automation"));
            let checks = Arc::new(AtomicUsize::new(0));
            let (signal, receiver) = tokio::sync::watch::channel(false);
            let mut cancel = ToolCancellation::for_task(receiver);
            cancel.goal = Some(crate::automation::Run::copy_fixture(&config, {
                let config = config.clone();
                let checks = checks.clone();
                move || {
                    let check = checks.fetch_add(1, Relaxed) + 1;
                    if interruption == "cancel" && check == last_check.saturating_sub(2) {
                        signal.send_replace(true);
                    }
                    if check == last_check {
                        if let Some(lease) = &revoked {
                            lease.revoke();
                        } else if interruption == "emergency" {
                            crate::automation::stop(&config).unwrap();
                        }
                    }
                }
            }));
            let result = plan.apply(&cancel, &ActionLog::default(), |_, _| {});
            if interruption == "none" {
                assert_eq!(result["outcome"], "verified", "{result}");
                assert_eq!(
                    fs::read(root.join("copy.txt")).unwrap(),
                    vec![0x5a; 4 * 8192]
                );
                last_check = checks.load(Relaxed);
                assert!(last_check >= 8);
            } else {
                let error = if matches!(interruption, "cancel" | "emergency") {
                    "cancelled"
                } else {
                    "permission_revoked"
                };
                assert_eq!(result["operations"][0]["error"], error, "{result}");
                assert!(!root.join("copy.txt").exists());
            }
            assert_eq!(
                fs::read(root.join("original.txt")).unwrap(),
                vec![0x5a; 4 * 8192]
            );
            assert!(fs::read_dir(root).unwrap().all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".jarvis-stage-")
            }));
        }
    }

    #[test]
    #[ignore = "synthetic 1 MiB native copy with a durable goal checkpoint"]
    fn synthetic_checkpoint_copy_benchmark() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        for _ in 0..5 {
            let fixture = fixture();
            let plan = checkpoint_copy(fixture.path(), MAX_COPY);
            let mut config = crate::config::Config::default();
            config.automation.directory = Some(fixture.path().join("automation"));
            let reads = Arc::new(AtomicUsize::new(0));
            let count = reads.clone();
            let mut cancel = ToolCancellation::default();
            cancel.goal = Some(crate::automation::Run::copy_fixture(&config, move || {
                count.fetch_add(1, Relaxed);
            }));
            let start = Instant::now();
            let result = plan.apply(&cancel, &ActionLog::default(), |_, _| {});
            let elapsed = start.elapsed();
            assert_eq!(result["outcome"], "verified", "{result}");
            assert_eq!(
                fs::read(fixture.path().join("copy.txt")).unwrap(),
                vec![0x5a; MAX_COPY]
            );
            println!(
                "1 MiB copy: {elapsed:?}, {} checkpoint reads",
                reads.load(Relaxed)
            );
        }
    }

    #[test]
    fn windows_file_plan_stops_at_revocation_conflict_and_parent_replacement() {
        let fixture = fixture();
        let root = fixture.path();
        let batch = plan(
            root,
            vec![
                item("create_directory", "first"),
                item("create_directory", "second"),
            ],
            |_, _| true,
        )
        .unwrap();
        let lease = batch.steps[1].0.target.access.lease.clone();
        let result = batch.apply(
            &ToolCancellation::default(),
            &ActionLog::default(),
            |_, status| {
                if status == "verified" {
                    lease.revoke();
                }
            },
        );
        assert_eq!(result["outcome"], "partial", "{result}");
        assert_eq!(result["operations"][1]["error"], "permission_revoked");
        assert!(!root.join("second").exists());
        let batch = plan(
            root,
            vec![
                item("create_directory", "conflict"),
                item("create_directory", "after"),
            ],
            |_, _| true,
        )
        .unwrap();
        fs::write(root.join("conflict"), b"original").unwrap();
        let result = run(batch);
        assert_eq!(result["operations"][0]["error"], "destination_conflict");
        assert_eq!(result["operations"][1]["status"], "not_attempted");
        assert_eq!(fs::read(root.join("conflict")).unwrap(), b"original");

        fs::create_dir(root.join("parent")).unwrap();
        let action = plan(
            root,
            vec![item("create_directory", "parent/child")],
            |_, _| true,
        )
        .unwrap();
        fs::rename(root.join("parent"), root.join("saved")).unwrap();
        fs::create_dir(root.join("parent")).unwrap();
        let result = run(action);
        assert_eq!(result["operations"][0]["error"], "stale_target");
        assert!(!root.join("parent/child").exists());
    }

    #[test]
    fn windows_file_plan_discards_only_its_unpublished_stage() {
        let fixture = fixture();
        let root = fixture.path();
        let cancel = ToolCancellation::default();
        let grants = Grants::runtime(root.to_owned(), true, &cancel).unwrap();
        let target = Parent {
            opened: grants.resolve("scope", ".", false, &cancel).unwrap(),
            name: "sample.txt".into(),
        };
        let mut stage = open_relative(
            &target.opened,
            ".jarvis-stage-fixture",
            true,
            false,
            true,
            FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | DELETE,
            0,
        )
        .unwrap();
        stage.write_all(b"incomplete").unwrap();
        assert!(!discard_stage(&stage, "sample.txt"));
        assert!(discard_stage(&stage, ".jarvis-stage-fixture"));
        drop(stage);
        assert!(!root.join(".jarvis-stage-fixture").exists());
        assert!(!root.join("sample.txt").exists());
    }

    #[test]
    #[ignore = "requires permission to create a real Windows directory symlink"]
    fn windows_file_plan_rejects_symlink_parent_and_leaves_target_untouched() {
        let fixture = fixture();
        let root = fixture.path();
        fs::create_dir(root.join("scope")).unwrap();
        fs::create_dir(root.join("outside")).unwrap();
        std::os::windows::fs::symlink_dir(root.join("outside"), root.join("scope/link")).unwrap();
        assert!(
            plan(
                &root.join("scope"),
                vec![item("create_directory", "link/escaped")],
                |_, _| true
            )
            .is_err()
        );
        assert!(!root.join("outside/escaped").exists());
    }
}
