//! Duplicate finder. Candidates are narrowed in three steps so big files are rarely read in
//! full: same size, then same SHA-256 of the first 64 KiB, then same SHA-256 of the whole file.
//! Deleting always keeps at least one copy and re-verifies content right before removal.

use crate::audit::Audit;
use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const HEAD_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub struct Group {
    pub size: u64,
    pub hash: String,
    pub files: Vec<PathBuf>,
}

impl Group {
    /// Space freed if every copy but one were removed.
    pub fn wasted(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Ignore files smaller than this. Tiny files are rarely worth the review time.
    pub min_size: u64,
    pub exclude: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options { min_size: 1024 * 1024, exclude: Vec::new() }
    }
}

fn hash_file(path: &Path, limit: Option<u64>) -> std::io::Result<String> {
    let mut f = File::open(path)?.take(limit.unwrap_or(u64::MAX));
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn collect(dir: &Path, opts: &Options, by_size: &mut HashMap<u64, Vec<PathBuf>>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if opts.exclude.iter().any(|x| path.starts_with(x)) {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else { continue };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        } else if ft.is_dir() {
            collect(&path, opts, by_size);
        } else if ft.is_file() && meta.len() >= opts.min_size.max(1) {
            by_size.entry(meta.len()).or_default().push(path);
        }
    }
}

pub fn find(root: &Path, opts: &Options) -> Vec<Group> {
    let mut by_size = HashMap::new();
    collect(root, opts, &mut by_size);

    let mut groups = Vec::new();
    for (size, paths) in by_size.into_iter().filter(|(_, p)| p.len() > 1) {
        let mut by_head: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for p in paths {
            if let Ok(h) = hash_file(&p, Some(HEAD_BYTES)) {
                by_head.entry(h).or_default().push(p);
            }
        }
        for same_head in by_head.into_values().filter(|p| p.len() > 1) {
            let mut by_full: HashMap<String, Vec<PathBuf>> = HashMap::new();
            for p in same_head {
                if let Ok(h) = hash_file(&p, None) {
                    by_full.entry(h).or_default().push(p);
                }
            }
            for (hash, mut files) in by_full.into_iter().filter(|(_, p)| p.len() > 1) {
                files.sort();
                groups.push(Group { size, hash, files });
            }
        }
    }
    groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then_with(|| a.files[0].cmp(&b.files[0])));
    groups
}

pub fn total_wasted(groups: &[Group]) -> u64 {
    groups.iter().map(Group::wasted).sum()
}

/// Delete the chosen copies from one group. Refuses to remove every copy, and refuses any
/// file whose content no longer matches the copy being kept. Returns (deleted, bytes freed).
pub fn remove(group: &Group, delete: &[PathBuf], audit: &mut Audit) -> Result<(usize, u64)> {
    if let Some(stranger) = delete.iter().find(|d| !group.files.contains(d)) {
        return Err(Error::new(format!("{} is not part of this duplicate group", stranger.display())));
    }
    let keeper = group
        .files
        .iter()
        .find(|f| !delete.contains(f) && f.is_file())
        .ok_or_else(|| Error::new("refusing to delete: no intact copy would remain"))?;
    let keeper_hash = hash_file(keeper, None)?;

    let (mut count, mut freed) = (0, 0);
    for d in delete {
        let same = d.symlink_metadata().map(|m| m.file_type().is_file()).unwrap_or(false)
            && hash_file(d, None).map(|h| h == keeper_hash).unwrap_or(false);
        if !same {
            audit.record("SKIP", d, group.size, "content changed or file missing since the scan");
            continue;
        }
        match fs::remove_file(d) {
            Ok(()) => {
                count += 1;
                freed += group.size;
                audit.record("DELETE", d, group.size, &format!("duplicate of {}", keeper.display()));
            }
            Err(e) => audit.record("SKIP", d, group.size, &format!("could not delete: {e}")),
        }
    }
    Ok((count, freed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trimline-dupes-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("a.bin"), vec![1u8; 100]).unwrap();
        fs::write(d.join("b.bin"), vec![1u8; 100]).unwrap();
        fs::write(d.join("sub/d.bin"), vec![1u8; 100]).unwrap();
        fs::write(d.join("c.bin"), vec![2u8; 100]).unwrap(); // same size, different content
        fs::write(d.join("tiny1"), b"x").unwrap();
        fs::write(d.join("tiny2"), b"x").unwrap();
        d
    }

    fn small() -> Options {
        Options { min_size: 10, exclude: vec![] }
    }

    #[test]
    fn groups_identical_files_and_ignores_same_size_different_content() {
        let d = fixture("a");
        let groups = find(&d, &small());
        assert_eq!(groups.len(), 1, "{groups:?}");
        assert_eq!(groups[0].files.len(), 3);
        assert_eq!(groups[0].wasted(), 200);
        assert_eq!(total_wasted(&groups), 200);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn min_size_hides_small_duplicates() {
        let d = fixture("b");
        let groups = find(&d, &Options { min_size: 1, exclude: vec![] });
        assert_eq!(groups.len(), 2, "tiny files form their own group at min_size 1");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn same_head_but_different_tail_is_not_a_duplicate() {
        let d = fixture("c");
        let mut big1 = vec![7u8; 200_000];
        let mut big2 = big1.clone();
        big1[199_999] = 1;
        big2[199_999] = 2;
        fs::write(d.join("big1"), big1).unwrap();
        fs::write(d.join("big2"), big2).unwrap();
        let groups = find(&d, &small());
        assert!(!groups.iter().any(|g| g.files.iter().any(|f| f.ends_with("big1"))));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn remove_keeps_one_copy_and_logs() {
        let d = fixture("d");
        let g = find(&d, &small()).remove(0);
        let doomed = vec![d.join("b.bin"), d.join("sub/d.bin")];
        let mut audit = Audit::memory();
        let (n, freed) = remove(&g, &doomed, &mut audit).unwrap();
        assert_eq!((n, freed), (2, 200));
        assert!(d.join("a.bin").exists() && !d.join("b.bin").exists());
        assert_eq!(audit.lines().len(), 2);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn remove_refuses_to_delete_every_copy() {
        let d = fixture("e");
        let g = find(&d, &small()).remove(0);
        assert!(remove(&g, &g.files.clone(), &mut Audit::off()).is_err());
        assert!(g.files.iter().all(|f| f.exists()));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn remove_skips_a_file_that_changed_after_the_scan() {
        let d = fixture("f");
        let g = find(&d, &small()).remove(0);
        fs::write(d.join("b.bin"), vec![9u8; 100]).unwrap(); // edited since the scan
        let (n, _) = remove(&g, &[d.join("b.bin")], &mut Audit::off()).unwrap();
        assert_eq!(n, 0);
        assert!(d.join("b.bin").exists(), "edited file must survive");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn remove_rejects_files_outside_the_group() {
        let d = fixture("g");
        let g = find(&d, &small()).remove(0);
        assert!(remove(&g, &[d.join("c.bin")], &mut Audit::off()).is_err());
        assert!(d.join("c.bin").exists());
        let _ = fs::remove_dir_all(d);
    }
}
