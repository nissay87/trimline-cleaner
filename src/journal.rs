use crate::error::Result;
use crate::tweak::{Hive, RegValue};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The value a registry entry held before Trimline touched it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub hive: Hive,
    pub path: String,
    pub name: String,
    /// `None` means the value did not exist.
    pub previous: Option<RegValue>,
}

/// Undo log. Keyed by tweak id; the *first* previous value is kept, so reverting always
/// returns to the state before Trimline, even if a tweak is applied twice.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Journal {
    pub tweaks: BTreeMap<String, Vec<JournalEntry>>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Journal {
    /// Default location: `%APPDATA%\Trimline` on Windows, `~/.config/trimline` elsewhere.
    /// `TRIMLINE_HOME` overrides both (used by tests).
    pub fn default_path() -> PathBuf {
        if let Some(home) = std::env::var_os("TRIMLINE_HOME") {
            return PathBuf::from(home).join("journal.json");
        }
        #[cfg(windows)]
        let base = std::env::var_os("APPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
        base.unwrap_or_else(std::env::temp_dir)
            .join(if cfg!(windows) { "Trimline" } else { "trimline" })
            .join("journal.json")
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut j = match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str::<Journal>(&text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Journal::default(),
            Err(e) => return Err(e.into()),
        };
        j.path = Some(path.to_path_buf());
        Ok(j)
    }

    /// A journal that never touches disk (dry runs, tests).
    pub fn in_memory() -> Self {
        Journal::default()
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Write to a temp file then rename, so a crash never leaves a half-written journal.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn has(&self, tweak_id: &str) -> bool {
        self.tweaks.contains_key(tweak_id)
    }
}
