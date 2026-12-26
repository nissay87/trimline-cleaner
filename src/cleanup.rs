//! File-level scan and delete primitives, shared by the rule cleaner. Conservative by design:
//! files only, never follows symlinks, skips recent files and excluded paths, and re-checks
//! every path is still inside the scanned root immediately before deleting.

use crate::audit::Audit;
use crate::glob::wildcard_match;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub files: Vec<(PathBuf, u64)>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CleanResult {
    pub deleted: usize,
    pub freed: u64,
    pub skipped: usize,
}

/// Default age floor: files touched in the last 24 hours are left alone (they may be in use).
pub const DEFAULT_MIN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug)]
pub struct Options {
    pub min_age: Duration,
    /// Paths (and everything under them) that are never listed or deleted.
    pub exclude: Vec<PathBuf>,
    /// If set, only files whose name matches this wildcard are listed.
    pub name_filter: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options { min_age: DEFAULT_MIN_AGE, exclude: Vec::new(), name_filter: None }
    }
}

pub fn scan(root: &Path, min_age: Duration) -> Scan {
    scan_with(root, &Options { min_age, ..Options::default() })
}

pub fn scan_with(root: &Path, opts: &Options) -> Scan {
    let mut out = Scan::default();
    walk(root, SystemTime::now(), opts, &mut out);
    out
}

fn walk(dir: &Path, now: SystemTime, opts: &Options, out: &mut Scan) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if opts.exclude.iter().any(|x| path.starts_with(x)) {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else { continue };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue; // never follow links out of the root
        }
        if ft.is_dir() {
            walk(&path, now, opts, out);
        } else if ft.is_file() {
            if let Some(filter) = &opts.name_filter
                && !wildcard_match(filter, &entry.file_name().to_string_lossy())
            {
                continue;
            }
            let old_enough = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .map(|age| age >= opts.min_age)
                .unwrap_or(false);
            if old_enough {
                out.bytes += meta.len();
                out.files.push((path, meta.len()));
            }
        }
    }
}

/// Delete the scanned files. Locked or vanished files are skipped, not treated as errors.
pub fn clean(root: &Path, scan: &Scan) -> CleanResult {
    clean_logged(root, scan, &mut Audit::off())
}

/// Same as [`clean`], writing one audit line per file (deleted, or skipped with the reason).
pub fn clean_logged(root: &Path, scan: &Scan, audit: &mut Audit) -> CleanResult {
    let mut res = CleanResult::default();
    let Ok(canon_root) = root.canonicalize() else { return res };
    for (path, size) in &scan.files {
        let inside = path.canonicalize().map(|p| p.starts_with(&canon_root)).unwrap_or(false);
        let is_plain_file = path.symlink_metadata().map(|m| m.file_type().is_file()).unwrap_or(false);
        if !inside || !is_plain_file {
            res.skipped += 1;
            audit.record("SKIP", path, *size, "no longer a plain file inside the scanned folder");
        } else if fs::remove_file(path).is_ok() {
            res.deleted += 1;
            res.freed += size;
            audit.record("DELETE", path, *size, "ok");
        } else {
            res.skipped += 1;
            audit.record("SKIP", path, *size, "locked or in use");
        }
    }
    res
}

pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} B") } else { format!("{v:.1} {}", UNITS[i]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trimline-clean-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        d
    }

    #[test]
    fn scans_and_cleans_files_only() {
        let d = scratch("a");
        fs::write(d.join("a.tmp"), vec![0u8; 100]).unwrap();
        fs::write(d.join("sub/b.tmp"), vec![0u8; 50]).unwrap();
        let s = scan(&d, Duration::ZERO);
        assert_eq!(s.files.len(), 2);
        assert_eq!(s.bytes, 150);
        let r = clean(&d, &s);
        assert_eq!((r.deleted, r.freed, r.skipped), (2, 150, 0));
        assert!(d.join("sub").is_dir(), "directories are kept");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn recent_files_are_skipped_by_default_age() {
        let d = scratch("b");
        fs::write(d.join("fresh.tmp"), b"x").unwrap();
        assert!(scan(&d, DEFAULT_MIN_AGE).files.is_empty());
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_never_followed_or_deleted() {
        let d = scratch("c");
        let outside = scratch("c-outside");
        fs::write(outside.join("keep.txt"), b"precious").unwrap();
        std::os::unix::fs::symlink(&outside, d.join("link")).unwrap();
        let s = scan(&d, Duration::ZERO);
        assert!(s.files.is_empty());
        clean(&d, &s);
        assert!(outside.join("keep.txt").exists());
        let _ = fs::remove_dir_all(d);
        let _ = fs::remove_dir_all(outside);
    }

    #[test]
    fn exclusions_and_name_filter_are_respected() {
        let d = scratch("d");
        fs::write(d.join("thumbcache_32.db"), b"x").unwrap();
        fs::write(d.join("iconcache_32.db"), b"x").unwrap();
        fs::write(d.join("sub/thumbcache_96.db"), b"x").unwrap();
        let opts = Options {
            min_age: Duration::ZERO,
            exclude: vec![d.join("sub")],
            name_filter: Some("thumbcache_*.db".into()),
        };
        let s = scan_with(&d, &opts);
        assert_eq!(s.files.len(), 1, "{:?}", s.files);
        assert!(s.files[0].0.ends_with("thumbcache_32.db"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn cleaning_writes_an_audit_trail() {
        let d = scratch("e");
        fs::write(d.join("a.tmp"), b"abc").unwrap();
        let s = scan(&d, Duration::ZERO);
        let mut audit = Audit::memory();
        clean_logged(&d, &s, &mut audit);
        assert_eq!(audit.lines().len(), 1);
        assert!(audit.lines()[0].contains("DELETE"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.5 KB");
    }
}
