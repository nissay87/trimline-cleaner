use clap::{Args, Parser, Subcommand};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;
use trimline::audit::Audit;
use trimline::glob::Env;
use trimline::journal::Journal;
use trimline::tweak::{Category, TweakState};
use trimline::{
    analyzer, appdata, catalog, cleanup, cpu, debloat, devclean, dupes, engine, installer, memory, power, registry,
    rules, schedule, systools,
};

#[derive(Parser)]
#[command(name = "trimline", version, about = "Reversible, previewed Windows optimization and cleaning")]
struct Cli {
    /// Print machine-readable JSON instead of text (where supported)
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Args)]
struct Common {
    /// Actually make the change. Without this, every command is only a preview.
    #[arg(long)]
    yes: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the graphical app (default)
    /// Open the window
    Gui {
        /// Graphics backend: glow (OpenGL) or wgpu (DirectX/Vulkan). Default tries glow, then wgpu.
        #[arg(long)]
        renderer: Option<String>,
    },
    /// List tweaks and whether each is applied
    List {
        #[arg(long)]
        category: Option<String>,
    },
    /// Show what applying tweaks would change
    Preview { ids: Vec<String> },
    /// Apply tweaks (previews unless --yes)
    Apply {
        ids: Vec<String>,
        #[command(flatten)]
        c: Common,
    },
    /// Undo tweaks using the saved journal
    Revert { ids: Vec<String> },
    /// List, remove or restore preinstalled apps
    Debloat {
        /// Package names. With none, the curated list is shown.
        ids: Vec<String>,
        /// Bring the named apps back instead of removing them
        #[arg(long)]
        restore: bool,
        /// List every app installed on this PC with a Safe/Caution/Unknown/Protected label
        #[arg(long)]
        installed: bool,
        /// Remove for every user and de-provision. The files are deleted, so this cannot be restored
        #[arg(long)]
        all_users: bool,
        #[command(flatten)]
        c: Common,
    },
    /// Show or set the active power plan
    Power { guid: Option<String> },
    /// Clean caches and temp files using named rules
    Clean {
        /// Rule ids (see --list). With none, every default-on rule runs.
        ids: Vec<String>,
        /// Only these categories: windows, browsers, gpu, dev, apps
        #[arg(long = "category")]
        categories: Vec<String>,
        /// Include opt-in rules (GPU shader and developer caches)
        #[arg(long)]
        all: bool,
        /// List the available rules and exit
        #[arg(long)]
        list: bool,
        /// Leave this path alone (repeatable)
        #[arg(long = "exclude")]
        exclude: Vec<PathBuf>,
        /// Only touch files older than this many hours
        #[arg(long, default_value_t = 24)]
        min_age_hours: u64,
        #[command(flatten)]
        c: Common,
    },
    /// Find (and remove) build output like node_modules and target
    Dev {
        /// Folder to search
        root: PathBuf,
        #[arg(long, default_value_t = 6)]
        depth: usize,
        /// Skip folders changed in the last N days
        #[arg(long, default_value_t = 0)]
        min_age_days: u64,
        /// Only these kinds (see output); repeatable
        #[arg(long = "kind")]
        kinds: Vec<String>,
        #[command(flatten)]
        c: Common,
    },
    /// Find (and remove) cache, temp and crash folders in AppData
    Appdata {
        #[arg(long, default_value_t = 4)]
        depth: usize,
        #[arg(long, default_value_t = 7)]
        min_age_days: u64,
        #[command(flatten)]
        c: Common,
    },
    /// Find duplicate files (keeps the first copy of each group when removing)
    Dupes {
        root: PathBuf,
        /// Ignore files smaller than this many KiB
        #[arg(long, default_value_t = 1024)]
        min_kib: u64,
        #[arg(long = "exclude")]
        exclude: Vec<PathBuf>,
        #[command(flatten)]
        c: Common,
    },
    /// Show where disk space went
    Analyze {
        root: PathBuf,
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Write the result as CSV to this file
        #[arg(long)]
        csv: Option<PathBuf>,
    },
    /// Show RAM use, or trim idle memory out of running programs (Windows)
    Memory {
        /// Trim working sets now
        #[arg(long)]
        trim: bool,
        /// With --trim, only act when free memory is below this percentage
        #[arg(long)]
        if_free_below: Option<f32>,
    },
    /// Show or change CPU power settings: core parking, boost mode, processor state (Windows)
    Cpu {
        /// performance | efficiency
        #[arg(long)]
        preset: Option<String>,
        /// Minimum cores kept awake, 0-100 (100 turns core parking off)
        #[arg(long)]
        min_cores: Option<u32>,
        #[arg(long)]
        max_cores: Option<u32>,
        /// Minimum processor state, 0-100
        #[arg(long)]
        min_state: Option<u32>,
        /// Maximum processor state, 0-100
        #[arg(long)]
        max_state: Option<u32>,
        /// Boost mode, 0-6 (0 off, 2 aggressive)
        #[arg(long)]
        boost: Option<u32>,
        /// Change only the plugged-in values, not battery
        #[arg(long)]
        ac_only: bool,
        /// Put back the values Trimline saved before its first change
        #[arg(long)]
        reset: bool,
        #[command(flatten)]
        c: Common,
    },
    /// Find orphaned Windows Installer files; move them to a backup folder or put them back (Windows)
    Installer {
        /// Move the orphaned files into the backup folder
        #[arg(long = "move")]
        move_files: bool,
        /// Put previously moved files back
        #[arg(long)]
        restore: bool,
        /// Backup folder (default: inside Trimline's data folder)
        #[arg(long)]
        to: Option<PathBuf>,
        /// Never report files whose name contains this text; repeatable
        #[arg(long = "exclude")]
        exclude: Vec<String>,
        /// Go ahead even when almost every file looks orphaned (usually means the list is wrong)
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        c: Common,
    },
    /// One-click maintenance commands (DISM cleanup, hibernation, Recycle Bin)
    Tools {
        id: Option<String>,
        #[command(flatten)]
        c: Common,
    },
    /// Schedule `clean --yes` with Windows Task Scheduler
    Schedule {
        /// create | remove
        action: String,
        #[arg(long, default_value = "03:00")]
        time: String,
        /// daily | weekly
        #[arg(long, default_value = "weekly")]
        every: String,
    },
}

fn main() {
    // `trimline clean --list | head` closes our output early. println! would panic with a
    // scary message, so exit quietly when stdout is gone.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("");
        if msg.contains("failed printing to stdout") {
            std::process::exit(0);
        }
        default_hook(info);
    }));
    let cli = Cli::parse();
    let json = cli.json;
    let code = match run(cli.command.unwrap_or(Cmd::Gui { renderer: None }), json) {
        Ok(()) => 0,
        Err(e) => {
            if json {
                println!("{}", json!({ "error": e.to_string() }));
            } else {
                eprintln!("error: {e}");
            }
            1
        }
    };
    std::process::exit(code);
}

fn resolve(ids: &[String]) -> trimline::Result<Vec<trimline::tweak::Tweak>> {
    ids.iter()
        .map(|id| {
            catalog::find(id).ok_or_else(|| trimline::Error::new(format!("unknown tweak: {id} (try `trimline list`)")))
        })
        .collect()
}

fn hours(h: u64) -> Duration {
    Duration::from_secs(h * 3600)
}

fn days(d: u64) -> Duration {
    Duration::from_secs(d * 86_400)
}

fn run(cmd: Cmd, as_json: bool) -> trimline::Result<()> {
    match cmd {
        Cmd::Gui { renderer } => {
            #[cfg(feature = "gui")]
            {
                return trimline::gui::run(renderer.as_deref());
            }
            #[cfg(not(feature = "gui"))]
            {
                let _ = renderer;
                return Err(trimline::Error::new("this build has no GUI; rebuild with the `gui` feature"));
            }
        }
        Cmd::List { category } => {
            let reg = registry::system_registry();
            let want = category.map(|c| c.to_ascii_lowercase());
            let mut rows = Vec::new();
            for cat in Category::ALL {
                if want.as_deref().is_some_and(|w| w != cat.label().to_ascii_lowercase()) {
                    continue;
                }
                for t in catalog::all().iter().filter(|t| t.category == cat) {
                    let st = engine::state(reg.as_ref(), t)?;
                    rows.push((cat, t.clone(), st));
                }
            }
            if as_json {
                let v: Vec<_> = rows
                    .iter()
                    .map(|(c, t, s)| json!({"id": t.id, "title": t.title, "category": c.label(), "needs_admin": t.needs_admin,
                        "state": match s { TweakState::Applied => "applied", TweakState::Partial => "partial", TweakState::NotApplied => "off" }}))
                    .collect();
                println!("{}", json!({"backend": reg.describe(), "tweaks": v}));
            } else {
                println!("backend: {}\n", reg.describe());
                let mut last = None;
                for (cat, t, st) in &rows {
                    if last != Some(*cat) {
                        println!("{}", cat.label());
                        last = Some(*cat);
                    }
                    let mark = match st {
                        TweakState::Applied => "[x]",
                        TweakState::Partial => "[~]",
                        TweakState::NotApplied => "[ ]",
                    };
                    println!("  {mark} {:<28} {}{}", t.id, t.title, if t.needs_admin { " (admin)" } else { "" });
                }
            }
        }
        Cmd::Preview { ids } => {
            let reg = registry::system_registry();
            let changes = engine::plan_apply(reg.as_ref(), &resolve(&ids)?)?;
            if as_json {
                let v: Vec<_> = changes.iter().map(|c| c.describe()).collect();
                println!("{}", json!({"changes": v}));
            } else if changes.is_empty() {
                println!("Nothing to change.");
            } else {
                for c in changes {
                    println!("{}", c.describe());
                }
            }
        }
        Cmd::Apply { ids, c } => {
            let tweaks = resolve(&ids)?;
            let mut reg = registry::system_registry();
            let changes = engine::plan_apply(reg.as_ref(), &tweaks)?;
            println!("backend: {}", reg.describe());
            for ch in &changes {
                println!("  {}", ch.describe());
            }
            if changes.is_empty() {
                println!("Nothing to change.");
                return Ok(());
            }
            if !c.yes {
                println!("\nPreview only. Re-run with --yes to apply.");
                return Ok(());
            }
            let mut journal = Journal::load(&Journal::default_path())?;
            let report = engine::apply(reg.as_mut(), &mut journal, &tweaks);
            for id in &report.applied {
                println!("applied  {id}");
            }
            for (id, e) in &report.failed {
                eprintln!("FAILED   {id}: {e}");
            }
            if !report.failed.is_empty() {
                return Err(trimline::Error::new("some tweaks failed and were rolled back"));
            }
        }
        Cmd::Revert { ids } => {
            let tweaks = resolve(&ids)?;
            let mut reg = registry::system_registry();
            let mut journal = Journal::load(&Journal::default_path())?;
            for t in &tweaks {
                let n = engine::revert(reg.as_mut(), &mut journal, t)?;
                println!("reverted {} ({n} values)", t.id);
            }
        }
        Cmd::Debloat { ids, restore, installed, all_users, c } => {
            if installed {
                for (name, risk) in debloat::installed()? {
                    println!("{:<10} {name}", risk.label());
                }
                return Ok(());
            }
            if ids.is_empty() {
                for p in debloat::catalog() {
                    let warn = p.caution.map(|c| format!("  ! {c}")).unwrap_or_default();
                    println!("{:<8} {:<44} {}{warn}", debloat::risk_of(p.id).label(), p.id, p.title);
                }
                return Ok(());
            }
            let scope = if all_users { debloat::Scope::AllUsers } else { debloat::Scope::CurrentUser };
            let verb = if restore { "restore" } else { "remove" };
            for id in &ids {
                println!(
                    "{}",
                    if restore { debloat::restore_script_for(id)? } else { debloat::script_for(id, scope)? }
                );
            }
            if !restore && all_users {
                println!(
                    "\nNote: --all-users deletes the app's files. `debloat --restore` cannot bring it back; you would reinstall from the Microsoft Store."
                );
            }
            if !c.yes {
                println!("\nPreview only. Re-run with --yes to {verb}.");
                return Ok(());
            }
            let mut failed = false;
            for id in &ids {
                let result = if restore { debloat::restore(id) } else { debloat::remove(id, scope) };
                match result {
                    Ok(()) => println!("{}  {id}", if restore { "restored" } else { "removed " }),
                    Err(e) => {
                        failed = true;
                        eprintln!("FAILED   {id}: {e}");
                    }
                }
            }
            if failed {
                return Err(trimline::Error::new("some apps could not be processed"));
            }
        }
        Cmd::Power { guid } => match guid {
            Some(g) => {
                power::set_active(&g)?;
                println!("activated {g}");
            }
            None => {
                for p in power::list()? {
                    println!("{} {}  {}", if p.active { "*" } else { " " }, p.guid, p.name);
                }
            }
        },
        Cmd::Clean { ids, categories, all, list, exclude, min_age_hours, c } => {
            if list {
                for r in rules::all() {
                    let flags = format!(
                        "{}{}",
                        if r.default_on { "" } else { " [opt-in]" },
                        if r.needs_admin { " [admin]" } else { "" }
                    );
                    println!("{:<28} {:<18} {}{flags}", r.id, r.category.label(), r.name);
                }
                return Ok(());
            }
            let chosen = rules::select(&ids, &categories, all)?;
            let env = Env::from_process();
            let opts = cleanup::Options { min_age: hours(min_age_hours), exclude, name_filter: None };
            let mut audit = if c.yes { Audit::file(Audit::default_path()) } else { Audit::off() };
            let (mut total_bytes, mut total_freed) = (0u64, 0u64);
            let mut rows = Vec::new();
            for r in &chosen {
                let scan = rules::scan_rule(r, &env, &opts);
                total_bytes += scan.bytes();
                let freed = if c.yes && scan.files() > 0 { rules::clean_rule(&scan, &mut audit).freed } else { 0 };
                total_freed += freed;
                rows.push(json!({"rule": r.id, "files": scan.files(), "bytes": scan.bytes(), "freed": freed}));
                if !as_json && scan.files() > 0 {
                    print!("{:<28} {:>6} files  {:>10}", r.id, scan.files(), cleanup::human(scan.bytes()));
                    if c.yes {
                        print!("   freed {}", cleanup::human(freed));
                    }
                    println!();
                    if let Some(note) = r.caution {
                        println!("{:<28} ! {note}", "");
                    }
                }
            }
            if as_json {
                println!(
                    "{}",
                    json!({"dry_run": !c.yes, "reclaimable": total_bytes, "freed": total_freed, "rules": rows})
                );
            } else if c.yes {
                println!("\nFreed {}. Audit log: {}", cleanup::human(total_freed), Audit::default_path().display());
            } else {
                println!("\n{} reclaimable. Preview only; re-run with --yes to delete.", cleanup::human(total_bytes));
            }
        }
        Cmd::Dev { root, depth, min_age_days, kinds, c } => {
            let opts = devclean::ScanOptions {
                max_depth: depth,
                min_age: days(min_age_days),
                only_kinds: if kinds.is_empty() { None } else { Some(kinds) },
            };
            let found = devclean::scan(&root, &opts);
            let total: u64 = found.iter().map(|f| f.bytes).sum();
            if as_json {
                let v: Vec<_> = found
                    .iter()
                    .map(|f| json!({"path": f.path, "kind": f.kind, "bytes": f.bytes, "restore": f.restore}))
                    .collect();
                println!("{}", json!({"dry_run": !c.yes, "total": total, "found": v}));
            } else {
                for f in &found {
                    println!(
                        "{:>10}  {:<14} {}  (restore: {})",
                        cleanup::human(f.bytes),
                        f.kind,
                        f.path.display(),
                        f.restore
                    );
                }
                println!("\n{} folders, {}", found.len(), cleanup::human(total));
            }
            if c.yes {
                let mut audit = Audit::file(Audit::default_path());
                let mut freed = 0;
                for f in &found {
                    match devclean::remove(f, &root, &mut audit) {
                        Ok(b) => freed += b,
                        Err(e) => eprintln!("skipped: {e}"),
                    }
                }
                println!("Freed {}", cleanup::human(freed));
            } else if !as_json {
                println!("Preview only. Re-run with --yes to delete these folders permanently.");
            }
        }
        Cmd::Appdata { depth, min_age_days, c } => {
            let roots = appdata::roots(&Env::from_process());
            let found = appdata::scan(&roots, depth, days(min_age_days));
            let total: u64 = found.iter().map(|f| f.bytes).sum();
            if as_json {
                let v: Vec<_> = found.iter().map(|f| json!({"path": f.path, "app": f.app, "bytes": f.bytes})).collect();
                println!("{}", json!({"dry_run": !c.yes, "total": total, "found": v}));
            } else {
                for f in &found {
                    println!("{:>10}  {:<22} {}", cleanup::human(f.bytes), f.app, f.path.display());
                }
                println!("\n{} folders, {}", found.len(), cleanup::human(total));
            }
            if c.yes {
                let mut audit = Audit::file(Audit::default_path());
                let mut freed = 0;
                for f in &found {
                    match appdata::remove(f, &roots, &mut audit) {
                        Ok(b) => freed += b,
                        Err(e) => eprintln!("skipped: {e}"),
                    }
                }
                println!("Freed {}", cleanup::human(freed));
            } else if !as_json {
                println!("Preview only. Re-run with --yes to delete these folders permanently.");
            }
        }
        Cmd::Dupes { root, min_kib, exclude, c } => {
            let groups = dupes::find(&root, &dupes::Options { min_size: min_kib * 1024, exclude });
            let wasted = dupes::total_wasted(&groups);
            if as_json {
                let v: Vec<_> =
                    groups.iter().map(|g| json!({"size": g.size, "sha256": g.hash, "files": g.files})).collect();
                println!("{}", json!({"dry_run": !c.yes, "wasted": wasted, "groups": v}));
            } else {
                for g in &groups {
                    println!("{} x {} each  (sha256 {}...)", g.files.len(), cleanup::human(g.size), &g.hash[..12]);
                    for (i, f) in g.files.iter().enumerate() {
                        println!("   {} {}", if i == 0 { "keep  " } else { "remove" }, f.display());
                    }
                }
                println!("\n{} groups, {} reclaimable", groups.len(), cleanup::human(wasted));
            }
            if c.yes {
                let mut audit = Audit::file(Audit::default_path());
                let mut freed = 0;
                for g in &groups {
                    let doomed: Vec<PathBuf> = g.files[1..].to_vec();
                    match dupes::remove(g, &doomed, &mut audit) {
                        Ok((_, b)) => freed += b,
                        Err(e) => eprintln!("skipped: {e}"),
                    }
                }
                println!("Freed {}. First copy of every group was kept.", cleanup::human(freed));
            } else if !as_json {
                println!("Preview only. Re-run with --yes to delete the copies marked 'remove'.");
            }
        }
        Cmd::Analyze { root, top, csv } => {
            let a = analyzer::analyze(&root, top);
            if let Some(path) = csv {
                std::fs::write(&path, analyzer::to_csv(&a))?;
                println!("wrote {}", path.display());
            }
            if as_json {
                let largest: Vec<_> = a.largest.iter().map(|(p, b)| json!({"path": p, "bytes": b})).collect();
                let types: Vec<_> = a
                    .by_extension
                    .iter()
                    .take(15)
                    .map(|e| json!({"ext": e.ext, "bytes": e.bytes, "files": e.files}))
                    .collect();
                let kids: Vec<_> = a.by_child.iter().map(|(n, b)| json!({"name": n, "bytes": b})).collect();
                println!(
                    "{}",
                    json!({"total_bytes": a.total_bytes, "total_files": a.total_files, "largest": largest, "types": types, "folders": kids})
                );
            } else {
                println!("{}: {} in {} files\n", a.root.display(), cleanup::human(a.total_bytes), a.total_files);
                println!("Biggest folders");
                for (n, b) in a.by_child.iter().take(10) {
                    println!("  {:>10}  {n}", cleanup::human(*b));
                }
                println!("\nBiggest file types");
                for e in a.by_extension.iter().take(10) {
                    println!("  {:>10}  .{} ({} files)", cleanup::human(e.bytes), e.ext, e.files);
                }
                println!("\nLargest files");
                for (p, b) in &a.largest {
                    println!("  {:>10}  {}", cleanup::human(*b), p.display());
                }
            }
        }
        Cmd::Memory { trim, if_free_below } => {
            let before = memory::stats();
            let mut after = None;
            let mut result = None;
            let mut skipped_reason = None;
            if trim {
                if memory::should_trim(&before, if_free_below) {
                    result = Some(memory::trim()?);
                    after = Some(memory::stats());
                } else {
                    skipped_reason = Some(format!(
                        "{:.0}% is free, which is not below the {:.0}% limit",
                        before.free_percent(),
                        if_free_below.unwrap_or(0.0)
                    ));
                }
            }
            if as_json {
                println!(
                    "{}",
                    json!({
                        "used": before.used, "total": before.total, "free_percent": before.free_percent(),
                        "trimmed": result.map(|r| r.trimmed), "skipped": result.map(|r| r.skipped),
                        "used_after": after.map(|a| a.used), "not_trimmed_because": skipped_reason,
                    })
                );
            } else {
                println!(
                    "Memory in use: {} of {} ({:.0}% free)",
                    cleanup::human(before.used),
                    cleanup::human(before.total),
                    before.free_percent()
                );
                if let (Some(r), Some(a)) = (result, after) {
                    println!(
                        "Trimmed {} programs ({} skipped, usually protected or already exited).",
                        r.trimmed, r.skipped
                    );
                    println!(
                        "Now in use: {}  (freed {})",
                        cleanup::human(a.used),
                        cleanup::human(before.used.saturating_sub(a.used))
                    );
                    println!(
                        "Note: trimmed pages come back when a program needs them, so the gain is often temporary."
                    );
                } else if let Some(why) = skipped_reason {
                    println!("Not trimmed: {why}.");
                } else if !trim {
                    println!("Add --trim to free idle memory. This does not clear the standby list.");
                }
            }
        }
        Cmd::Cpu { preset, min_cores, max_cores, min_state, max_state, boost, ac_only, reset, c } => {
            let mut run = |a: &[&str]| cpu::system_runner(a);
            let backup = cpu::backup_path();
            if reset {
                println!("Will restore the CPU values saved in {}", backup.display());
                if !c.yes {
                    println!("\nPreview only. Re-run with --yes to reset.");
                    return Ok(());
                }
                let n = cpu::reset(&mut run, &backup)?;
                println!("Restored {n} settings.");
                return Ok(());
            }
            let mut changes: Vec<(&str, u32)> = Vec::new();
            if let Some(name) = &preset {
                let p = cpu::preset(name).ok_or_else(|| {
                    trimline::Error::new(format!("unknown preset: {name} (use {})", cpu::PRESETS.join(" or ")))
                })?;
                changes.extend(p);
            }
            for (alias, v) in [
                ("CPMINCORES", min_cores),
                ("CPMAXCORES", max_cores),
                ("PROCTHROTTLEMIN", min_state),
                ("PROCTHROTTLEMAX", max_state),
                ("PERFBOOSTMODE", boost),
            ] {
                if let Some(v) = v {
                    changes.retain(|(a, _)| *a != alias); // an explicit flag beats the preset
                    changes.push((alias, v));
                }
            }
            if changes.is_empty() {
                let (scheme, readings) = cpu::read(&mut run)?;
                if as_json {
                    let v: Vec<_> = readings.iter().map(|r| json!({"alias": r.alias, "name": r.name, "ac": r.values.map(|x| x.0), "battery": r.values.map(|x| x.1)})).collect();
                    println!("{}", json!({"plan": scheme, "settings": v}));
                } else {
                    println!("Active power plan: {scheme}\n");
                    println!("{:<30} {:>8} {:>8}", "", "plugged", "battery");
                    for r in &readings {
                        match r.values {
                            Some((ac, dc)) => println!("{:<30} {:>8} {:>8}", r.name, ac, dc),
                            None => println!("{:<30} {:>8}", r.name, "n/a"),
                        }
                    }
                    println!("\nTry: trimline cpu --preset performance   (previews; add --yes to apply)");
                }
                return Ok(());
            }
            cpu::validate(&changes)?;
            let scheme = cpu::active_scheme(&mut run)?;
            for line in cpu::plan(&scheme, &changes, ac_only) {
                println!("{line}");
            }
            if !c.yes {
                println!("\nPreview only. Re-run with --yes to apply. Undo later with: trimline cpu --reset --yes");
                return Ok(());
            }
            cpu::apply(&mut run, &backup, &changes, ac_only)?;
            println!("\nApplied. Undo with: trimline cpu --reset --yes");
        }
        Cmd::Installer { move_files, restore, to, exclude, force, c } => {
            let manifest = installer::manifest_path();
            if restore {
                println!("Will put back every file listed in {}", manifest.display());
                if !c.yes {
                    println!("\nPreview only. Re-run with --yes to restore.");
                    return Ok(());
                }
                let r = installer::restore(&manifest)?;
                println!("Restored {} files.", r.restored);
                for (p, why) in &r.failed {
                    eprintln!("not restored: {}: {why}", p.display());
                }
                if !r.failed.is_empty() {
                    return Err(trimline::Error::new("some files could not be restored"));
                }
                return Ok(());
            }
            let refs = installer::fetch_refs()?;
            let dir = installer::installer_dir();
            let scan = installer::scan(&dir, &refs, &exclude)?;
            if as_json {
                let v: Vec<_> = scan.orphans.iter().map(|o| json!({"path": o.path, "bytes": o.bytes})).collect();
                println!(
                    "{}",
                    json!({"orphans": v, "in_use": scan.in_use, "excluded": scan.excluded, "orphan_bytes": scan.bytes()})
                );
            } else {
                for o in &scan.orphans {
                    println!("{:>10}  {}", cleanup::human(o.bytes), o.path.display());
                }
                println!(
                    "\n{} orphaned ({}), {} in use, {} excluded",
                    scan.orphans.len(),
                    cleanup::human(scan.bytes()),
                    scan.in_use,
                    scan.excluded
                );
            }
            if !move_files {
                if !as_json {
                    println!("Nothing was changed. Add --move --yes to move them to a backup folder.");
                }
                return Ok(());
            }
            if installer::looks_suspicious(&scan) && !force {
                return Err(trimline::Error::new(
                    "almost every file looks orphaned, which usually means the list of installed programs is incomplete. Not moving anything. Use --force only if you are sure.",
                ));
            }
            let dest = to.unwrap_or_else(installer::default_backup_dir);
            if !c.yes {
                println!("Would move {} files to {}", scan.orphans.len(), dest.display());
                println!(
                    "\nPreview only. Re-run with --yes to move. Put them back with: trimline installer --restore --yes"
                );
                return Ok(());
            }
            let r = installer::move_orphans(&scan.orphans, &dest, &manifest)?;
            println!("Moved {} files ({}) to {}", r.moved, cleanup::human(r.bytes), dest.display());
            for (p, why) in &r.failed {
                eprintln!("not moved: {}: {why}", p.display());
            }
            println!("If a program later asks for its installer, run: trimline installer --restore --yes");
        }
        Cmd::Tools { id, c } => {
            let Some(id) = id else {
                for t in systools::all() {
                    println!("{:<20} {}{}", t.id, t.title, if t.needs_admin { " (admin)" } else { "" });
                    println!("{:<20}   {}", "", t.description);
                    if let Some(w) = t.caution {
                        println!("{:<20}   ! {w}", "");
                    }
                }
                return Ok(());
            };
            let tool = systools::find(&id).ok_or_else(|| trimline::Error::new(format!("unknown tool: {id}")))?;
            println!("{}", systools::preview(&tool));
            if let Some(w) = tool.caution {
                println!("! {w}");
            }
            if !c.yes {
                println!("\nPreview only. Re-run with --yes to run it.");
                return Ok(());
            }
            let out = systools::run(&tool)?;
            if !out.is_empty() {
                println!("{out}");
            }
            println!("done");
        }
        Cmd::Schedule { action, time, every } => match action.as_str() {
            "create" => {
                let freq = match every.as_str() {
                    "daily" => schedule::Frequency::Daily,
                    "weekly" => schedule::Frequency::Weekly,
                    other => {
                        return Err(trimline::Error::new(format!("--every must be daily or weekly, got {other:?}")));
                    }
                };
                let exe = std::env::current_exe()?.to_string_lossy().into_owned();
                println!("{}", schedule::create(&exe, &time, freq)?);
            }
            "remove" => println!("{}", schedule::delete()?),
            other => return Err(trimline::Error::new(format!("action must be create or remove, got {other:?}"))),
        },
    }
    Ok(())
}
