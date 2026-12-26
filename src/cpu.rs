//! CPU tuning through the active power plan's processor settings, in the spirit of QuickCPU:
//! core parking, minimum/maximum processor state and boost mode.
//!
//! Only standard Windows power settings are changed, through `powercfg`. There is no driver,
//! no MSR access and no undervolting. Before the first change the original values are saved,
//! and `reset` puts exactly those back. It never runs `powercfg /restoredefaultschemes`,
//! which would delete every custom plan.

use crate::error::{Error, Result};
use crate::power;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub struct Setting {
    /// `powercfg` alias. Only these are ever passed to powercfg.
    pub alias: &'static str,
    pub name: &'static str,
    pub max: u32,
    pub help: &'static str,
}

pub const SETTINGS: [Setting; 5] = [
    Setting {
        alias: "CPMINCORES",
        name: "Minimum cores unparked (%)",
        max: 100,
        help: "100 keeps every core awake (no core parking).",
    },
    Setting { alias: "CPMAXCORES", name: "Maximum cores unparked (%)", max: 100, help: "Upper limit for awake cores." },
    Setting {
        alias: "PROCTHROTTLEMIN",
        name: "Minimum processor state (%)",
        max: 100,
        help: "Lowest clock speed Windows lets the CPU idle at.",
    },
    Setting {
        alias: "PROCTHROTTLEMAX",
        name: "Maximum processor state (%)",
        max: 100,
        help: "Highest clock speed. Below 100 also limits boost on many CPUs.",
    },
    Setting {
        alias: "PERFBOOSTMODE",
        name: "Boost mode (0-6)",
        max: 6,
        help: "0 off, 1 enabled, 2 aggressive, 3 efficient enabled, 4 efficient aggressive, 5 aggressive at guaranteed, 6 efficient aggressive at guaranteed.",
    },
];

pub fn setting(alias: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.alias.eq_ignore_ascii_case(alias))
}

/// Named bundles of changes.
pub fn preset(name: &str) -> Option<Vec<(&'static str, u32)>> {
    match name.to_ascii_lowercase().as_str() {
        "performance" => {
            Some(vec![("CPMINCORES", 100), ("CPMAXCORES", 100), ("PROCTHROTTLEMAX", 100), ("PERFBOOSTMODE", 2)])
        }
        "efficiency" => Some(vec![("PERFBOOSTMODE", 0), ("PROCTHROTTLEMAX", 80)]),
        _ => None,
    }
}

pub const PRESETS: [&str; 2] = ["performance", "efficiency"];

/// How the engine talks to powercfg. The real one is `power::powercfg`; tests pass a fake.
pub type Runner<'a> = &'a mut dyn FnMut(&[&str]) -> Result<String>;

pub fn system_runner(args: &[&str]) -> Result<String> {
    power::powercfg(args)
}

/// Read AC and DC values from `powercfg /query` output. The last two lines that end in a hex
/// number are the AC and DC indexes. Going by position, not by label, keeps this working on
/// Windows installed in other languages.
pub fn parse_query(text: &str) -> Option<(u32, u32)> {
    let vals: Vec<u32> = text
        .lines()
        .filter_map(|l| {
            let tok = l.split_whitespace().last()?;
            u32::from_str_radix(tok.strip_prefix("0x")?, 16).ok()
        })
        .collect();
    match vals.as_slice() {
        [.., ac, dc] => Some((*ac, *dc)),
        _ => None,
    }
}

/// First GUID found in the text (works for `powercfg /getactivescheme` in any language).
pub fn find_guid(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == ':' || c == '(' || c == ')')
        .find(|t| power::is_guid(t))
        .map(|t| t.to_ascii_lowercase())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub alias: &'static str,
    pub name: &'static str,
    /// `None` when this power plan does not expose the setting.
    pub values: Option<(u32, u32)>,
}

pub fn active_scheme(run: Runner) -> Result<String> {
    find_guid(&run(&["/getactivescheme"])?).ok_or_else(|| Error::new("could not read the active power plan"))
}

pub fn read(run: Runner) -> Result<(String, Vec<Reading>)> {
    let scheme = active_scheme(run)?;
    let mut out = Vec::new();
    for s in &SETTINGS {
        let values = run(&["/query", &scheme, "SUB_PROCESSOR", s.alias]).ok().and_then(|t| parse_query(&t));
        out.push(Reading { alias: s.alias, name: s.name, values });
    }
    Ok((scheme, out))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub alias: String,
    pub ac: u32,
    pub dc: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Backup {
    pub scheme: String,
    pub values: Vec<Saved>,
}

fn load_backup(path: &Path) -> Result<Option<Backup>> {
    match fs::read_to_string(path) {
        Ok(t) => Ok(Some(serde_json::from_str(&t)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save_backup(path: &Path, b: &Backup) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(b)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Check aliases and ranges before anything reaches powercfg.
pub fn validate(changes: &[(&str, u32)]) -> Result<()> {
    if changes.is_empty() {
        return Err(Error::new("nothing to change"));
    }
    for (alias, value) in changes {
        let s = setting(alias).ok_or_else(|| Error::new(format!("unknown CPU setting: {alias}")))?;
        if *value > s.max {
            return Err(Error::new(format!("{} must be between 0 and {} (got {value})", s.alias, s.max)));
        }
    }
    let get = |a: &str| changes.iter().find(|(x, _)| x.eq_ignore_ascii_case(a)).map(|(_, v)| *v);
    for (lo, hi) in [("CPMINCORES", "CPMAXCORES"), ("PROCTHROTTLEMIN", "PROCTHROTTLEMAX")] {
        if let (Some(l), Some(h)) = (get(lo), get(hi))
            && l > h
        {
            return Err(Error::new(format!("{lo} ({l}) cannot be higher than {hi} ({h})")));
        }
    }
    Ok(())
}

/// The powercfg commands that applying would run, for previews.
pub fn plan(scheme: &str, changes: &[(&str, u32)], ac_only: bool) -> Vec<String> {
    let mut v = Vec::new();
    for (alias, value) in changes {
        let alias = alias.to_ascii_uppercase();
        v.push(format!("powercfg /setacvalueindex {scheme} SUB_PROCESSOR {alias} {value}"));
        if !ac_only {
            v.push(format!("powercfg /setdcvalueindex {scheme} SUB_PROCESSOR {alias} {value}"));
        }
    }
    v.push(format!("powercfg /setactive {scheme}"));
    v
}

/// Apply changes to the active plan. The first time a setting is changed its original values
/// are saved; later changes never overwrite that record.
pub fn apply(run: Runner, backup_path: &Path, changes: &[(&str, u32)], ac_only: bool) -> Result<()> {
    validate(changes)?;
    let scheme = active_scheme(run)?;
    let mut backup = load_backup(backup_path)?.unwrap_or_else(|| Backup { scheme: scheme.clone(), values: vec![] });
    if backup.scheme != scheme && !backup.values.is_empty() {
        return Err(Error::new(
            "CPU changes were saved for a different power plan. Run `cpu --reset` first, or switch back to that plan.",
        ));
    }
    backup.scheme = scheme.clone();

    for (alias, _) in changes {
        let alias_up = alias.to_ascii_uppercase();
        if backup.values.iter().any(|s| s.alias == alias_up) {
            continue;
        }
        let text = run(&["/query", &scheme, "SUB_PROCESSOR", &alias_up])
            .map_err(|e| Error::new(format!("{alias_up} is not available on this power plan: {e}")))?;
        let (ac, dc) =
            parse_query(&text).ok_or_else(|| Error::new(format!("could not read the current {alias_up}")))?;
        backup.values.push(Saved { alias: alias_up, ac, dc });
    }
    // Save the originals BEFORE changing anything, so a crash is recoverable.
    save_backup(backup_path, &backup)?;

    for (alias, value) in changes {
        let alias = alias.to_ascii_uppercase();
        let v = value.to_string();
        run(&["/setacvalueindex", &scheme, "SUB_PROCESSOR", &alias, &v])?;
        if !ac_only {
            run(&["/setdcvalueindex", &scheme, "SUB_PROCESSOR", &alias, &v])?;
        }
    }
    run(&["/setactive", &scheme])?;
    Ok(())
}

/// Put back every value saved by `apply`, then forget the backup.
pub fn reset(run: Runner, backup_path: &Path) -> Result<usize> {
    let backup = load_backup(backup_path)?
        .ok_or_else(|| Error::new("no CPU changes are recorded, so there is nothing to reset"))?;
    for s in &backup.values {
        run(&["/setacvalueindex", &backup.scheme, "SUB_PROCESSOR", &s.alias, &s.ac.to_string()])?;
        run(&["/setdcvalueindex", &backup.scheme, "SUB_PROCESSOR", &s.alias, &s.dc.to_string()])?;
    }
    run(&["/setactive", &backup.scheme])?;
    fs::remove_file(backup_path)?;
    Ok(backup.values.len())
}

pub fn backup_path() -> std::path::PathBuf {
    crate::journal::Journal::default_path().with_file_name("cpu_backup.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SCHEME: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

    /// A pretend powercfg that keeps AC/DC values and answers in real powercfg's format.
    struct Fake {
        vals: HashMap<(String, bool), u32>,
        log: Vec<String>,
    }

    impl Fake {
        fn new() -> Self {
            let mut vals = HashMap::new();
            for (a, ac, dc) in [
                ("CPMINCORES", 10, 5),
                ("CPMAXCORES", 100, 100),
                ("PROCTHROTTLEMIN", 5, 5),
                ("PROCTHROTTLEMAX", 100, 100),
                ("PERFBOOSTMODE", 1, 0),
            ] {
                vals.insert((a.to_string(), true), ac);
                vals.insert((a.to_string(), false), dc);
            }
            Fake { vals, log: vec![] }
        }

        fn run(&mut self, args: &[&str]) -> Result<String> {
            self.log.push(args.join(" "));
            match args {
                ["/getactivescheme"] => Ok(format!("Power Scheme GUID: {SCHEME}  (Balanced)")),
                ["/query", _, "SUB_PROCESSOR", alias] => {
                    let ac = *self.vals.get(&(alias.to_string(), true)).ok_or_else(|| Error::new("no such setting"))?;
                    let dc = self.vals[&(alias.to_string(), false)];
                    Ok(format!(
                        "  Power Setting GUID: x  (name)\n    GUID Alias: {alias}\n    Minimum Possible Setting: 0x00000000\n    Maximum Possible Setting: 0x00000064\n  Current AC Power Setting Index: 0x{ac:08x}\n  Current DC Power Setting Index: 0x{dc:08x}\n"
                    ))
                }
                [cmd @ ("/setacvalueindex" | "/setdcvalueindex"), _, "SUB_PROCESSOR", alias, v] => {
                    self.vals.insert((alias.to_string(), *cmd == "/setacvalueindex"), v.parse().unwrap());
                    Ok(String::new())
                }
                ["/setactive", _] => Ok(String::new()),
                other => Err(Error::new(format!("unexpected powercfg call: {other:?}"))),
            }
        }
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("trimline-cpu-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d.join("cpu_backup.json")
    }

    #[test]
    fn parses_query_output_without_relying_on_labels() {
        let text = "  Power Setting GUID: a  (x)\n    Minimum Possible Setting: 0x00000000\n    Maximum Possible Setting: 0x00000064\n    Possible Settings units: %\n  Current AC Power Setting Index: 0x00000064\n  Current DC Power Setting Index: 0x0000000a\n";
        assert_eq!(parse_query(text), Some((100, 10)));
        // Same numbers under made-up non-English labels.
        assert_eq!(parse_query("x: 0x00000000\nQ: 0x00000032\nW: 0x00000001"), Some((50, 1)));
        assert_eq!(parse_query("no numbers"), None);
    }

    #[test]
    fn finds_scheme_guid() {
        assert_eq!(find_guid(&format!("Power Scheme GUID: {SCHEME}  (Balanced)")).as_deref(), Some(SCHEME));
        assert_eq!(find_guid("nothing"), None);
    }

    #[test]
    fn apply_then_reset_restores_every_original_value() {
        let path = tmp("roundtrip");
        let mut f = Fake::new();
        let before = f.vals.clone();
        apply(&mut |a| f.run(a), &path, &preset("performance").unwrap(), false).unwrap();
        assert_eq!(f.vals[&("CPMINCORES".to_string(), true)], 100);
        assert_eq!(f.vals[&("CPMINCORES".to_string(), false)], 100);
        assert_eq!(f.vals[&("PERFBOOSTMODE".to_string(), true)], 2);
        assert!(path.exists(), "backup must exist after applying");

        let n = reset(&mut |a| f.run(a), &path).unwrap();
        assert_eq!(n, 4);
        assert_eq!(f.vals, before, "reset must restore every value exactly");
        assert!(!path.exists());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_second_apply_keeps_the_first_backup() {
        let path = tmp("twice");
        let mut f = Fake::new();
        let before = f.vals.clone();
        apply(&mut |a| f.run(a), &path, &[("PERFBOOSTMODE", 2)], false).unwrap();
        apply(&mut |a| f.run(a), &path, &[("PERFBOOSTMODE", 0), ("CPMINCORES", 100)], false).unwrap();
        reset(&mut |a| f.run(a), &path).unwrap();
        assert_eq!(f.vals, before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn ac_only_leaves_battery_values_alone() {
        let path = tmp("ac");
        let mut f = Fake::new();
        apply(&mut |a| f.run(a), &path, &[("CPMINCORES", 100)], true).unwrap();
        assert_eq!(f.vals[&("CPMINCORES".to_string(), true)], 100);
        assert_eq!(f.vals[&("CPMINCORES".to_string(), false)], 5);
        assert!(!f.log.iter().any(|l| l.starts_with("/setdcvalueindex")));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn validation_blocks_bad_input_before_powercfg_runs() {
        assert!(validate(&[("CPMINCORES", 101)]).is_err());
        assert!(validate(&[("PERFBOOSTMODE", 7)]).is_err());
        assert!(validate(&[("NOPE; calc", 1)]).is_err());
        assert!(validate(&[("PROCTHROTTLEMIN", 90), ("PROCTHROTTLEMAX", 50)]).is_err());
        assert!(validate(&[]).is_err());
        assert!(validate(&[("cpmincores", 100)]).is_ok(), "aliases are case-insensitive");

        let path = tmp("bad");
        let mut f = Fake::new();
        assert!(apply(&mut |a| f.run(a), &path, &[("CPMINCORES", 999)], false).is_err());
        assert!(f.log.is_empty(), "nothing may reach powercfg: {:?}", f.log);
    }

    #[test]
    fn a_missing_setting_fails_cleanly_and_changes_nothing() {
        let path = tmp("missing");
        let mut f = Fake::new();
        f.vals.remove(&("PERFBOOSTMODE".to_string(), true));
        assert!(apply(&mut |a| f.run(a), &path, &[("PERFBOOSTMODE", 2)], false).is_err());
        assert!(!f.log.iter().any(|l| l.starts_with("/setac")), "{:?}", f.log);
        assert!(!path.exists());
    }

    #[test]
    fn reset_without_a_backup_is_an_error() {
        let path = tmp("none");
        let mut f = Fake::new();
        assert!(reset(&mut |a| f.run(a), &path).is_err());
    }

    #[test]
    fn plan_lists_the_exact_commands() {
        let p = plan(SCHEME, &[("cpmincores", 100)], false);
        assert_eq!(p.len(), 3);
        assert!(p[0].contains("/setacvalueindex") && p[0].contains("CPMINCORES 100"));
        assert!(p[1].contains("/setdcvalueindex"));
        assert!(p[2].contains("/setactive"));
        assert_eq!(plan(SCHEME, &[("cpmincores", 100)], true).len(), 2);
    }

    #[test]
    fn presets_are_valid() {
        for name in PRESETS {
            validate(&preset(name).unwrap()).unwrap();
        }
        assert!(preset("turbo-everything").is_none());
    }
}
