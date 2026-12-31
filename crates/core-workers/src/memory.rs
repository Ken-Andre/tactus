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

/// Return all running PIDs whose executable name matches `exe_name` (case-insensitive).
#[cfg(windows)]
pub fn find_process_pids(exe_name: &str) -> Vec<u32> {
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
    let mut pids = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return pids;
        }
        let mut entry = std::mem::zeroed::<ProcessEntry32W>();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]).to_lowercase();
                if name == target {
                    pids.push(entry.th32_process_id);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    pids
}

#[cfg(not(windows))]
pub fn find_process_pids(_exe_name: &str) -> Vec<u32> {
    Vec::new()
}

/// Zero-spawn process check via Win32 Toolhelp32 snapshot (never forks `tasklist.exe`).
pub fn is_process_running(exe_name: &str) -> bool {
    !find_process_pids(exe_name).is_empty()
}

/// Restore and bring to foreground the first visible top-level window belonging to `pid`.
#[cfg(windows)]
pub fn focus_process_window(pid: u32) -> bool {
    struct SearchCtx {
        target_pid: u32,
        found_hwnd: isize,
    }
    const SW_RESTORE: i32 = 9;
    extern "system" {
        fn EnumWindows(
            cb: extern "system" fn(isize, isize) -> i32,
            lparam: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }
    extern "system" fn enum_cb(hwnd: isize, lparam: isize) -> i32 {
        let ctx = unsafe { &mut *(lparam as *mut SearchCtx) };
        let mut wpid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut wpid);
            if wpid == ctx.target_pid && IsWindowVisible(hwnd) != 0 {
                ctx.found_hwnd = hwnd;
                return 0; // stop enumerating
            }
        }
        1
    }

    let mut ctx = SearchCtx {
        target_pid: pid,
        found_hwnd: 0,
    };
    unsafe {
        EnumWindows(enum_cb, (&mut ctx as *mut SearchCtx) as isize);
        if ctx.found_hwnd != 0 {
            ShowWindow(ctx.found_hwnd, SW_RESTORE);
            SetForegroundWindow(ctx.found_hwnd);
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn focus_process_window(_pid: u32) -> bool {
    false
}

/// Returns `(left, top, width, height)` of the primary monitor work area (excluding taskbar) in physical pixels.
#[cfg(windows)]
pub fn primary_work_area() -> Option<(i32, i32, i32, i32)> {
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    const SPI_GETWORKAREA: u32 = 0x0030;
    extern "system" {
        fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut core::ffi::c_void,
            f_win_ini: u32,
        ) -> i32;
    }
    let mut rect = Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            (&mut rect as *mut Rect) as *mut core::ffi::c_void,
            0,
        ) != 0
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            return Some((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top));
        }
    }
    None
}

#[cfg(not(windows))]
pub fn primary_work_area() -> Option<(i32, i32, i32, i32)> {
    None
}

/// Returns `(output_device_count, input_device_count)` via lightweight Win32 `winmm.dll` (zero `cpal`).
#[cfg(windows)]
pub fn count_win32_audio_devices() -> (u32, u32) {
    #[link(name = "winmm")]
    extern "system" {
        fn waveOutGetNumDevs() -> u32;
        fn waveInGetNumDevs() -> u32;
    }
    unsafe { (waveOutGetNumDevs(), waveInGetNumDevs()) }
}

#[cfg(not(windows))]
pub fn count_win32_audio_devices() -> (u32, u32) {
    (0, 0)
}

/// Returns `true` if Windows AppsUseLightTheme registry key is 0 (dark mode).
#[cfg(windows)]
pub fn windows_prefers_dark_mode() -> bool {
    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut u8,
            pcb_data: *mut u32,
        ) -> i32;
    }
    let sub: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let val: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size: u32 = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32) as *mut u8,
            &mut size,
        )
    };
    status == 0 && data == 0
}

#[cfg(not(windows))]
pub fn windows_prefers_dark_mode() -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceProfile {
    pub name: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub comfort_low: u8,
    pub comfort_high: u8,
    pub fach: String,
}

pub fn load_voice_profiles() -> Vec<VoiceProfile> {
    let p = crate::cache::tactus_data_dir().join("voice_profiles.json");
    let Ok(txt) = std::fs::read_to_string(p) else {
        return Vec::new();
    };
    serde_json::from_str(&txt).unwrap_or_default()
}

pub fn save_voice_profile(profile: VoiceProfile) -> Result<(), String> {
    let dir = crate::cache::tactus_data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Création dossier profils : {e}"))?;
    let mut list = load_voice_profiles();
    if let Some(existing) = list.iter_mut().find(|v| v.name == profile.name) {
        *existing = profile;
    } else {
        list.push(profile);
    }
    let txt = serde_json::to_string_pretty(&list).map_err(|e| format!("JSON profils : {e}"))?;
    std::fs::write(dir.join("voice_profiles.json"), txt)
        .map_err(|e| format!("Écriture profils : {e}"))
}

/// Returns `(running_child_app_count, total_working_set_mb_including_toolbox)`.
pub fn suite_memory_summary(app_exes: &[&str]) -> (usize, f32) {
    let mut total_ws = current_process_memory_mb().working_set_mb;
    let mut running_apps = 0usize;
    for exe in app_exes {
        let pids = find_process_pids(exe);
        if !pids.is_empty() {
            running_apps += 1;
            for pid in pids {
                total_ws += process_memory_mb(pid).working_set_mb;
            }
        }
    }
    (running_apps, total_ws)
}
