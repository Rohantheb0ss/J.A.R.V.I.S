use super::*;
use crate::agent::windows::apps::ComObject;
use std::{
    ffi::c_void,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
};
use windows_sys::{
    Win32::System::{
        IO::DeviceIoControl, Ioctl::*, SystemInformation::GetPhysicallyInstalledSystemMemory,
    },
    core::GUID,
};

pub(super) fn device(letter: u8) -> Value {
    let Ok(volume) = std::fs::OpenOptions::new()
        .access_mode(0)
        .open(format!(r"\\.\{}:", char::from(letter)))
    else {
        return Value::Null;
    };
    let query = |property: u32| {
        let input = [property, 0, 0];
        let mut buf = [0u8; 1024];
        let mut returned = 0;
        let ok = unsafe {
            DeviceIoControl(
                volume.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                input.as_ptr().cast(),
                12,
                buf.as_mut_ptr().cast(),
                1024,
                &mut returned,
                null_mut(),
            )
        };
        (ok != 0)
            .then(|| buf.get(..returned as usize).map(<[u8]>::to_vec))
            .flatten()
    };
    let penalty =
        query(StorageDeviceSeekPenaltyProperty as u32).and_then(|v| v.get(8).map(|n| *n != 0));
    let bus = query(StorageDeviceProperty as u32).and_then(|v| bus(&v));
    json!({"bus":bus,"incurs_seek_penalty":penalty})
}
fn bus(data: &[u8]) -> Option<&'static str> {
    // STORAGE_DEVICE_DESCRIPTOR.BusType follows the four string offsets.
    Some(
        match u32::from_le_bytes(data.get(28..32)?.try_into().ok()?) {
            1 => "SCSI",
            3 => "ATA",
            7 => "USB",
            8 => "RAID",
            10 => "SAS",
            11 => "SATA",
            12 => "SD",
            13 => "MMC",
            14 => "virtual",
            15 => "file-backed virtual",
            16 => "Storage Spaces",
            17 => "NVMe",
            18 => "SCM",
            19 => "UFS",
            _ => return None,
        },
    )
}

#[repr(C)]
struct Desc {
    name: [u16; 128],
    ids: [u32; 4],
    dedicated: usize,
    system: usize,
    shared: usize,
    luid: [u32; 2],
    flags: u32,
}
#[repr(C)]
struct Factory {
    // IUnknown, IDXGIObject and IDXGIFactory precede IDXGIFactory1::EnumAdapters1.
    base: [usize; 12],
    enumerate: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
}
#[repr(C)]
struct Adapter {
    base: [usize; 10],
    description: unsafe extern "system" fn(*mut c_void, *mut Desc) -> i32,
}
#[link(name = "dxgi")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const GUID, out: *mut *mut c_void) -> i32;
}
fn adapters(signal: &ToolCancellation) -> ToolResult<Vec<Value>> {
    let mut rows = Vec::new();
    let mut raw = null_mut();
    let iid = GUID::from_u128(0x770aae78_f26f_4dba_a829_253c83d1b387);
    let status = unsafe { CreateDXGIFactory1(&iid, &mut raw) };
    if let Some(factory) = ComObject::<Factory>::from_out(status, raw) {
        for i in 0..16 {
            signal.check()?;
            let mut raw = null_mut();
            let status = unsafe { (factory.table().enumerate)(factory.raw(), i, &mut raw) };
            let Some(adapter) = ComObject::<Adapter>::from_out(status, raw) else {
                break;
            };
            let mut d = unsafe { std::mem::zeroed::<Desc>() };
            if unsafe { (adapter.table().description)(adapter.raw(), &mut d) } >= 0
                && d.flags & 2 == 0
            {
                rows.push(json!({"model":wide_label(&d.name,128),"dedicated_video_bytes":d.dedicated,"shared_system_limit_bytes":d.shared}));
            }
        }
    }
    Ok(rows)
}
pub(in crate::agent) fn hardware(signal: &ToolCancellation) -> ToolResult<Value> {
    let field = |name| {
        let mut buf = [0u16; 128];
        let mut len = 256;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
                name,
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        (status == ERROR_SUCCESS)
            .then(|| wide_label(&buf, 120))
            .flatten()
    };
    let mut ram = 0;
    let installed = (unsafe { GetPhysicallyInstalledSystemMemory(&mut ram) } != 0)
        .then(|| ram.checked_mul(1024))
        .flatten();
    let threads = logical_processors();
    Ok(
        json!({"cpu":processor_model(),"cores":physical_cores(),"threads":(threads>0).then_some(threads),"installed_ram_bytes":installed,
        "edition":field(w!("EditionID")),"release":field(w!("DisplayVersion")),"build":field(w!("CurrentBuildNumber")),
        "graphics_adapters":adapters(signal)?,"note":"DXGI hardware adapters. Empty means unavailable. Shared memory is a limit. Do not infer GPU type from memory size."}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_bus_rejects_unknown_or_short_descriptors() {
        let mut raw = [0; 32];
        assert_eq!(bus(&raw), None);
        raw[28] = 17;
        assert_eq!(bus(&raw), Some("NVMe"));
        assert_eq!(bus(&raw[..31]), None);
    }
}
