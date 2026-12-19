//! 系统状态：内存余量、电池与磁盘空间，供策略闸门使用。

use luma_application::ports::{SystemPort, SystemSnapshot};

#[derive(Debug, Clone, Copy, Default)]
pub struct PlatformSystem;

impl PlatformSystem {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
fn memory_ratio() -> f64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0 || status.ullTotalPhys == 0 {
            return 1.0;
        }
        (status.ullAvailPhys as f64 / status.ullTotalPhys as f64).clamp(0.0, 1.0)
    }
}

#[cfg(not(windows))]
fn memory_ratio() -> f64 {
    1.0
}

#[cfg(windows)]
fn power() -> (bool, bool) {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    unsafe {
        let mut status: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut status) == 0 {
            return (false, true);
        }
        let on_battery = status.ACLineStatus == 0;
        let charging = status.BatteryFlag & 8 != 0;
        (on_battery, charging)
    }
}

#[cfg(not(windows))]
fn power() -> (bool, bool) {
    (false, true)
}

#[cfg(windows)]
fn disk_ratio(path: &str) -> f64 {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut free_to_caller = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        if GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_to_caller,
            &mut total,
            &mut total_free,
        ) == 0
            || total == 0
        {
            return 1.0;
        }
        (free_to_caller as f64 / total as f64).clamp(0.0, 1.0)
    }
}

#[cfg(not(windows))]
fn disk_ratio(_path: &str) -> f64 {
    1.0
}

impl SystemPort for PlatformSystem {
    fn snapshot(&self, data_dir: &str) -> SystemSnapshot {
        let (on_battery, charging) = power();
        SystemSnapshot {
            on_battery,
            charging,
            free_memory_ratio: memory_ratio(),
            free_disk_ratio: disk_ratio(data_dir),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_returns_sane_ratios() {
        let sys = PlatformSystem::new();
        let snap = sys.snapshot(".");
        assert!((0.0..=1.0).contains(&snap.free_memory_ratio));
        assert!((0.0..=1.0).contains(&snap.free_disk_ratio));
    }
}
