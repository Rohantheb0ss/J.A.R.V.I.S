use super::*;
use crate::agent::files;
use serde_json::json;
use std::{fs, path::Path};
use windows_sys::Win32::{
    System::{
        Com::CoTaskMemFree,
        Registry::{KEY_QUERY_VALUE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    },
    UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_Programs, FOLDERID_UserPinned, KF_FLAG_DONT_VERIFY,
        SHGetKnownFolderPath,
    },
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct Inventory {
    name_contains: Option<String>,
    limit: u32,
}

fn shortcuts(
    path: &Path,
    needle: &str,
    signal: &ToolCancellation,
    remaining: &mut usize,
    depth: u8,
    out: &mut Vec<String>,
) -> ToolResult<bool> {
    let Ok(entries) = fs::read_dir(path) else {
        return Ok(false);
    };
    let mut complete = true;
    for entry in entries {
        signal.check()?;
        if *remaining == 0 {
            return Ok(false);
        }
        *remaining -= 1;
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if files::validate_name(name).is_err() || files::looks_sensitive(name) {
            continue;
        }
        let Ok(file) = files::open_part(&entry.path(), false) else {
            complete = false;
            continue;
        };
        let Ok(meta) = file.metadata() else {
            complete = false;
            continue;
        };
        if files::verify(&file, &meta, true).is_err() {
            complete = false;
            continue;
        }
        if meta.is_dir() {
            if depth == 0 {
                complete = false;
                continue;
            }
            complete &= shortcuts(&entry.path(), needle, signal, remaining, depth - 1, out)?;
        } else if let Some((stem, ext)) = name.rsplit_once('.')
            && ext.eq_ignore_ascii_case("lnk")
            && stem.to_lowercase().contains(needle)
        {
            out.push(stem.chars().take(80).collect());
        }
    }
    Ok(complete)
}
fn known(
    id: &GUID,
    pins: bool,
    needle: &str,
    cap: usize,
    signal: &ToolCancellation,
) -> ToolResult<Value> {
    let mut raw = null_mut();
    let status =
        unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut raw) };
    if status < 0 || raw.is_null() {
        return Ok(Value::Null);
    }
    let mut n = 0;
    while unsafe { *raw.add(n) } != 0 {
        n += 1
    }
    let text = String::from_utf16(unsafe { std::slice::from_raw_parts(raw, n) });
    unsafe { CoTaskMemFree(raw.cast()) };
    let Ok(text) = text else {
        return Ok(Value::Null);
    };
    let mut path = std::path::PathBuf::from(text);
    if pins {
        path.push("TaskBar")
    }
    // Only these OS-selected shortcut roots may cross AppData or ProgramData.
    let Ok(root) = files::open_with(&path, false, false, Some(signal), None, |name, _| {
        if name.eq_ignore_ascii_case("appdata") || name.eq_ignore_ascii_case("programdata") {
            Ok(())
        } else {
            files::validate_name(name)
        }
    }) else {
        return Ok(Value::Null);
    };
    let mut out = vec![];
    let mut remaining = 4096;
    let complete = shortcuts(
        &root.path,
        needle,
        signal,
        &mut remaining,
        if pins { 0 } else { 6 },
        &mut out,
    )?;
    out.sort();
    out.dedup();
    let partial = !complete || out.len() > cap;
    out.truncate(cap);
    Ok(json!({"names":out,"partial":partial}))
}

pub(in crate::agent) fn inventory(args: Inventory, signal: &ToolCancellation) -> ToolResult<Value> {
    let cap = limit(args.limit)?.min(8);
    let needle = args
        .name_contains
        .as_deref()
        .map(query)
        .transpose()?
        .unwrap_or_default();
    let mut rows = Vec::new();
    let mut everything = false;
    let mut incomplete = false;
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        let mut raw = null_mut();
        let ok = unsafe {
            RegOpenKeyExW(
                hive,
                w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
                0,
                KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | view,
                &mut raw,
            )
        };
        if ok != ERROR_SUCCESS {
            incomplete = true;
            continue;
        }
        let key = RegKey(raw);
        for index in 0..MAX_SCAN {
            signal.check()?;
            let mut name = [0; 256];
            let mut len = 256;
            let result = unsafe {
                RegEnumKeyExW(
                    key.0,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if result == ERROR_NO_MORE_ITEMS {
                break;
            }
            if result != ERROR_SUCCESS || index + 1 == MAX_SCAN {
                incomplete = true;
                break;
            }
            let mut buf = [0u16; 256];
            let mut bytes = 512;
            if unsafe {
                RegGetValueW(
                    key.0,
                    name.as_ptr(),
                    w!("DisplayName"),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut bytes,
                )
            } != ERROR_SUCCESS
            {
                continue;
            }
            let Some(title) = wide_label(&buf, 96) else {
                continue;
            };
            let lower = title.to_lowercase();
            everything |= lower == "everything" || lower.starts_with("everything 1.");
            if !lower.contains(&needle) || files::looks_sensitive(&title) {
                continue;
            }
            let mut size = 0u32;
            let mut count = 4;
            let known = unsafe {
                RegGetValueW(
                    key.0,
                    name.as_ptr(),
                    w!("EstimatedSize"),
                    RRF_RT_REG_DWORD,
                    null_mut(),
                    (&raw mut size).cast(),
                    &mut count,
                )
            } == ERROR_SUCCESS;
            rows.push((known.then_some(u64::from(size) * 1024), title));
        }
    }
    rows.sort_by(|a, b| b.cmp(a));
    rows.dedup();
    let truncated = rows.len() > cap;
    rows.truncate(cap);
    let installed: Vec<_> = rows
        .into_iter()
        .map(|(estimate, name)| json!({"name":name,"estimated_bytes":estimate}))
        .collect();
    let mut shell = Vec::new();
    let source = shell_apps(&needle, &mut shell, signal)?;
    shell.retain(|app| !files::looks_sensitive(&app.name));
    shell.truncate(cap);
    let shell: Vec<_> = shell.into_iter().map(|app| app.name).collect();
    Ok(
        json!({"installed":installed,"registry_partial":incomplete||truncated,"everything_registration_seen":everything,
        "apps_folder":shell,"apps_folder_status":source,
        "possible_taskbar_pins":known(&FOLDERID_UserPinned,true,&needle,cap,signal)?,
        "user_start":known(&FOLDERID_Programs,false,&needle,cap,signal)?,
        "common_start":known(&FOLDERID_CommonPrograms,false,&needle,cap,signal)?,
        "partial":true,"note":"Up to eight per source. Registration estimates may overlap or be stale. Shortcut names only. Pins can be absent or stale. No launch authority."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_portable_shortcut_names_without_reading_targets() {
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        for name in ["UniLauncher.LNK", "UniLauncher.exe", "Other.lnk"] {
            fs::write(root.path().join(name), "never executed").unwrap()
        }
        let mut names = vec![];
        let mut budget = 10;
        assert!(
            shortcuts(
                root.path(),
                "unilaunch",
                &ToolCancellation::default(),
                &mut budget,
                0,
                &mut names
            )
            .unwrap()
        );
        assert_eq!(names, ["UniLauncher"]);
    }
}
