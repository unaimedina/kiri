//! Usage numbers of the computer, and shortcuts to Windows' own tools.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{
    GetSystemDirectoryW, GetWindowsDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::util::{open_path, shell_execute};

mod counters;

#[derive(Clone, Default, Debug)]
pub struct SystemSnapshot {
    pub cpu_percent: u32,
    pub cpu_cores: u32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    /// Bytes per second.
    pub net_down_bps: u64,
    /// Bytes per second.
    pub net_up_bps: u64,
    /// `None` without a GPU that reports its use.
    pub gpu_percent: Option<u32>,
}

// ---- Processor ----

/// Processor time since the computer started, in 100 ns units.
#[derive(Clone, Copy, Default)]
struct CpuTimes {
    idle: u64,
    /// Kernel (which includes the idle time) and user.
    total: u64,
}

impl CpuTimes {
    fn now() -> Result<Self> {
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        // SAFETY: plain out parameters.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }?;
        let ticks =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Ok(Self {
            idle: ticks(idle),
            total: ticks(kernel).saturating_add(ticks(user)),
        })
    }

    fn percent_since(self, before: Self) -> u32 {
        let total = self.total.saturating_sub(before.total);
        let busy = total.saturating_sub(self.idle.saturating_sub(before.idle));
        let percent = u128::from(busy) * 100 / u128::from(total.max(1));
        percent.min(100) as u32
    }
}

/// Measures between one call and the next.
struct CpuMeter(Mutex<CpuTimes>);

impl CpuMeter {
    const fn new() -> Self {
        Self(Mutex::new(CpuTimes { idle: 0, total: 0 }))
    }

    fn percent(&self) -> Result<u32> {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let now = CpuTimes::now()?;
        Ok(now.percent_since(std::mem::replace(&mut *last, now)))
    }
}

/// Percent since the previous call; the first time, since the computer started.
pub fn cpu_usage() -> std::result::Result<u32, String> {
    static METER: CpuMeter = CpuMeter::new();
    METER
        .percent()
        .map_err(|error| format!("GetSystemTimes failed: {error}"))
}

// ---- Memory and disk ----

fn memory() -> Result<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` is set.
    unsafe { GlobalMemoryStatusEx(&mut status) }?;
    Ok(status)
}

/// Percent of the physical memory in use.
pub fn ram_usage() -> std::result::Result<f32, String> {
    memory()
        .map(|status| status.dwMemoryLoad as f32)
        .map_err(|error| format!("GlobalMemoryStatusEx failed: {error}"))
}

/// Free (for this user) and total bytes of the drive of a folder.
fn disk(folder: &HSTRING) -> Result<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    // SAFETY: plain out parameters.
    unsafe { GetDiskFreeSpaceExW(folder, Some(&mut free), Some(&mut total), None) }?;
    Ok((free, total))
}

/// Free space in `C:`, in whole GiB.
pub fn disk_space() -> std::result::Result<u64, String> {
    disk(&HSTRING::from("C:\\"))
        .map(|(free, _)| free >> 30)
        .map_err(|error| format!("GetDiskFreeSpaceEx failed: {error}"))
}

fn directory(ask: impl Fn(&mut [u16]) -> u32) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let length = ask(&mut path) as usize;
    (1..path.len())
        .contains(&length)
        .then(|| String::from_utf16_lossy(&path[..length]).into())
}

fn windows_drive() -> HSTRING {
    // SAFETY: writes within the buffer.
    directory(|buffer| unsafe { GetWindowsDirectoryW(Some(buffer)) })
        .and_then(|path| Some(path.ancestors().last()?.as_os_str().into()))
        .unwrap_or_else(|| "C:\\".into())
}

// ---- Network ----

/// Bytes sent and received so far.
type Traffic = (u64, u64);

/// Adds up the network cards. Windows also lists the filters and virtual adapters on top of them,
/// which see the same bytes again.
fn count<'a>(rows: impl Iterator<Item = &'a MIB_IF_ROW2> + Clone) -> Traffic {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    let is_card = |row: &&MIB_IF_ROW2| {
        row.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER) == HARDWARE
    };
    let add = |(sent, received): Traffic, row: &MIB_IF_ROW2| {
        (
            sent.saturating_add(row.OutOctets),
            received.saturating_add(row.InOctets),
        )
    };
    if rows.clone().any(|row| is_card(&row)) {
        rows.filter(is_card).fold((0, 0), add)
    } else {
        rows.fold((0, 0), add)
    }
}

/// Shows every network interface of Windows, physical or not, to `look`.
pub(crate) fn with_interfaces<T>(
    look: impl FnOnce(&[MIB_IF_ROW2]) -> T,
) -> std::result::Result<T, String> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: the table holds `NumEntries` rows, although it is declared with one, until it is
    // freed; the pointer to the rows comes from the whole allocation.
    unsafe {
        GetIfTable2(&mut table)
            .ok()
            .map_err(|error| format!("GetIfTable2 failed: {error}"))?;
        if table.is_null() {
            return Err("GetIfTable2 returned no table".into());
        }
        let rows = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
        let answer = look(std::slice::from_raw_parts(
            rows,
            (*table).NumEntries as usize,
        ));
        FreeMibTable(table.cast_const().cast());
        Ok(answer)
    }
}

fn per_second(before: u64, now: u64, elapsed: Duration) -> u64 {
    let bytes = u128::from(now.saturating_sub(before));
    u64::try_from(bytes * 1000 / elapsed.as_millis().max(1)).unwrap_or(u64::MAX)
}

/// Bytes per second sent and received since the previous call, whoever made it.
pub fn network_speed() -> std::result::Result<(u64, u64), String> {
    static LAST: Mutex<Option<(Instant, Traffic)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let (sent, received) = with_interfaces(|rows| count(rows.iter()))?;
    let now = Instant::now();
    let previous = last.replace((now, (sent, received)));
    Ok(previous.map_or((0, 0), |(at, (sent_then, received_then))| {
        let elapsed = now - at;
        (
            per_second(sent_then, sent, elapsed),
            per_second(received_then, received, elapsed),
        )
    }))
}

/// Everything at once. What can't be read is zero.
pub fn snapshot() -> SystemSnapshot {
    static FALLBACK: CpuMeter = CpuMeter::new();
    let counters = counters::sample();
    let memory = memory().unwrap_or_default();
    let (disk_free_bytes, disk_total_bytes) = disk(&windows_drive()).unwrap_or_default();
    let (net_up_bps, net_down_bps) = network_speed().unwrap_or_default();
    SystemSnapshot {
        cpu_percent: counters
            .cpu
            .unwrap_or_else(|| FALLBACK.percent().unwrap_or(0)),
        cpu_cores: std::thread::available_parallelism().map_or(1, |cores| cores.get() as u32),
        memory_used_bytes: memory.ullTotalPhys.saturating_sub(memory.ullAvailPhys),
        memory_total_bytes: memory.ullTotalPhys,
        disk_free_bytes,
        disk_total_bytes,
        net_down_bps,
        net_up_bps,
        gpu_percent: counters.gpu,
    }
}

// ---- Animations ----

/// Whether the user wants animations ("Animation effects" in Windows' settings). Rune's own
/// motion already follows it; ask here before moving something by hand or waiting for it.
pub fn animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: Windows writes one BOOL, which lives through the call.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_err() || enabled.as_bool()
}

// ---- Windows' tools ----

pub fn open_sound_settings() {
    let _ = open_path("ms-settings:sound");
}

pub fn open_notification_center() {
    let _ = open_path("ms-actioncenter:");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Shows the desktop, or brings the windows back.
    ShowDesktop,
}

/// What to launch for each action.
enum Launch {
    Page(&'static str),
    /// A program in the system folder; its full path keeps another with that name from running.
    Tool(&'static str),
    /// A snap-in of the management console, in the system folder.
    Console(&'static str),
    Explorer(&'static str),
}

impl SystemAction {
    fn launch(self) -> Launch {
        match self {
            Self::TaskManager => Launch::Tool("Taskmgr.exe"),
            Self::DiskManagement => Launch::Console("diskmgmt.msc"),
            Self::DeviceManager => Launch::Console("devmgmt.msc"),
            Self::ComputerManagement => Launch::Console("compmgmt.msc"),
            Self::Settings => Launch::Page("ms-settings:"),
            Self::TaskbarSettings => Launch::Page("ms-settings:taskbar"),
            Self::InstalledApps => Launch::Page("ms-settings:appsfeatures"),
            Self::PowerOptions => Launch::Page("ms-settings:powersleep"),
            Self::NetworkConnections => Launch::Page("ms-settings:network"),
            // Simulating Win+Tab would mix with any key held down.
            Self::TaskView => Launch::Explorer("shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}"),
            Self::ShowDesktop => Launch::Explorer("shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}"),
        }
    }
}

impl Launch {
    /// The file and its parameters. `system` is only asked for when needed.
    fn command(
        self,
        system: impl FnOnce() -> Option<PathBuf>,
    ) -> std::result::Result<(String, Option<String>), String> {
        let in_system = |files: &[&str]| -> std::result::Result<Vec<String>, String> {
            let folder = system().ok_or("Windows system directory is unavailable.")?;
            let full = |file: &&str| folder.join(file).to_string_lossy().into_owned();
            Ok(files.iter().map(full).collect())
        };
        Ok(match self {
            Self::Page(uri) => (uri.into(), None),
            Self::Explorer(folder) => ("explorer.exe".into(), Some(folder.into())),
            Self::Tool(file) => (in_system(&[file])?.remove(0), None),
            Self::Console(file) => {
                let mut paths = in_system(&["mmc.exe", file])?;
                let snap_in = format!("\"{}\"", paths.remove(1));
                (paths.remove(0), Some(snap_in))
            }
        })
    }
}

/// The error is shown to the user.
pub fn open_system_action(action: SystemAction) -> std::result::Result<(), String> {
    // SAFETY: writes within the buffer.
    let system = || directory(|buffer| unsafe { GetSystemDirectoryW(Some(buffer)) });
    let (file, parameters) = action.launch().command(system)?;
    shell_execute("open", &file, parameters.as_deref())
        .map_err(|_| "Windows could not open this system tool.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_use_comes_from_the_time_not_idle() {
        let percent = |idle: u64, kernel: u64, user: u64| {
            let before = CpuTimes {
                idle: 1000,
                total: 5000,
            };
            let now = CpuTimes {
                idle: 1000 + idle,
                total: 5000 + kernel + user,
            };
            now.percent_since(before)
        };
        assert_eq!(percent(50, 80, 20), 50);
        assert_eq!(percent(0, 50, 50), 100);
        assert_eq!(percent(100, 100, 0), 0);
        assert_eq!(percent(0, 0, 0), 0);
        assert_eq!(percent(200, 100, 0), 0);
        assert_eq!(
            CpuTimes::default().percent_since(CpuTimes { idle: 9, total: 9 }),
            0
        );
    }

    #[test]
    fn rates_survive_odd_counters() {
        let ms = Duration::from_millis;
        assert_eq!(per_second(1000, 2000, ms(500)), 2000);
        assert_eq!(per_second(2000, 1000, ms(500)), 0);
        assert_eq!(per_second(0, 5, ms(0)), 5000);
        assert_eq!(per_second(0, u64::MAX, ms(1)), u64::MAX);
    }

    #[test]
    fn traffic_is_counted_once_per_card() {
        let row = |flags, bytes| {
            let mut row = MIB_IF_ROW2 {
                OutOctets: bytes,
                InOctets: bytes * 2,
                ..Default::default()
            };
            row.InterfaceAndOperStatusFlags._bitfield = flags;
            row
        };
        let (card, filter, tunnel) = (row(0b101, 10), row(0b111, 10), row(0, 7));
        assert_eq!(count([card, filter, tunnel].iter()), (10, 20));
        assert_eq!(count([tunnel].iter()), (7, 14));
        assert_eq!(count([].iter()), (0, 0));
    }

    #[test]
    fn tools_run_from_the_system_folder() {
        let command = |action: SystemAction| action.launch().command(|| Some("X:\\sys".into()));
        assert_eq!(
            command(SystemAction::TaskManager),
            Ok(("X:\\sys\\Taskmgr.exe".into(), None))
        );
        assert_eq!(
            command(SystemAction::DeviceManager),
            Ok((
                "X:\\sys\\mmc.exe".into(),
                Some("\"X:\\sys\\devmgmt.msc\"".into())
            ))
        );
        assert_eq!(
            command(SystemAction::TaskView),
            Ok((
                "explorer.exe".into(),
                Some("shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}".into())
            ))
        );
        assert_eq!(
            command(SystemAction::ShowDesktop),
            Ok((
                "explorer.exe".into(),
                Some("shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}".into())
            ))
        );
        let without_folder = |action: SystemAction| action.launch().command(|| None);
        assert!(without_folder(SystemAction::TaskManager).is_err());
        assert_eq!(
            without_folder(SystemAction::Settings),
            Ok(("ms-settings:".into(), None))
        );
    }

    #[test]
    fn a_second_snapshot_is_complete() {
        snapshot();
        std::thread::sleep(Duration::from_millis(250));
        let now = snapshot();
        assert!(now.cpu_percent <= 100 && now.cpu_cores > 0);
        assert!(now.memory_total_bytes > 0 && now.memory_used_bytes <= now.memory_total_bytes);
        assert!(now.disk_total_bytes > 0 && now.disk_free_bytes <= now.disk_total_bytes);
        assert!(now.gpu_percent.is_none_or(|percent| percent <= 100));
    }
}
