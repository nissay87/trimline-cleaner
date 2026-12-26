//! Plain-text audit log: one line per file, recording what was done or why it was refused.
//! Logging never aborts a clean: write failures are ignored on purpose.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub enum Audit {
    File(PathBuf),
    Memory(Vec<String>),
    Off,
}

impl Audit {
    pub fn file(path: PathBuf) -> Self {
        Audit::File(path)
    }

    pub fn memory() -> Self {
        Audit::Memory(Vec::new())
    }

    pub fn off() -> Self {
        Audit::Off
    }

    /// `%APPDATA%\Trimline\audit.log` (or the platform equivalent), next to the journal.
    pub fn default_path() -> PathBuf {
        crate::journal::Journal::default_path().with_file_name("audit.log")
    }

    pub fn record(&mut self, action: &str, path: &Path, bytes: u64, note: &str) {
        let line = format!("{}\t{}\t{}\t{}\t{}", utc_timestamp(now_secs()), action, bytes, path.display(), note);
        match self {
            Audit::Off => {}
            Audit::Memory(v) => v.push(line),
            Audit::File(p) => {
                if let Some(dir) = p.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&*p) {
                    let _ = writeln!(f, "{line}");
                }
            }
        }
    }

    pub fn lines(&self) -> &[String] {
        match self {
            Audit::Memory(v) => v,
            _ => &[],
        }
    }
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `YYYY-MM-DDTHH:MM:SSZ` from Unix seconds (UTC), with no date library.
pub fn utc_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_correct() {
        assert_eq!(utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(utc_timestamp(951_782_400), "2000-02-29T00:00:00Z"); // leap day
    }

    #[test]
    fn memory_log_records_lines() {
        let mut a = Audit::memory();
        a.record("DELETE", Path::new("/tmp/x"), 42, "ok");
        assert_eq!(a.lines().len(), 1);
        assert!(a.lines()[0].contains("\tDELETE\t42\t/tmp/x\tok"));
    }
}
