use super::{SearchArgs, cancelled, limit, query, wide_label};
use crate::agent::tools::{ToolCancellation, ToolError, ToolResult};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    ffi::c_void,
    marker::PhantomData,
    ptr::{NonNull, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, S_FALSE},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS,
                KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
            },
        },
        UI::Shell::{
            BHID_EnumItems, FOLDERID_AppsFolder, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY,
            SIGDN_PARENTRELATIVEPARSING,
        },
    },
    core::{GUID, HRESULT, PWSTR, w},
};

const MAX_SCAN: u32 = 4096;
mod inventory;
pub(in crate::agent) use inventory::inventory;

#[derive(Serialize)]
struct Application {
    name: String,
    id: Option<String>,
    source: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Available,
    Partial,
    Unavailable,
}

pub(in crate::agent) fn search(args: SearchArgs, signal: &ToolCancellation) -> ToolResult<Value> {
    let cap = limit(args.limit)?;
    let needle = query(&args.name_contains)?;
    let mut matches = Vec::new();
    let shell = shell_apps(&needle, &mut matches, signal)?;
    let registered = registered_apps(&needle, &mut matches, signal)?;
    search_result(matches, &needle, cap, shell, registered)
}

pub(in crate::agent) fn add_launch_ids(
    result: &mut Value,
    catalog: &launch::Catalog,
    signal: &ToolCancellation,
) -> ToolResult<()> {
    for row in result["applications"]
        .as_array_mut()
        .expect("application rows")
    {
        signal.check()?;
        let app = Application {
            source: if row["source"] == "app_paths" {
                "app_paths"
            } else {
                "apps_folder"
            },
            name: row["name"].as_str().expect("application name").to_owned(),
            id: row["id"].as_str().map(str::to_owned),
        };
        row["launch_id"] = json!(catalog.remember(&app, signal));
    }
    Ok(())
}

fn search_result(
    mut matches: Vec<Application>,
    needle: &str,
    cap: usize,
    shell: Source,
    registered: Source,
) -> ToolResult<Value> {
    if shell == Source::Unavailable && registered == Source::Unavailable {
        return Err(ToolError::WindowsApi(
            "Windows application registration sources were unavailable.",
        ));
    }
    let mut seen = HashSet::new();
    matches.retain(|app| {
        seen.insert((
            app.source,
            app.id.as_ref().unwrap_or(&app.name).to_lowercase(),
        ))
    });
    matches.sort_by_cached_key(|app| {
        let name = app.name.to_lowercase();
        let exact = name == needle || name.strip_suffix(".exe") == Some(needle);
        (!exact, app.source != "apps_folder", name, app.id.clone())
    });
    let mut result = super::collection(
        "applications",
        matches,
        cap,
        shell != Source::Available || registered != Source::Available,
    );
    result["sources"] = json!({"apps_folder": shell, "app_paths": registered});
    Ok(result)
}

fn shell_apps(
    needle: &str,
    matches: &mut Vec<Application>,
    signal: &ToolCancellation,
) -> ToolResult<Source> {
    let Some(_apartment) = Apartment::start() else {
        return Ok(Source::Unavailable);
    };
    let Some(items) = known_folder_items(&FOLDERID_AppsFolder) else {
        return Ok(Source::Unavailable);
    };
    let mut complete = true;
    for _ in 0..MAX_SCAN {
        cancelled(signal)?;
        let item = match items.next_item() {
            Ok(Some(item)) => item,
            Ok(None) => {
                return Ok(if complete {
                    Source::Available
                } else {
                    Source::Partial
                });
            }
            Err(_) => return Ok(Source::Partial),
        };
        let Some(name) = item.display(SIGDN_NORMALDISPLAY, 100) else {
            complete = false;
            continue;
        };
        if name.to_lowercase().contains(needle) {
            let id = item
                .display(SIGDN_PARENTRELATIVEPARSING, 160)
                .filter(|s| is_app_identifier(s));
            matches.push(Application {
                name,
                id,
                source: "apps_folder",
            });
        }
    }
    Ok(Source::Partial)
}

fn is_app_identifier(value: &str) -> bool {
    // Keep only short identifier tokens. Shell parsing names can also be paths or URLs.
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._!-{}".contains(&b))
}

fn registered_apps(
    needle: &str,
    matches: &mut Vec<Application>,
    signal: &ToolCancellation,
) -> ToolResult<Source> {
    let mut complete = true;
    let mut readable = false;
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        cancelled(signal)?;
        let mut raw = null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                hive,
                w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths"),
                0,
                KEY_ENUMERATE_SUB_KEYS | view,
                &mut raw,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            readable = true;
            continue;
        }
        if status != ERROR_SUCCESS {
            complete = false;
            continue;
        }
        readable = true;
        let key = RegKey(raw);
        let mut finished = false;
        for index in 0..MAX_SCAN {
            cancelled(signal)?;
            let mut buffer = [0u16; 256];
            let mut length = buffer.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    key.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut length,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                finished = true;
                break;
            }
            if status != ERROR_SUCCESS {
                break;
            }
            if let Some(name) = wide_label(&buffer[..length as usize], 100) {
                let lower = name.to_lowercase();
                if lower.contains(needle)
                    && lower.ends_with(".exe")
                    && !name.contains(['\\', '/', ':'])
                {
                    matches.push(Application {
                        id: Some(name.clone()),
                        name,
                        source: "app_paths",
                    });
                }
            }
        }
        complete &= finished;
    }
    Ok(if !readable {
        Source::Unavailable
    } else if complete {
        Source::Available
    } else {
        Source::Partial
    })
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

pub(in crate::agent) struct Apartment;

impl Apartment {
    pub(in crate::agent) fn start() -> Option<Self> {
        let status = unsafe {
            CoInitializeEx(
                null_mut(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        (status >= 0).then(|| Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

// windows-sys exposes the factory and folder GUIDs, but not these two COM vtables.
// The repr(C) prefixes below follow the public Windows SDK interface layouts.
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const IID_ENUM_SHELL_ITEMS: GUID = GUID::from_u128(0x70629033_e363_4a28_a567_0db78006e6d7);

#[repr(C)]
pub(in crate::agent) struct Unknown {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
pub(in crate::agent) struct ShellItem {
    unknown: Unknown,
    bind: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    parent: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    display: unsafe extern "system" fn(*mut c_void, SIGDN, *mut PWSTR) -> HRESULT,
}

#[repr(C)]
pub(in crate::agent) struct EnumShellItems {
    unknown: Unknown,
    next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> HRESULT,
}

pub(in crate::agent) struct ComObject<T>(NonNull<c_void>, PhantomData<T>);

impl<T> ComObject<T> {
    pub(in crate::agent) fn from_out(status: HRESULT, object: *mut c_void) -> Option<Self> {
        if status < 0 {
            return None;
        }
        NonNull::new(object).map(|object| Self(object, PhantomData))
    }

    pub(in crate::agent) fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    pub(in crate::agent) fn table(&self) -> &T {
        // Each object is obtained using the IID for T from a native COM interface.
        unsafe { &**self.raw().cast::<*const T>() }
    }

    pub(in crate::agent) fn query<U>(&self, iid: &GUID) -> Option<ComObject<U>> {
        let mut object = null_mut();
        let unknown = unsafe { &**self.raw().cast::<*const Unknown>() };
        let status = unsafe { (unknown.query)(self.raw(), iid, &mut object) };
        ComObject::from_out(status, object)
    }
}

impl ComObject<ShellItem> {
    pub(in crate::agent) fn display(&self, kind: SIGDN, cap: usize) -> Option<String> {
        let mut text: PWSTR = null_mut();
        let status = unsafe { (self.table().display)(self.raw(), kind, &mut text) };
        if status < 0 || text.is_null() {
            return None;
        }
        let mut len = 0;
        while len < 512 && unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        let units = unsafe { std::slice::from_raw_parts(text, len) };
        let value = if kind == SIGDN_PARENTRELATIVEPARSING {
            (len <= cap).then(|| String::from_utf16_lossy(units))
        } else {
            wide_label(units, cap)
        };
        unsafe { CoTaskMemFree(text.cast()) };
        value
    }
}

pub(in crate::agent) fn known_folder_items(id: &GUID) -> Option<ComObject<EnumShellItems>> {
    let mut object = null_mut();
    let status = unsafe { SHGetKnownFolderItem(id, 0, null_mut(), &IID_SHELL_ITEM, &mut object) };
    let folder = ComObject::<ShellItem>::from_out(status, object)?;
    let mut object = null_mut();
    let status = unsafe {
        (folder.table().bind)(
            folder.raw(),
            null_mut(),
            &BHID_EnumItems,
            &IID_ENUM_SHELL_ITEMS,
            &mut object,
        )
    };
    ComObject::from_out(status, object)
}

impl ComObject<EnumShellItems> {
    pub(in crate::agent) fn next_item(&self) -> ToolResult<Option<ComObject<ShellItem>>> {
        let mut object = null_mut();
        let mut fetched = 0;
        let status = unsafe { (self.table().next)(self.raw(), 1, &mut object, &mut fetched) };
        let item = ComObject::from_out(status, object);
        match (status, fetched, item) {
            (S_FALSE, 0, None) => Ok(None),
            (0, 1, Some(item)) => Ok(Some(item)),
            _ => Err(ToolError::WindowsStatus(
                "Shell item enumeration failed",
                status,
            )),
        }
    }
}

impl<T> Drop for ComObject<T> {
    fn drop(&mut self) {
        // All requested COM interfaces start with IUnknown.
        let unknown = unsafe { &**self.raw().cast::<*const Unknown>() };
        unsafe { (unknown.release)(self.raw()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_search_preserves_distinct_same_name_apps_but_removes_duplicate_ids() {
        let shell = |id: &str| Application {
            name: "Fixture App".into(),
            id: Some(id.into()),
            source: "apps_folder",
        };
        let matches = vec![
            shell("Fixture.One"),
            shell("fixture.one"),
            shell("Fixture.Two"),
        ];
        let result = search_result(
            matches,
            "fixture",
            2,
            Source::Available,
            Source::Unavailable,
        )
        .unwrap();
        assert_eq!(result["applications"].as_array().unwrap().len(), 2);
        assert_eq!(result["sources"]["app_paths"], "unavailable");
        assert_eq!(result["partial"], true);
        assert_eq!(result["truncated"], false);
        assert!(is_app_identifier("Example.Package_abc!App"));
        assert!(!is_app_identifier("C:\\private\\app.exe"));
        assert!(!is_app_identifier("https://private.test"));
    }

    #[test]
    fn app_search_bounds_results_and_reports_windows_failure() {
        let matches = (0..5)
            .map(|i| Application {
                name: format!("Fixture {i}"),
                id: None,
                source: "apps_folder",
            })
            .collect();
        let result =
            search_result(matches, "fixture", 2, Source::Available, Source::Available).unwrap();
        assert_eq!(result["applications"].as_array().unwrap().len(), 2);
        assert_eq!(result["truncated"], true);
        assert!(matches!(
            search_result(
                vec![],
                "fixture",
                2,
                Source::Unavailable,
                Source::Unavailable
            ),
            Err(ToolError::WindowsApi(_))
        ));
        assert!(query(" ").is_err());
    }

    #[test]
    #[ignore = "requires Windows Shell and application registrations for the interactive user"]
    fn windows_application_search_queries_real_registration_sources() {
        let result = search(
            SearchArgs {
                name_contains: "windows".into(),
                limit: 5,
            },
            &ToolCancellation::default(),
        )
        .unwrap();
        assert_eq!(result["sources"]["apps_folder"], "available");
        let apps = result["applications"].as_array().unwrap();
        assert!(!apps.is_empty() && apps.len() <= 5);
        assert!(apps.iter().all(|app| {
            app["name"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("windows")
        }));
    }
}
pub(in crate::agent) mod launch;
