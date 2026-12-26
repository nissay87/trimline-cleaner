//! Finds cache, temp and crash-report folders inside AppData (Roaming, Local, LocalLow).
//! Only folders whose *name* marks them as disposable are reported; app data folders as a
//! whole are never offered. Deletion is permanent, so the person reviews and selects.

use crate::audit::Audit;
use crate::error::{Error, Result};
use crate::fsutil::{dir_size, old_enough};
use crate::glob::Env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Folder names (case-insensitive) that apps recreate on demand.
pub const JUNK_NAMES: &[&str] = &[
    "cache",
    "code cache",
    "gpucache",
    "dawncache",
    "graphitedawncache",
    "shadercache",
    "grshadercache",
    "temp",
    "tmp",
    "crash reports",
    "crashes",
];

/// Never entered at any depth: UWP package state and Windows components.
const SKIP_ANYWHERE: &[&str] = &["packages", "windows", "trimline"];
/// Skipped only directly under a root (the user temp folder has its own rule).
const SKIP_TOP: &[&str] = &["temp"];

#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    /// The top-level AppData folder this belongs to, usually the app's name.
    pub app: String,
    pub bytes: u64,
}

pub fn roots(env: &Env) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = env.get("APPDATA") {
        v.push(PathBuf::from(p));
    }
    if let Some(local) = env.get("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        if let Some(parent) = local.parent() {
            let low = parent.join("LocalLow");
            if low.is_dir() {
                v.push(low);
            }
        }
        v.push(local);
    }
    v
}

fn lower(name: &std::ffi::OsStr) -> String {
    name.to_string_lossy().to_lowercase()
}

pub fn scan(roots: &[PathBuf], max_depth: usize, min_age: Duration) -> Vec<Found> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(rd) = fs::read_dir(root) else { continue };
        for top in rd.flatten() {
            let path = top.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if !meta.file_type().is_dir() {
                continue;
            }
            let name = lower(&top.file_name());
            if SKIP_ANYWHERE.contains(&name.as_str()) || SKIP_TOP.contains(&name.as_str()) {
                continue;
            }
            let app = top.file_name().to_string_lossy().into_owned();
            walk(&path, &app, 1, max_depth, min_age, &mut out);
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    out
}

fn walk(dir: &Path, app: &str, depth: usize, max_depth: usize, min_age: Duration, out: &mut Vec<Found>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else { continue };
        if !meta.file_type().is_dir() {
            continue;
        }
        let name = lower(&entry.file_name());
        if SKIP_ANYWHERE.contains(&name.as_str()) {
            continue;
        }
        if JUNK_NAMES.contains(&name.as_str()) {
            if old_enough(&path, min_age) {
                out.push(Found { bytes: dir_size(&path).0, path, app: app.to_string() });
            }
            continue;
        }
        if depth < max_depth {
            walk(&path, app, depth + 1, max_depth, min_age, out);
        }
    }
}

/// Delete one folder after re-checking it is inside a root and still has a junk name.
pub fn remove(found: &Found, roots: &[PathBuf], audit: &mut Audit) -> Result<u64> {
    let refuse = |audit: &mut Audit, why: &str| {
        audit.record("SKIP", &found.path, found.bytes, why);
        Err(Error::new(format!("{}: {why}", found.path.display())))
    };
    let Ok(meta) = found.path.symlink_metadata() else { return refuse(audit, "no longer exists") };
    if !meta.file_type().is_dir() {
        return refuse(audit, "not a plain folder any more");
    }
    let Ok(canon) = found.path.canonicalize() else { return refuse(audit, "path could not be resolved") };
    let inside = roots.iter().filter_map(|r| r.canonicalize().ok()).any(|r| canon.starts_with(&r) && canon != r);
    if !inside {
        return refuse(audit, "outside the AppData folders");
    }
    let name = found.path.file_name().map(lower).unwrap_or_default();
    if !JUNK_NAMES.contains(&name.as_str()) {
        return refuse(audit, "folder name is not a cache/temp/crash name");
    }
    match fs::remove_dir_all(&found.path) {
        Ok(()) => {
            audit.record("DELETE_DIR", &found.path, found.bytes, "ok");
            Ok(found.bytes)
        }
        Err(e) => refuse(audit, &format!("could not delete: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("trimline-appdata-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let roaming = base.join("Roaming");
        let local = base.join("Local");
        let w = |p: PathBuf, n: usize| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![0u8; n]).unwrap();
        };
        w(roaming.join("Code/Cache/a"), 10);
        w(roaming.join("Code/User/settings.json"), 5); // real user data: never offered
        w(local.join("Spotify/Data/x"), 7); // not a junk name
        w(local.join("Acme/Crash Reports/r.dmp"), 30);
        w(local.join("Acme/Local Storage/leveldb/db"), 99); // never offered
        w(local.join("Temp/t.tmp"), 1); // top-level Temp has its own rule
        w(local.join("Packages/Some.App/AC/Cache/c"), 50); // UWP: skipped
        w(local.join("Microsoft/Windows/Cache/w"), 50); // Windows component: skipped
        (base, roaming)
    }

    fn env(base: &Path) -> Env {
        Env::from_pairs(&[
            ("APPDATA", base.join("Roaming").to_str().unwrap()),
            ("LOCALAPPDATA", base.join("Local").to_str().unwrap()),
        ])
    }

    #[test]
    fn finds_only_junk_named_folders_and_skips_protected_ones() {
        let (base, _) = fixture("a");
        let r = roots(&env(&base));
        let found = scan(&r, 4, Duration::ZERO);
        let names: Vec<String> =
            found.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(found.len(), 2, "{names:?}");
        assert!(names.contains(&"Cache".to_string()) && names.contains(&"Crash Reports".to_string()));
        assert_eq!(found[0].bytes, 30, "sorted biggest first");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn remove_deletes_the_junk_folder_but_not_its_app() {
        let (base, roaming) = fixture("b");
        let r = roots(&env(&base));
        let f = scan(&r, 4, Duration::ZERO).into_iter().find(|f| f.app == "Code").unwrap();
        let mut audit = Audit::memory();
        remove(&f, &r, &mut audit).unwrap();
        assert!(!roaming.join("Code/Cache").exists());
        assert!(roaming.join("Code/User/settings.json").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn remove_refuses_non_junk_names_and_foreign_paths() {
        let (base, roaming) = fixture("c");
        let r = roots(&env(&base));
        let user_data = Found { path: roaming.join("Code/User"), app: "Code".into(), bytes: 5 };
        assert!(remove(&user_data, &r, &mut Audit::off()).is_err());
        assert!(roaming.join("Code/User/settings.json").exists());
        let outside = std::env::temp_dir().join(format!("trimline-appdata-out-{}/Cache", std::process::id()));
        fs::create_dir_all(&outside).unwrap();
        let foreign = Found { path: outside.clone(), app: "x".into(), bytes: 0 };
        assert!(remove(&foreign, &r, &mut Audit::off()).is_err());
        assert!(outside.exists());
        let _ = fs::remove_dir_all(outside.parent().unwrap());
        let _ = fs::remove_dir_all(base);
    }
}
