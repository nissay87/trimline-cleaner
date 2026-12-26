//! Disk analyzer: where the space went. Largest files, usage by file type and by top-level
//! folder, with CSV export. Read-only; never follows symlinks or junctions.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtStat {
    pub ext: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub root: PathBuf,
    pub total_bytes: u64,
    pub total_files: u64,
    /// Largest files first.
    pub largest: Vec<(PathBuf, u64)>,
    /// Biggest file types first.
    pub by_extension: Vec<ExtStat>,
    /// Immediate children of the root, biggest first. Loose files are grouped together.
    pub by_child: Vec<(String, u64)>,
}

struct State {
    top_n: usize,
    heap: BinaryHeap<Reverse<(u64, PathBuf)>>,
    ext: BTreeMap<String, (u64, u64)>,
    total_bytes: u64,
    total_files: u64,
}

impl State {
    fn add_file(&mut self, path: PathBuf, size: u64) {
        self.total_bytes += size;
        self.total_files += 1;
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "(none)".to_string());
        let e = self.ext.entry(ext).or_default();
        e.0 += size;
        e.1 += 1;
        if self.top_n > 0 {
            self.heap.push(Reverse((size, path)));
            if self.heap.len() > self.top_n {
                self.heap.pop();
            }
        }
    }
}

/// Walk `dir`, returning the bytes found beneath it.
fn walk(dir: &Path, st: &mut State) -> u64 {
    let mut sum = 0;
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else { continue };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        } else if ft.is_dir() {
            sum += walk(&path, st);
        } else if ft.is_file() {
            sum += meta.len();
            st.add_file(path, meta.len());
        }
    }
    sum
}

pub fn analyze(root: &Path, top_n: usize) -> Analysis {
    let mut st = State { top_n, heap: BinaryHeap::new(), ext: BTreeMap::new(), total_bytes: 0, total_files: 0 };
    let mut by_child: Vec<(String, u64)> = Vec::new();
    let mut loose = 0;

    if let Ok(rd) = fs::read_dir(root) {
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            let ft = meta.file_type();
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                let b = walk(&path, &mut st);
                by_child.push((entry.file_name().to_string_lossy().into_owned(), b));
            } else if ft.is_file() {
                loose += meta.len();
                st.add_file(path, meta.len());
            }
        }
    }
    if loose > 0 {
        by_child.push(("(files directly in this folder)".to_string(), loose));
    }
    by_child.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut largest: Vec<(PathBuf, u64)> = st.heap.into_iter().map(|Reverse((s, p))| (p, s)).collect();
    largest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut by_extension: Vec<ExtStat> =
        st.ext.into_iter().map(|(ext, (bytes, files))| ExtStat { ext, bytes, files }).collect();
    by_extension.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.ext.cmp(&b.ext)));

    Analysis {
        root: root.to_path_buf(),
        total_bytes: st.total_bytes,
        total_files: st.total_files,
        largest,
        by_extension,
        by_child,
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// One table with a `kind` column: `file`, `type` or `folder`.
pub fn to_csv(a: &Analysis) -> String {
    let mut out = String::from("kind,name,bytes,files\n");
    for (p, b) in &a.largest {
        out.push_str(&format!("file,{},{b},1\n", csv_field(&p.display().to_string())));
    }
    for e in &a.by_extension {
        out.push_str(&format!("type,{},{},{}\n", csv_field(&e.ext), e.bytes, e.files));
    }
    for (name, b) in &a.by_child {
        out.push_str(&format!("folder,{},{b},\n", csv_field(name)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trimline-analyze-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("big")).unwrap();
        fs::create_dir_all(d.join("small/deep")).unwrap();
        fs::write(d.join("big/movie.MKV"), vec![0u8; 1000]).unwrap();
        fs::write(d.join("big/note.txt"), vec![0u8; 10]).unwrap();
        fs::write(d.join("small/deep/a.txt"), vec![0u8; 30]).unwrap();
        fs::write(d.join("readme"), vec![0u8; 5]).unwrap();
        d
    }

    #[test]
    fn totals_and_rankings_are_correct() {
        let d = fixture("totals");
        let a = analyze(&d, 2);
        assert_eq!((a.total_bytes, a.total_files), (1045, 4));
        assert_eq!(a.largest.len(), 2);
        assert_eq!(a.largest[0].1, 1000);
        assert_eq!(a.largest[1].1, 30);
        assert_eq!(a.by_extension[0], ExtStat { ext: "mkv".into(), bytes: 1000, files: 1 });
        let txt = a.by_extension.iter().find(|e| e.ext == "txt").unwrap();
        assert_eq!((txt.bytes, txt.files), (40, 2));
        assert!(a.by_extension.iter().any(|e| e.ext == "(none)"));
        assert_eq!(a.by_child[0], ("big".to_string(), 1010));
        assert!(a.by_child.iter().any(|(n, b)| n.contains("directly") && *b == 5));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn csv_escapes_commas_and_quotes() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        let d = fixture("csv");
        let csv = to_csv(&analyze(&d, 1));
        assert!(csv.starts_with("kind,name,bytes,files\n"));
        assert!(csv.lines().any(|l| l.starts_with("type,mkv,1000,1")));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn top_zero_still_counts_everything() {
        let d = fixture("topzero");
        let a = analyze(&d, 0);
        assert!(a.largest.is_empty());
        assert_eq!(a.total_files, 4);
        let _ = fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let d = fixture("symlink");
        std::os::unix::fs::symlink(std::env::temp_dir(), d.join("loop")).unwrap();
        assert_eq!(analyze(&d, 1).total_files, 4);
        let _ = fs::remove_dir_all(d);
    }
}
