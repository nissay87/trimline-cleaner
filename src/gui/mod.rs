//! Graphical front end. A thin layer over the same engine the command line uses.
//!
//! Rules this window follows:
//! * Nothing that changes or deletes anything runs without a review window first.
//! * Scans and removals run on background threads, so the window never freezes.

mod pages;
mod task;

use crate::analyzer;
use crate::appdata;
use crate::audit::Audit;
use crate::cleanup;
use crate::cpu;
use crate::debloat::{self, Risk, Scope};
use crate::devclean;
use crate::dupes;
use crate::engine;
use crate::installer;
use crate::journal::Journal;
use crate::memory;
use crate::power::{self, Plan};
use crate::registry::{self, RegistryBackend};
use crate::rules::{self, Rule, RuleCategory, RuleScan};
use crate::schedule::{self, Frequency};
use crate::sysmon::{Monitor, Snapshot};
use crate::systools;
use crate::tweak::{Category, Tweak, TweakState};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use task::Job;

pub(crate) const GREEN: egui::Color32 = egui::Color32::from_rgb(90, 200, 120);
pub(crate) const AMBER: egui::Color32 = egui::Color32::from_rgb(230, 180, 70);
pub(crate) const RED: egui::Color32 = egui::Color32::from_rgb(230, 100, 100);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    Tweaks,
    Debloat,
    PowerCpu,
    Memory,
    Cleaner,
    DevAppData,
    Duplicates,
    Disk,
    Installer,
    Tools,
}

type Section = (&'static str, &'static [(Page, &'static str)]);

const SECTIONS: [Section; 3] = [
    ("OVERVIEW", &[(Page::Dashboard, "Dashboard")]),
    (
        "OPTIMIZE",
        &[
            (Page::Tweaks, "Tweaks"),
            (Page::Debloat, "Debloat"),
            (Page::PowerCpu, "Power and CPU"),
            (Page::Memory, "Memory"),
        ],
    ),
    (
        "CLEAN",
        &[
            (Page::Cleaner, "Cleaner"),
            (Page::DevAppData, "Developer and AppData"),
            (Page::Duplicates, "Duplicates"),
            (Page::Disk, "Disk analyzer"),
            (Page::Installer, "Installer cache"),
            (Page::Tools, "Maintenance"),
        ],
    ),
];

/// Work that runs on a background thread after the person confirms.
enum BgAction {
    DebloatRemove(Vec<String>, Scope),
    DebloatRestore(Vec<String>),
    CleanRules(Vec<RuleScan>),
    DevRemove { found: Vec<devclean::Found>, root: PathBuf },
    AppDataRemove { found: Vec<appdata::Found>, roots: Vec<PathBuf> },
    DupesRemove(Vec<dupes::Group>),
    InstallerMove { orphans: Vec<installer::Orphan>, dest: PathBuf },
    InstallerRestore,
    Tool(&'static str),
    ScheduleCreate { time: String, freq: Frequency },
    ScheduleRemove,
}

/// What a review window does when confirmed.
enum Action {
    Tweaks(Vec<Tweak>),
    CpuApply { changes: Vec<(&'static str, u32)>, ac_only: bool },
    CpuReset,
    Bg(BgAction),
}

struct Pending {
    title: String,
    lines: Vec<String>,
    note: Option<String>,
    confirm_label: &'static str,
    action: Action,
}

pub(crate) struct CleanerState {
    rules: Vec<Rule>,
    selected: HashSet<&'static str>,
    category: Option<RuleCategory>,
    min_age_hours: u64,
    job: Job<Vec<RuleScan>>,
}

pub(crate) struct DevState {
    root: String,
    depth: usize,
    min_age_days: u64,
    selected: HashSet<usize>,
    scanned_root: PathBuf,
    job: Job<Vec<devclean::Found>>,
}

pub(crate) struct AppDataState {
    depth: usize,
    min_age_days: u64,
    selected: HashSet<usize>,
    roots: Vec<PathBuf>,
    job: Job<Vec<appdata::Found>>,
}

pub(crate) struct DupesState {
    root: String,
    min_kib: u64,
    skip: HashSet<usize>,
    job: Job<Vec<dupes::Group>>,
}

pub(crate) struct DiskState {
    root: String,
    top: usize,
    csv: String,
    job: Job<analyzer::Analysis>,
}

pub(crate) struct InstallerState {
    exclude: String,
    dest: String,
    job: Job<Result<installer::Scan, String>>,
}

pub(crate) struct DebloatState {
    selected: HashSet<String>,
    all_users: bool,
    installed: Job<Result<Vec<(String, Risk)>, String>>,
}

type TrimOutcome = Result<(memory::TrimResult, memory::MemStats, memory::MemStats), String>;

pub(crate) struct PowerState {
    plans: Result<Vec<Plan>, String>,
    cpu: Option<Result<(String, Vec<cpu::Reading>), String>>,
    /// One row per `cpu::SETTINGS` entry: (change it?, value).
    edit: Vec<(bool, u32)>,
    ac_only: bool,
}

pub(crate) struct ToolsState {
    time: String,
    weekly: bool,
}

pub struct App {
    page: Page,
    monitor: Monitor,
    snap: Snapshot,
    last_sample: Instant,

    reg: Box<dyn RegistryBackend>,
    journal: Journal,
    tweaks: Vec<Tweak>,
    states: HashMap<&'static str, TweakState>,
    selected: HashSet<&'static str>,
    search: String,
    category: Option<Category>,

    debloat: DebloatState,
    power: PowerState,
    memory_job: Job<TrimOutcome>,
    cleaner: CleanerState,
    dev: DevState,
    appdata: AppDataState,
    dupes: DupesState,
    disk: DiskState,
    installer: InstallerState,
    tools: ToolsState,

    pending: Option<Pending>,
    work: Job<String>,
    log: Vec<String>,
}

pub fn run(renderer: Option<&str>) -> crate::Result<()> {
    let wanted = renderer.map(str::to_string).or_else(|| std::env::var("TRIMLINE_RENDERER").ok());
    let order: Vec<(&str, eframe::Renderer)> = match wanted.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("glow") | Some("opengl") => vec![("OpenGL", eframe::Renderer::Glow)],
        Some("wgpu") => vec![("DirectX/Vulkan", eframe::Renderer::Wgpu)],
        Some(other) => return Err(crate::Error::new(format!("unknown renderer '{other}' (use glow or wgpu)"))),
        None => vec![("OpenGL", eframe::Renderer::Glow), ("DirectX/Vulkan", eframe::Renderer::Wgpu)],
    };
    let mut last = String::new();
    for (label, kind) in order {
        eprintln!("Trimline: opening the window using {label} ...");
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1120.0, 740.0])
                .with_min_inner_size([820.0, 540.0])
                .with_title("Trimline"),
            renderer: kind,
            ..Default::default()
        };
        let result = eframe::run_native(
            "Trimline",
            options,
            Box::new(|cc| {
                cc.egui_ctx.set_visuals(egui::Visuals::dark());
                Ok(Box::new(App::new()))
            }),
        );
        match result {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!("Trimline: {label} failed: {e}");
                last = e.to_string();
            }
        }
    }
    Err(crate::Error::new(format!(
        "could not open a window ({last}). Update your graphics driver, or use the command line (see `trimline --help`)."
    )))
}

pub(crate) fn home_dir() -> String {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".to_string())
}

/// At most `max` lines, with a final line saying how many were left out.
pub(crate) fn cap_lines(mut lines: Vec<String>, max: usize) -> Vec<String> {
    if lines.len() > max {
        let extra = lines.len() - max;
        lines.truncate(max);
        lines.push(format!("... and {extra} more"));
    }
    lines
}

/// "N of M succeeded" plus the first few failures.
fn summarize(verb: &str, total: usize, errors: Vec<String>) -> String {
    let ok = total - errors.len();
    let mut s = format!("{verb} {ok} of {total}.");
    for e in errors.iter().take(3) {
        s.push_str(&format!(" {e}."));
    }
    if errors.len() > 3 {
        s.push_str(&format!(" (+{} more problems)", errors.len() - 3));
    }
    s
}

/// Runs on a background thread. Returns one line for the status bar.
fn run_bg(a: BgAction) -> String {
    let mut audit = Audit::file(Audit::default_path());
    match a {
        BgAction::DebloatRemove(ids, scope) => {
            let errs =
                ids.iter().filter_map(|id| debloat::remove(id, scope).err().map(|e| format!("{id}: {e}"))).collect();
            summarize("Removed", ids.len(), errs)
        }
        BgAction::DebloatRestore(ids) => {
            let errs = ids.iter().filter_map(|id| debloat::restore(id).err().map(|e| format!("{id}: {e}"))).collect();
            summarize("Restored", ids.len(), errs)
        }
        BgAction::CleanRules(scans) => {
            let (mut freed, mut skipped) = (0, 0);
            for s in &scans {
                let r = rules::clean_rule(s, &mut audit);
                freed += r.freed;
                skipped += r.skipped;
            }
            format!("Cleaned: freed {} ({skipped} files skipped, usually in use)", cleanup::human(freed))
        }
        BgAction::DevRemove { found, root } => {
            let (mut freed, mut errs) = (0, Vec::new());
            for f in &found {
                match devclean::remove(f, &root, &mut audit) {
                    Ok(b) => freed += b,
                    Err(e) => errs.push(e.to_string()),
                }
            }
            format!("{} Freed {}.", summarize("Removed", found.len(), errs), cleanup::human(freed))
        }
        BgAction::AppDataRemove { found, roots } => {
            let (mut freed, mut errs) = (0, Vec::new());
            for f in &found {
                match appdata::remove(f, &roots, &mut audit) {
                    Ok(b) => freed += b,
                    Err(e) => errs.push(e.to_string()),
                }
            }
            format!("{} Freed {}.", summarize("Removed", found.len(), errs), cleanup::human(freed))
        }
        BgAction::DupesRemove(groups) => {
            let (mut freed, mut errs) = (0, Vec::new());
            for g in &groups {
                let doomed: Vec<PathBuf> = g.files[1..].to_vec();
                match dupes::remove(g, &doomed, &mut audit) {
                    Ok((_, b)) => freed += b,
                    Err(e) => errs.push(e.to_string()),
                }
            }
            format!(
                "{} Freed {}. The first copy of each group was kept.",
                summarize("Cleaned", groups.len(), errs),
                cleanup::human(freed)
            )
        }
        BgAction::InstallerMove { orphans, dest } => {
            match installer::move_orphans(&orphans, &dest, &installer::manifest_path()) {
                Ok(r) => format!(
                    "Moved {} installer files ({}) to {}. {} could not be moved. Undo from the Installer cache page.",
                    r.moved,
                    cleanup::human(r.bytes),
                    dest.display(),
                    r.failed.len()
                ),
                Err(e) => format!("Could not move files: {e}"),
            }
        }
        BgAction::InstallerRestore => match installer::restore(&installer::manifest_path()) {
            Ok(r) => format!("Restored {} installer files. {} could not be restored.", r.restored, r.failed.len()),
            Err(e) => format!("Could not restore: {e}"),
        },
        BgAction::Tool(id) => match systools::find(id) {
            Some(t) => match systools::run(&t) {
                Ok(out) => {
                    let first = out.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("done");
                    format!("{}: {first}", t.title)
                }
                Err(e) => format!("{} failed: {e}", t.title),
            },
            None => format!("Unknown tool {id}"),
        },
        BgAction::ScheduleCreate { time, freq } => {
            let exe =
                std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "trimline".into());
            match schedule::create(&exe, &time, freq) {
                Ok(_) => format!("Scheduled a cleanup at {time}."),
                Err(e) => format!("Could not schedule: {e}"),
            }
        }
        BgAction::ScheduleRemove => match schedule::delete() {
            Ok(_) => "Removed the scheduled cleanup.".to_string(),
            Err(e) => format!("Could not remove the schedule: {e}"),
        },
    }
}

impl App {
    fn new() -> Self {
        let mut monitor = Monitor::new();
        let snap = monitor.sample();
        let journal = Journal::load(&Journal::default_path()).unwrap_or_else(|_| Journal::in_memory());
        let rules_all = rules::all();
        let selected_rules = rules_all.iter().filter(|r| r.default_on).map(|r| r.id).collect();
        let mut app = App {
            page: Page::Dashboard,
            monitor,
            snap,
            last_sample: Instant::now(),
            reg: registry::system_registry(),
            journal,
            tweaks: crate::catalog::all(),
            states: HashMap::new(),
            selected: HashSet::new(),
            search: String::new(),
            category: None,
            debloat: DebloatState { selected: HashSet::new(), all_users: false, installed: Job::default() },
            power: PowerState {
                plans: power::list().map_err(|e| e.to_string()),
                cpu: None,
                edit: cpu::SETTINGS.iter().map(|_| (false, 100)).collect(),
                ac_only: false,
            },
            memory_job: Job::default(),
            cleaner: CleanerState {
                rules: rules_all,
                selected: selected_rules,
                category: None,
                min_age_hours: 24,
                job: Job::default(),
            },
            dev: DevState {
                root: home_dir(),
                depth: 6,
                min_age_days: 14,
                selected: HashSet::new(),
                scanned_root: PathBuf::new(),
                job: Job::default(),
            },
            appdata: AppDataState {
                depth: 4,
                min_age_days: 7,
                selected: HashSet::new(),
                roots: Vec::new(),
                job: Job::default(),
            },
            dupes: DupesState { root: home_dir(), min_kib: 1024, skip: HashSet::new(), job: Job::default() },
            disk: DiskState { root: home_dir(), top: 20, csv: String::new(), job: Job::default() },
            installer: InstallerState { exclude: String::new(), dest: String::new(), job: Job::default() },
            tools: ToolsState { time: "03:00".to_string(), weekly: true },
            pending: None,
            work: Job::default(),
            log: Vec::new(),
        };
        app.refresh_states();
        app
    }

    fn refresh_states(&mut self) {
        self.states.clear();
        for t in &self.tweaks {
            if let Ok(s) = engine::state(self.reg.as_ref(), t) {
                self.states.insert(t.id, s);
            }
        }
    }

    fn refresh_cpu(&mut self) {
        let mut run = |a: &[&str]| cpu::system_runner(a);
        self.power.cpu = Some(cpu::read(&mut run).map_err(|e| e.to_string()));
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.log.push(msg.into());
        if self.log.len() > 100 {
            self.log.remove(0);
        }
    }

    fn sample_if_due(&mut self) {
        if self.last_sample.elapsed() >= Duration::from_millis(1000) {
            self.snap = self.monitor.sample();
            self.last_sample = Instant::now();
        }
    }

    fn any_busy(&self) -> bool {
        self.work.busy()
            || self.memory_job.busy()
            || self.cleaner.job.busy()
            || self.dev.job.busy()
            || self.appdata.job.busy()
            || self.dupes.job.busy()
            || self.disk.job.busy()
            || self.installer.job.busy()
            || self.debloat.installed.busy()
    }

    /// Collect finished background jobs. Called once per frame.
    fn pump_jobs(&mut self) {
        if self.work.pump() {
            let msg = if self.work.crashed {
                "A background task stopped unexpectedly.".to_string()
            } else {
                self.work.result.take().unwrap_or_default()
            };
            self.say(msg);
            // Whatever was listed may have changed, so make the person scan again.
            self.cleaner.job.clear();
            self.dev.job.clear();
            self.dev.selected.clear();
            self.appdata.job.clear();
            self.appdata.selected.clear();
            self.dupes.job.clear();
            self.dupes.skip.clear();
            self.installer.job.clear();
            self.debloat.installed.clear();
            self.debloat.selected.clear();
        }
        if self.memory_job.pump() {
            let msg = match self.memory_job.result.as_ref() {
                Some(Ok((r, before, after))) => format!(
                    "Trimmed {} programs ({} skipped). In use: {} -> {}.",
                    r.trimmed,
                    r.skipped,
                    cleanup::human(before.used),
                    cleanup::human(after.used)
                ),
                Some(Err(e)) => format!("RAM trim failed: {e}"),
                None => "RAM trim stopped unexpectedly.".to_string(),
            };
            self.say(msg);
        }
        self.cleaner.job.pump();
        if self.dev.job.pump() {
            self.dev.selected.clear();
        }
        if self.appdata.job.pump() {
            self.appdata.selected.clear();
        }
        if self.dupes.job.pump() {
            self.dupes.skip.clear();
        }
        self.disk.job.pump();
        self.installer.job.pump();
        self.debloat.installed.pump();
    }

    // ---- review window --------------------------------------------------------------------

    fn review_window(&mut self, ctx: &egui::Context) {
        let Some(p) = self.pending.take() else { return };
        let mut confirm = false;
        let mut cancel = false;
        let is_registry = matches!(p.action, Action::Tweaks(_));
        let is_bg = matches!(p.action, Action::Bg(_));

        egui::Window::new(p.title.clone()).collapsible(false).resizable(true).default_width(660.0).show(ctx, |ui| {
            if let Some(n) = &p.note {
                ui.colored_label(AMBER, n);
                ui.add_space(4.0);
            }
            if is_registry && !self.reg.is_live() {
                ui.colored_label(AMBER, format!("Mode: {}", self.reg.describe()));
            }
            egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                if p.lines.is_empty() {
                    ui.label("Nothing to change.");
                }
                for l in &p.lines {
                    ui.monospace(l);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                let can = !(is_bg && self.work.busy());
                if ui.add_enabled(can, egui::Button::new(p.confirm_label)).clicked() {
                    confirm = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                if !can {
                    ui.weak("Another task is still running.");
                }
            });
        });

        if cancel {
            return;
        }
        if !confirm {
            self.pending = Some(p);
            return;
        }

        match p.action {
            Action::Tweaks(tweaks) => {
                let report = engine::apply(self.reg.as_mut(), &mut self.journal, &tweaks);
                for id in &report.applied {
                    self.say(format!("Applied {id}"));
                }
                for (id, e) in &report.failed {
                    self.say(format!("Failed {id}: {e} (rolled back)"));
                }
                self.selected.clear();
                self.refresh_states();
            }
            Action::CpuApply { changes, ac_only } => {
                let mut run = |a: &[&str]| cpu::system_runner(a);
                match cpu::apply(&mut run, &cpu::backup_path(), &changes, ac_only) {
                    Ok(()) => self.say("CPU settings applied. Use Reset to undo."),
                    Err(e) => self.say(format!("Could not apply CPU settings: {e}")),
                }
                self.refresh_cpu();
            }
            Action::CpuReset => {
                let mut run = |a: &[&str]| cpu::system_runner(a);
                match cpu::reset(&mut run, &cpu::backup_path()) {
                    Ok(n) => self.say(format!("Restored {n} CPU settings.")),
                    Err(e) => self.say(format!("Could not reset: {e}")),
                }
                self.refresh_cpu();
            }
            Action::Bg(b) => self.work.start(move || run_bg(b)),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sample_if_due();
        self.pump_jobs();
        ctx.request_repaint_after(Duration::from_millis(if self.any_busy() { 100 } else { 1000 }));

        egui::Panel::left("nav").exact_size(190.0).show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading("Trimline");
            for (section, pages) in SECTIONS {
                ui.add_space(10.0);
                ui.weak(section);
                for (page, label) in pages {
                    if ui.selectable_label(self.page == *page, *label).clicked() {
                        self.page = *page;
                        match page {
                            Page::Tweaks => self.refresh_states(),
                            Page::PowerCpu if self.power.cpu.is_none() => self.refresh_cpu(),
                            _ => {}
                        }
                    }
                }
            }
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.work.busy() {
                    ui.spinner();
                    ui.label("Working...");
                } else {
                    ui.weak(self.log.last().cloned().unwrap_or_else(|| self.reg.describe().to_string()));
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| match self.page {
            Page::Dashboard => self.dashboard(ui),
            Page::Tweaks => self.tweaks_page(ui),
            Page::Debloat => self.debloat_page(ui),
            Page::PowerCpu => self.power_cpu_page(ui),
            Page::Memory => self.memory_page(ui),
            Page::Cleaner => self.cleaner_page(ui),
            Page::DevAppData => self.dev_appdata_page(ui),
            Page::Duplicates => self.dupes_page(ui),
            Page::Disk => self.disk_page(ui),
            Page::Installer => self.installer_page(ui),
            Page::Tools => self.tools_page(ui),
        });

        self.review_window(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_long_line_lists() {
        let lines: Vec<String> = (0..5).map(|i| i.to_string()).collect();
        assert_eq!(cap_lines(lines.clone(), 10), lines);
        let capped = cap_lines(lines, 2);
        assert_eq!(capped, vec!["0", "1", "... and 3 more"]);
    }

    #[test]
    fn summaries_count_successes_and_show_a_few_errors() {
        assert_eq!(summarize("Removed", 3, vec![]), "Removed 3 of 3.");
        let s = summarize("Removed", 5, vec!["a".into(), "b".into(), "c".into(), "d".into()]);
        assert!(
            s.starts_with("Removed 1 of 5.") && s.contains("a.") && !s.contains("d.") && s.contains("+1 more"),
            "{s}"
        );
    }

    #[test]
    fn every_page_is_reachable_from_the_menu() {
        let pages: Vec<Page> = SECTIONS.iter().flat_map(|(_, p)| p.iter().map(|(pg, _)| *pg)).collect();
        assert_eq!(pages.len(), 11);
        for want in [
            Page::Dashboard,
            Page::Tweaks,
            Page::Debloat,
            Page::PowerCpu,
            Page::Memory,
            Page::Cleaner,
            Page::DevAppData,
            Page::Duplicates,
            Page::Disk,
            Page::Installer,
            Page::Tools,
        ] {
            assert!(pages.contains(&want));
        }
    }
}
