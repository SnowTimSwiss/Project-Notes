//! Speicherverbrauch des eigenen Prozesses (für Datei → Informationen).

/// Belegter Arbeitsspeicher in Bytes. Unter Linux PSS (geteilte Seiten anteilig, wie im
/// Benchmark), sonst die Working Set Size. `None`, wenn das System es nicht verrät.
pub fn process_memory() -> Option<u64> {
    imp()
}

#[cfg(target_os = "linux")]
fn imp() -> Option<u64> {
    let kb = |text: &str, key: &str| text.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok());
    if let Ok(s) = std::fs::read_to_string("/proc/self/smaps_rollup") {
        if let Some(v) = kb(&s, "Pss:") {
            return Some(v * 1024);
        }
    }
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    kb(&s, "VmRSS:").map(|v| v * 1024)
}

#[cfg(windows)]
fn imp() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: Die Struktur wird mit ihrer Grösse übergeben und nur gelesen, wenn der Aufruf gelingt.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0).then_some(c.WorkingSetSize as u64)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn imp() -> Option<u64> {
    None
}

/// „123 MB“ (Dezimal-Megabyte wie im Benchmark).
pub fn format_mb(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1_000_000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_own_memory() {
        #[cfg(target_os = "linux")]
        assert!(super::process_memory().unwrap() > 1_000_000);
        assert_eq!(super::format_mb(192_400_000), "192 MB");
    }
}
