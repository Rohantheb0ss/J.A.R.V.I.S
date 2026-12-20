//! Snapshot approved trees before either native deletion path.
use super::*;
use crate::agent::windows::apps::{Apartment, ComObject, Unknown};
use std::{
    ffi::{OsString, c_void},
    fs::{self, OpenOptions},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
    },
    path::PathBuf,
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FILE_SHARE_WRITE,
        },
        System::Com::CoTaskMemFree,
        UI::Shell::{
            BHID_Transfer, FOLDERID_RecycleBinFolder, SHCreateItemFromParsingName,
            SHGetKnownFolderItem, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
    core::{GUID, HRESULT, PWSTR},
};

const MAX_TREE: usize = 2048;
const MAX_DEPTH: usize = 24;

#[derive(PartialEq, Eq)]
pub(super) struct Node {
    name: String,
    metadata: Snapshot,
    children: Vec<Self>,
}

impl Node {
    pub(super) fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }
}

#[derive(Default)]
pub(super) struct Report {
    pub(super) removed: usize,
    pub(super) error: Option<ToolError>,
    uncertain: bool,
    pub(super) examples: Vec<PathBuf>,
}

fn check_protected(path: &Path, file: &File) -> ToolResult<()> {
    files::validate_name(
        path.file_name()
            .and_then(|n| n.to_str())
            .ok_or(ToolError::Denied)?,
    )?;
    let normalized = files::normalized_path(file)?;
    let canonical = files::comparison_path(&normalized);
    let executable = std::env::current_exe().map_err(|_| ToolError::Denied)?;
    let leaf = path.file_name().unwrap().to_string_lossy().to_lowercase();
    if [
        "jarvis.exe",
        "config.toml",
        "session.lock",
        "daily.pending",
        "credentials.json",
    ]
    .contains(&leaf.as_str())
        || normalized.components().any(|c| {
            matches!(
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "program files"
                    | "program files (x86)"
                    | "recovery"
                    | "startup"
                    | ".agents"
                    | "browserprofiles"
            )
        })
        || files::comparison_path(&executable).starts_with(&canonical)
        || dirs::home_dir()
            .is_some_and(|home| files::comparison_path(&home).starts_with(&canonical))
        || std::env::current_dir()
            .is_ok_and(|dir| files::comparison_path(&dir).starts_with(&canonical))
        || file
            .metadata()
            .map_err(|_| ToolError::Io)?
            .file_attributes()
            & FILE_ATTRIBUTE_SYSTEM
            != 0
    {
        return Err(ToolError::Denied);
    }
    Ok(())
}

fn child(parent: &File, name: &str, access: u32, share: u32) -> ToolResult<File> {
    files::validate_name(name)?;
    open_relative_handle(parent, name, false, false, false, access, share).map_err(native_error)
}

pub(super) fn snapshot(
    parent: &Parent,
    expected: Snapshot,
    check: impl Fn() -> ToolResult<()>,
) -> ToolResult<Node> {
    let mut remaining = MAX_TREE;
    let node = collect(
        parent.opened.handle(),
        &parent.opened.path,
        &parent.name,
        0,
        &mut remaining,
        &check,
    )?;
    if node.metadata != expected {
        return Err(ToolError::StaleFileTarget);
    }
    Ok(node)
}

fn collect(
    parent: &File,
    parent_path: &Path,
    name: &str,
    depth: usize,
    remaining: &mut usize,
    check: &impl Fn() -> ToolResult<()>,
) -> ToolResult<Node> {
    check()?;
    if *remaining == 0 || depth > MAX_DEPTH {
        return Err(ToolError::Limit(
            "A selected deletion tree exceeds 2048 items or 24 levels.",
        ));
    }
    *remaining -= 1;
    let path = parent_path.join(name);
    let file = child(parent, name, FILE_READ_ATTRIBUTES, FILE_SHARE_READ)?;
    let metadata = Snapshot::read(&file)?;
    check_protected(&path, &file)?;
    let mut children = Vec::new();
    if metadata.directory {
        for entry in fs::read_dir(&path).map_err(|_| ToolError::Io)? {
            let name = entry
                .map_err(|_| ToolError::Io)?
                .file_name()
                .into_string()
                .map_err(|_| ToolError::Denied)?;
            children.push(collect(&file, &path, &name, depth + 1, remaining, check)?);
        }
        children.sort_by(|a, b| a.name.cmp(&b.name));
    }
    if Snapshot::read(&file)? != metadata {
        return Err(ToolError::StaleFileTarget);
    }
    Ok(Node {
        name: name.into(),
        metadata,
        children,
    })
}

pub(super) fn apply(
    parent: &Parent,
    tree: &Node,
    recycle: bool,
    check: impl Fn() -> ToolResult<()>,
    report: &mut Report,
) -> ToolResult<&'static str> {
    let result = if recycle {
        recycle_item(parent, tree, &check, report)
    } else {
        erase(
            parent.opened.handle(),
            &parent.opened.path,
            tree,
            &check,
            report,
        )
    };
    match result {
        Ok(()) => Ok("verified"),
        Err(error) if report.removed != 0 || report.uncertain => {
            report.error = Some(error);
            Ok(if report.removed != 0 {
                "partial"
            } else {
                "unknown"
            })
        }
        Err(error) => Err(error),
    }
}

fn absent(parent: &File, name: &str) -> bool {
    matches!(
        open_relative_handle(
            parent,
            name,
            false,
            false,
            false,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ
        ),
        Err(NOT_FOUND)
    )
}

fn erase(
    parent: &File,
    parent_path: &Path,
    tree: &Node,
    check: &impl Fn() -> ToolResult<()>,
    report: &mut Report,
) -> ToolResult<()> {
    check()?;
    let file = child(
        parent,
        &tree.name,
        DELETE | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ,
    )?;
    let path = parent_path.join(&tree.name);
    check_protected(&path, &file)?;
    if Snapshot::read(&file)? != tree.metadata {
        return Err(ToolError::StaleFileTarget);
    }
    for entry in &tree.children {
        erase(&file, &path, entry, check, report)?;
    }
    check()?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // The kernel refuses a nonempty directory. A new child is never enumerated for deletion.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(ToolError::WindowsStatus(
            "Permanent deletion failed",
            unsafe { GetLastError() } as i32,
        ));
    }
    report.uncertain = true;
    drop(file);
    if !absent(parent, &tree.name) {
        return Err(ToolError::Io);
    }
    report.removed += 1;
    if report.examples.len() < 8 && path.to_string_lossy().len() < 512 {
        report.examples.push(path);
    }
    report.uncertain = false;
    Ok(())
}

const SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const TRANSFER_SOURCE: GUID = GUID::from_u128(0x00adb003_bde9_45c6_8e29_d09f9353e108);

#[repr(C)]
struct ShellItem {
    unknown: Unknown,
    bind: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    parent: usize,
    display_name: unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
struct TransferSource {
    unknown: Unknown,
    preceding_methods: [usize; 5],
    recycle: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        i32,
        *mut *mut c_void,
    ) -> HRESULT,
}

fn shell_item(path: &Path) -> ToolResult<ComObject<ShellItem>> {
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut object = null_mut();
    let hr =
        unsafe { SHCreateItemFromParsingName(path.as_ptr(), null_mut(), &SHELL_ITEM, &mut object) };
    ComObject::from_out(hr, object).ok_or(ToolError::WindowsStatus(
        "Could not bind the selected Shell item",
        hr,
    ))
}

fn recycled_identity(item: &ComObject<ShellItem>) -> Option<(u32, u64)> {
    let mut raw = null_mut();
    let hr = unsafe { (item.table().display_name)(item.raw(), SIGDN_FILESYSPATH, &mut raw) };
    if hr < 0 || raw.is_null() {
        return None;
    }
    let len = (0..2048).find(|&index| unsafe { *raw.add(index) } == 0);
    let path = len.map(|len| {
        PathBuf::from(OsString::from_wide(unsafe {
            std::slice::from_raw_parts(raw, len)
        }))
    });
    unsafe { CoTaskMemFree(raw.cast()) };
    let path = path?;
    if !path
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
    {
        return None;
    }
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    files::identity(&file).ok()
}

fn recycle_item(
    parent: &Parent,
    tree: &Node,
    check: &impl Fn() -> ToolResult<()>,
    report: &mut Report,
) -> ToolResult<()> {
    let _apartment = Apartment::start().ok_or(ToolError::Unsupported(
        "Windows Shell recycling is unavailable.",
    ))?;
    let directory = shell_item(&parent.opened.path)?;
    let source = shell_item(&parent.opened.path.join(&tree.name))?;
    let mut object = null_mut();
    let hr = unsafe {
        (directory.table().bind)(
            directory.raw(),
            null_mut(),
            &BHID_Transfer,
            &TRANSFER_SOURCE,
            &mut object,
        )
    };
    let transfer: ComObject<TransferSource> = ComObject::from_out(hr, object).ok_or(
        ToolError::WindowsStatus("Could not open the Shell recycle handler", hr),
    )?;
    let mut object = null_mut();
    let hr = unsafe {
        SHGetKnownFolderItem(
            &FOLDERID_RecycleBinFolder,
            0,
            null_mut(),
            &SHELL_ITEM,
            &mut object,
        )
    };
    let bin: ComObject<ShellItem> = ComObject::from_out(hr, object)
        .ok_or(ToolError::WindowsStatus("Recycle Bin unavailable", hr))?;
    // Keep the parent chain pinned. The Shell needs delete sharing on the item.
    let before = child(
        parent.opened.handle(),
        &tree.name,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_DELETE,
    )?;
    if Snapshot::read(&before)? != tree.metadata {
        return Err(ToolError::StaleFileTarget);
    }
    if tree.metadata.directory && snapshot(parent, tree.metadata, check)? != *tree {
        return Err(ToolError::StaleFileTarget);
    }
    check()?;
    report.uncertain = true;
    let mut result = null_mut();
    let hr = unsafe {
        (transfer.table().recycle)(
            transfer.raw(),
            source.raw(),
            bin.raw(),
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
            &mut result,
        )
    };
    let recycled: Option<ComObject<ShellItem>> = ComObject::from_out(hr, result);
    drop(before);
    if recycled.as_ref().and_then(recycled_identity) == Some(tree.metadata.identity)
        && absent(parent.opened.handle(), &tree.name)
    {
        report.removed = tree.count();
        report.uncertain = false;
        Ok(())
    } else {
        Err(ToolError::WindowsStatus(
            "Recycle Bin placement could not be verified",
            hr,
        ))
    }
}
