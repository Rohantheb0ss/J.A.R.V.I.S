use super::{cancelled, percent, sample_wait, ticks, wide_label};
mod specs;
use crate::agent::tools::{ToolCancellation, ToolError, ToolResult};
use serde::Deserialize;
use serde_json::{Value, json};
pub(in crate::agent) use specs::hardware;
use std::{mem::size_of, ptr::null_mut, time::Instant};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, FILETIME},
        Storage::FileSystem::{
            DISK_SPACE_INFORMATION, GetDiskSpaceInformationW, GetDriveTypeW, GetLogicalDrives,
        },
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::{
                GetLogicalProcessorInformationEx, GetTickCount64, GlobalMemoryStatusEx,
                MEMORYSTATUSEX, RelationProcessorCore,
            },
            Threading::{
                ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount,
                GetSystemTimes,
            },
            WindowsProgramming::{
                DRIVE_CDROM, DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_REMOTE,
                DRIVE_REMOVABLE,
            },
        },
    },
    core::w,
};

struct CpuTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

impl CpuTimes {
    fn read() -> ToolResult<Self> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return Err(ToolError::WindowsApi(
                "Windows could not read processor counters.",
            ));
        }
        Ok(Self {
            idle: ticks(idle),
            kernel: ticks(kernel),
            user: ticks(user),
        })
    }

    fn busy_since(&self, earlier: &Self) -> Option<f64> {
        let kernel = self.kernel.checked_sub(earlier.kernel)?;
        let user = self.user.checked_sub(earlier.user)?;
        let idle = self.idle.checked_sub(earlier.idle)?;
        let total = kernel.checked_add(user)?;
        // GetSystemTimes includes the idle time in the kernel counter.
        percent(total.checked_sub(idle)?, total)
    }
}

pub(in crate::agent) fn logical_processors() -> u32 {
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }
}

pub(in crate::agent) fn cpu(cancel: &ToolCancellation) -> ToolResult<Value> {
    let first = CpuTimes::read()?;
    let started = Instant::now();
    sample_wait(started, cancel)?;
    let last = CpuTimes::read()?;
    let interval = started.elapsed().as_millis();
    let value = last.busy_since(&first).ok_or(ToolError::Unsupported(
        "Windows did not return a usable delta for processor utilization.",
    ))?;
    let logical = logical_processors();
    let groups = unsafe { GetActiveProcessorGroupCount() };
    Ok(json!({
        "cpu_percent": value,
        "sample_ms": interval,
        "counter_scope": if groups > 1 { "primary_processor_group" } else { "system" },
        "logical_processors": (logical != 0).then_some(logical),
        "physical_cores": physical_cores(),
        "processor_0_model": processor_model(),
    }))
}

fn physical_cores() -> Option<usize> {
    const MAX_BYTES: u32 = 1024 * 1024;
    let mut bytes = 0;
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut bytes) };
    if !(8..=MAX_BYTES).contains(&bytes) {
        return None;
    }
    // Win32 returns variable-sized, pointer-aligned records with an eight-byte header.
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(size_of::<u64>())];
    let result = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result == 0 || bytes as usize > buffer.len() * size_of::<u64>() {
        return None;
    }
    let data = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes as usize) };
    count_core_records(data)
}

fn count_core_records(mut data: &[u8]) -> Option<usize> {
    let mut count = 0;
    while !data.is_empty() {
        let relationship = i32::from_ne_bytes(data.get(..4)?.try_into().ok()?);
        let size = u32::from_ne_bytes(data.get(4..8)?.try_into().ok()?) as usize;
        if relationship != RelationProcessorCore || size < 8 {
            return None;
        }
        data = data.get(size..)?;
        count += 1;
    }
    (count != 0).then_some(count)
}

fn processor_model() -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = size_of::<[u16; 128]>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (result == ERROR_SUCCESS)
        .then(|| wide_label(&buffer, 96))
        .flatten()
}

pub(in crate::agent) fn memory() -> ToolResult<Value> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(ToolError::WindowsApi(
            "Windows could not read physical memory counters.",
        ));
    }
    memory_result(status.ullTotalPhys, status.ullAvailPhys)
}

fn memory_result(total: u64, available: u64) -> ToolResult<Value> {
    let used = total
        .checked_sub(available)
        .filter(|_| total > 0)
        .ok_or(ToolError::Unsupported(
            "Windows did not report consistent physical memory counters.",
        ))?;
    Ok(json!({
        "total_physical_bytes": total, "available_physical_bytes": available,
        "used_physical_bytes": used, "used_percent": percent(used, total),
    }))
}

pub(in crate::agent) fn uptime() -> Value {
    json!({"uptime_ms": unsafe { GetTickCount64() }})
}

pub(in crate::agent) fn battery() -> ToolResult<Value> {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return Err(ToolError::WindowsApi(
            "Windows could not read power status.",
        ));
    }
    Ok(battery_result(status))
}

fn battery_result(status: SYSTEM_POWER_STATUS) -> Value {
    let plugged_in = match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let present = (status.BatteryFlag != 255).then_some(status.BatteryFlag & 128 == 0);
    json!({
        "on_ac_power": plugged_in,
        "battery_present": present,
        "charging": (present == Some(true)).then_some(status.BatteryFlag & 8 != 0),
        "battery_percent": (present != Some(false) && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent),
        "remaining_seconds": (present != Some(false) && plugged_in == Some(false) && status.BatteryLifeTime != u32::MAX).then_some(status.BatteryLifeTime),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct DriveArgs {
    pub drive_letter: Option<String>,
}

fn drive_filter(input: Option<&str>) -> ToolResult<Option<u8>> {
    let Some(input) = input else { return Ok(None) };
    let letter = match input.as_bytes() {
        [letter] | [letter, b':'] if letter.is_ascii_alphabetic() => letter.to_ascii_uppercase(),
        _ => {
            return Err(ToolError::Invalid(
                "Use a drive letter such as C or C:, without a path.",
            ));
        }
    };
    Ok(Some(letter))
}

pub(in crate::agent) fn storage(args: DriveArgs, cancel: &ToolCancellation) -> ToolResult<Value> {
    let filter = drive_filter(args.drive_letter.as_deref())?;
    let drives = unsafe { GetLogicalDrives() };
    if drives == 0 {
        return Err(ToolError::WindowsApi(
            "Windows could not enumerate logical drives.",
        ));
    }
    let mut rows = Vec::new();
    for letter in b'A'..=b'Z' {
        cancelled(cancel)?;
        if filter.is_some_and(|requested| requested != letter)
            || drives & (1 << (letter - b'A')) == 0
        {
            continue;
        }
        let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
        let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
        let kind = match drive_type {
            DRIVE_FIXED => "fixed",
            DRIVE_REMOTE => "network",
            DRIVE_REMOVABLE => "removable",
            DRIVE_CDROM => "optical",
            DRIVE_RAMDISK => "ram_disk",
            DRIVE_NO_ROOT_DIR => "unavailable",
            _ => "unknown",
        };
        let mut row = json!({"drive_letter": char::from(letter), "drive_type": kind});
        if drive_type == DRIVE_FIXED {
            row["device"] = specs::device(letter);
            let mut info = DISK_SPACE_INFORMATION::default();
            if unsafe { GetDiskSpaceInformationW(root.as_ptr(), &mut info) } >= 0
                && let Some(counters) = capacity(info)
            {
                row["capacity"] = counters;
                row["capacity_status"] = json!("available");
            } else {
                row["capacity_status"] = json!("unavailable");
            }
        } else {
            row["capacity_status"] = json!("not_queried");
        }
        rows.push(row);
    }
    Ok(json!({
        "drives": rows,
        "requested_drive_mounted": filter.map(|_| !rows.is_empty()),
        "partial": rows.iter().any(|row| row["capacity_status"] != "available"),
    }))
}

fn capacity(info: DISK_SPACE_INFORMATION) -> Option<Value> {
    let unit = u64::from(info.SectorsPerAllocationUnit) * u64::from(info.BytesPerSector);
    if unit == 0 || info.ActualTotalAllocationUnits == 0 {
        return None;
    }
    Some(json!({
        "total_bytes": info.ActualTotalAllocationUnits.checked_mul(unit)?,
        "available_bytes": info.CallerAvailableAllocationUnits.checked_mul(unit)?,
        "volume_free_bytes": info.ActualAvailableAllocationUnits.checked_mul(unit)?,
        "used_bytes": info.UsedAllocationUnits.checked_mul(unit)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_uses_two_samples_and_rejects_missing_or_impossible_deltas() {
        let first = CpuTimes {
            idle: 40,
            kernel: 60,
            user: 40,
        };
        let second = CpuTimes {
            idle: 100,
            kernel: 130,
            user: 70,
        };
        assert_eq!(second.busy_since(&first), Some(40.0));
        assert_eq!(first.busy_since(&first), None);
        assert_eq!(first.busy_since(&second), None);
    }

    #[test]
    fn memory_is_physical_and_validates_arithmetic() {
        let result = memory_result(2000, 500).unwrap();
        assert_eq!(result["used_physical_bytes"], 1500);
        assert_eq!(result["used_percent"], 75.0);
        assert!(memory_result(500, 800).is_err());
    }

    #[test]
    fn battery_distinguishes_charging_absence_and_unknown() {
        let mut status = SYSTEM_POWER_STATUS {
            ACLineStatus: 1,
            BatteryFlag: 8,
            BatteryLifePercent: 67,
            BatteryLifeTime: u32::MAX,
            ..Default::default()
        };
        let charging = battery_result(status);
        assert_eq!(charging["battery_percent"], 67);
        assert_eq!(charging["charging"], true);
        assert!(charging["remaining_seconds"].is_null());
        status.BatteryFlag = 128;
        assert_eq!(battery_result(status)["battery_present"], false);
        assert!(battery_result(status)["battery_percent"].is_null());
        status.BatteryFlag = 255;
        status.BatteryLifePercent = 255;
        status.ACLineStatus = 255;
        let unknown = battery_result(status);
        assert!(unknown["battery_present"].is_null());
        assert!(unknown["on_ac_power"].is_null());
        assert!(unknown["charging"].is_null());
    }

    #[test]
    fn volume_capacity_uses_bytes_and_preserves_caller_quota() {
        let result = capacity(DISK_SPACE_INFORMATION {
            ActualTotalAllocationUnits: 100,
            ActualAvailableAllocationUnits: 30,
            CallerAvailableAllocationUnits: 12,
            UsedAllocationUnits: 70,
            SectorsPerAllocationUnit: 8,
            BytesPerSector: 512,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(result["total_bytes"], 409_600);
        assert_eq!(result["available_bytes"], 49_152);
        assert_eq!(result["volume_free_bytes"], 122_880);
        assert_eq!(drive_filter(Some("c:")).unwrap(), Some(b'C'));
        assert!(drive_filter(Some("C:\\secret")).is_err());
    }

    #[test]
    fn windows_reports_live_resource_data_and_handles_an_unmounted_drive() {
        let cancel = ToolCancellation::default();
        let start = Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(memory().unwrap());
            std::hint::black_box(uptime());
        }
        eprintln!(
            "1000 memory and uptime pairs {} us",
            start.elapsed().as_micros()
        );
        let reading = cpu(&cancel).unwrap();
        assert!(reading["sample_ms"].as_u64().unwrap() >= 250);
        assert!((0.0..=100.0).contains(&reading["cpu_percent"].as_f64().unwrap()));
        assert!(memory().unwrap()["total_physical_bytes"].as_u64().unwrap() > 0);
        let before = uptime()["uptime_ms"].as_u64().unwrap();
        assert!(uptime()["uptime_ms"].as_u64().unwrap() >= before);
        assert!(battery().unwrap().get("battery_present").is_some());
        let start = Instant::now();
        let all = storage(DriveArgs { drive_letter: None }, &cancel).unwrap();
        eprintln!("mounted capacity {} us", start.elapsed().as_micros());
        let rows = all["drives"].as_array().unwrap();
        assert!(rows.iter().any(|row| {
            row["drive_type"] == "fixed"
                && row["capacity"]["total_bytes"]
                    .as_u64()
                    .is_some_and(|n| n > 0)
        }));
        let mask = unsafe { GetLogicalDrives() };
        if let Some(index) = (0..26).rev().find(|i| mask & (1 << i) == 0) {
            let result = storage(
                DriveArgs {
                    drive_letter: Some(char::from(b'A' + index).to_string()),
                },
                &cancel,
            )
            .unwrap();
            assert_eq!(result["requested_drive_mounted"], false);
            assert_eq!(result["drives"], json!([]));
        }
    }
}
