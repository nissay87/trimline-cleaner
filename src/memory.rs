//! RAM trimming in the style of Mem Reduct's "working set" option.
//!
//! Asks Windows to move idle pages out of each process's working set. The pages are not lost:
//! they go to the standby list and come back on demand, so apps can feel slower for a moment
//! after a trim. The standby list and modified list are NOT cleared (that needs a kernel call
//! Trimline does not make). The Windows step runs in PowerShell so this crate has no
//! Windows-only Rust code to get wrong.

use crate::error::{Error, Result};
use std::process::Command;
use sysinfo::System;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemStats {
    pub used: u64,
    pub total: u64,
}

impl MemStats {
    pub fn free(&self) -> u64 {
        self.total.saturating_sub(self.used)
    }

    pub fn free_percent(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.free() as f64 / self.total as f64 * 100.0) as f32 }
    }
}

pub fn stats() -> MemStats {
    match System::new() {
        Ok(mut s) => {
            s.refresh_memory();
            MemStats { used: s.used_memory(), total: s.total_memory() }
        }
        Err(_) => MemStats::default(),
    }
}

/// Process ids 0 to 4 are Idle and System; they cannot be trimmed, so they are skipped.
pub const TRIM_SCRIPT: &str = r#"
$sig = '[DllImport("psapi.dll")] public static extern bool EmptyWorkingSet(System.IntPtr h);'
Add-Type -MemberDefinition $sig -Name Mem -Namespace Trimline
$ok = 0; $skip = 0
foreach ($p in Get-Process) {
  if ($p.Id -le 4) { continue }
  try { if ([Trimline.Mem]::EmptyWorkingSet($p.Handle)) { $ok++ } else { $skip++ } } catch { $skip++ }
}
Write-Output "trimmed=$ok skipped=$skip"
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimResult {
    pub trimmed: u32,
    pub skipped: u32,
}

/// Read the `trimmed=N skipped=M` line the script prints.
pub fn parse_result(text: &str) -> Option<TrimResult> {
    let line = text.lines().rev().map(str::trim).find(|l| l.starts_with("trimmed="))?;
    let mut trimmed = None;
    let mut skipped = None;
    for part in line.split_whitespace() {
        if let Some(v) = part.strip_prefix("trimmed=") {
            trimmed = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("skipped=") {
            skipped = v.parse().ok();
        }
    }
    Some(TrimResult { trimmed: trimmed?, skipped: skipped? })
}

/// With `Some(pct)`, trim only when free memory is below that percentage.
pub fn should_trim(s: &MemStats, if_free_below: Option<f32>) -> bool {
    match if_free_below {
        Some(limit) => s.free_percent() < limit,
        None => true,
    }
}

/// Windows only. Elevated runs can trim more processes; the rest are counted as skipped.
pub fn trim() -> Result<TrimResult> {
    if !cfg!(windows) {
        return Err(Error::new("RAM trimming is only available on Windows"));
    }
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", TRIM_SCRIPT])
        .output()?;
    if !out.status.success() {
        return Err(Error::new(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    parse_result(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| Error::new("trim finished but reported no result"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_script_output() {
        assert_eq!(parse_result("trimmed=87 skipped=12\r\n"), Some(TrimResult { trimmed: 87, skipped: 12 }));
        assert_eq!(parse_result("noise\ntrimmed=1 skipped=0"), Some(TrimResult { trimmed: 1, skipped: 0 }));
        assert_eq!(parse_result("trimmed=x skipped=1"), None);
        assert_eq!(parse_result("nothing here"), None);
    }

    #[test]
    fn free_percent_and_threshold() {
        let s = MemStats { used: 9_000, total: 10_000 };
        assert_eq!(s.free(), 1_000);
        assert!((s.free_percent() - 10.0).abs() < 0.01);
        assert!(should_trim(&s, Some(15.0)));
        assert!(!should_trim(&s, Some(5.0)));
        assert!(should_trim(&s, None));
        assert_eq!(MemStats::default().free_percent(), 0.0);
    }

    #[test]
    fn script_skips_system_processes_and_has_balanced_braces() {
        assert!(TRIM_SCRIPT.contains("-le 4"));
        assert!(TRIM_SCRIPT.contains("EmptyWorkingSet"));
        assert_eq!(TRIM_SCRIPT.matches('{').count(), TRIM_SCRIPT.matches('}').count());
    }

    #[test]
    fn reads_real_memory_here() {
        let s = stats();
        assert!(s.total > 0 && s.used <= s.total);
    }

    #[cfg(not(windows))]
    #[test]
    fn refuses_off_windows() {
        assert!(trim().is_err());
    }
}
