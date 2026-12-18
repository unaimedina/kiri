//! Live system usage for the notch's System panel.
//!
//! Everything here samples on demand: the frontend polls only while the panel
//! is open. CPU and GPU come from PDH counters; memory, disk and network come
//! from the Win32 calls the status widgets already use. No hardware-monitor
//! driver or new dependency is involved.

use serde::Serialize;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Serialize, Default, Debug)]
pub struct SystemSnapshot {
    pub cpu_percent: u32,
    pub cpu_cores: u32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    pub net_down_bps: u64,
    pub net_up_bps: u64,
    /// The busiest GPU engine, the way Task Manager reports overall GPU use.
    /// `None` when Windows exposes no GPU performance counters on this machine.
    pub gpu_percent: Option<u32>,
}

// PDH handles are raw pointers, so keep them as `usize` in the static. Only the
// System panel queries them, and they live for the process lifetime.
#[derive(Default)]
struct PdhCounters {
    query: usize,
    cpu_total: usize,
    gpu: usize,
}

static PDH: Mutex<Option<PdhCounters>> = Mutex::new(None);

fn windows_directory() -> &'static str {
    static DIRECTORY: OnceLock<String> = OnceLock::new();
    DIRECTORY.get_or_init(|| unsafe {
        use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
        let mut buffer = [0u16; 260];
        let length = GetWindowsDirectoryW(Some(&mut buffer));
        if length == 0 || length as usize >= buffer.len() {
            "C:\\Windows".to_string()
        } else {
            String::from_utf16_lossy(&buffer[..length as usize])
        }
    })
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn add_counter(query: usize, path: &str) -> usize {
    use windows::core::PCWSTR;
    use windows::Win32::System::Performance::{PdhAddEnglishCounterW, PDH_HCOUNTER, PDH_HQUERY};

    let path = wide(path);
    let mut counter = PDH_HCOUNTER::default();
    if PdhAddEnglishCounterW(
        PDH_HQUERY(query as *mut _),
        PCWSTR(path.as_ptr()),
        0,
        &mut counter,
    ) == 0
    {
        counter.0 as usize
    } else {
        0
    }
}

unsafe fn open_pdh() -> PdhCounters {
    use windows::core::PCWSTR;
    use windows::Win32::System::Performance::{PdhOpenQueryW, PDH_HQUERY};

    let mut query = PDH_HQUERY::default();
    if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
        return PdhCounters::default();
    }
    let query = query.0 as usize;

    let mut cpu_total = add_counter(query, r"\Processor Information(_Total)\% Processor Utility");
    if cpu_total == 0 {
        // Older builds only expose the classic processor object.
        cpu_total = add_counter(query, r"\Processor(_Total)\% Processor Time");
    }

    PdhCounters {
        query,
        cpu_total,
        gpu: add_counter(query, r"\GPU Engine(*)\Utilization Percentage"),
    }
}

unsafe fn read_scalar(handle: usize) -> Option<f64> {
    use windows::Win32::System::Performance::{
        PdhGetFormattedCounterValue, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    };

    if handle == 0 {
        return None;
    }
    let mut value = PDH_FMT_COUNTERVALUE::default();
    if PdhGetFormattedCounterValue(
        PDH_HCOUNTER(handle as *mut _),
        PDH_FMT_DOUBLE,
        None,
        &mut value,
    ) != 0
    {
        return None;
    }
    if value.CStatus != 0 && value.CStatus != 1 {
        return None;
    }
    let value = unsafe { value.Anonymous.doubleValue };
    value.is_finite().then_some(value.max(0.0))
}

unsafe fn read_array(handle: usize) -> Vec<(String, f64)> {
    use windows::Win32::System::Performance::{
        PdhGetFormattedCounterArrayW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
        PDH_MORE_DATA,
    };

    if handle == 0 {
        return Vec::new();
    }

    let mut size = 0u32;
    let mut count = 0u32;
    let status = PdhGetFormattedCounterArrayW(
        PDH_HCOUNTER(handle as *mut _),
        PDH_FMT_DOUBLE,
        &mut size,
        &mut count,
        None,
    );
    if status != PDH_MORE_DATA || size == 0 {
        return Vec::new();
    }

    let item_size = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let capacity = (size as usize).div_ceil(item_size);
    let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); capacity];
    let status = PdhGetFormattedCounterArrayW(
        PDH_HCOUNTER(handle as *mut _),
        PDH_FMT_DOUBLE,
        &mut size,
        &mut count,
        Some(buffer.as_mut_ptr()),
    );
    if status != 0 || count as usize > capacity {
        return Vec::new();
    }

    let items = unsafe { std::slice::from_raw_parts(buffer.as_ptr(), count as usize) };
    items
        .iter()
        .filter_map(|item| {
            let name = unsafe { item.szName.to_string() }.ok()?;
            if item.FmtValue.CStatus != 0 && item.FmtValue.CStatus != 1 {
                return None;
            }
            let value = unsafe { item.FmtValue.Anonymous.doubleValue };
            value.is_finite().then_some((name, value.max(0.0)))
        })
        .collect()
}

fn fallback_cpu_percent() -> u32 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;

    static LAST: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);

    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
            return 0;
        }
    }
    let ticks = |time: FILETIME| ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
    let current = (ticks(idle), ticks(kernel), ticks(user));
    let mut last = match LAST.lock() {
        Ok(last) => last,
        Err(_) => return 0,
    };
    let Some((idle, kernel, user)) = *last else {
        *last = Some(current);
        return 0;
    };
    *last = Some(current);

    let idle = current.0.saturating_sub(idle);
    let total = current
        .1
        .saturating_sub(kernel)
        .saturating_add(current.2.saturating_sub(user));
    if total == 0 {
        return 0;
    }
    (((total.saturating_sub(idle)) * 100) / total).min(100) as u32
}

fn round_percent(value: f64) -> u32 {
    value.round().clamp(0.0, 100.0) as u32
}

fn sample_metrics() -> SystemSnapshot {
    use windows::Win32::System::Performance::{PdhCollectQueryData, PDH_HQUERY};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut snapshot = SystemSnapshot::default();

    let (cpu_total, gpu) = {
        let mut guard = match PDH.lock() {
            Ok(guard) => guard,
            Err(_) => return snapshot,
        };
        if guard.is_none() {
            *guard = Some(unsafe { open_pdh() });
        }
        let counters = guard.as_ref().expect("PDH counters were just initialized");
        if counters.query == 0
            || unsafe { PdhCollectQueryData(PDH_HQUERY(counters.query as *mut _)) } != 0
        {
            (None, None)
        } else {
            let cpu_total = unsafe { read_scalar(counters.cpu_total) };
            let gpu = if counters.gpu == 0 {
                None
            } else {
                let busiest = unsafe { read_array(counters.gpu) }
                    .into_iter()
                    .filter(|(name, _)| !name.ends_with("_Total"))
                    .map(|(_, value)| value)
                    .fold(0.0, f64::max);
                Some(round_percent(busiest))
            };
            (cpu_total, gpu)
        }
    };

    snapshot.cpu_percent = cpu_total
        .map(round_percent)
        .unwrap_or_else(fallback_cpu_percent);
    snapshot.cpu_cores = std::thread::available_parallelism()
        .map(|count| count.get() as u32)
        .unwrap_or(1);
    snapshot.gpu_percent = gpu;

    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
        snapshot.memory_total_bytes = memory.ullTotalPhys;
        let available = memory.ullAvailPhys.min(memory.ullTotalPhys);
        snapshot.memory_used_bytes = memory.ullTotalPhys.saturating_sub(available);
    }

    let windows = windows_directory();
    let root = format!("{}\\", windows.chars().take(2).collect::<String>());
    let root = wide(&root);
    let mut free = 0u64;
    let mut total = 0u64;
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        if GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&mut free),
            Some(&mut total),
            None,
        )
        .is_ok()
        {
            snapshot.disk_free_bytes = free;
            snapshot.disk_total_bytes = total;
        }
    }

    if let Ok((up, down)) = network_speed() {
        snapshot.net_up_bps = up;
        snapshot.net_down_bps = down;
    }
    snapshot
}

/// One sample of CPU, GPU, memory, disk and network usage. Blocking (PDH).
pub fn snapshot() -> SystemSnapshot {
    sample_metrics()
}

// --- Metrics for the status widgets ---

/// Total CPU use since the previous call, percent.
pub fn cpu_usage() -> Result<u32, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_IDLE: AtomicU64 = AtomicU64::new(0);
    static LAST_KERNEL: AtomicU64 = AtomicU64::new(0);
    static LAST_USER: AtomicU64 = AtomicU64::new(0);

    unsafe {
        let mut idle = windows::Win32::Foundation::FILETIME::default();
        let mut kernel = windows::Win32::Foundation::FILETIME::default();
        let mut user = windows::Win32::Foundation::FILETIME::default();
        windows::Win32::System::Threading::GetSystemTimes(
            Some(&mut idle),
            Some(&mut kernel),
            Some(&mut user),
        )
        .map_err(|e| format!("GetSystemTimes failed: {e}"))?;

        let idle_u64 = (idle.dwHighDateTime as u64) << 32 | idle.dwLowDateTime as u64;
        let kernel_u64 = (kernel.dwHighDateTime as u64) << 32 | kernel.dwLowDateTime as u64;
        let user_u64 = (user.dwHighDateTime as u64) << 32 | user.dwLowDateTime as u64;

        let prev_idle = LAST_IDLE.swap(idle_u64, Ordering::Relaxed);
        let prev_kernel = LAST_KERNEL.swap(kernel_u64, Ordering::Relaxed);
        let prev_user = LAST_USER.swap(user_u64, Ordering::Relaxed);

        let idle_delta = idle_u64.saturating_sub(prev_idle);
        let kernel_delta = kernel_u64.saturating_sub(prev_kernel);
        let user_delta = user_u64.saturating_sub(prev_user);
        let total = kernel_delta + user_delta;

        if total == 0 {
            return Ok(0);
        }
        let usage = ((total - idle_delta) * 100) / total;
        Ok(usage as u32)
    }
}

/// Memory load, percent.
pub fn ram_usage() -> Result<f32, String> {
    unsafe {
        let mut mem = windows::Win32::System::SystemInformation::MEMORYSTATUSEX::default();
        mem.dwLength =
            std::mem::size_of::<windows::Win32::System::SystemInformation::MEMORYSTATUSEX>() as u32;
        windows::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut mem)
            .map_err(|e| format!("GlobalMemoryStatusEx failed: {e}"))?;
        Ok(mem.dwMemoryLoad as f32)
    }
}

/// Free space on C:, GiB.
pub fn disk_space() -> Result<u64, String> {
    unsafe {
        let mut free_bytes = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free = 0u64;
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::w!("C:\\"),
            Some(&mut free_bytes),
            Some(&mut total_bytes),
            Some(&mut total_free),
        )
        .map_err(|e| format!("GetDiskFreeSpaceEx failed: {e}"))?;
        Ok(free_bytes / (1024 * 1024 * 1024))
    }
}

/// (upload, download) bytes per second since the previous call.
pub fn network_speed() -> Result<(u64, u64), String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static LAST_SAMPLE: OnceLock<Mutex<Option<(Instant, u64, u64)>>> = OnceLock::new();

    let (mut total_in, mut total_out) = (0u64, 0u64);
    unsafe {
        // GetIfTable2 allocates the table and writes its address here.
        let mut out = std::mem::MaybeUninit::<
            *mut windows::Win32::NetworkManagement::IpHelper::MIB_IF_TABLE2,
        >::uninit();
        let ret = windows::Win32::NetworkManagement::IpHelper::GetIfTable2(out.as_mut_ptr());
        if !ret.is_ok() {
            return Err(format!("GetIfTable2 failed: {ret:?}"));
        }
        let Some(table) = std::ptr::NonNull::new(out.assume_init()) else {
            return Err("GetIfTable2 returned no table".to_string());
        };
        let table_ptr = table.as_ptr();
        // `Table` is declared with one element but holds `NumEntries` rows, so
        // read them through a pointer to the whole allocation, not the array.
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table_ptr).Table)
                .cast::<windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            table.as_ref().NumEntries as usize,
        );
        for row in rows {
            total_in = total_in.saturating_add(row.InOctets);
            total_out = total_out.saturating_add(row.OutOctets);
        }
        windows::Win32::NetworkManagement::IpHelper::FreeMibTable(table_ptr as *const _);
    }

    let now = Instant::now();
    let mut last = LAST_SAMPLE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|e| e.to_string())?;
    let speed = if let Some((previous, sent, recv)) = *last {
        let elapsed_ms = now.duration_since(previous).as_millis().max(1);
        let rate = |current: u64, previous: u64| {
            ((current.saturating_sub(previous) as u128 * 1000) / elapsed_ms).min(u64::MAX as u128)
                as u64
        };
        (rate(total_out, sent), rate(total_in, recv))
    } else {
        (0, 0)
    };
    *last = Some((now, total_out, total_in));
    Ok(speed)
}

fn open_uri(uri: &str) {
    let _ = crate::util::open_path(uri);
}

/// Windows' Sound settings.
pub fn open_sound_settings() {
    open_uri("ms-settings:sound");
}

/// Windows' notification center.
pub fn open_notification_center() {
    open_uri("ms-actioncenter:");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SystemAction {
    TaskManager,
    DiskManagement,
    DeviceManager,
    ComputerManagement,
    Settings,
    TaskbarSettings,
    InstalledApps,
    PowerOptions,
    NetworkConnections,
    TaskView,
}

/// Opens a Windows system tool or settings page.
pub fn open_system_action(action: SystemAction) -> Result<(), String> {
    unsafe {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let mut directory = [0u16; 32768];
        let length =
            windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut directory));
        if length == 0 || length as usize >= directory.len() {
            return Err("Windows system directory is unavailable.".into());
        }
        let system = String::from_utf16_lossy(&directory[..length as usize]);
        let (file, args) = match action {
            SystemAction::TaskManager => (format!("{system}\\Taskmgr.exe"), String::new()),
            SystemAction::DiskManagement => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\diskmgmt.msc\""),
            ),
            SystemAction::DeviceManager => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\devmgmt.msc\""),
            ),
            SystemAction::ComputerManagement => (
                format!("{system}\\mmc.exe"),
                format!("\"{system}\\compmgmt.msc\""),
            ),
            SystemAction::Settings => ("ms-settings:".into(), String::new()),
            SystemAction::TaskbarSettings => ("ms-settings:taskbar".into(), String::new()),
            SystemAction::InstalledApps => ("ms-settings:appsfeatures".into(), String::new()),
            SystemAction::PowerOptions => ("ms-settings:powersleep".into(), String::new()),
            SystemAction::NetworkConnections => ("ms-settings:network".into(), String::new()),
            // Task View's shell folder opens Task View like the taskbar's
            // button, without sending Win+Tab, which a held Ctrl or Shift
            // would turn into a different shortcut.
            SystemAction::TaskView => (
                "explorer.exe".into(),
                "shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}".into(),
            ),
        };
        let file: Vec<u16> = file.encode_utf16().chain(Some(0)).collect();
        let args: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
        let result = ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(file.as_ptr()),
            windows::core::PCWSTR(args.as_ptr()),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if result.0 as usize <= 32 {
            Err("Windows could not open this system tool.".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn samples_system_usage() {
        let _ = sample_metrics();
        std::thread::sleep(Duration::from_millis(250));
        let snapshot = sample_metrics();

        assert!(snapshot.memory_total_bytes > 0);
        assert!(snapshot.memory_used_bytes <= snapshot.memory_total_bytes);
        assert!(snapshot.disk_total_bytes > 0);
        assert!(snapshot.cpu_cores > 0);
        assert!(snapshot.cpu_percent <= 100);
        if let Some(gpu) = snapshot.gpu_percent {
            assert!(gpu <= 100);
        }
    }
}
