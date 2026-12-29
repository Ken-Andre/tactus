use serde::{Deserialize, Serialize};

/// Minimum free physical RAM required before spawning a disposable ONNX INT8 worker.
pub const ONNX_MIN_FREE_MB: u64 = 1_200;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SystemMemoryInfo {
    pub total_mb: u64,
    pub available_mb: u64,
    pub onnx_worker_allowed: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ProcessMemoryInfo {
    pub working_set_mb: f32,
    pub private_mb: f32,
}

#[cfg(windows)]
pub fn query_system_memory() -> SystemMemoryInfo {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut s = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut s) != 0 {
            let total_mb = s.ull_total_phys / (1024 * 1024);
            let available_mb = s.ull_avail_phys / (1024 * 1024);
            return SystemMemoryInfo {
                total_mb,
                available_mb,
                onnx_worker_allowed: available_mb >= ONNX_MIN_FREE_MB,
            };
        }
    }
    SystemMemoryInfo::default()
}

#[cfg(not(windows))]
pub fn query_system_memory() -> SystemMemoryInfo {
    SystemMemoryInfo::default()
}

#[cfg(windows)]
pub fn current_process_memory_mb() -> ProcessMemoryInfo {
    extern "system" {
        fn GetCurrentProcessId() -> u32;
    }
    let pid = unsafe { GetCurrentProcessId() };
    process_memory_mb(pid)
}

#[cfg(not(windows))]
pub fn current_process_memory_mb() -> ProcessMemoryInfo {
    ProcessMemoryInfo::default()
}

#[cfg(windows)]
pub fn process_memory_mb(pid: u32) -> ProcessMemoryInfo {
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
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut core::ffi::c_void;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return ProcessMemoryInfo::default();
        }
        let mut c = std::mem::zeroed::<ProcessMemoryCounters>();
        c.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let ok = K32GetProcessMemoryInfo(handle, &mut c, c.cb);
        CloseHandle(handle);
        if ok != 0 {
            let mib = 1024.0 * 1024.0;
            return ProcessMemoryInfo {
                working_set_mb: c.working_set_size as f32 / mib,
                private_mb: c.pagefile_usage as f32 / mib,
            };
        }
    }
    ProcessMemoryInfo::default()
}

#[cfg(not(windows))]
pub fn process_memory_mb(_pid: u32) -> ProcessMemoryInfo {
    ProcessMemoryInfo::default()
}

/// Zero-spawn process check via Win32 Toolhelp32 snapshot (never forks `tasklist.exe`).
#[cfg(windows)]
pub fn is_process_running(exe_name: &str) -> bool {
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: *mut core::ffi::c_void = -1isize as *mut core::ffi::c_void;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut core::ffi::c_void;
        fn Process32FirstW(snapshot: *mut core::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: *mut core::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    }

    let target = exe_name.to_lowercase();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry = std::mem::zeroed::<ProcessEntry32W>();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]).to_lowercase();
                if name == target {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn is_process_running(_exe_name: &str) -> bool {
    false
}
