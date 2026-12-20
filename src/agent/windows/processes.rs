use super::{
    Handle, cancelled, collection, label, limit, query, resources::logical_processors, sample_wait,
    ticks, wide_label,
};
use crate::agent::tools::{ToolCancellation, ToolError, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{mem::size_of, time::Instant};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, FILETIME, GetLastError},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

const MAX_PROCESS_SCAN: usize = 4096;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::agent) enum Sort {
    Name,
    Memory,
    Cpu,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct ListArgs {
    pub name_contains: Option<String>,
    pub sort_by: Sort,
    pub limit: u32,
}

#[derive(Serialize)]
struct Process {
    pid: u32,
    name: String,
    working_set_bytes: Option<u64>,
    cpu_percent_of_system: Option<f64>,
}

struct CpuSample {
    handle: Handle,
    started_at: Instant,
    initial_ticks: u64,
}

impl CpuSample {
    fn start(handle: Handle) -> Option<Self> {
        Some(Self {
            initial_ticks: cpu_ticks(&handle)?,
            started_at: Instant::now(),
            handle,
        })
    }

    fn finish(self, logical: u32) -> Option<f64> {
        let delta = cpu_ticks(&self.handle)?.checked_sub(self.initial_ticks)?;
        let capacity = self.started_at.elapsed().as_secs_f64() * 10_000_000.0 * f64::from(logical);
        (capacity > 0.0).then(|| (1000.0 * (delta as f64 / capacity).min(1.0)).round() / 10.0)
    }
}

pub(in crate::agent) fn list(args: ListArgs, cancel: &ToolCancellation) -> ToolResult<Value> {
    let cap = limit(args.limit)?;
    let filter = args.name_contains.as_deref().map(query).transpose()?;
    let snapshot = Handle::from_raw(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
        .ok_or(ToolError::WindowsApi(
            "Windows could not take a process snapshot.",
        ))?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot.raw(), &mut entry) } == 0 {
        return Err(ToolError::WindowsApi(
            "Windows could not read the process snapshot.",
        ));
    }
    let mut rows = Vec::new();
    let mut samples = Vec::new();
    let mut read = 0;
    let mut partial = loop {
        cancelled(cancel)?;
        read += 1;
        if let Some(name) = wide_label(&entry.szExeFile, 96)
            && matches_name(&name, filter.as_deref())
            && entry.th32ProcessID != 0
        {
            let pid = entry.th32ProcessID;
            // Read metrics only when the snapshot identity matches the opened process.
            let handle = open(pid).filter(|handle| {
                image_name(handle).is_some_and(|actual| actual.eq_ignore_ascii_case(&name))
            });
            let working_set_bytes = handle.as_ref().and_then(memory);
            if matches!(args.sort_by, Sort::Cpu)
                && let Some(sample) = handle.and_then(CpuSample::start)
            {
                samples.push((rows.len(), sample));
            }
            rows.push(Process {
                pid,
                name,
                working_set_bytes,
                cpu_percent_of_system: None,
            });
        }
        let more = unsafe { Process32NextW(snapshot.raw(), &mut entry) };
        if more == 0 {
            break unsafe { GetLastError() } != ERROR_NO_MORE_FILES;
        }
        if read >= MAX_PROCESS_SCAN {
            break true;
        }
    };
    drop(snapshot);

    if !samples.is_empty() {
        sample_wait(Instant::now(), cancel)?;
        let logical = logical_processors();
        for (index, sample) in samples {
            cancelled(cancel)?;
            rows[index].cpu_percent_of_system = sample.finish(logical);
        }
    }
    sort_rows(&mut rows, args.sort_by);
    let sample_cpu = matches!(args.sort_by, Sort::Cpu);
    partial |= rows.iter().take(cap).any(|row| {
        row.working_set_bytes.is_none() || (sample_cpu && row.cpu_percent_of_system.is_none())
    });
    let mut result = collection("processes", rows, cap, partial);
    result["cpu_sampled"] = serde_json::json!(sample_cpu && samples_available(&result));
    Ok(result)
}

fn samples_available(result: &Value) -> bool {
    result["processes"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|row| row["cpu_percent_of_system"].is_number())
    })
}

fn sort_rows(rows: &mut [Process], sort: Sort) {
    rows.sort_unstable_by(|a, b| {
        let metric = match sort {
            Sort::Name => std::cmp::Ordering::Equal,
            Sort::Memory => b.working_set_bytes.cmp(&a.working_set_bytes),
            Sort::Cpu => b
                .cpu_percent_of_system
                .partial_cmp(&a.cpu_percent_of_system)
                .unwrap_or(std::cmp::Ordering::Equal),
        };
        metric
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.pid.cmp(&b.pid))
    });
}

fn matches_name(name: &str, filter: Option<&str>) -> bool {
    filter.is_none_or(|needle| name.to_lowercase().contains(needle))
}

pub(in crate::agent) fn open(pid: u32) -> Option<Handle> {
    Handle::from_raw(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
}

pub(in crate::agent) fn image_name(handle: &Handle) -> Option<String> {
    let path = image_path(handle)?;
    label(path.rsplit(['\\', '/']).next()?, 96)
}

pub(in crate::agent) fn image_path(handle: &Handle) -> Option<String> {
    let mut buffer = [0u16; 2048];
    let mut len = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle.raw(), 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(buffer.get(..len as usize)?))
}

fn memory(handle: &Handle) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    (unsafe { K32GetProcessMemoryInfo(handle.raw(), &mut counters, counters.cb) } != 0)
        .then_some(counters.WorkingSetSize as u64)
}

fn cpu_ticks(handle: &Handle) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            handle.raw(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
        || ticks(exit) != 0
    {
        return None;
    }
    ticks(kernel).checked_add(ticks(user))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_sorting_keeps_unknown_metrics_after_zero_and_truncates() {
        let mut rows = vec![
            Process {
                pid: 1,
                name: "unavailable.exe".into(),
                working_set_bytes: None,
                cpu_percent_of_system: None,
            },
            Process {
                pid: 2,
                name: "big.exe".into(),
                working_set_bytes: Some(4096),
                cpu_percent_of_system: Some(0.0),
            },
            Process {
                pid: 3,
                name: "busy.exe".into(),
                working_set_bytes: Some(2048),
                cpu_percent_of_system: Some(5.0),
            },
        ];
        sort_rows(&mut rows, Sort::Memory);
        assert_eq!(rows[0].pid, 2);
        sort_rows(&mut rows, Sort::Cpu);
        assert_eq!(rows[0].pid, 3);
        assert_eq!(rows[2].pid, 1);
        let result = collection("processes", rows, 2, false);
        assert_eq!(result["processes"].as_array().unwrap().len(), 2);
        assert_eq!(result["truncated"], true);
        assert!(matches_name("Fixture.EXE", Some("fixture")));
        assert!(!matches_name("different.exe", Some("fixture")));
    }

    #[test]
    fn windows_process_snapshot_finds_this_process_using_limited_access() {
        let pid = std::process::id();
        let handle = open(pid).unwrap();
        let name = image_name(&handle).unwrap();
        assert!(memory(&handle).unwrap() > 0);
        assert!(open(u32::MAX).is_none()); // A vanished or inaccessible PID has no metrics.
        let result = list(
            ListArgs {
                name_contains: Some(name),
                sort_by: Sort::Cpu,
                limit: 32,
            },
            &ToolCancellation::default(),
        )
        .unwrap();
        let rows = result["processes"].as_array().unwrap();
        assert!(
            rows.iter()
                .any(|row| row["pid"] == pid && row["cpu_percent_of_system"].is_number())
        );
    }
}
