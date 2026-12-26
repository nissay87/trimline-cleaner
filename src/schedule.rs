//! Scheduled cleaning through Windows Task Scheduler (`schtasks`). Trimline keeps no
//! background process and adds no startup entry: Windows runs `trimline clean --yes` on time.

use crate::error::{Error, Result};
use std::process::Command;

pub const TASK_NAME: &str = "Trimline Cleanup";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frequency {
    Daily,
    Weekly,
}

/// `HH:MM`, 24-hour, zero-padded.
pub fn validate_time(t: &str) -> Result<()> {
    let ok = t.len() == 5
        && t.as_bytes()[2] == b':'
        && t[..2].chars().all(|c| c.is_ascii_digit())
        && t[3..].chars().all(|c| c.is_ascii_digit())
        && t[..2].parse::<u32>().is_ok_and(|h| h < 24)
        && t[3..].parse::<u32>().is_ok_and(|m| m < 60);
    if ok { Ok(()) } else { Err(Error::new(format!("time must look like 03:00 (24-hour), got {t:?}"))) }
}

pub fn create_args(exe: &str, time: &str, freq: Frequency) -> Result<Vec<String>> {
    validate_time(time)?;
    if exe.is_empty() || exe.contains('"') {
        return Err(Error::new("executable path is empty or contains a quote"));
    }
    let mut a: Vec<String> = ["/Create", "/TN", TASK_NAME, "/TR"].iter().map(|s| s.to_string()).collect();
    a.push(format!("\"{exe}\" clean --yes"));
    a.push("/SC".into());
    match freq {
        Frequency::Daily => a.push("DAILY".into()),
        Frequency::Weekly => {
            a.push("WEEKLY".into());
            a.push("/D".into());
            a.push("SUN".into());
        }
    }
    a.extend(["/ST".to_string(), time.to_string(), "/F".to_string()]);
    Ok(a)
}

pub fn delete_args() -> Vec<String> {
    ["/Delete", "/TN", TASK_NAME, "/F"].iter().map(|s| s.to_string()).collect()
}

fn schtasks(args: &[String]) -> Result<String> {
    if !cfg!(windows) {
        return Err(Error::new("scheduling is only available on Windows"));
    }
    let out = Command::new("schtasks").args(args).output()?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(Error::new(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

pub fn create(exe: &str, time: &str, freq: Frequency) -> Result<String> {
    schtasks(&create_args(exe, time, freq)?)
}

pub fn delete() -> Result<String> {
    schtasks(&delete_args())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_validation() {
        for ok in ["00:00", "03:00", "23:59"] {
            assert!(validate_time(ok).is_ok(), "{ok}");
        }
        for bad in ["24:00", "3:00", "03:60", "0300", "ab:cd", "03:00; calc", ""] {
            assert!(validate_time(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn daily_and_weekly_args() {
        let d = create_args("C:\\Program Files\\Trimline\\trimline.exe", "03:00", Frequency::Daily).unwrap();
        assert!(d.contains(&"\"C:\\Program Files\\Trimline\\trimline.exe\" clean --yes".to_string()));
        assert!(d.windows(2).any(|w| w == ["/SC", "DAILY"]));
        assert_eq!(d.last().unwrap(), "/F");
        let w = create_args("C:\\t.exe", "21:30", Frequency::Weekly).unwrap();
        assert!(w.windows(2).any(|p| p == ["/D", "SUN"]));
        assert!(w.windows(2).any(|p| p == ["/ST", "21:30"]));
    }

    #[test]
    fn rejects_quote_injection_in_exe_path() {
        assert!(create_args("C:\\a\" & calc & \"b.exe", "03:00", Frequency::Daily).is_err());
        assert!(create_args("", "03:00", Frequency::Daily).is_err());
    }
}
