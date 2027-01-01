//! How much memory a child took at most, asked while it is still there.

use std::process::Child;

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn of(child: &Child) -> Option<u64> {
    // Not what `wait4` tells, which counts the memory of the app that started it.
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok()?;
    let peak = status
        .lines()
        .find_map(|line| line.strip_prefix(texts::untranslated("VmHWM:")))?;
    let kilobytes: u64 = peak.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kilobytes << 10)
}

#[cfg(target_os = "macos")]
pub fn of(child: &Child) -> Option<u64> {
    let child = libc::c_int::try_from(child.id()).ok()?;
    // SAFETY: the system fills the struct of the version it is told.
    unsafe {
        let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
        let told = libc::proc_pid_rusage(child, libc::RUSAGE_INFO_V4, (&raw mut usage).cast());
        (told == 0).then_some(usage.ri_lifetime_max_phys_footprint)
    }
}

#[cfg(windows)]
pub fn of(child: &Child) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    // SAFETY: the call fills the struct, whose length it is told, and the child holds its handle.
    unsafe {
        let mut usage: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let length = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
        let told = K32GetProcessMemoryInfo(child.as_raw_handle(), &raw mut usage, length);
        (told != 0).then_some(usage.PeakPagefileUsage as u64)
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
pub const fn of(_: &Child) -> Option<u64> {
    None
}
