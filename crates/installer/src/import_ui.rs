//! The import panel (INST-5): finds old portable installs in the background, shows what would be copied (with sizes, ticks), copies it into the
//! new install's `data\` folder. Shown on the setup's last page and, later, by `uninstall.exe --import`.

use crate::folders::fmt_bytes;
use crate::import::{self, CopyReport, Found};
use crate::os::Drive;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

type CopyProgress = Arc<Mutex<(u64, u64)>>;

pub struct ImportPanel {
    data: PathBuf,
    exclude: Vec<PathBuf>,
    scan: Option<Receiver<Vec<PathBuf>>>,
    found: Vec<PathBuf>,
    chosen: Option<Found>,
    message: Option<String>,
    copying: Option<(Receiver<CopyReport>, CopyProgress)>,
    cancel: Arc<AtomicBool>,
    result: Option<CopyReport>,
}

impl ImportPanel {
    /// Starts the search for old installs (`install` itself is never offered).
    pub fn new(ctx: &egui::Context, drives: &[Drive], install: &Path) -> Self {
        let (tx, rx) = channel();
        let roots = import::default_search_roots(&import::with_usual_drives(&drives.iter().map(|d| d.root.clone()).collect::<Vec<_>>()), std::env::var_os("USERPROFILE").map(PathBuf::from).as_deref());
        let exclude = vec![install.to_path_buf()];
        let ex = exclude.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(import::find_portable_installs(&roots, &ex));
            ctx.request_repaint();
        });
        Self { data: install.join(mc_update::suite::DATA_DIR), exclude, scan: Some(rx), found: Vec::new(), chosen: None, message: None, copying: None, cancel: Arc::new(AtomicBool::new(false)), result: None }
    }

    fn choose(&mut self, root: &Path) {
        self.result = None;
        self.message = None;
        if self.exclude.iter().any(|e| e == root) {
            self.message = Some("That is the new install itself.".into());
            return;
        }
        if !import::is_portable_install(root) {
            self.message = Some("That folder has no mc-launcher.exe with a run or game folder next to it, so it does not look like an old portable install.".into());
            return;
        }
        let f = import::describe(root);
        if f.items.is_empty() {
            self.message = Some("Nothing to import was found in that folder.".into());
        }
        self.chosen = Some(f);
    }

    fn start_copy(&mut self, ctx: &egui::Context) {
        let Some(found) = &self.chosen else { return };
        let items = found.items.clone();
        let data = self.data.clone();
        let (tx, rx) = channel();
        let prog = Arc::new(Mutex::new((0u64, 1u64)));
        let p2 = prog.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::Relaxed);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let rep = import::copy(&items, &data, &cancel, &mut |d, t| {
                if let Ok(mut g) = p2.lock() {
                    *g = (d, t.max(1));
                }
                ctx.request_repaint();
            });
            let _ = tx.send(rep);
            ctx.request_repaint();
        });
        self.copying = Some((rx, prog));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(rx) = &self.scan {
            if let Ok(v) = rx.try_recv() {
                self.found = v;
                self.scan = None;
            }
        }
        if let Some((rx, _)) = &self.copying {
            if let Ok(rep) = rx.try_recv() {
                self.result = Some(rep);
                self.copying = None;
            }
        }
        ui.heading("Bring over your old worlds and settings");
        ui.label("Copies from an old portable folder into this install's data folder. The old folder is not changed, and nothing already here is overwritten.");
        ui.add_space(4.0);
        if self.scan.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for old installs...");
            });
        } else if self.found.is_empty() {
            ui.label("No old install was found in the usual places.");
        }
        let busy = self.copying.is_some();
        let mut pick: Option<PathBuf> = None;
        for f in &self.found {
            let on = self.chosen.as_ref().is_some_and(|c| &c.root == f);
            if ui.add_enabled(!busy, egui::Button::selectable(on, f.display().to_string())).clicked() {
                pick = Some(f.clone());
            }
        }
        if ui.add_enabled(!busy, egui::Button::new("Browse to an old folder...")).clicked() {
            pick = rfd::FileDialog::new().set_title("Pick the old Minecraft 1.6.4 RS folder (the one with mc-launcher.exe)").pick_folder();
        }
        if let Some(p) = pick {
            self.choose(&p);
        }
        if let Some(m) = &self.message {
            ui.colored_label(egui::Color32::from_rgb(200, 60, 40), m);
        }
        let mut start = false;
        if let Some(found) = &mut self.chosen {
            ui.separator();
            ui.label(format!("What will be copied from {}:", found.root.display()));
            for it in &mut found.items {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.checkbox(&mut it.selected, format!("{} - {}  ({})", it.label, fmt_bytes(it.bytes), it.from));
                });
            }
            let bytes: u64 = found.items.iter().filter(|i| i.selected).map(|i| i.bytes).sum();
            ui.add_space(4.0);
            if let Some((_, prog)) = &self.copying {
                let (d, t) = prog.lock().map(|g| *g).unwrap_or((0, 1));
                ui.add(egui::ProgressBar::new(d as f32 / t as f32).show_percentage());
                if ui.button("Cancel").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else if ui.add_enabled(bytes > 0, egui::Button::new(format!("Copy {}", fmt_bytes(bytes)))).clicked() {
                start = true;
            }
        }
        if start {
            self.start_copy(&ctx);
        }
        if let Some(r) = &self.result {
            ui.add_space(4.0);
            ui.label(format!("Copied {} files ({}); {} were already here and kept.", r.files_copied, fmt_bytes(r.bytes_copied), r.skipped_existing));
            for (from, to) in r.renamed_worlds.iter().take(5) {
                ui.label(format!("The world \"{from}\" was already here: imported as \"{to}\"."));
            }
            for f in r.failed.iter().take(5) {
                ui.colored_label(egui::Color32::from_rgb(200, 60, 40), f);
            }
        }
    }
}
