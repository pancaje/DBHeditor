//! DBHEditor — Offset-safe save editor for Detroit: Become Human (PC).
#![cfg_attr(windows, windows_subsystem = "windows")]

use dbheditor::qdsav::{self, DiscoveredScalar, Scalar, QUICK_VARS};
use dbheditor::saves::{self, FullBackup, SaveEntry};
use eframe::egui;
use std::path::PathBuf;

const DEVIANCE_VAR: &str = "GM 0000XJaugeConnorDeviance";

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([860.0, 540.0])
            .with_title("DBHEditor — Detroit: Become Human Save Editor"),
        ..Default::default()
    };
    eframe::run_native(
        "DBHEditor",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            cc.egui_ctx.set_zoom_factor(1.1);
            Ok(Box::new(App::new()))
        }),
    )
}

#[derive(PartialEq, Clone, Copy)]
enum StatusKind {
    Info,
    Good,
    Warn,
    Error,
}

struct App {
    root: Option<PathBuf>,
    saves: Vec<SaveEntry>,
    edited: Vec<bool>,
    chapter_filter: String,
    var_filter: String,
    selected: Option<usize>,
    payload: Option<Vec<u8>>,
    quick: Vec<Option<Scalar>>,
    quick_orig: Vec<Option<Scalar>>,
    discovered: Vec<DiscoveredScalar>,
    discovered_orig: Vec<DiscoveredScalar>,
    status: String,
    status_kind: StatusKind,
    show_restore: bool,
    full_backups: Vec<FullBackup>,
    pending_restore: Option<PathBuf>,
}

impl App {
    fn new() -> Self {
        let root = saves::default_save_root();
        let mut app = Self {
            root,
            saves: Vec::new(),
            edited: Vec::new(),
            chapter_filter: String::new(),
            var_filter: String::new(),
            selected: None,
            payload: None,
            quick: Vec::new(),
            quick_orig: Vec::new(),
            discovered: Vec::new(),
            discovered_orig: Vec::new(),
            status: String::new(),
            status_kind: StatusKind::Info,
            show_restore: false,
            full_backups: Vec::new(),
            pending_restore: None,
        };
        app.rescan();
        match (&app.root, app.saves.is_empty()) {
            (Some(_), false) => app.set_status(
                StatusKind::Info,
                format!("Found {} checkpoints. Select one on the left to edit.", app.saves.len()),
            ),
            (Some(_), true) => app.set_status(StatusKind::Warn, "Save folder found, but no checkpoints were detected."),
            (None, _) => app.set_status(StatusKind::Warn, "Could not auto-detect saves. Click “Open folder…”."),
        }
        app
    }

    fn set_status(&mut self, kind: StatusKind, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_kind = kind;
    }

    fn rescan(&mut self) {
        if let Some(root) = self.root.clone() {
            self.saves = saves::find_checkpoints(&root);
            self.edited = self.saves.iter().map(|s| saves::latest_file_backup(&s.path).is_some()).collect();
        }
    }

    fn set_root(&mut self, dir: PathBuf) {
        self.root = Some(dir);
        self.selected = None;
        self.payload = None;
        self.rescan();
        self.set_status(StatusKind::Info, format!("{} checkpoints found.", self.saves.len()));
    }

    fn load_selected(&mut self, index: usize) {
        let path = self.saves[index].path.clone();
        self.load_path(path, Some(index));
    }

    fn load_path(&mut self, path: PathBuf, list_index: Option<usize>) {
        match qdsav::read_qdsav(&path) {
            Ok(payload) => {
                let quick: Vec<Option<Scalar>> = QUICK_VARS.iter().map(|q| qdsav::read_scalar(&payload, q.var)).collect();
                self.quick_orig = quick.clone();
                self.quick = quick;

                let discovered = qdsav::scan_all_scalars(&payload);
                self.discovered_orig = discovered.clone();
                self.discovered = discovered;

                self.payload = Some(payload);
                self.selected = list_index;
                self.set_status(
                    StatusKind::Good,
                    format!("Loaded “{}” — {} variables scanned.", path.display(), self.discovered.len()),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Failed to read save: {e}")),
        }
    }

    fn quick_changes(&self) -> Vec<(usize, Scalar)> {
        self.quick
            .iter()
            .zip(&self.quick_orig)
            .enumerate()
            .filter_map(|(i, (now, orig))| now.and_then(|n| (Some(n) != *orig).then_some((i, n))))
            .collect()
    }

    fn discovered_changes(&self) -> Vec<(usize, Scalar)> {
        self.discovered
            .iter()
            .zip(&self.discovered_orig)
            .enumerate()
            .filter_map(|(i, (now, orig))| (now.value != orig.value).then_some((i, now.value)))
            .collect()
    }

    fn dirty(&self) -> bool {
        !self.quick_changes().is_empty() || !self.discovered_changes().is_empty()
    }

    fn revert(&mut self) {
        self.quick = self.quick_orig.clone();
        self.discovered = self.discovered_orig.clone();
    }

    fn save(&mut self) {
        let Some(sel) = self.selected else { return };
        let path = self.saves[sel].path.clone();
        let q_changes = self.quick_changes();
        let d_changes = self.discovered_changes();

        if q_changes.is_empty() && d_changes.is_empty() {
            self.set_status(StatusKind::Info, "No changes to save.");
            return;
        }
        let Some(mut payload) = self.payload.clone() else { return };
        let backup = match saves::backup(&path) {
            Ok(b) => b,
            Err(e) => return self.set_status(StatusKind::Error, format!("Backup failed, nothing written: {e}")),
        };

        for (qi, val) in &q_changes {
            if let Err(e) = qdsav::set_scalar(&mut payload, QUICK_VARS[*qi].var, *val) {
                let _ = std::fs::remove_file(&backup);
                return self.set_status(StatusKind::Error, format!("Edit failed ({}): {e}", QUICK_VARS[*qi].label));
            }
        }
        for (di, val) in &d_changes {
            let item = &self.discovered[*di];
            if let Err(e) = qdsav::set_scalar_at(&mut payload, item.offset, *val) {
                let _ = std::fs::remove_file(&backup);
                return self.set_status(StatusKind::Error, format!("Edit failed ({}): {e}", item.name));
            }
        }

        match qdsav::write_qdsav(&path, &payload) {
            Ok(()) => {
                self.load_path(path, Some(sel));
                self.edited[sel] = true;
                let total = d_changes.len().max(q_changes.len());
                let name = backup.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                self.set_status(
                    StatusKind::Good,
                    format!("Saved {total} change(s) safely. Backup: {name}. Load this checkpoint in-game."),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Write failed: {e}")),
        }
    }

    fn queue_unlock_deviant(&mut self) {
        if let Some(i) = QUICK_VARS.iter().position(|q| q.var == DEVIANCE_VAR) {
            if self.quick[i].is_some() {
                self.quick[i] = Some(Scalar::Float(100.0));
                self.sync_discovered_from_quick(DEVIANCE_VAR, Scalar::Float(100.0));
                self.set_status(StatusKind::Info, "Connor instability queued to 100. Click “Save changes” to apply.");
            } else {
                self.set_status(StatusKind::Warn, "This checkpoint does not track Connor's instability.");
            }
        }
    }

    fn undo_last_save(&mut self) {
        let Some(sel) = self.selected else { return };
        let path = self.saves[sel].path.clone();
        let bak_to_remove = saves::latest_file_backup(&path);
        match saves::restore_latest_file_backup(&path) {
            Ok(()) => {
                if let Some(b) = bak_to_remove {
                    let _ = std::fs::remove_file(b);
                }
                self.edited[sel] = saves::latest_file_backup(&path).is_some();
                self.load_selected(sel);
                self.set_status(StatusKind::Good, "Reverted checkpoint to its previous state.");
            }
            Err(e) => self.set_status(StatusKind::Warn, format!("Nothing to undo: {e}")),
        }
    }

    fn do_full_backup(&mut self) {
        let Some(root) = self.root.clone() else { return };
        match saves::create_full_backup(&root, None) {
            Ok(dir) => {
                let name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                self.set_status(StatusKind::Good, format!("Full backup created: {name}"));
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Full backup failed: {e}")),
        }
    }

    fn open_restore(&mut self) {
        if let Some(root) = &self.root {
            self.full_backups = saves::list_full_backups(root);
        }
        self.show_restore = true;
    }

    fn perform_restore(&mut self, backup: PathBuf) {
        let Some(root) = self.root.clone() else { return };
        match saves::restore_full_backup(&root, &backup) {
            Ok(safety) => {
                let s = safety.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                self.selected = None;
                self.payload = None;
                self.rescan();
                self.set_status(StatusKind::Good, format!("Restored backup (previous state saved as “{s}”)."));
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Restore failed: {e}")),
        }
        self.show_restore = false;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.top_bar(ctx);
        self.left_panel(ctx);
        self.status_bar(ctx);
        self.central(ctx);
        self.restore_window(ctx);
        self.confirm_window(ctx);
    }
}

impl App {
    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("DBHEditor");
                ui.label(egui::RichText::new("Detroit: Become Human Save Editor").weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Open folder…").on_hover_text("Select save folder manually").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.set_root(dir);
                        }
                    }
                    if let Some(root) = self.root.clone() {
                        if ui.button("Reveal saves").on_hover_text("Open save folder in Explorer").clicked() {
                            saves::reveal(&root);
                        }
                    }
                    ui.separator();
                    if ui.button("↩ Restore backup…").on_hover_text("Restore entire save folder from a backup").clicked() {
                        self.open_restore();
                    }
                    if ui
                        .add_enabled(self.root.is_some(), egui::Button::new("💾 Full backup"))
                        .on_hover_text("Create a complete backup copy of your save folder")
                        .clicked()
                    {
                        self.do_full_backup();
                    }
                });
            });
            ui.add_space(4.0);
        });
    }

    fn left_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("saves").resizable(true).default_width(330.0).show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Checkpoints").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("⟳").on_hover_text("Rescan save folder").clicked() {
                        self.rescan();
                    }
                });
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.chapter_filter)
                    .hint_text("Filter chapters, e.g. Crossroads...")
                    .desired_width(f32::INFINITY),
            );
            ui.separator();

            let filter = self.chapter_filter.to_lowercase();
            let mut to_load = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut i = 0;
                while i < self.saves.len() {
                    let chapter = self.saves[i].chapter.clone();
                    let group_end = self.saves[i..].iter().take_while(|e| e.chapter == chapter).count() + i;
                    let visible: Vec<usize> = (i..group_end)
                        .filter(|&j| filter.is_empty() || self.saves[j].label().to_lowercase().contains(&filter))
                        .collect();
                    if !visible.is_empty() {
                        let header = if chapter.is_empty() { "Other".to_string() } else { chapter };
                        egui::CollapsingHeader::new(egui::RichText::new(header).strong())
                            .default_open(true)
                            .id_salt(i)
                            .show(ui, |ui| {
                                for j in visible {
                                    let sel = self.selected == Some(j);
                                    let mut label = self.saves[j].checkpoint.clone();
                                    if self.edited[j] {
                                        label.push_str("  ✎");
                                    }
                                    if ui
                                        .selectable_label(sel, label)
                                        .on_hover_text(if self.edited[j] { "Edited (backup available)" } else { "" })
                                        .clicked()
                                    {
                                        to_load = Some(j);
                                    }
                                }
                            });
                    }
                    i = group_end;
                }
            });
            if let Some(j) = to_load {
                self.load_selected(j);
            }
        });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(3.0);
            let color = match self.status_kind {
                StatusKind::Info => egui::Color32::GRAY,
                StatusKind::Good => egui::Color32::from_rgb(120, 200, 120),
                StatusKind::Warn => egui::Color32::from_rgb(230, 190, 90),
                StatusKind::Error => egui::Color32::from_rgb(230, 110, 110),
            };
            ui.label(egui::RichText::new(&self.status).color(color));
            ui.add_space(3.0);
        });
    }

    fn central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.payload.is_none() {
                self.welcome(ui);
                return;
            }
            let dirty = self.dirty();
            let title = self.selected.map(|s| self.saves[s].label()).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_btn = egui::Button::new(egui::RichText::new(if dirty { "  💾 Save changes  " } else { "  Saved  " }).strong());
                    if ui.add_enabled(dirty, save_btn).clicked() {
                        self.save();
                    }
                    if ui.add_enabled(dirty, egui::Button::new("Revert")).on_hover_text("Discard unsaved edits").clicked() {
                        self.revert();
                    }
                    if ui.button("↺ Undo last save").on_hover_text("Restore this checkpoint from its last backup").clicked() {
                        self.undo_last_save();
                    }
                });
            });
            ui.add_space(6.0);

            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.deviant_card(ui);
                ui.add_space(8.0);
                self.variables_section(ui);
                ui.add_space(8.0);
                self.quick_deviancy_section(ui);
                ui.add_space(12.0);
            });
        });
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.heading("Select a checkpoint from the left panel");
            ui.add_space(10.0);
            ui.label("Edit character relationship gauges, public opinion, or Connor's instability, then click Save.");
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Recommended: click “💾 Full backup” once before editing so you can always restore everything.").weak());
        });
    }

    fn deviant_card(&mut self, ui: &mut egui::Ui) {
        let has_var = QUICK_VARS
            .iter()
            .position(|q| q.var == DEVIANCE_VAR)
            .map(|i| self.quick[i].is_some())
            .unwrap_or(false);
        egui::Frame::group(ui.style())
            .fill(ui.visuals().faint_bg_color)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Connor's Deviant Path").strong().size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(has_var, egui::Button::new("Unlock deviant option"))
                            .on_hover_text("Sets Connor's software instability to 100")
                            .clicked()
                        {
                            self.queue_unlock_deviant();
                        }
                    });
                });
                if has_var {
                    ui.label(
                        egui::RichText::new("Sets Connor's software instability to 100 so deviant dialogue choices appear. Click, then Save.")
                            .weak()
                            .size(11.0),
                    );
                } else {
                    ui.label(egui::RichText::new("This checkpoint does not track Connor's instability.").weak().size(11.0));
                }
            });
    }

    fn variables_section(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Relationships & Flowchart Variables").strong().size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for preset in ["Public", "Simon", "Josh", "North", "Luther", "Alice", "Hank", "Jauge"] {
                        if ui.small_button(preset).clicked() {
                            self.var_filter = preset.to_string();
                        }
                    }
                    if ui.small_button("All").clicked() {
                        self.var_filter.clear();
                    }
                });
            });
            ui.label(
                egui::RichText::new("Filter by character or keyword (e.g. Hank, Alice, North, Public, Jauge). Fixed-width edits preserve file offsets.")
                    .weak()
                    .size(11.0),
            );
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.var_filter)
                    .hint_text("Filter variable names...")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);

            let filter = self.var_filter.to_lowercase();
            let mut shown = 0;

            egui::ScrollArea::vertical()
                .id_salt("vars_scroll")
                .max_height(340.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for i in 0..self.discovered.len() {
                        if !filter.is_empty() && !self.discovered[i].name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        shown += 1;
                        let changed = self.discovered[i].value != self.discovered_orig[i].value;
                        let var_name = self.discovered[i].name.clone();
                        let mut updated_val: Option<Scalar> = None;

                        ui.horizontal(|ui| {
                            match &mut self.discovered[i].value {
                                Scalar::Bool(b) => {
                                    if ui.checkbox(b, "").changed() {
                                        updated_val = Some(Scalar::Bool(*b));
                                    }
                                }
                                Scalar::Int(n) => {
                                    if ui.add(egui::DragValue::new(n).speed(1)).changed() {
                                        updated_val = Some(Scalar::Int(*n));
                                    }
                                    if ui.small_button("100").clicked() {
                                        *n = 100;
                                        updated_val = Some(Scalar::Int(*n));
                                    }
                                    if ui.small_button("0").clicked() {
                                        *n = 0;
                                        updated_val = Some(Scalar::Int(*n));
                                    }
                                    if ui.small_button("-100").clicked() {
                                        *n = -100;
                                        updated_val = Some(Scalar::Int(*n));
                                    }
                                }
                                Scalar::Float(f) => {
                                    if ui.add(egui::DragValue::new(f).speed(1.0)).changed() {
                                        updated_val = Some(Scalar::Float(*f));
                                    }
                                    if ui.small_button("100").clicked() {
                                        *f = 100.0;
                                        updated_val = Some(Scalar::Float(*f));
                                    }
                                    if ui.small_button("0").clicked() {
                                        *f = 0.0;
                                        updated_val = Some(Scalar::Float(*f));
                                    }
                                    if ui.small_button("-100").clicked() {
                                        *f = -100.0;
                                        updated_val = Some(Scalar::Float(*f));
                                    }
                                }
                            }
                            ui.monospace(&var_name);
                            if changed {
                                ui.label(egui::RichText::new("· modified").color(egui::Color32::from_rgb(230, 190, 90)));
                            }
                        });

                        if let Some(val) = updated_val {
                            self.sync_quick_from_discovered(&var_name, val);
                        }
                    }
                    if shown == 0 {
                        ui.label(egui::RichText::new("No matching variables in this checkpoint.").weak());
                    }
                });
        });
    }

    fn sync_quick_from_discovered(&mut self, name: &str, val: Scalar) {
        if let Some(qi) = QUICK_VARS.iter().position(|q| q.var == name) {
            if self.quick[qi].is_some() {
                self.quick[qi] = Some(val);
            }
        }
    }

    fn sync_discovered_from_quick(&mut self, name: &str, val: Scalar) {
        if let Some(di) = self.discovered.iter().position(|d| d.name == name) {
            self.discovered[di].value = val;
        }
    }

    fn quick_deviancy_section(&mut self, ui: &mut egui::Ui) {
        let any = self.quick_orig.iter().any(|v| v.is_some());
        egui::CollapsingHeader::new(egui::RichText::new("Connor Deviancy Flags (Detailed)").strong())
            .default_open(false)
            .show(ui, |ui| {
                if !any {
                    ui.label(egui::RichText::new("None of these flags exist in this checkpoint.").weak());
                    return;
                }
                for (i, q) in QUICK_VARS.iter().enumerate() {
                    let Some(orig) = self.quick_orig[i] else { continue };
                    let changed = self.quick[i] != Some(orig);
                    let var_name = q.var;
                    let mut updated_val: Option<Scalar> = None;

                    ui.horizontal(|ui| {
                        match self.quick[i].get_or_insert(orig) {
                            Scalar::Bool(b) => {
                                if ui.checkbox(b, q.label).changed() {
                                    updated_val = Some(Scalar::Bool(*b));
                                }
                            }
                            Scalar::Int(n) => {
                                if ui.add(egui::DragValue::new(n).speed(1)).changed() {
                                    updated_val = Some(Scalar::Int(*n));
                                }
                                ui.label(q.label);
                            }
                            Scalar::Float(f) => {
                                if ui.add(egui::DragValue::new(f).speed(1.0)).changed() {
                                    updated_val = Some(Scalar::Float(*f));
                                }
                                if ui.small_button("100").clicked() {
                                    *f = 100.0;
                                    updated_val = Some(Scalar::Float(*f));
                                }
                                if ui.small_button("-100").clicked() {
                                    *f = -100.0;
                                    updated_val = Some(Scalar::Float(*f));
                                }
                                ui.label(q.label);
                            }
                        }
                        if changed {
                            ui.label(egui::RichText::new("· modified").color(egui::Color32::from_rgb(230, 190, 90)));
                        }
                    });
                    if let Some(val) = updated_val {
                        self.sync_discovered_from_quick(var_name, val);
                    }
                    ui.label(egui::RichText::new(q.help).weak().size(11.0));
                    ui.add_space(4.0);
                }
            });
    }

    fn restore_window(&mut self, ctx: &egui::Context) {
        if !self.show_restore {
            return;
        }
        let mut open = true;
        let mut pick: Option<PathBuf> = None;
        egui::Window::new("Restore a full backup")
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Restores your entire save folder to a chosen full backup (current state is backed up first).");
                ui.separator();
                if self.full_backups.is_empty() {
                    ui.label(egui::RichText::new("No full backups yet. Use “💾 Full backup” to create one.").weak());
                }
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for b in &self.full_backups {
                        ui.horizontal(|ui| {
                            if ui.button("Restore").clicked() {
                                pick = Some(b.path.clone());
                            }
                            if ui.small_button("📁").on_hover_text("Reveal in Explorer").clicked() {
                                saves::reveal(&b.path);
                            }
                            ui.label(b.label());
                        });
                    }
                });
            });
        if let Some(p) = pick {
            self.pending_restore = Some(p);
        }
        if !open {
            self.show_restore = false;
        }
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(target) = self.pending_restore.clone() else { return };
        let mut decided: Option<bool> = None;
        egui::Window::new("Confirm restore")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Overwrite your current saves with this backup?");
                ui.label(egui::RichText::new("A safety backup of the current state is taken automatically.").weak().size(11.0));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Yes, restore").clicked() {
                        decided = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        decided = Some(false);
                    }
                });
            });
        match decided {
            Some(true) => {
                self.pending_restore = None;
                self.perform_restore(target);
            }
            Some(false) => self.pending_restore = None,
            None => {}
        }
    }
}