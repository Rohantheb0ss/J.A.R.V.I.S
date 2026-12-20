use super::{Apartment, Application, ComObject, Unknown, is_app_identifier, shell_apps};
use crate::agent::{
    tools::{ToolCancellation, ToolError, ToolResult},
    windows::{
        Handle,
        control::{ActionLog, DesktopGrant, next_id, outcome},
        desktop::actions::limited_token,
        processes,
    },
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::c_void,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HWND, LPARAM, PROPERTYKEY,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, GetDriveTypeW,
            GetFileInformationByHandle,
        },
        Storage::Packaging::Appx::GetApplicationUserModelId,
        System::{
            Com::StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToString},
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Registry::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
                RRF_SUBKEY_WOW6464KEY, RegGetValueW,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                CreateProcessW, GetCurrentProcess, GetExitCodeProcess, PROCESS_INFORMATION,
                STARTUPINFOW,
            },
            WindowsProgramming::DRIVE_FIXED,
        },
        UI::{
            Shell::{ApplicationActivationManager, PropertiesSystem::SHGetPropertyStoreForWindow},
            WindowsAndMessaging::{EnumChildWindows, GetWindowThreadProcessId, IsWindowVisible},
        },
    },
    core::{GUID, HRESULT},
};

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Win32 {
        alias: String,
        path: PathBuf,
        identity: FileIdentity,
    },
    Packaged(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileIdentity(u32, u32, u32, u64);

#[derive(Default)]
pub(in crate::agent) struct Catalog {
    entries: Mutex<HashMap<String, (String, Target)>>,
}

impl Catalog {
    pub(super) fn remember(&self, app: &Application, cancel: &ToolCancellation) -> Option<String> {
        let id = app.id.as_deref()?;
        let target = match app.source {
            "apps_folder" if packaged_id(id) => Target::Packaged(id.into()),
            "app_paths" => {
                let executable = resolve_win32(id, cancel).ok()?;
                Target::Win32 {
                    alias: id.into(),
                    path: executable.path,
                    identity: executable.identity,
                }
            }
            _ => return None,
        };
        let mut entries = self.entries.lock().ok()?;
        if let Some((id, _)) = entries
            .iter()
            .find(|(_, (_, existing))| *existing == target)
        {
            return Some(id.clone());
        }
        if entries.len() >= 64 {
            return None;
        }
        let id = format!("application-{}", next_id());
        entries.insert(id.clone(), (app.name.clone(), target));
        Some(id)
    }
}

fn packaged_id(value: &str) -> bool {
    is_app_identifier(value)
        && value.split_once('!').is_some_and(|(family, app)| {
            !app.is_empty()
                && !app.contains('!')
                && family.split_once('_').is_some_and(|(name, publisher)| {
                    !name.is_empty()
                        && publisher.len() == 13
                        && publisher.bytes().all(|b| b.is_ascii_alphanumeric())
                })
        })
}

fn exe_alias(name: &str) -> bool {
    is_app_identifier(name) && name.to_ascii_lowercase().ends_with(".exe") && !name.contains('!')
}

struct PinnedExecutable {
    path: PathBuf,
    identity: FileIdentity,
    _file: File,
    _ancestors: Vec<File>,
}

fn resolve_win32(alias: &str, cancel: &ToolCancellation) -> ToolResult<PinnedExecutable> {
    if !exe_alias(alias) {
        return Err(ToolError::StaleTarget);
    }
    let subkey: Vec<u16> =
        format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{alias}")
            .encode_utf16()
            .chain([0])
            .collect();
    let mut target = None::<PinnedExecutable>;
    for (hive, flags) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6464KEY),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6432KEY),
    ] {
        cancel.check()?;
        let mut path = [0u16; 1024];
        let mut bytes = size_of::<[u16; 1024]>() as u32;
        let status = unsafe {
            RegGetValueW(
                hive,
                subkey.as_ptr(),
                null(),
                RRF_RT_REG_SZ | flags,
                null_mut(),
                path.as_mut_ptr().cast(),
                &mut bytes,
            )
        } as u32;
        if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            continue;
        }
        if status != ERROR_SUCCESS {
            return Err(ToolError::StaleTarget);
        }
        let len = path
            .iter()
            .position(|&b| b == 0)
            .ok_or(ToolError::StaleTarget)?;
        let value = String::from_utf16(&path[..len]).map_err(|_| ToolError::StaleTarget)?;
        let executable = pin_executable(Path::new(&value), cancel)?;
        if let Some(existing) = &target {
            if existing.path != executable.path || existing.identity != executable.identity {
                return Err(ToolError::Invalid(
                    "The registered executable has conflicting App Paths targets.",
                ));
            }
        } else {
            target = Some(executable);
        }
    }
    target.ok_or(ToolError::StaleTarget)
}

fn pin_executable(path: &Path, cancel: &ToolCancellation) -> ToolResult<PinnedExecutable> {
    if !local_executable(path) {
        return Err(ToolError::StaleTarget);
    }
    let mut parents = path.ancestors().skip(1).collect::<Vec<_>>();
    if parents.len() > 32 {
        return Err(ToolError::StaleTarget);
    }
    parents.reverse();
    let mut ancestors = Vec::new();
    for parent in parents {
        // The prefix by itself (e.g. C:) is not a rooted directory.
        if !parent.has_root() {
            continue;
        }
        cancel.check()?;
        let handle = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(parent)
            .map_err(|_| ToolError::StaleTarget)?;
        let metadata = handle.metadata().map_err(|_| ToolError::StaleTarget)?;
        if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(ToolError::StaleTarget);
        }
        ancestors.push(handle);
    }
    cancel.check()?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| ToolError::StaleTarget)?;
    let metadata = file.metadata().map_err(|_| ToolError::StaleTarget)?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(ToolError::StaleTarget);
    }
    let identity = fingerprint(&mut file)?;
    let path = path.canonicalize().map_err(|_| ToolError::StaleTarget)?;
    if !local_executable(&path) {
        return Err(ToolError::StaleTarget);
    }
    Ok(PinnedExecutable {
        path,
        identity,
        _file: file,
        _ancestors: ancestors,
    })
}

fn local_executable(path: &Path) -> bool {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return false;
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
        _ => return false,
    };
    if components.next() != Some(Component::RootDir) {
        return false;
    }
    let root = [u16::from(drive), b':' as u16, b'\\' as u16, 0];
    (unsafe { GetDriveTypeW(root.as_ptr()) }) == DRIVE_FIXED
        && components.all(|c| match c {
            Component::Normal(part) => part
                .to_str()
                .is_some_and(|s| !s.contains([':', '"']) && !s.chars().any(char::is_control)),
            _ => false,
        })
        && path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
}

fn fingerprint(file: &mut File) -> ToolResult<FileIdentity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || !is_gui_pe(file).unwrap_or(false)
    {
        return Err(ToolError::Unsupported(
            "The registration does not resolve to a supported local Windows GUI executable.",
        ));
    }
    Ok(FileIdentity(
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        super::super::ticks(info.ftLastWriteTime),
    ))
}

fn is_gui_pe(file: &mut (impl Read + Seek)) -> std::io::Result<bool> {
    let mut header = [0u8; 64];
    file.read_exact(&mut header)?;
    let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
    if &header[..2] != b"MZ" || !(64..=1024 * 1024).contains(&offset) {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(u64::from(offset)))?;
    let mut pe = [0u8; 94];
    file.read_exact(&mut pe)?;
    let size = u16::from_le_bytes([pe[20], pe[21]]);
    let flags = u16::from_le_bytes([pe[22], pe[23]]);
    let magic = u16::from_le_bytes([pe[24], pe[25]]);
    Ok(&pe[..4] == b"PE\0\0"
        && size >= 70
        && flags & 0x0002 != 0
        && flags & 0x2000 == 0
        && matches!(magic, 0x10b | 0x20b)
        && pe[92..94] == [2, 0])
}

fn registered_package(name: &str, id: &str, cancel: &ToolCancellation) -> ToolResult<()> {
    let mut matches = Vec::new();
    shell_apps(&name.to_lowercase(), &mut matches, cancel)?;
    if matches
        .iter()
        .any(|app| app.name == name && app.id.as_deref() == Some(id))
    {
        Ok(())
    } else {
        Err(ToolError::StaleTarget)
    }
}

pub(in crate::agent) fn launch(
    catalog: &Catalog,
    id: &str,
    grant: &DesktopGrant,
    log: &ActionLog,
    cancel: &ToolCancellation,
) -> ToolResult<Value> {
    const ACTION: &str = "launch_application";
    let (name, target) = catalog
        .entries
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or(ToolError::StaleTarget)?;
    if !limited_token(unsafe { GetCurrentProcess() }) {
        return Err(ToolError::Unsupported(
            "Application launching requires a non-elevated J.A.R.V.I.S. session.",
        ));
    }
    let request = json!({"application_id":id,"application":name});
    let description = match &target {
        Target::Win32 { path, .. } => {
            if existing_process(path, cancel)?.is_some() {
                return Ok(
                    json!({"action":ACTION,"validated_request":request,"permission":"granted",
                    "attempted":false,"outcome":"already_running","observed":{"matching_process":true}}),
                );
            }
            path.display().to_string()
        }
        Target::Packaged(id) => id.clone(),
    };
    log.admit(
        "launch_confirmation",
        &json!({"target":description}),
        cancel,
    )?;
    grant.confirm(format!("Open {name} from {description}"), cancel)?;
    let _apartment = if matches!(target, Target::Packaged(_)) {
        Some(Apartment::start().ok_or(ToolError::WindowsApi(
            "Could not initialize Windows app activation.",
        ))?)
    } else {
        None
    };
    let (pid, process, api_code) = match &target {
        Target::Win32 {
            alias,
            path,
            identity,
        } => {
            let pinned = resolve_win32(alias, cancel)?;
            if &pinned.path != path || &pinned.identity != identity {
                return Err(ToolError::StaleTarget);
            }
            if existing_process(path, cancel)?.is_some() {
                return Ok(
                    json!({"action":ACTION,"validated_request":request,"permission":"granted",
                    "attempted":false,"outcome":"already_running","observed":{"matching_process":true}}),
                );
            }
            log.admit(ACTION, &json!({"path":pinned.path}), cancel)?;
            start_win32(&pinned.path)
        }
        Target::Packaged(app_id) => {
            registered_package(&name, app_id, cancel)?;
            let activation = Activator::open()?;
            let app: Vec<u16> = app_id.encode_utf16().chain([0]).collect();
            log.admit(ACTION, &json!({"packaged_identity":app_id}), cancel)?;
            let (pid, code) = activation.launch(&app);
            (pid, processes::open(pid), code)
        }
    };
    let accepted = api_code == 0;
    let (status, evidence) = if accepted {
        let aumid = match &target {
            Target::Packaged(id) => Some(id.as_str()),
            _ => None,
        };
        wait_for_window(cancel, Duration::from_millis(2400), || {
            let mut exit = 0;
            let process_verified = process.as_ref().is_some_and(|handle| {
                (unsafe { GetExitCodeProcess(handle.raw(), &mut exit) }) != 0 && exit == 259
            });
            let foreground = super::super::desktop::find_visible_window(cancel, |hwnd, owner| {
                (process_verified && owner == pid)
                    || aumid.is_some_and(|id| {
                        packaged_window(hwnd, owner, id, process_verified.then_some(pid))
                    })
            })
            .ok()
            .flatten();
            LaunchEvidence {
                process: process_verified,
                foreground,
            }
        })
    } else {
        ("failed", LaunchEvidence::default())
    };
    log.record(ACTION, status);
    Ok(outcome(
        ACTION,
        request,
        accepted,
        status,
        json!({"process_id":(pid>0).then_some(pid),"activation_accepted":accepted,
            "process_verified":evidence.process,"visible_window":evidence.foreground.is_some(),
            "foreground_verified":evidence.foreground == Some(true),"api_code":api_code}),
    ))
}

#[derive(Default)]
struct LaunchEvidence {
    process: bool,
    foreground: Option<bool>,
}

fn wait_for_window(
    cancel: &ToolCancellation,
    budget: Duration,
    mut observe: impl FnMut() -> LaunchEvidence,
) -> (&'static str, LaunchEvidence) {
    let deadline = Instant::now() + budget;
    let mut evidence = LaunchEvidence::default();
    loop {
        if cancel.check().is_err() {
            return ("cancelled_unknown", evidence);
        }
        evidence = observe();
        if evidence.foreground.is_some() {
            return ("verified", evidence);
        }
        if Instant::now() >= deadline {
            return (
                if evidence.process {
                    "partial"
                } else {
                    "unverified"
                },
                evidence,
            );
        }
        std::thread::sleep(
            Duration::from_millis(60).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

#[repr(C)]
struct WindowProperties {
    unknown: Unknown,
    count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    key: unsafe extern "system" fn(*mut c_void, u32, *mut PROPERTYKEY) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT,
}

fn packaged_window(hwnd: HWND, owner: u32, expected: &str, activation_pid: Option<u32>) -> bool {
    if process_app_id(owner, expected) {
        return true;
    }
    const STORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
    const APP_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    let mut raw = null_mut();
    let status = unsafe { SHGetPropertyStoreForWindow(hwnd, &STORE, &mut raw) };
    if let Some(store) = ComObject::<WindowProperties>::from_out(status, raw) {
        let mut property = PROPVARIANT::default();
        let mut buffer = [0; 256];
        let status = unsafe { (store.table().get)(store.raw(), &APP_ID, &mut property) };
        let parsed = status >= 0
            && unsafe { PropVariantToString(&property, buffer.as_mut_ptr(), buffer.len() as u32) }
                >= 0
            && matches_aumid(&buffer, expected);
        unsafe { PropVariantClear(&mut property) };
        if parsed {
            return true;
        }
    }
    let mut scan = Hosted {
        expected,
        activation_pid,
        scanned: 0,
        matched: false,
    };
    unsafe {
        EnumChildWindows(
            hwnd,
            Some(child_match),
            std::ptr::from_mut(&mut scan) as LPARAM,
        )
    };
    scan.matched
}

struct Hosted<'a> {
    expected: &'a str,
    activation_pid: Option<u32>,
    scanned: u32,
    matched: bool,
}

unsafe extern "system" fn child_match(hwnd: HWND, input: LPARAM) -> i32 {
    // EnumChildWindows calls synchronously with this stack-owned context.
    let scan = unsafe { &mut *(input as *mut Hosted<'_>) };
    scan.scanned += 1;
    if scan.scanned > 64 {
        return 0;
    }
    if unsafe { IsWindowVisible(hwnd) } != 0 {
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != 0 {
            scan.matched = scan.activation_pid == Some(pid) || process_app_id(pid, scan.expected);
        }
    }
    i32::from(!scan.matched)
}

fn process_app_id(pid: u32, expected: &str) -> bool {
    process_aumid(pid).is_some_and(|id| id.eq_ignore_ascii_case(expected))
}

pub(in crate::agent) fn process_aumid(pid: u32) -> Option<String> {
    let process = processes::open(pid)?;
    let mut buffer = [0; 256];
    let mut length = buffer.len() as u32;
    if unsafe { GetApplicationUserModelId(process.raw(), &mut length, buffer.as_mut_ptr()) }
        != ERROR_SUCCESS
    {
        return None;
    }
    let end = buffer.iter().position(|unit| *unit == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&buffer[..end]))
}

fn matches_aumid(buffer: &[u16], expected: &str) -> bool {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end]).eq_ignore_ascii_case(expected)
}

fn start_win32(path: &Path) -> (u32, Option<Handle>, i64) {
    let executable: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let directory: Vec<u16> = path
        .parent()
        .unwrap_or(path)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessW(
            executable.as_ptr(),
            null_mut(),
            null(),
            null(),
            0,
            0,
            null(),
            directory.as_ptr(),
            &startup,
            &mut process,
        )
    };
    if ok == 0 {
        let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
        return (0, None, i64::from(error));
    }
    drop(Handle::from_raw(process.hThread));
    (process.dwProcessId, Handle::from_raw(process.hProcess), 0)
}

fn existing_process(path: &Path, cancel: &ToolCancellation) -> ToolResult<Option<u32>> {
    let snapshot = Handle::from_raw(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
        .ok_or(ToolError::WindowsApi(
            "Could not check for an existing instance.",
        ))?;
    let mut item = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut current_session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut current_session) } == 0 {
        return Err(ToolError::WindowsApi(
            "Could not identify the current Windows session.",
        ));
    }
    if unsafe { Process32FirstW(snapshot.raw(), &mut item) } == 0 {
        return Err(ToolError::WindowsApi(
            "Could not read the Windows process snapshot.",
        ));
    }
    let expected = path.to_string_lossy().to_lowercase();
    for _ in 0..4096 {
        cancel.check()?;
        let mut session = 0;
        let same_session = unsafe { ProcessIdToSessionId(item.th32ProcessID, &mut session) } != 0
            && session == current_session;
        if same_session
            && let Some(process) = processes::open(item.th32ProcessID)
            && let Some(image) = processes::image_path(&process)
            && image.to_lowercase().trim_start_matches(r"\\?\")
                == expected.trim_start_matches(r"\\?\")
            && super::super::desktop::visible_process(item.th32ProcessID, cancel)?
        {
            return Ok(Some(item.th32ProcessID));
        }
        if unsafe { Process32NextW(snapshot.raw(), &mut item) } == 0 {
            return Ok(None);
        }
    }
    Err(ToolError::Limit(
        "The process snapshot was too large to check for an existing instance.",
    ))
}

const IID_ACTIVATION_MANAGER: GUID = GUID::from_u128(0x2e941141_7f97_4756_ba1d_9decde894a3d);

#[repr(C)]
struct Activator {
    unknown: Unknown,
    activate:
        unsafe extern "system" fn(*mut c_void, *const u16, *const u16, i32, *mut u32) -> HRESULT,
}

impl Activator {
    fn open() -> ToolResult<ComObject<Self>> {
        let mut object = null_mut();
        let status = unsafe {
            CoCreateInstance(
                &ApplicationActivationManager,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ACTIVATION_MANAGER,
                &mut object,
            )
        };
        ComObject::from_out(status, object).ok_or(ToolError::WindowsStatus(
            "Could not open the Windows application activation manager",
            status,
        ))
    }
}

impl ComObject<Activator> {
    fn launch(&self, id: &[u16]) -> (u32, i64) {
        let mut pid = 0;
        let code = unsafe { (self.table().activate)(self.raw(), id.as_ptr(), null(), 0, &mut pid) };
        (pid, if code >= 0 { 0 } else { i64::from(code) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_readback_waits_for_delayed_window_and_reports_process_only_as_partial() {
        let cancel = ToolCancellation::default();
        let mut polls = 0;
        let (status, evidence) = wait_for_window(&cancel, Duration::from_secs(1), || {
            polls += 1;
            LaunchEvidence {
                process: true,
                foreground: (polls == 2).then_some(false),
            }
        });
        assert_eq!(status, "verified");
        assert_eq!(evidence.foreground, Some(false));
        let (status, _) = wait_for_window(&cancel, Duration::ZERO, || LaunchEvidence {
            process: true,
            foreground: None,
        });
        assert_eq!(status, "partial");
        let id = "Example.Package_abc!App";
        assert!(matches_aumid(
            &id.to_uppercase()
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>(),
            id
        ));
        assert!(!matches_aumid(
            &"Example.Package_abc!Other"
                .encode_utf16()
                .collect::<Vec<_>>(),
            id
        ));
    }

    #[test]
    fn activation_selectors_reject_command_lines_paths_and_unregistered_ids() {
        assert!(packaged_id("Fixture.Package_abcdefghijklm!App"));
        assert!(!packaged_id("fixture.exe"));
        assert!(!packaged_id("Fixture.Package_abcdefghijklm!App --args"));
        assert!(exe_alias("fixture.exe"));
        assert!(!exe_alias("..\\fixture.exe"));
        assert!(!exe_alias("fixture.exe C:\\other.exe"));
        assert!(
            Catalog::default()
                .entries
                .lock()
                .unwrap()
                .get("application-1")
                .is_none()
        );
    }

    #[test]
    fn process_launch_only_accepts_valid_gui_executable_headers() {
        fn image(subsystem: u8, flags: u8) -> std::io::Cursor<Vec<u8>> {
            let mut bytes = vec![0; 158];
            bytes[..2].copy_from_slice(b"MZ");
            bytes[60] = 64;
            bytes[64..68].copy_from_slice(b"PE\0\0");
            bytes[84] = 70;
            bytes[86] = 2;
            bytes[87] = flags;
            bytes[88..90].copy_from_slice(&[0x0b, 0x02]);
            bytes[156] = subsystem;
            std::io::Cursor::new(bytes)
        }
        assert!(is_gui_pe(&mut image(2, 0)).unwrap());
        assert!(!is_gui_pe(&mut image(3, 0)).unwrap());
        assert!(!is_gui_pe(&mut image(2, 0x20)).unwrap());
    }

    #[test]
    #[ignore = "builds and starts a disposable Rust GUI-subsystem executable with no visible window"]
    fn windows_launches_only_the_pinned_win32_fixture() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let src = dir.path().join("probe.rs");
        let exe = dir.path().join("probe.exe");
        std::fs::write(
            &src,
            "#![windows_subsystem = \"windows\"]\nfn main() { std::process::exit(17); }\n",
        )
        .unwrap();
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let status = std::process::Command::new(compiler)
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap();
        assert!(status.success());
        let pinned = pin_executable(&exe, &ToolCancellation::default()).unwrap();
        let (pid, process, status) = start_win32(&pinned.path);
        assert_eq!(status, 0);
        assert!(pid > 0);
        let process = process.expect("native process handle");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut code = 0;
        loop {
            assert_ne!(unsafe { GetExitCodeProcess(process.raw(), &mut code) }, 0);
            if code != 259 {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(code, 17);
    }

    #[tokio::test]
    #[ignore = "opens or activates the registered Windows Calculator after a fixture-only approval"]
    async fn windows_activates_registered_calculator() {
        use super::super::{add_launch_ids, search};
        use crate::agent::windows::SearchArgs;
        let grant = DesktopGrant::typed(true, false, false);
        let mut notice = grant.notices();
        let approving = grant.clone();
        let confirmation = async move {
            notice.changed().await.unwrap();
            let request = notice.borrow().clone().expect("one scoped launch approval");
            assert!(request.summary.contains("Calculator"));
            assert!(approving.decide(request.code, true));
        };
        let (done, mut result) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let catalog = Catalog::default();
            let cancel = ToolCancellation::default();
            let mut found = search(
                SearchArgs {
                    name_contains: "Calculator".into(),
                    limit: 8,
                },
                &cancel,
            )
            .unwrap();
            add_launch_ids(&mut found, &catalog, &cancel).unwrap();
            let id = found["applications"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|row| {
                    (row["name"] == "Calculator")
                        .then(|| row["launch_id"].as_str())
                        .flatten()
                })
                .expect("Calculator must be available as a registered launch target");
            let observed = launch(&catalog, id, &grant, &ActionLog::default(), &cancel);
            done.send(observed).unwrap();
        });
        let response = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                result = &mut result => result.unwrap(),
                () = confirmation => result.await.unwrap(),
            }
        })
        .await
        .unwrap()
        .unwrap();
        assert!(
            matches!(
                response["outcome"].as_str(),
                Some("verified" | "already_running")
            ),
            "{response}"
        );
    }
}
