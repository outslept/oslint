//! Best-effort peak working-set measurement for benchmark child processes.

use std::process::Child;

#[cfg(windows)]
#[allow(unsafe_code)]
fn peak_working_set(child: &Child) -> u64 {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    let mut counters = ProcessMemoryCounters {
        cb: size_of::<ProcessMemoryCounters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: `child` owns a live process handle, and `counters` is a valid,
    // correctly sized PROCESS_MEMORY_COUNTERS for the duration of the call.
    let ok = unsafe {
        GetProcessMemoryInfo(
            child.as_raw_handle(),
            &raw mut counters,
            size_of::<ProcessMemoryCounters>() as u32,
        )
    };
    if ok == 0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        counters.peak_working_set_size as u64
    }
}

#[cfg(not(windows))]
fn peak_working_set(_child: &Child) -> u64 {
    0
}

#[cfg(target_os = "linux")]
pub fn sample_peak(pid: u32) -> u64 {
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
        return 0;
    };
    for line in status.lines() {
        if let Some(value) = line.strip_prefix("VmHWM:") {
            let mut parts = value.split_whitespace();
            let Some(kilobytes) = parts.next().and_then(|value| value.parse::<u64>().ok()) else {
                return 0;
            };
            return kilobytes.saturating_mul(1024);
        }
    }
    0
}

#[cfg(not(target_os = "linux"))]
pub fn sample_peak(_pid: u32) -> u64 {
    0
}

pub fn child_peak(child: &Child) -> u64 {
    peak_working_set(child)
}
