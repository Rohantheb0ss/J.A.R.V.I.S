//! Read-only Windows Recycle Bin metadata. Shell paths stay local.
use super::{
    files::{self, Grants},
    tools::{Registry, ToolCancellation, ToolError, ToolResult, arguments},
    windows::apps::{Apartment, ComObject, ShellItem, known_folder_items},
};
use crate::{
    permissions::{Capability, Decision, Lifetime, Proposal},
    task::Reporter,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    path::Path,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::PROPERTYKEY,
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
        UI::Shell::{
            FOLDERID_RecycleBinFolder, SHQUERYRBINFO, SHQueryRecycleBinW, SIGDN_FILESYSPATH,
            SIGDN_NORMALDISPLAY,
        },
    },
    core::{GUID, HRESULT},
};

const SCAN_LIMIT: usize = 1024;
const SCAN_TIME: Duration = Duration::from_secs(3);

pub(super) fn schema() -> Value {
    json!({
        "drive":{"type":["string","null"],"description":"One drive letter, or null for mounted local drives."},
        "list_items":{"type":"boolean","description":"True for names and item sizes. False for totals only."},
        "name_prefix":{"type":["string","null"],"description":"Optional literal item name prefix filter for inventory only."},
        "limit":{"type":["integer","null"],"description":"Inventory limit, 1 to 32. Null defaults to 12."}
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    drive: Option<String>,
    list_items: bool,
    name_prefix: Option<String>,
    limit: Option<usize>,
}

impl Args {
    fn drive(&self) -> ToolResult<Option<u8>> {
        if !self.list_items && (self.name_prefix.is_some() || self.limit.is_some()) {
            return Err(ToolError::Invalid(
                "Use name_prefix and limit only when listing items.",
            ));
        }
        if self.limit.is_some_and(|n| !(1..=32).contains(&n)) {
            return Err(ToolError::Invalid(
                "Recycle Bin inventory limit must be 1 to 32.",
            ));
        }
        if self.name_prefix.as_ref().is_some_and(|p| {
            p.len() > 100 || p.contains(['/', '\\']) || files::validate_name(p).is_err()
        }) {
            return Err(ToolError::Invalid(
                "Use a short non-sensitive literal name prefix.",
            ));
        }
        self.drive
            .as_deref()
            .map(|drive| match drive.as_bytes() {
                [letter] if letter.is_ascii_alphabetic() => Ok(letter.to_ascii_uppercase()),
                _ => Err(ToolError::Invalid(
                    "Use one drive letter, such as C, or null.",
                )),
            })
            .transpose()
    }
}

pub(super) async fn execute(reg: &Registry, reporter: &Reporter, raw: &str) -> ToolResult<Value> {
    let args: Args = arguments(raw)?;
    let drive = args.drive()?;
    let (broker, task) = reporter.permission_scope();
    let scope = drive.map_or_else(
        || "mounted local drives".into(),
        |d| format!("{}:", char::from(d)),
    );
    let mode = if args.list_items {
        "totals and item names/sizes"
    } else {
        "totals only"
    };
    let prefix = args.name_prefix.as_deref().unwrap_or("");
    let label = format!("Recycle Bin, {scope}, {mode}");
    let proposal = Proposal {
        capability: Capability::RecycleBinRead,
        path: format!("{label} [{prefix}]").into(),
        label,
        directory: false,
        lifetime: Lifetime::Task,
        seconds: None,
        purpose: "Read only the reviewed metadata and return it to the reasoning provider. No file content, original paths, restore or empty operations.".into(),
    };
    let mut pending = broker.request(task, proposal).ok_or(ToolError::Denied)?;
    let id = {
        let _waiting = reporter.awaiting_permission();
        match pending.wait().await {
            Decision::Approved => pending
                .install(Grants::default())
                .ok_or(ToolError::Revoked)?,
            Decision::Denied => return Err(ToolError::ConfirmationDenied),
            Decision::Expired => return Err(ToolError::ConfirmationExpired),
            Decision::Cancelled => return Err(ToolError::Cancelled),
        }
    };
    let lease = broker
        .access(task, &id, Capability::RecycleBinRead)
        .ok_or(ToolError::Revoked)?
        .lease;
    let output = reg
        .blocking(Some(lease.clone()), move |cancel| {
            read(&args, drive, &cancel)
        })
        .await?;
    reg.check_cancelled()?;
    if lease.loss().is_some() {
        return Err(ToolError::Revoked);
    }
    Ok(output)
}

fn drive_root(drive: u8) -> [u16; 4] {
    [u16::from(drive), 58, 92, 0]
}

#[derive(Serialize)]
struct Total {
    drive: char,
    item_count: Option<u64>,
    logical_bytes: Option<u64>,
}

fn query_total(drive: u8) -> Option<(u64, u64)> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    let result = unsafe { SHQueryRecycleBinW(drive_root(drive).as_ptr(), &mut info) };
    if result != 0 {
        return None;
    }
    Some((
        u64::try_from(info.i64NumItems).ok()?,
        u64::try_from(info.i64Size).ok()?,
    ))
}

fn totals(
    drives: &[u8],
    mut query: impl FnMut(u8) -> Option<(u64, u64)>,
    cancel: &ToolCancellation,
) -> ToolResult<Value> {
    let mut rows = Vec::new();
    let mut counts = Some((0u64, 0u64));
    let mut unavailable = Vec::new();
    for &drive in drives {
        cancel.check()?;
        let result = query(drive);
        let drive = char::from(drive);
        if let Some((count, bytes)) = result {
            counts = counts.and_then(|(c, b)| Some((c.checked_add(count)?, b.checked_add(bytes)?)));
        } else {
            unavailable.push(drive);
        }
        rows.push(Total {
            drive,
            item_count: result.map(|(c, _)| c),
            logical_bytes: result.map(|(_, b)| b),
        });
    }
    let coverage = if rows.is_empty() || unavailable.len() == rows.len() {
        "unavailable"
    } else if !unavailable.is_empty() || counts.is_none() {
        "partial"
    } else {
        "complete"
    };
    let sum = counts.filter(|_| coverage != "unavailable");
    Ok(
        json!({"volumes":rows, "unavailable_volumes":unavailable, "total_coverage":coverage,
        "covered_item_count":sum.map(|(c,_)| c), "covered_logical_bytes":sum.map(|(_,b)| b)}),
    )
}

#[derive(Serialize)]
struct Item {
    name: String,
    logical_bytes: Option<u64>,
    volume: Option<char>,
}

fn inventory(
    args: &Args,
    drives: &[u8],
    mut next: impl FnMut() -> ToolResult<Option<Item>>,
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<Value> {
    let prefix = args.name_prefix.as_ref().map(|s| s.to_lowercase());
    let mut rows = Vec::new();
    let mut omitted = 0;
    let mut unknown_volume = 0;
    let mut coverage = "partial";
    for _ in 0..SCAN_LIMIT {
        cancel.check()?;
        if Instant::now() >= deadline {
            break;
        }
        match next() {
            Ok(Some(mut item)) => {
                let Some(volume) = item.volume else {
                    unknown_volume += 1;
                    continue;
                };
                if !drives.iter().any(|&d| char::from(d) == volume) {
                    continue;
                }
                if item.name.contains(['/', '\\']) || files::validate_name(&item.name).is_err() {
                    omitted += 1;
                    continue;
                }
                if prefix
                    .as_ref()
                    .is_some_and(|p| !item.name.to_lowercase().starts_with(p))
                {
                    continue;
                }
                if rows.len() == args.limit.unwrap_or(12) {
                    break;
                }
                item.name.truncate(item.name.floor_char_boundary(120));
                rows.push(item);
            }
            Ok(None) => {
                coverage = if omitted + unknown_volume == 0 {
                    "complete"
                } else {
                    "partial"
                };
                break;
            }
            Err(ToolError::Cancelled) => return Err(ToolError::Cancelled),
            Err(_) => {
                break;
            }
        }
    }
    Ok(
        json!({"inventory_coverage":coverage,"withheld_items":omitted + unknown_volume,
        "withheld_unknown_volume":unknown_volume,"withheld_missing_or_protected_name":omitted,"items":rows}),
    )
}

fn read(args: &Args, drive: Option<u8>, cancel: &ToolCancellation) -> ToolResult<Value> {
    let mask = unsafe { GetLogicalDrives() };
    let local = |letter| matches!(unsafe { GetDriveTypeW(drive_root(letter).as_ptr()) }, 2 | 3);
    let drives = drive.map_or_else(
        || {
            (b'A'..=b'Z')
                .filter(|&letter| mask & (1 << (letter - b'A')) != 0 && local(letter))
                .collect()
        },
        |d| vec![d],
    );
    if drive.is_some_and(|d| !local(d)) {
        return Err(ToolError::Unsupported(
            "Select a mounted local fixed or removable drive.",
        ));
    }
    let totals_deadline = Instant::now() + SCAN_TIME;
    let mut result = totals(
        &drives,
        |d| {
            (Instant::now() < totals_deadline && local(d))
                .then(|| query_total(d))
                .flatten()
        },
        cancel,
    )?;
    result["size_note"] =
        json!("Shell logical byte sizes. Disk allocation and reclaimable space are unknown.");
    if args.list_items {
        cancel.check()?;
        let apartment = Apartment::start();
        let enumeration = apartment
            .as_ref()
            .and_then(|_| known_folder_items(&FOLDERID_RecycleBinFolder));
        let items = if let Some(items) = enumeration {
            let prefix = args.name_prefix.as_ref().map(|p| p.to_lowercase());
            inventory(
                args,
                &drives,
                || {
                    Ok(items
                        .next_item()?
                        .map(|item| shell_item_metadata(item, &drives, prefix.as_deref())))
                },
                cancel,
                Instant::now() + SCAN_TIME,
            )?
        } else {
            json!({"inventory_coverage":"unavailable","items":[]})
        };
        if let Value::Object(items) = items {
            result.as_object_mut().unwrap().extend(items);
        }
    }
    cancel.check()?;
    Ok(result)
}

// IShellItem2 in ShObjIdl_core.h. GetString and GetUInt64 occupy slots 17 and 19.
#[repr(C)]
struct ShellItem2 {
    preceding_methods: [usize; 17],
    get_string:
        unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut *mut u16) -> HRESULT,
    get_uint32: usize,
    get_uint64: unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut u64) -> HRESULT,
}
const ITEM2: GUID = GUID::from_u128(0x7e9fb0d3_919f_4307_ab2e_9b1860310c93);
// FMTID_Displaced / PID_DISPLACED_FROM in ShlGuid.h.
const DELETED_FROM: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871),
    pid: 2,
};
const SIZE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac),
    pid: 12,
};

fn original_volume(item: &ComObject<ShellItem2>) -> Option<char> {
    let mut raw = std::ptr::null_mut();
    // The Shell returns a task-allocated, null-terminated string. Read only
    // enough units to validate a drive root, including a possible \\?\ prefix.
    unsafe {
        let status = (item.table().get_string)(item.raw(), &DELETED_FROM, &mut raw);
        if raw.is_null() {
            return None;
        }
        let mut len = 0;
        while status == 0 && len < 7 && *raw.add(len) != 0 {
            len += 1;
        }
        let prefix = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
        windows_sys::Win32::System::Com::CoTaskMemFree(raw.cast());
        volume_letter(&prefix)
    }
}

fn shell_item_metadata(item: ComObject<ShellItem>, drives: &[u8], prefix: Option<&str>) -> Item {
    let properties = item.query::<ShellItem2>(&ITEM2);
    let volume = item
        .display(SIGDN_FILESYSPATH, 512)
        .and_then(|path| volume_letter(&path))
        .or_else(|| properties.as_ref().and_then(original_volume));
    let name = if drives.iter().any(|&d| volume == Some(char::from(d))) {
        item.display(SIGDN_NORMALDISPLAY, 512).unwrap_or_default()
    } else {
        String::new()
    };
    let logical_bytes = properties
        .filter(|_| {
            !name.contains(['/', '\\'])
                && files::validate_name(&name).is_ok()
                && prefix.is_none_or(|p| name.to_lowercase().starts_with(p))
        })
        .and_then(|item| {
            let mut bytes = 0;
            (unsafe { (item.table().get_uint64)(item.raw(), &SIZE, &mut bytes) } == 0)
                .then_some(bytes)
        });
    Item {
        name,
        volume,
        logical_bytes,
    }
}

fn volume_letter(path: &str) -> Option<char> {
    let path = files::comparison_path(Path::new(path));
    match path.to_str()?.as_bytes() {
        [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => {
            Some(char::from(drive.to_ascii_uppercase()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycle_bin_shell_item_size_abi_works_on_an_owned_file() {
        use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
        use windows_sys::Win32::UI::Shell::SHCreateItemFromParsingName;
        let fixture = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let path = fixture.path().join("owned-item.txt");
        std::fs::write(&path, b"fixture").unwrap();
        let _apartment = Apartment::start().unwrap();
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let iid = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
        let mut raw = null_mut();
        let status =
            unsafe { SHCreateItemFromParsingName(wide.as_ptr(), null_mut(), &iid, &mut raw) };
        let item = ComObject::from_out(status, raw).unwrap();
        let item: ComObject<ShellItem> = item;
        assert_eq!(original_volume(&item.query(&ITEM2).unwrap()), None);
        let row = shell_item_metadata(item, b"ABCDEFGHIJKLMNOPQRSTUVWXYZ", Some("owned-"));
        assert_eq!(row.logical_bytes, Some(7));
        assert!(row.volume.is_some());
    }

    #[test]
    fn recycle_bin_only_emits_scoped_single_component_names() {
        let args: Args = serde_json::from_value(json!({"list_items":true})).unwrap();
        let mut rows = [
            ("ok.txt", Some('C')),
            (r"private\name.txt", Some('C')),
            ("unknown.txt", None),
        ]
        .into_iter()
        .map(|(name, volume)| Item {
            name: name.into(),
            volume,
            logical_bytes: None,
        });
        let result = inventory(
            &args,
            b"CD",
            || Ok(rows.next()),
            &ToolCancellation::default(),
            Instant::now() + SCAN_TIME,
        )
        .unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["withheld_items"], 2);
        assert_eq!(result["withheld_unknown_volume"], 1);
    }

    #[test]
    fn recycle_bin_totals_preserve_partial_volume_coverage() {
        let value = totals(
            b"CD",
            |d| (d == b'C').then_some((3, 123)),
            &ToolCancellation::default(),
        )
        .unwrap();
        assert_eq!(value["total_coverage"], "partial");
        assert_eq!(value["covered_logical_bytes"], 123);
        assert_eq!(value["volumes"][1]["logical_bytes"], Value::Null);
        let none = totals(b"C", |_| None, &ToolCancellation::default()).unwrap();
        assert_eq!(none["covered_item_count"], Value::Null);
    }

    #[test]
    fn recycle_bin_inventory_filters_scope_and_protected_names() {
        let args: Args = serde_json::from_value(
            json!({"drive":"c","list_items":true,"name_prefix":"owned-","limit":1}),
        )
        .unwrap();
        let mut rows = [
            ("owned-other-volume", Some('D')),
            ("owned-unmapped", None),
            ("owned-secret.key", Some('C')),
            ("owned-one.txt", Some('C')),
            ("owned-two.txt", Some('C')),
        ]
        .into_iter()
        .map(|(name, volume)| Item {
            name: name.into(),
            volume,
            logical_bytes: Some(10),
        });
        let result = inventory(
            &args,
            &[args.drive().unwrap().unwrap()],
            || Ok(rows.next()),
            &ToolCancellation::default(),
            Instant::now() + SCAN_TIME,
        )
        .unwrap();
        assert_eq!(result["inventory_coverage"], "partial");
        assert_eq!(result["withheld_items"], 2);
        assert_eq!(result["items"][0]["name"], "owned-one.txt");
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(volume_letter(r"\\?\d:\owned"), Some('D'));
    }
}
