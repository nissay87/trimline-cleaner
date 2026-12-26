//! Orphaned Windows Installer files, in the style of PatchCleaner.
//!
//! `C:\Windows\Installer` holds the `.msi` and `.msp` packages Windows needs to repair, patch
//! or uninstall programs. Files there that no installed product or patch points at are
//! orphans. Deleting a file that is still needed can break an uninstall or an update, and
//! even PatchCleaner's author says false positives cannot be ruled out. So:
//!
//! * Files are MOVED to a folder you can see, never deleted, and `restore` puts them back.
//! * A file counts as in use if ANY installed product or patch references a file of that
//!   name. Matching by name (installer names are unique hex) is stricter than by full path.
//! * Only top-level `.msi` and `.msp` files are considered. Sub-folders (such as
//!   `$PatchCache$`) and every other file type are left alone.
//! * If the list of in-use files is empty or incomplete, nothing runs.
//! * If nearly everything looks orphaned, the list is probably wrong, so it stops unless forced.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Prints every `LocalPackage` path that an installed product or patch points at, then
/// `count=N`. Reads the same registry data the Windows Installer API reports.
pub const REF_SCRIPT: &str = r#"
$refs = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
$root = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData'
foreach ($sid in Get-ChildItem $root -ErrorAction SilentlyContinue) {
  foreach ($prod in Get-ChildItem (Join-Path $sid.PSPath 'Products') -ErrorAction SilentlyContinue) {
    $v = (Get-ItemProperty (Join-Path $prod.PSPath 'InstallProperties') -ErrorAction SilentlyContinue).LocalPackage
    if ($v) { [void]$refs.Add($v) }
  }
  foreach ($patch in Get-ChildItem (Join-Path $sid.PSPath 'Patches') -ErrorAction SilentlyContinue) {
    $v = (Get-ItemProperty $patch.PSPath -ErrorAction SilentlyContinue).LocalPackage
    if ($v) { [void]$refs.Add($v) }
  }
}
foreach ($r in $refs) { Write-Output $r }
Write-Output "count=$($refs.Count)"
"#;

/// Lowercase file name of a Windows or Unix style path.
fn file_key(p: &str) -> String {
    p.rsplit(['\\', '/']).next().unwrap_or(p).trim().to_ascii_lowercase()
}

/// Parse the script output into the set of in-use file names.
/// Fails if the trailing `count=N` line is missing or does not match, which means the output
/// was cut short.
pub fn parse_refs(text: &str) -> Result<HashSet<String>> {
    let mut declared: Option<usize> = None;
    let mut paths = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(n) = line.strip_prefix("count=") {
            declared = n.parse().ok();
        } else {
            paths.push(line);
        }
    }
    let declared =
        declared.ok_or_else(|| Error::new("the list of installed packages was cut short (no count line)"))?;
    if declared != paths.len() {
        return Err(Error::new(format!(
            "the list of installed packages is incomplete (expected {declared}, got {})",
            paths.len()
        )));
    }
    Ok(paths.into_iter().map(file_key).collect())
}

/// Windows only. Needs an elevated process to read every user's install data.
pub fn fetch_refs() -> Result<HashSet<String>> {
    if !cfg!(windows) {
        return Err(Error::new("the installer cleaner is only available on Windows"));
    }
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", REF_SCRIPT])
        .output()?;
    if !out.status.success() {
        return Err(Error::new(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    parse_refs(&String::from_utf8_lossy(&out.stdout))
}

pub fn installer_dir() -> PathBuf {
    let win =
        std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")).unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(win).join("Installer")
}

#[derive(Clone, Debug)]
pub struct Orphan {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub orphans: Vec<Orphan>,
    pub in_use: usize,
    pub excluded: usize,
}

impl Scan {
    pub fn bytes(&self) -> u64 {
        self.orphans.iter().map(|o| o.bytes).sum()
    }

    pub fn total(&self) -> usize {
        self.orphans.len() + self.in_use + self.excluded
    }
}

fn is_package(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".msi") || n.ends_with(".msp")
}

/// Compare the folder against the in-use names. `exclude` are lowercase-insensitive file-name
/// fragments that must never be reported (for example an app whose patches were misjudged).
pub fn scan(dir: &Path, refs: &HashSet<String>, exclude: &[String]) -> Result<Scan> {
    if refs.is_empty() {
        return Err(Error::new(
            "no installed packages were found, so every file would look orphaned. Refusing to continue.",
        ));
    }
    let rd = fs::read_dir(dir)
        .map_err(|e| Error::new(format!("cannot read {}: {e} (run as Administrator)", dir.display())))?;
    let ex: Vec<String> = exclude.iter().map(|e| e.to_ascii_lowercase()).filter(|e| !e.is_empty()).collect();
    let mut out = Scan::default();
    for entry in rd.flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        if !meta.file_type().is_file() {
            continue; // folders, links
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_package(&name) {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if refs.contains(&key) {
            out.in_use += 1;
        } else if ex.iter().any(|e| key.contains(e.as_str())) {
            out.excluded += 1;
        } else {
            out.orphans.push(Orphan { path: entry.path(), bytes: meta.len() });
        }
    }
    out.orphans.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// A sanity check on the scan. When almost everything looks orphaned, the in-use list is
/// probably incomplete, and moving the files could break uninstalls.
pub fn looks_suspicious(s: &Scan) -> bool {
    s.total() >= 10 && s.orphans.len() * 100 / s.total() > 85
}

#[derive(Debug, Default)]
pub struct MoveResult {
    pub moved: usize,
    pub bytes: u64,
    pub failed: Vec<(PathBuf, String)>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    original: PathBuf,
    moved_to: PathBuf,
}

pub fn default_backup_dir() -> PathBuf {
    crate::journal::Journal::default_path().with_file_name("installer-backup")
}

pub fn manifest_path() -> PathBuf {
    crate::journal::Journal::default_path().with_file_name("installer_moved.jsonl")
}

fn free_name(dest: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let first = dest.join(name);
    if !first.exists() {
        return first;
    }
    (1..)
        .map(|i| dest.join(format!("{}.{i}", name.to_string_lossy())))
        .find(|p| !p.exists())
        .expect("an unused name exists")
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Different drive: copy, then remove the original only if the copy is complete.
    fs::copy(from, to)?;
    let same_size = fs::metadata(from)?.len() == fs::metadata(to)?.len();
    if !same_size {
        let _ = fs::remove_file(to);
        return Err(std::io::Error::other("copy was incomplete; original left in place"));
    }
    if let Err(e) = fs::remove_file(from) {
        let _ = fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

/// Move orphans into `dest`. Each move is recorded in the manifest before the next one starts.
pub fn move_orphans(orphans: &[Orphan], dest: &Path, manifest: &Path) -> Result<MoveResult> {
    fs::create_dir_all(dest)?;
    if let Some(dir) = manifest.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut log = fs::OpenOptions::new().create(true).append(true).open(manifest)?;
    let mut res = MoveResult::default();
    for o in orphans {
        let Some(name) = o.path.file_name() else { continue };
        let target = free_name(dest, name);
        match move_file(&o.path, &target) {
            Ok(()) => {
                let line = serde_json::to_string(&Entry { original: o.path.clone(), moved_to: target })?;
                writeln!(log, "{line}")?;
                log.flush()?;
                res.moved += 1;
                res.bytes += o.bytes;
            }
            Err(e) => res.failed.push((o.path.clone(), e.to_string())),
        }
    }
    Ok(res)
}

#[derive(Debug, Default)]
pub struct RestoreResult {
    pub restored: usize,
    pub failed: Vec<(PathBuf, String)>,
}

/// Put every moved file back where it came from. Entries that fail stay in the manifest.
pub fn restore(manifest: &Path) -> Result<RestoreResult> {
    let text = match fs::read_to_string(manifest) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::new("nothing has been moved, so there is nothing to restore"));
        }
        Err(e) => return Err(e.into()),
    };
    let mut res = RestoreResult::default();
    let mut keep = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let entry: Entry = serde_json::from_str(line)?;
        if entry.original.exists() {
            res.failed.push((entry.original.clone(), "a file already exists at the original location".into()));
            keep.push(line.to_string());
        } else if !entry.moved_to.exists() {
            res.failed.push((entry.moved_to.clone(), "the moved file is missing".into()));
            keep.push(line.to_string());
        } else if let Err(e) = move_file(&entry.moved_to, &entry.original) {
            res.failed.push((entry.original.clone(), e.to_string()));
            keep.push(line.to_string());
        } else {
            res.restored += 1;
        }
    }
    if keep.is_empty() {
        fs::remove_file(manifest)?;
    } else {
        fs::write(manifest, keep.join("\n") + "\n")?;
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trimline-inst-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn refs(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_ascii_lowercase()).collect()
    }

    fn fake_installer(tag: &str) -> PathBuf {
        let d = scratch(tag);
        for (n, size) in
            [("1a2b.msi", 10), ("3c4d.msi", 20), ("5e6f.MSP", 30), ("7a8b.msi", 40), ("notes.txt", 5), ("icon.ico", 5)]
        {
            fs::write(d.join(n), vec![0u8; size]).unwrap();
        }
        fs::create_dir_all(d.join("$PatchCache$")).unwrap();
        fs::write(d.join("$PatchCache$").join("keep.msi"), b"x").unwrap();
        d
    }

    #[test]
    fn parses_reference_list_and_matches_by_file_name() {
        let out = "C:\\WINDOWS\\Installer\\1a2b.msi\r\nC:\\Windows\\Installer\\5E6F.msp\r\ncount=2\r\n";
        let r = parse_refs(out).unwrap();
        assert!(r.contains("1a2b.msi") && r.contains("5e6f.msp"));
    }

    #[test]
    fn a_cut_short_list_is_rejected() {
        assert!(parse_refs("C:\\a.msi\ncount=2").is_err(), "count mismatch");
        assert!(parse_refs("C:\\a.msi").is_err(), "no count line");
        assert!(parse_refs("count=0").unwrap().is_empty());
    }

    #[test]
    fn finds_only_unreferenced_top_level_packages() {
        let d = fake_installer("scan");
        let s = scan(&d, &refs(&["1a2b.msi", "5e6f.msp"]), &[]).unwrap();
        let names: Vec<_> =
            s.orphans.iter().map(|o| o.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["3c4d.msi", "7a8b.msi"]);
        assert_eq!(s.in_use, 2);
        assert_eq!(s.bytes(), 60);
        assert!(!names.iter().any(|n| n.ends_with(".txt") || n.ends_with(".ico") || n == "keep.msi"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn matching_ignores_case_and_folder_spelling() {
        let d = fake_installer("case");
        let s = scan(&d, &refs(&["5E6F.MSP"]), &[]).unwrap();
        assert!(s.orphans.iter().all(|o| !o.path.ends_with("5e6f.MSP")));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn exclusions_are_never_reported() {
        let d = fake_installer("excl");
        let s = scan(&d, &refs(&["1a2b.msi"]), &["3C4D".to_string(), "".to_string()]).unwrap();
        assert_eq!(s.excluded, 1);
        assert!(s.orphans.iter().all(|o| !o.path.ends_with("3c4d.msi")));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn an_empty_reference_list_refuses_to_scan() {
        let d = fake_installer("empty");
        assert!(scan(&d, &HashSet::new(), &[]).is_err());
        assert!(scan(&d.join("missing"), &refs(&["a.msi"]), &[]).is_err());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn nearly_everything_orphaned_is_suspicious() {
        let ten = Scan {
            orphans: (0..9).map(|i| Orphan { path: format!("{i}.msi").into(), bytes: 1 }).collect(),
            in_use: 1,
            excluded: 0,
        };
        assert!(looks_suspicious(&ten));
        let healthy = Scan {
            orphans: (0..3).map(|i| Orphan { path: format!("{i}.msi").into(), bytes: 1 }).collect(),
            in_use: 7,
            excluded: 0,
        };
        assert!(!looks_suspicious(&healthy));
        let tiny = Scan { orphans: vec![Orphan { path: "a.msi".into(), bytes: 1 }], in_use: 0, excluded: 0 };
        assert!(!looks_suspicious(&tiny), "too few files to judge");
    }

    #[test]
    fn move_then_restore_round_trips_every_file() {
        let d = fake_installer("move");
        let backup = scratch("move-backup");
        let manifest = backup.join("moved.jsonl");
        let s = scan(&d, &refs(&["1a2b.msi", "5e6f.msp"]), &[]).unwrap();

        let r = move_orphans(&s.orphans, &backup.join("files"), &manifest).unwrap();
        assert_eq!((r.moved, r.bytes, r.failed.len()), (2, 60, 0));
        assert!(!d.join("3c4d.msi").exists() && backup.join("files/3c4d.msi").exists());
        assert!(d.join("1a2b.msi").exists(), "in-use files must not move");
        assert!(d.join("notes.txt").exists());

        let back = restore(&manifest).unwrap();
        assert_eq!((back.restored, back.failed.len()), (2, 0));
        assert_eq!(fs::read(d.join("3c4d.msi")).unwrap().len(), 20);
        assert!(d.join("7a8b.msi").exists());
        assert!(!manifest.exists(), "manifest is removed once everything is back");
        let _ = fs::remove_dir_all(d);
        let _ = fs::remove_dir_all(backup);
    }

    #[test]
    fn restore_never_overwrites_a_file_that_reappeared() {
        let d = fake_installer("over");
        let backup = scratch("over-backup");
        let manifest = backup.join("moved.jsonl");
        let s = scan(&d, &refs(&["1a2b.msi", "5e6f.msp", "7a8b.msi"]), &[]).unwrap();
        move_orphans(&s.orphans, &backup.join("files"), &manifest).unwrap();
        fs::write(d.join("3c4d.msi"), b"new").unwrap();

        let back = restore(&manifest).unwrap();
        assert_eq!(back.restored, 0);
        assert_eq!(back.failed.len(), 1);
        assert_eq!(fs::read(d.join("3c4d.msi")).unwrap(), b"new");
        assert!(backup.join("files/3c4d.msi").exists(), "the moved copy is kept");
        assert!(manifest.exists(), "the failed entry stays recorded");
        let _ = fs::remove_dir_all(d);
        let _ = fs::remove_dir_all(backup);
    }

    #[test]
    fn restore_with_no_history_is_an_error() {
        assert!(restore(&scratch("nohist").join("none.jsonl")).is_err());
    }

    #[test]
    fn name_collisions_in_the_backup_folder_do_not_overwrite() {
        let d = scratch("coll");
        fs::write(d.join("a.msi"), b"first").unwrap();
        assert_eq!(free_name(&d, std::ffi::OsStr::new("a.msi")), d.join("a.msi.1"));
        assert_eq!(free_name(&d, std::ffi::OsStr::new("b.msi")), d.join("b.msi"));
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(not(windows))]
    #[test]
    fn refuses_off_windows() {
        assert!(fetch_refs().is_err());
    }
}
