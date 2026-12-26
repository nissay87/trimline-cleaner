use std::fs;
use std::path::Path;

/// Total bytes and file count under `path`. Never follows symlinks or junctions.
pub fn dir_size(path: &Path) -> (u64, u64) {
    let mut bytes = 0;
    let mut files = 0;
    let Ok(rd) = fs::read_dir(path) else { return (0, 0) };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = p.symlink_metadata() else { continue };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        } else if ft.is_dir() {
            let (b, f) = dir_size(&p);
            bytes += b;
            files += f;
        } else if ft.is_file() {
            bytes += meta.len();
            files += 1;
        }
    }
    (bytes, files)
}

/// True if the directory's own modified time is at least `min_age` ago.
pub fn old_enough(path: &Path, min_age: std::time::Duration) -> bool {
    path.symlink_metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|m| std::time::SystemTime::now().duration_since(m).ok())
        .map(|age| age >= min_age)
        .unwrap_or(false)
}
