//! One function per page. Each page only collects choices; changes happen through the
//! review window in `mod.rs`.

use super::task::Job;
use super::*;
use crate::glob::Env;

fn note_job<T: Send + 'static>(ui: &mut egui::Ui, job: &Job<T>, what: &str) {
    if job.busy() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("{what}..."));
        });
    } else if job.crashed {
        ui.colored_label(RED, format!("{what} stopped unexpectedly."));
    }
}

fn path_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).desired_width(440.0));
    });
}

fn review(
    title: &str,
    lines: Vec<String>,
    note: Option<String>,
    confirm_label: &'static str,
    action: Action,
) -> Pending {
    Pending { title: title.to_string(), lines: cap_lines(lines, 250), note, confirm_label, action }
}

fn risk_color(r: Risk) -> egui::Color32 {
    match r {
        Risk::Safe => GREEN,
        Risk::Caution => AMBER,
        Risk::Unknown => egui::Color32::LIGHT_GRAY,
        Risk::Protected => RED,
    }
}

fn frac(used: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { (used as f64 / total as f64) as f32 }
}

fn toggle<T: std::hash::Hash + Eq>(set: &mut HashSet<T>, key: T, on: bool) {
    if on {
        set.insert(key);
    } else {
        set.remove(&key);
    }
}

impl App {
    // ---- dashboard ----------------------------------------------------------------------

    pub(super) fn dashboard(&mut self, ui: &mut egui::Ui) {
        ui.heading("Dashboard");
        ui.label(format!("{}  ·  {}", self.snap.host, self.snap.os));
        if !self.reg.is_live() {
            ui.colored_label(AMBER, format!("Registry mode: {}", self.reg.describe()));
        }
        ui.add_space(12.0);

        ui.label(format!("CPU  {:.0}%", self.snap.cpu_percent));
        ui.add(egui::ProgressBar::new(self.snap.cpu_percent / 100.0).desired_width(420.0));
        ui.add_space(8.0);
        ui.label(format!("Memory  {} of {}", cleanup::human(self.snap.mem_used), cleanup::human(self.snap.mem_total)));
        ui.add(egui::ProgressBar::new(frac(self.snap.mem_used, self.snap.mem_total)).desired_width(420.0));
        ui.add_space(8.0);
        for d in &self.snap.disks {
            ui.label(format!("{}  {} of {}", d.mount, cleanup::human(d.used), cleanup::human(d.total)));
            ui.add(egui::ProgressBar::new(frac(d.used, d.total)).desired_width(420.0));
        }

        ui.add_space(14.0);
        let applied = self.states.values().filter(|s| **s == TweakState::Applied).count();
        ui.label(format!("{applied} of {} tweaks applied", self.tweaks.len()));

        ui.add_space(14.0);
        ui.strong("Recent activity");
        if self.log.is_empty() {
            ui.weak("Nothing yet.");
        }
        for l in self.log.iter().rev().take(10) {
            ui.label(l);
        }
    }

    // ---- tweaks -------------------------------------------------------------------------

    pub(super) fn tweaks_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tweaks");
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.text_edit_singleline(&mut self.search);
            ui.separator();
            if ui.selectable_label(self.category.is_none(), "All").clicked() {
                self.category = None;
            }
            for c in Category::ALL {
                if ui.selectable_label(self.category == Some(c), c.label()).clicked() {
                    self.category = Some(c);
                }
            }
        });
        ui.separator();

        let needle = self.search.to_ascii_lowercase();
        let visible: Vec<Tweak> = self
            .tweaks
            .iter()
            .filter(|t| self.category.is_none_or(|c| c == t.category))
            .filter(|t| {
                needle.is_empty()
                    || t.title.to_ascii_lowercase().contains(&needle)
                    || t.description.to_ascii_lowercase().contains(&needle)
            })
            .cloned()
            .collect();

        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 48.0).show(
            ui,
            |ui| {
                for t in &visible {
                    let state = self.states.get(t.id).copied().unwrap_or(TweakState::NotApplied);
                    ui.horizontal(|ui| {
                        let mut on = self.selected.contains(t.id);
                        if ui.checkbox(&mut on, "").changed() {
                            toggle(&mut self.selected, t.id, on);
                        }
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(t.title);
                                match state {
                                    TweakState::Applied => ui.colored_label(GREEN, "applied"),
                                    TweakState::Partial => ui.colored_label(AMBER, "partly applied"),
                                    TweakState::NotApplied => ui.weak("off"),
                                };
                                if t.needs_admin {
                                    ui.weak("needs admin");
                                }
                            });
                            ui.weak(t.description);
                        });
                    });
                    ui.add_space(4.0);
                }
            },
        );

        ui.separator();
        let n = self.selected.len();
        let (mut want_apply, mut want_undo, mut want_clear) = (false, false, false);
        ui.horizontal(|ui| {
            want_apply = ui.add_enabled(n > 0, egui::Button::new(format!("Review and apply ({n})"))).clicked();
            want_undo = ui.add_enabled(n > 0, egui::Button::new("Undo selected")).clicked();
            want_clear = ui.button("Clear selection").clicked();
        });
        let chosen: Vec<Tweak> = self.tweaks.iter().filter(|t| self.selected.contains(t.id)).cloned().collect();
        if want_apply {
            match engine::plan_apply(self.reg.as_ref(), &chosen) {
                Ok(changes) => {
                    let lines = changes.iter().map(|c| c.describe()).collect();
                    self.pending = Some(review("Review changes", lines, None, "Apply", Action::Tweaks(chosen)));
                }
                Err(e) => self.say(format!("Could not plan: {e}")),
            }
        } else if want_undo {
            for t in &chosen {
                match engine::revert(self.reg.as_mut(), &mut self.journal, t) {
                    Ok(n) => self.say(format!("Reverted {} ({n} values)", t.title)),
                    Err(e) => self.say(format!("Could not revert {}: {e}", t.title)),
                }
            }
            self.refresh_states();
        } else if want_clear {
            self.selected.clear();
        }
    }

    // ---- debloat ------------------------------------------------------------------------

    pub(super) fn debloat_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Debloat");
        ui.label("Remove preinstalled apps, and bring them back later. The Store, Edge and Windows components are never removed.");
        ui.checkbox(
            &mut self.debloat.all_users,
            "Remove for all users (deletes the app files, so Restore cannot bring it back)",
        );
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 48.0).show(
            ui,
            |ui| {
                let mut last_group = "";
                for p in debloat::catalog() {
                    if p.group != last_group {
                        ui.add_space(6.0);
                        ui.strong(p.group);
                        last_group = p.group;
                    }
                    ui.horizontal(|ui| {
                        let mut on = self.debloat.selected.contains(p.id);
                        if ui.checkbox(&mut on, p.title).changed() {
                            toggle(&mut self.debloat.selected, p.id.to_string(), on);
                        }
                        let risk = debloat::risk_of(p.id);
                        ui.colored_label(risk_color(risk), risk.label());
                        if let Some(c) = p.caution {
                            ui.weak(c);
                        }
                    });
                }

                ui.add_space(10.0);
                ui.collapsing("Everything installed on this PC", |ui| {
                    if ui.add_enabled(!self.debloat.installed.busy(), egui::Button::new("Load list")).clicked() {
                        self.debloat.installed.start(|| debloat::installed().map_err(|e| e.to_string()));
                    }
                    note_job(ui, &self.debloat.installed, "Reading installed apps");
                    let DebloatState { selected, installed, .. } = &mut self.debloat;
                    match &installed.result {
                        Some(Err(e)) => {
                            ui.colored_label(AMBER, e);
                        }
                        Some(Ok(list)) => {
                            ui.weak("Unknown apps are not in Trimline's list. Look them up before removing.");
                            for (name, risk) in list {
                                ui.horizontal(|ui| {
                                    if *risk == Risk::Protected {
                                        ui.add_enabled(false, egui::Checkbox::new(&mut false, name.as_str()));
                                    } else {
                                        let mut on = selected.contains(name);
                                        if ui.checkbox(&mut on, name.as_str()).changed() {
                                            toggle(selected, name.clone(), on);
                                        }
                                    }
                                    ui.colored_label(risk_color(*risk), risk.label());
                                });
                            }
                        }
                        None => {}
                    }
                });
            },
        );

        ui.separator();
        let n = self.debloat.selected.len();
        let (mut want_remove, mut want_restore) = (false, false);
        ui.horizontal(|ui| {
            want_remove = ui.add_enabled(n > 0, egui::Button::new(format!("Review and remove ({n})"))).clicked();
            want_restore = ui.add_enabled(n > 0, egui::Button::new(format!("Restore ({n})"))).clicked();
        });
        let mut ids: Vec<String> = self.debloat.selected.iter().cloned().collect();
        ids.sort();
        if want_remove {
            let scope = if self.debloat.all_users { Scope::AllUsers } else { Scope::CurrentUser };
            let lines: Vec<String> =
                ids.iter().map(|id| debloat::script_for(id, scope).unwrap_or_else(|e| format!("{id}: {e}"))).collect();
            let note = match scope {
                Scope::CurrentUser => "Removed for your account only. Restore can bring these back.",
                Scope::AllUsers => {
                    "This deletes the app files for every user. Restore cannot bring them back; you would reinstall from the Microsoft Store."
                }
            };
            self.pending = Some(review(
                "Review removal",
                lines,
                Some(note.into()),
                "Remove",
                Action::Bg(BgAction::DebloatRemove(ids, scope)),
            ));
        } else if want_restore {
            let lines: Vec<String> =
                ids.iter().map(|id| debloat::restore_script_for(id).unwrap_or_else(|e| format!("{id}: {e}"))).collect();
            let note = "Works for apps removed for your account only. If the files are gone, reinstall from the Microsoft Store.";
            self.pending = Some(review(
                "Review restore",
                lines,
                Some(note.into()),
                "Restore",
                Action::Bg(BgAction::DebloatRestore(ids)),
            ));
        }
    }

    // ---- power and CPU ------------------------------------------------------------------

    pub(super) fn power_cpu_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Power and CPU");
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.strong("Power plan");
            match self.power.plans.clone() {
                Err(e) => {
                    ui.colored_label(AMBER, e);
                }
                Ok(plans) => {
                    for p in plans {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}{}", p.name, if p.active { "  (active)" } else { "" }));
                            if !p.active && ui.button("Use this plan").clicked() {
                                match power::set_active(&p.guid) {
                                    Ok(()) => self.say(format!("Switched to {}", p.name)),
                                    Err(e) => self.say(format!("Could not switch plan: {e}")),
                                }
                                self.power.plans = power::list().map_err(|e| e.to_string());
                                self.refresh_cpu();
                            }
                        });
                    }
                    if ui.button("Add Ultimate Performance plan").clicked() {
                        match power::add_ultimate() {
                            Ok(_) => self.say("Added the Ultimate Performance plan"),
                            Err(e) => self.say(format!("Could not add plan: {e}")),
                        }
                        self.power.plans = power::list().map_err(|e| e.to_string());
                    }
                }
            }

            ui.add_space(14.0);
            ui.separator();
            ui.strong("CPU");
            ui.label("Core parking, boost mode and processor state, set through the active power plan. The original values are saved before the first change, and Reset puts exactly those back.");
            ui.weak("Not included: undervolting, power limits and P-core/E-core policy.");

            let mut want_refresh = false;
            let mut preset: Option<&'static str> = None;
            ui.horizontal(|ui| {
                want_refresh = ui.button("Read current values").clicked();
                ui.label("Presets:");
                for name in cpu::PRESETS {
                    if ui.button(name).clicked() {
                        preset = Some(name);
                    }
                }
            });
            if want_refresh {
                self.refresh_cpu();
            }
            if let Some(name) = preset {
                for e in &mut self.power.edit {
                    e.0 = false;
                }
                for (alias, v) in cpu::preset(name).unwrap_or_default() {
                    if let Some(i) = cpu::SETTINGS.iter().position(|s| s.alias == alias) {
                        self.power.edit[i] = (true, v);
                    }
                }
            }

            let readings = match &self.power.cpu {
                Some(Ok((scheme, r))) => {
                    ui.weak(format!("Active plan: {scheme}"));
                    Some(r.clone())
                }
                Some(Err(e)) => {
                    ui.colored_label(AMBER, e);
                    None
                }
                None => None,
            };
            egui::Grid::new("cpu_grid").striped(true).num_columns(5).show(ui, |ui| {
                ui.label("");
                ui.strong("Setting");
                ui.strong("Plugged in");
                ui.strong("Battery");
                ui.strong("New value");
                ui.end_row();
                for (i, s) in cpu::SETTINGS.iter().enumerate() {
                    let (on, val) = &mut self.power.edit[i];
                    ui.checkbox(on, "");
                    ui.label(s.name).on_hover_text(s.help);
                    match readings.as_ref().and_then(|r| r.get(i)).and_then(|r| r.values) {
                        Some((ac, dc)) => {
                            ui.label(ac.to_string());
                            ui.label(dc.to_string());
                        }
                        None => {
                            ui.weak("n/a");
                            ui.weak("n/a");
                        }
                    }
                    ui.add(egui::DragValue::new(val).range(0..=s.max));
                    ui.end_row();
                }
            });
            ui.checkbox(&mut self.power.ac_only, "Change only the plugged-in values");

            let any = self.power.edit.iter().any(|e| e.0);
            let (mut want_apply, mut want_reset) = (false, false);
            ui.horizontal(|ui| {
                want_apply = ui.add_enabled(any, egui::Button::new("Review and apply")).clicked();
                want_reset = ui.button("Reset to saved values").clicked();
            });
            if want_apply {
                let changes: Vec<(&'static str, u32)> =
                    cpu::SETTINGS.iter().zip(&self.power.edit).filter(|(_, e)| e.0).map(|(s, e)| (s.alias, e.1)).collect();
                match cpu::validate(&changes) {
                    Err(e) => self.say(format!("Not applied: {e}")),
                    Ok(()) => {
                        let mut run = |a: &[&str]| cpu::system_runner(a);
                        match cpu::active_scheme(&mut run) {
                            Err(e) => self.say(format!("Could not read the power plan: {e}")),
                            Ok(scheme) => {
                                let ac_only = self.power.ac_only;
                                let lines = cpu::plan(&scheme, &changes, ac_only);
                                let note = "The original values are saved first. Reset undoes this.".to_string();
                                self.pending = Some(review("Review CPU changes", lines, Some(note), "Apply", Action::CpuApply { changes, ac_only }));
                            }
                        }
                    }
                }
            } else if want_reset {
                let lines = vec![format!("Restore the values saved in {}", cpu::backup_path().display())];
                self.pending = Some(review("Reset CPU settings", lines, None, "Reset", Action::CpuReset));
            }
        });
    }

    // ---- memory -------------------------------------------------------------------------

    pub(super) fn memory_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Memory");
        ui.label(format!("In use: {} of {}", cleanup::human(self.snap.mem_used), cleanup::human(self.snap.mem_total)));
        ui.add(egui::ProgressBar::new(frac(self.snap.mem_used, self.snap.mem_total)).desired_width(420.0));
        ui.add_space(10.0);
        ui.label("Asks Windows to move idle pages out of every program's working set.");
        ui.weak("The pages are not lost: they return when a program needs them, so the gain is often temporary and programs can feel slower for a moment. The standby list is not cleared.");
        ui.add_space(8.0);
        if ui.add_enabled(!self.memory_job.busy(), egui::Button::new("Trim memory now")).clicked() {
            self.memory_job.start(|| {
                let before = memory::stats();
                memory::trim().map(|r| (r, before, memory::stats())).map_err(|e| e.to_string())
            });
        }
        note_job(ui, &self.memory_job, "Trimming");
        match &self.memory_job.result {
            Some(Ok((r, before, after))) => {
                ui.colored_label(
                    GREEN,
                    format!(
                        "Trimmed {} programs ({} skipped). In use: {} -> {}",
                        r.trimmed,
                        r.skipped,
                        cleanup::human(before.used),
                        cleanup::human(after.used)
                    ),
                );
            }
            Some(Err(e)) => {
                ui.colored_label(AMBER, e);
            }
            None => {}
        }
    }

    // ---- cleaner ------------------------------------------------------------------------

    pub(super) fn cleaner_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Cleaner");
        ui.label("Caches, temp files and logs only. Cookies, history, saved passwords and logins are never touched.");
        ui.horizontal(|ui| {
            ui.label("Skip files changed in the last");
            ui.add(egui::DragValue::new(&mut self.cleaner.min_age_hours).range(0..=720).suffix(" hours"));
        });
        ui.horizontal(|ui| {
            if ui.selectable_label(self.cleaner.category.is_none(), "All").clicked() {
                self.cleaner.category = None;
            }
            for c in RuleCategory::ALL {
                if ui.selectable_label(self.cleaner.category == Some(c), c.label()).clicked() {
                    self.cleaner.category = Some(c);
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 48.0).show(
            ui,
            |ui| {
                let CleanerState { rules, selected, category, job, .. } = &mut self.cleaner;
                for r in rules.iter().filter(|r| category.is_none_or(|c| c == r.category)) {
                    ui.horizontal(|ui| {
                        let mut on = selected.contains(r.id);
                        if ui.checkbox(&mut on, r.name).changed() {
                            toggle(selected, r.id, on);
                        }
                        if !r.default_on {
                            ui.weak("opt-in");
                        }
                        if r.needs_admin {
                            ui.weak("needs admin");
                        }
                        if let Some(c) = r.caution {
                            ui.colored_label(AMBER, c);
                        }
                        if let Some(s) = job.result.as_ref().and_then(|v| v.iter().find(|s| s.rule_id == r.id)) {
                            ui.label(format!("{} in {} files", cleanup::human(s.bytes()), s.files()));
                        }
                    });
                }
            },
        );

        ui.separator();
        let total: u64 = self
            .cleaner
            .job
            .result
            .iter()
            .flatten()
            .filter(|s| self.cleaner.selected.contains(s.rule_id))
            .map(|s| s.bytes())
            .sum();
        let (mut want_scan, mut want_clean) = (false, false);
        ui.horizontal(|ui| {
            want_scan = ui
                .add_enabled(!self.cleaner.job.busy() && !self.cleaner.selected.is_empty(), egui::Button::new("Scan"))
                .clicked();
            want_clean = ui
                .add_enabled(total > 0, egui::Button::new(format!("Review and clean ({})", cleanup::human(total))))
                .clicked();
            note_job(ui, &self.cleaner.job, "Scanning");
        });
        if want_scan {
            let chosen: Vec<Rule> =
                self.cleaner.rules.iter().filter(|r| self.cleaner.selected.contains(r.id)).cloned().collect();
            let opts = cleanup::Options {
                min_age: Duration::from_secs(self.cleaner.min_age_hours * 3600),
                ..cleanup::Options::default()
            };
            self.cleaner.job.start(move || {
                let env = Env::from_process();
                chosen.iter().map(|r| rules::scan_rule(r, &env, &opts)).collect()
            });
        } else if want_clean {
            let scans: Vec<RuleScan> = self
                .cleaner
                .job
                .result
                .iter()
                .flatten()
                .filter(|s| self.cleaner.selected.contains(s.rule_id) && s.files() > 0)
                .cloned()
                .collect();
            let lines = scans
                .iter()
                .map(|s| {
                    let name = rules::find(s.rule_id).map(|r| r.name).unwrap_or(s.rule_id);
                    format!("{name}: {} files, {}", s.files(), cleanup::human(s.bytes()))
                })
                .collect();
            let note =
                format!("Files are deleted permanently. Every file is listed in {}", Audit::default_path().display());
            self.pending =
                Some(review("Review cleanup", lines, Some(note), "Delete", Action::Bg(BgAction::CleanRules(scans))));
        }
    }

    // ---- developer and appdata ----------------------------------------------------------

    pub(super) fn dev_appdata_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Developer and AppData");
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // ---- developer projects
            ui.strong("Build output in your projects");
            ui.label("node_modules, Rust target, build, dist and similar folders. A folder only counts when its project file sits next to it. These folders are deleted permanently, but each can be rebuilt.");
            path_field(ui, "Search in", &mut self.dev.root);
            ui.horizontal(|ui| {
                ui.label("Depth");
                ui.add(egui::DragValue::new(&mut self.dev.depth).range(1..=12));
                ui.label("Skip projects changed in the last");
                ui.add(egui::DragValue::new(&mut self.dev.min_age_days).range(0..=365).suffix(" days"));
            });
            let (mut dev_scan, mut dev_clean) = (false, false);
            ui.horizontal(|ui| {
                dev_scan = ui.add_enabled(!self.dev.job.busy(), egui::Button::new("Scan projects")).clicked();
                let n = self.dev.selected.len();
                dev_clean = ui.add_enabled(n > 0, egui::Button::new(format!("Review and remove ({n})"))).clicked();
                note_job(ui, &self.dev.job, "Scanning");
            });
            {
                let DevState { job, selected, .. } = &mut self.dev;
                if let Some(found) = &job.result {
                    ui.horizontal(|ui| {
                        if ui.small_button("Select all").clicked() {
                            *selected = (0..found.len()).collect();
                        }
                        if ui.small_button("Select none").clicked() {
                            selected.clear();
                        }
                        ui.weak(format!("{} found, {}", found.len(), cleanup::human(found.iter().map(|f| f.bytes).sum())));
                    });
                    for (i, f) in found.iter().enumerate() {
                        let mut on = selected.contains(&i);
                        let text = format!("{:>9}  {}  {}", cleanup::human(f.bytes), f.label, f.path.display());
                        if ui.checkbox(&mut on, text).on_hover_text(format!("Rebuild with: {}", f.restore)).changed() {
                            toggle(selected, i, on);
                        }
                    }
                }
            }
            if dev_scan {
                let root = PathBuf::from(self.dev.root.trim());
                self.dev.scanned_root = root.clone();
                let opts = devclean::ScanOptions {
                    max_depth: self.dev.depth,
                    min_age: Duration::from_secs(self.dev.min_age_days * 86_400),
                    only_kinds: None,
                };
                self.dev.job.start(move || devclean::scan(&root, &opts));
            } else if dev_clean {
                let found: Vec<devclean::Found> = self
                    .dev
                    .job
                    .result
                    .iter()
                    .flatten()
                    .enumerate()
                    .filter(|(i, _)| self.dev.selected.contains(i))
                    .map(|(_, f)| f.clone())
                    .collect();
                let lines = found.iter().map(|f| format!("{}  {}  (rebuild with: {})", cleanup::human(f.bytes), f.path.display(), f.restore)).collect();
                let note = "Folders are deleted permanently. Each can be recreated with the command shown.".to_string();
                let root = self.dev.scanned_root.clone();
                self.pending = Some(review("Review removal", lines, Some(note), "Delete", Action::Bg(BgAction::DevRemove { found, root })));
            }

            ui.add_space(16.0);
            ui.separator();

            // ---- appdata
            ui.strong("Cache, temp and crash folders in AppData");
            ui.label("Only folders whose name marks them as disposable are listed, never a whole app's data folder. They are deleted permanently; apps recreate them as needed. Close the app first.");
            ui.horizontal(|ui| {
                ui.label("Depth");
                ui.add(egui::DragValue::new(&mut self.appdata.depth).range(1..=8));
                ui.label("Skip folders changed in the last");
                ui.add(egui::DragValue::new(&mut self.appdata.min_age_days).range(0..=365).suffix(" days"));
            });
            let (mut ad_scan, mut ad_clean) = (false, false);
            ui.horizontal(|ui| {
                ad_scan = ui.add_enabled(!self.appdata.job.busy(), egui::Button::new("Scan AppData")).clicked();
                let n = self.appdata.selected.len();
                ad_clean = ui.add_enabled(n > 0, egui::Button::new(format!("Review and remove ({n})"))).clicked();
                note_job(ui, &self.appdata.job, "Scanning");
            });
            {
                let AppDataState { job, selected, .. } = &mut self.appdata;
                if let Some(found) = &job.result {
                    ui.horizontal(|ui| {
                        if ui.small_button("Select all").clicked() {
                            *selected = (0..found.len()).collect();
                        }
                        if ui.small_button("Select none").clicked() {
                            selected.clear();
                        }
                        ui.weak(format!("{} found, {}", found.len(), cleanup::human(found.iter().map(|f| f.bytes).sum())));
                    });
                    for (i, f) in found.iter().enumerate() {
                        let mut on = selected.contains(&i);
                        let text = format!("{:>9}  {}  {}", cleanup::human(f.bytes), f.app, f.path.display());
                        if ui.checkbox(&mut on, text).changed() {
                            toggle(selected, i, on);
                        }
                    }
                }
            }
            if ad_scan {
                let roots = appdata::roots(&Env::from_process());
                self.appdata.roots = roots.clone();
                let (depth, age) = (self.appdata.depth, Duration::from_secs(self.appdata.min_age_days * 86_400));
                self.appdata.job.start(move || appdata::scan(&roots, depth, age));
            } else if ad_clean {
                let found: Vec<appdata::Found> = self
                    .appdata
                    .job
                    .result
                    .iter()
                    .flatten()
                    .enumerate()
                    .filter(|(i, _)| self.appdata.selected.contains(i))
                    .map(|(_, f)| f.clone())
                    .collect();
                let lines = found.iter().map(|f| format!("{}  {}  {}", cleanup::human(f.bytes), f.app, f.path.display())).collect();
                let note = "Folders are deleted permanently.".to_string();
                let roots = self.appdata.roots.clone();
                self.pending = Some(review("Review removal", lines, Some(note), "Delete", Action::Bg(BgAction::AppDataRemove { found, roots })));
            }
        });
    }

    // ---- duplicates ---------------------------------------------------------------------

    pub(super) fn dupes_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Duplicates");
        ui.label("Finds identical files by size, then a hash of the first 64 KiB, then a hash of the whole file. The first copy in each group is always kept.");
        path_field(ui, "Search in", &mut self.dupes.root);
        ui.horizontal(|ui| {
            ui.label("Ignore files smaller than");
            ui.add(egui::DragValue::new(&mut self.dupes.min_kib).range(1..=1_048_576).suffix(" KiB"));
        });
        let (mut want_scan, mut want_clean) = (false, false);
        ui.horizontal(|ui| {
            want_scan = ui.add_enabled(!self.dupes.job.busy(), egui::Button::new("Find duplicates")).clicked();
            let wasted: u64 = self
                .dupes
                .job
                .result
                .iter()
                .flatten()
                .enumerate()
                .filter(|(i, _)| !self.dupes.skip.contains(i))
                .map(|(_, g)| g.wasted())
                .sum();
            want_clean = ui
                .add_enabled(
                    wasted > 0,
                    egui::Button::new(format!("Review and delete copies ({})", cleanup::human(wasted))),
                )
                .clicked();
            note_job(ui, &self.dupes.job, "Hashing files");
        });
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let DupesState { job, skip, .. } = &mut self.dupes;
            if let Some(groups) = &job.result {
                if groups.is_empty() {
                    ui.label("No duplicates found.");
                }
                for (i, g) in groups.iter().enumerate() {
                    let mut include = !skip.contains(&i);
                    let head = format!("{} copies of {} each", g.files.len(), cleanup::human(g.size));
                    if ui.checkbox(&mut include, head).changed() {
                        toggle(skip, i, !include);
                    }
                    for (n, f) in g.files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_space(24.0);
                            if n == 0 {
                                ui.colored_label(GREEN, "keep  ");
                            } else {
                                ui.colored_label(RED, "delete");
                            }
                            ui.label(f.display().to_string());
                        });
                    }
                }
            }
        });

        if want_scan {
            let root = PathBuf::from(self.dupes.root.trim());
            let opts = dupes::Options { min_size: self.dupes.min_kib * 1024, exclude: Vec::new() };
            self.dupes.job.start(move || dupes::find(&root, &opts));
        } else if want_clean {
            let groups: Vec<dupes::Group> = self
                .dupes
                .job
                .result
                .iter()
                .flatten()
                .enumerate()
                .filter(|(i, _)| !self.dupes.skip.contains(i))
                .map(|(_, g)| g.clone())
                .collect();
            let lines =
                groups.iter().flat_map(|g| g.files[1..].iter().map(|f| format!("delete  {}", f.display()))).collect();
            let note = "Copies are deleted permanently. The first file in each group is kept and checked again right before deleting.".to_string();
            self.pending = Some(review(
                "Review duplicates",
                lines,
                Some(note),
                "Delete",
                Action::Bg(BgAction::DupesRemove(groups)),
            ));
        }
    }

    // ---- disk analyzer ------------------------------------------------------------------

    pub(super) fn disk_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Disk analyzer");
        ui.label("Where the space went. Read-only: nothing is changed here.");
        path_field(ui, "Folder", &mut self.disk.root);
        ui.horizontal(|ui| {
            ui.label("Show the largest");
            ui.add(egui::DragValue::new(&mut self.disk.top).range(5..=200));
            ui.label("files");
            if ui.add_enabled(!self.disk.job.busy(), egui::Button::new("Analyze")).clicked() {
                let root = PathBuf::from(self.disk.root.trim());
                let top = self.disk.top;
                self.disk.job.start(move || analyzer::analyze(&root, top));
            }
            note_job(ui, &self.disk.job, "Scanning");
        });
        ui.separator();

        let mut save_csv: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let DiskState { job, csv, .. } = &mut self.disk;
            let Some(a) = &job.result else { return };
            ui.label(format!("{}: {} in {} files", a.root.display(), cleanup::human(a.total_bytes), a.total_files));
            ui.horizontal(|ui| {
                ui.label("Save as CSV");
                ui.add(egui::TextEdit::singleline(csv).hint_text("path to a .csv file").desired_width(360.0));
                if ui.button("Save").clicked() {
                    save_csv = Some(csv.clone());
                }
            });
            ui.add_space(8.0);
            ui.strong("Biggest folders");
            for (n, b) in a.by_child.iter().take(12) {
                ui.label(format!("{:>10}  {n}", cleanup::human(*b)));
            }
            ui.add_space(8.0);
            ui.strong("Biggest file types");
            for e in a.by_extension.iter().take(12) {
                ui.label(format!("{:>10}  .{} ({} files)", cleanup::human(e.bytes), e.ext, e.files));
            }
            ui.add_space(8.0);
            ui.strong("Largest files");
            for (p, b) in &a.largest {
                ui.label(format!("{:>10}  {}", cleanup::human(*b), p.display()));
            }
        });
        if let Some(path) = save_csv {
            if path.trim().is_empty() {
                self.say("Type a file path for the CSV first.");
            } else if let Some(a) = &self.disk.job.result {
                let text = analyzer::to_csv(a);
                match std::fs::write(path.trim(), text) {
                    Ok(()) => self.say(format!("Saved {}", path.trim())),
                    Err(e) => self.say(format!("Could not save the CSV: {e}")),
                }
            }
        }
    }

    // ---- installer cache ----------------------------------------------------------------

    pub(super) fn installer_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Installer cache");
        ui.label("Finds orphaned .msi and .msp files in the Windows Installer folder: packages no installed program or patch points at.");
        ui.colored_label(AMBER, "Files are MOVED to a backup folder, never deleted, so you can put them back. Needs Administrator. False positives are possible, so keep the backup until everything works.");
        ui.add_space(6.0);
        path_field(ui, "Backup folder", &mut self.installer.dest);
        ui.weak("Leave empty to use Trimline's own data folder.");
        path_field(ui, "Never touch names containing", &mut self.installer.exclude);

        let (mut want_scan, mut want_move, mut want_restore) = (false, false, false);
        let suspicious = matches!(&self.installer.job.result, Some(Ok(s)) if installer::looks_suspicious(s));
        let orphan_count = match &self.installer.job.result {
            Some(Ok(s)) => s.orphans.len(),
            _ => 0,
        };
        ui.horizontal(|ui| {
            want_scan = ui.add_enabled(!self.installer.job.busy(), egui::Button::new("Scan")).clicked();
            want_move = ui.add_enabled(orphan_count > 0 && !suspicious, egui::Button::new("Review and move")).clicked();
            want_restore = ui.button("Restore moved files").clicked();
            note_job(ui, &self.installer.job, "Scanning");
        });
        ui.separator();

        match &self.installer.job.result {
            Some(Err(e)) => {
                ui.colored_label(AMBER, e);
            }
            Some(Ok(s)) => {
                ui.label(format!(
                    "{} orphaned ({}), {} in use, {} excluded",
                    s.orphans.len(),
                    cleanup::human(s.bytes()),
                    s.in_use,
                    s.excluded
                ));
                if suspicious {
                    ui.colored_label(RED, "Almost every file looks orphaned. That usually means the list of installed programs is incomplete, so moving is disabled. Use the command line with --force only if you are sure.");
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for o in &s.orphans {
                        ui.label(format!("{:>9}  {}", cleanup::human(o.bytes), o.path.display()));
                    }
                });
            }
            None => {}
        }

        if want_scan {
            let exclude: Vec<String> =
                self.installer.exclude.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            self.installer.job.start(move || {
                installer::fetch_refs()
                    .and_then(|refs| installer::scan(&installer::installer_dir(), &refs, &exclude))
                    .map_err(|e| e.to_string())
            });
        } else if want_move {
            if let Some(Ok(s)) = &self.installer.job.result {
                let dest = if self.installer.dest.trim().is_empty() {
                    installer::default_backup_dir()
                } else {
                    PathBuf::from(self.installer.dest.trim())
                };
                let lines =
                    s.orphans.iter().map(|o| format!("{:>9}  {}", cleanup::human(o.bytes), o.path.display())).collect();
                let note =
                    format!("These {} files move to {}. Restore puts them back.", s.orphans.len(), dest.display());
                let orphans = s.orphans.clone();
                self.pending = Some(review(
                    "Review installer files",
                    lines,
                    Some(note),
                    "Move",
                    Action::Bg(BgAction::InstallerMove { orphans, dest }),
                ));
            }
        } else if want_restore {
            let count = std::fs::read_to_string(installer::manifest_path())
                .map(|t| t.lines().filter(|l| !l.trim().is_empty()).count())
                .unwrap_or(0);
            let lines = vec![format!("{count} moved files are recorded in {}", installer::manifest_path().display())];
            self.pending =
                Some(review("Restore installer files", lines, None, "Restore", Action::Bg(BgAction::InstallerRestore)));
        }
    }

    // ---- maintenance --------------------------------------------------------------------

    pub(super) fn tools_page(&mut self, ui: &mut egui::Ui) {
        ui.heading("Maintenance");
        ui.label("One-click commands. Each runs a fixed, official Windows command.");
        ui.separator();
        let mut run_tool: Option<&'static str> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 150.0).show(
            ui,
            |ui| {
                for t in systools::all() {
                    ui.horizontal(|ui| {
                        if ui.button("Run").clicked() {
                            run_tool = Some(t.id);
                        }
                        ui.vertical(|ui| {
                            ui.strong(format!("{}{}", t.title, if t.needs_admin { "  (admin)" } else { "" }));
                            ui.weak(t.description);
                            if let Some(w) = t.caution {
                                ui.colored_label(AMBER, w);
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            },
        );
        if let Some(id) = run_tool
            && let Some(t) = systools::find(id)
        {
            self.pending = Some(review(
                t.title,
                vec![systools::preview(&t)],
                t.caution.map(str::to_string),
                "Run",
                Action::Bg(BgAction::Tool(t.id)),
            ));
        }

        ui.separator();
        ui.strong("Scheduled cleaning");
        ui.weak("Windows Task Scheduler runs `trimline clean --yes` for you. Trimline keeps nothing running in the background.");
        let (mut want_create, mut want_remove) = (false, false);
        ui.horizontal(|ui| {
            ui.label("At");
            ui.add(egui::TextEdit::singleline(&mut self.tools.time).desired_width(60.0).hint_text("03:00"));
            ui.radio_value(&mut self.tools.weekly, false, "daily");
            ui.radio_value(&mut self.tools.weekly, true, "weekly");
            want_create = ui.button("Create schedule").clicked();
            want_remove = ui.button("Remove schedule").clicked();
        });
        if want_create {
            match schedule::validate_time(&self.tools.time) {
                Err(e) => self.say(format!("Not scheduled: {e}")),
                Ok(()) => {
                    let freq = if self.tools.weekly { Frequency::Weekly } else { Frequency::Daily };
                    let time = self.tools.time.clone();
                    let lines = vec![format!(
                        "Run `trimline clean --yes` {} at {time}",
                        if self.tools.weekly { "every week" } else { "every day" }
                    )];
                    let note = "The scheduled run deletes files without asking, using the default rules (opt-in rules are off).".to_string();
                    self.pending = Some(review(
                        "Create schedule",
                        lines,
                        Some(note),
                        "Create",
                        Action::Bg(BgAction::ScheduleCreate { time, freq }),
                    ));
                }
            }
        } else if want_remove {
            let lines = vec![format!("Remove the Windows scheduled task \"{}\"", schedule::TASK_NAME)];
            self.pending = Some(review("Remove schedule", lines, None, "Remove", Action::Bg(BgAction::ScheduleRemove)));
        }
    }
}
