//! Plan, apply and revert registry tweaks, with a journal so every change can be undone.

use crate::error::{Error, Result};
use crate::journal::{Journal, JournalEntry};
use crate::registry::RegistryBackend;
use crate::tweak::{Hive, RegEdit, RegValue, Tweak, TweakState};

/// One line of a preview: what will change, from what, to what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub tweak_id: &'static str,
    pub hive: Hive,
    pub path: &'static str,
    pub name: &'static str,
    pub from: Option<RegValue>,
    pub to: RegValue,
}

impl Change {
    pub fn describe(&self) -> String {
        let from = match &self.from {
            Some(v) => v.to_string(),
            None => "(not set)".to_string(),
        };
        format!("{}\\{}\\{}: {} -> {}", self.hive, self.path, self.name, from, self.to)
    }
}

pub fn state(reg: &dyn RegistryBackend, tweak: &Tweak) -> Result<TweakState> {
    let mut matching = 0;
    for e in &tweak.edits {
        if reg.read(e.hive, e.path, e.name)?.as_ref() == Some(&e.apply) {
            matching += 1;
        }
    }
    Ok(match matching {
        0 => TweakState::NotApplied,
        n if n == tweak.edits.len() => TweakState::Applied,
        _ => TweakState::Partial,
    })
}

/// Everything that would change. Values that already match are left out.
pub fn plan_apply(reg: &dyn RegistryBackend, tweaks: &[Tweak]) -> Result<Vec<Change>> {
    let mut out = Vec::new();
    for t in tweaks {
        for e in &t.edits {
            let current = reg.read(e.hive, e.path, e.name)?;
            if current.as_ref() != Some(&e.apply) {
                out.push(Change {
                    tweak_id: t.id,
                    hive: e.hive,
                    path: e.path,
                    name: e.name,
                    from: current,
                    to: e.apply.clone(),
                });
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Default)]
pub struct Report {
    pub applied: Vec<&'static str>,
    pub failed: Vec<(&'static str, Error)>,
}

fn restore(reg: &mut dyn RegistryBackend, hive: Hive, path: &str, name: &str, prev: &Option<RegValue>) -> Result<()> {
    match prev {
        Some(v) => reg.write(hive, path, name, v),
        None => reg.delete(hive, path, name),
    }
}

/// Apply tweaks one at a time. Each tweak is all-or-nothing: if a write fails partway,
/// the values already written for that tweak are put back and the tweak is reported failed.
pub fn apply(reg: &mut dyn RegistryBackend, journal: &mut Journal, tweaks: &[Tweak]) -> Report {
    let mut report = Report::default();
    for t in tweaks {
        match apply_one(reg, journal, t) {
            Ok(()) => report.applied.push(t.id),
            Err(e) => report.failed.push((t.id, e)),
        }
    }
    report
}

fn apply_one(reg: &mut dyn RegistryBackend, journal: &mut Journal, t: &Tweak) -> Result<()> {
    // Capture previous values first. Keep the earliest record if the tweak was applied before.
    let already_journaled = journal.has(t.id);
    if !already_journaled {
        let mut entries = Vec::new();
        for e in &t.edits {
            entries.push(JournalEntry {
                hive: e.hive,
                path: e.path.to_string(),
                name: e.name.to_string(),
                previous: reg.read(e.hive, e.path, e.name)?,
            });
        }
        journal.tweaks.insert(t.id.to_string(), entries);
        // Persist the undo record BEFORE changing anything, so a crash is recoverable.
        journal.save()?;
    }

    let mut done: Vec<&RegEdit> = Vec::new();
    for e in &t.edits {
        if let Err(err) = reg.write(e.hive, e.path, e.name, &e.apply) {
            // Roll back this tweak's writes, newest first.
            let entries = journal.tweaks.get(t.id).cloned().unwrap_or_default();
            for d in done.iter().rev() {
                if let Some(entry) = entries.iter().find(|x| x.hive == d.hive && x.path == d.path && x.name == d.name) {
                    let _ = restore(reg, d.hive, d.path, d.name, &entry.previous);
                }
            }
            if !already_journaled {
                journal.tweaks.remove(t.id);
                let _ = journal.save();
            }
            return Err(err);
        }
        done.push(e);
    }
    Ok(())
}

/// Undo a tweak. Uses the journal when present; otherwise falls back to Windows' stock values.
/// Returns how many values were restored.
pub fn revert(reg: &mut dyn RegistryBackend, journal: &mut Journal, t: &Tweak) -> Result<usize> {
    let mut count = 0;
    if let Some(entries) = journal.tweaks.get(t.id).cloned() {
        for e in &entries {
            restore(reg, e.hive, &e.path, &e.name, &e.previous)?;
            count += 1;
        }
        journal.tweaks.remove(t.id);
        journal.save()?;
    } else {
        for e in &t.edits {
            restore(reg, e.hive, e.path, e.name, &e.default)?;
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;
    use crate::registry::MemoryRegistry;

    /// Backend that fails the Nth write, to test rollback.
    struct Flaky {
        inner: MemoryRegistry,
        writes_left: usize,
    }
    impl RegistryBackend for Flaky {
        fn read(&self, h: Hive, p: &str, n: &str) -> Result<Option<RegValue>> {
            self.inner.read(h, p, n)
        }
        fn write(&mut self, h: Hive, p: &str, n: &str, v: &RegValue) -> Result<()> {
            if self.writes_left == 0 {
                return Err(Error::new("simulated failure"));
            }
            self.writes_left -= 1;
            self.inner.write(h, p, n, v)
        }
        fn delete(&mut self, h: Hive, p: &str, n: &str) -> Result<()> {
            self.inner.delete(h, p, n)
        }
        fn describe(&self) -> &'static str {
            "flaky"
        }
        fn is_live(&self) -> bool {
            false
        }
    }

    #[test]
    fn apply_then_revert_restores_original_state() {
        let t = catalog::find("ui.taskbar-left").unwrap();
        let mut reg = MemoryRegistry::new();
        let e = &t.edits[0];
        reg.write(e.hive, e.path, e.name, &RegValue::Dword(1)).unwrap();
        let mut j = Journal::in_memory();

        assert_eq!(state(&reg, &t).unwrap(), TweakState::NotApplied);
        let report = apply(&mut reg, &mut j, std::slice::from_ref(&t));
        assert!(report.failed.is_empty());
        assert_eq!(state(&reg, &t).unwrap(), TweakState::Applied);

        revert(&mut reg, &mut j, &t).unwrap();
        assert_eq!(reg.read(e.hive, e.path, e.name).unwrap(), Some(RegValue::Dword(1)));
        assert!(!j.has(t.id));
    }

    #[test]
    fn revert_deletes_values_that_did_not_exist() {
        let t = catalog::find("privacy.start-web-search").unwrap();
        let mut reg = MemoryRegistry::new();
        let mut j = Journal::in_memory();
        apply(&mut reg, &mut j, std::slice::from_ref(&t));
        revert(&mut reg, &mut j, &t).unwrap();
        let e = &t.edits[0];
        assert_eq!(reg.read(e.hive, e.path, e.name).unwrap(), None);
    }

    #[test]
    fn applying_twice_keeps_the_first_previous_value() {
        let t = catalog::find("ui.menu-delay").unwrap();
        let mut reg = MemoryRegistry::new();
        let e = &t.edits[0];
        reg.write(e.hive, e.path, e.name, &RegValue::Sz("400".into())).unwrap();
        let mut j = Journal::in_memory();
        apply(&mut reg, &mut j, std::slice::from_ref(&t));
        apply(&mut reg, &mut j, std::slice::from_ref(&t));
        revert(&mut reg, &mut j, &t).unwrap();
        assert_eq!(reg.read(e.hive, e.path, e.name).unwrap(), Some(RegValue::Sz("400".into())));
    }

    #[test]
    fn plan_skips_values_that_already_match() {
        let t = catalog::find("ui.taskbar-left").unwrap();
        let mut reg = MemoryRegistry::new();
        assert_eq!(plan_apply(&reg, std::slice::from_ref(&t)).unwrap().len(), 1);
        apply(&mut reg, &mut Journal::in_memory(), std::slice::from_ref(&t));
        assert!(plan_apply(&reg, &[t]).unwrap().is_empty());
    }

    #[test]
    fn failed_tweak_is_rolled_back_completely() {
        // privacy.activity-history has three edits; let two writes succeed, fail the third.
        let t = catalog::find("privacy.activity-history").unwrap();
        let mut reg = Flaky { inner: MemoryRegistry::new(), writes_left: 2 };
        let mut j = Journal::in_memory();
        let report = apply(&mut reg, &mut j, std::slice::from_ref(&t));
        assert_eq!(report.failed.len(), 1);
        for e in &t.edits {
            assert_eq!(reg.inner.read(e.hive, e.path, e.name).unwrap(), None, "{} left behind", e.name);
        }
        assert!(!j.has(t.id), "journal entry should be dropped after rollback");
    }

    #[test]
    fn partial_state_is_detected() {
        let t = catalog::find("gaming.mouse-accel").unwrap();
        let mut reg = MemoryRegistry::new();
        let e = &t.edits[0];
        reg.write(e.hive, e.path, e.name, &e.apply).unwrap();
        assert_eq!(state(&reg, &t).unwrap(), TweakState::Partial);
    }

    #[test]
    fn journal_survives_a_save_and_load() {
        let dir = std::env::temp_dir().join(format!("trimline-test-{}", std::process::id()));
        let path = dir.join("journal.json");
        let t = catalog::find("ui.hidden-files").unwrap();
        let mut reg = MemoryRegistry::new();
        let mut j = Journal::load(&path).unwrap();
        apply(&mut reg, &mut j, std::slice::from_ref(&t));
        let loaded = Journal::load(&path).unwrap();
        assert!(loaded.has(t.id));
        let _ = std::fs::remove_dir_all(dir);
    }
}
