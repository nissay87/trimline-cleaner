//! Live CPU, memory and disk readings.
//!
//! sysinfo 0.40 constructors are fallible. If the OS refuses to give us a reading we report
//! zeros rather than panicking, so the dashboard degrades instead of crashing.

use sysinfo::{Disks, System};

#[derive(Clone, Debug, Default)]
pub struct DiskInfo {
    pub mount: String,
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub cpu_percent: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<DiskInfo>,
    pub host: String,
    pub os: String,
}

pub struct Monitor {
    sys: Option<System>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Monitor {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_usage();
            s.refresh_memory();
        }
        Monitor { sys }
    }

    /// CPU usage is measured between two refreshes, so call this on a steady interval.
    pub fn sample(&mut self) -> Snapshot {
        let mut snap = Snapshot {
            host: System::host_name().unwrap_or_default(),
            os: System::long_os_version().unwrap_or_default(),
            ..Snapshot::default()
        };
        if let Some(s) = self.sys.as_mut() {
            s.refresh_cpu_usage();
            s.refresh_memory();
            snap.cpu_percent = s.global_cpu_usage();
            snap.mem_used = s.used_memory();
            snap.mem_total = s.total_memory();
        }
        if let Ok(disks) = Disks::new_with_refreshed_list() {
            snap.disks = disks
                .iter()
                .filter(|d| d.total_space() > 0)
                .map(|d| DiskInfo {
                    mount: d.mount_point().to_string_lossy().into_owned(),
                    used: d.total_space().saturating_sub(d.available_space()),
                    total: d.total_space(),
                })
                .collect();
        }
        snap
    }
}
