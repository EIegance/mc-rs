//! The uninstall window (and the small window of `--import`): both run on the copy of `uninstall.exe` in the temp folder, so the install folder's
//! own copy can be deleted too.

use crate::folders::fmt_bytes;
use crate::import_ui::ImportPanel;
use crate::install::read_info;
use crate::os::{Drive, NAME};
use crate::setup_ui::SharedOs;
use crate::uninstall::{self, dir_size, Report};
use eframe::egui;
use mc_update::suite::DATA_DIR;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

const RED: egui::Color32 = egui::Color32::from_rgb(200, 60, 40);

enum Phase {
    Confirm,
    Working(Receiver<Result<Report, String>>),
    Done(Report),
    Failed(String),
}

pub struct UninstallApp {
    os: SharedOs,
    dir: PathBuf,
    phase: Phase,
    delete_data: bool,
    data_bytes: u64,
    version: String,
}

impl UninstallApp {
    /// `error`: show this instead of the question (the folder is not an install, or administrator rights were declined).
    pub fn new(os: SharedOs, dir: PathBuf, error: Option<String>) -> Self {
        let info = read_info(&dir);
        let data_bytes = dir_size(&dir.join(DATA_DIR));
        let phase = match (error, &info) {
            (Some(e), _) => Phase::Failed(e),
            (None, None) => Phase::Failed(format!("{} is not an installation made by this setup.", dir.display())),
            _ => Phase::Confirm,
        };
        Self { os, dir, phase, delete_data: false, data_bytes, version: info.map(|i| i.version).unwrap_or_default() }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (os, dir, del, c) = (self.os.clone(), self.dir.clone(), self.delete_data, ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(uninstall::uninstall(os.as_ref(), &dir, del));
            c.request_repaint();
        });
        self.phase = Phase::Working(rx);
    }
}

impl eframe::App for UninstallApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Phase::Working(rx) = &self.phase {
            if let Ok(r) = rx.try_recv() {
                self.phase = match r {
                    Ok(rep) => Phase::Done(rep),
                    Err(e) => Phase::Failed(e),
                };
            }
        }
        let mut go = false;
        let mut close = false;
        egui::Panel::bottom("buttons").show(ui, |ui| {
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &self.phase {
                Phase::Confirm => {
                    go = ui.button("Uninstall").clicked();
                    close = ui.button("Cancel").clicked();
                }
                Phase::Working(_) => {}
                Phase::Done(_) | Phase::Failed(_) => close = ui.button("Close").clicked(),
            });
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| match &self.phase {
            Phase::Confirm => {
                ui.heading(format!("Uninstall {NAME}"));
                ui.label(format!("Version {} in {}", self.version, self.dir.display()));
                ui.add_space(6.0);
                ui.label("This removes the programs, the Minecraft files that came with them, the shortcuts and the entry in Windows' app list.");
                ui.add_space(6.0);
                if self.data_bytes > 0 {
                    ui.label(format!("Your data folder ({}) holds your worlds, screenshots and settings.", fmt_bytes(self.data_bytes)));
                } else {
                    ui.label("Your data folder is empty or missing.");
                }
                ui.checkbox(&mut self.delete_data, "Also delete my data folder (worlds, screenshots, settings) - cannot be undone");
                if self.delete_data {
                    ui.colored_label(RED, format!("{} will be deleted for good.", self.dir.join(DATA_DIR).display()));
                } else {
                    ui.label("The data folder stays where it is (default).");
                }
            }
            Phase::Working(_) => {
                ui.heading("Removing...");
                ui.spinner();
            }
            Phase::Done(r) => {
                ui.heading(if r.complete { format!("{NAME} was removed") } else { "The uninstall is not finished".to_string() });
                ui.label(format!("{} files removed.", r.files_removed));
                if r.data_deleted {
                    ui.label("The data folder was deleted.");
                } else if r.data_kept {
                    ui.label(format!("Your data folder was kept: {}", self.dir.join(DATA_DIR).display()));
                }
                for f in r.failed.iter().take(6) {
                    ui.colored_label(RED, format!("Still there: {}", f.display()));
                }
                for w in &r.warnings {
                    ui.colored_label(RED, w);
                }
            }
            Phase::Failed(e) => {
                ui.heading("Nothing was removed");
                ui.colored_label(RED, e);
            }
        });
        if go {
            self.start(&ctx);
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if matches!(self.phase, Phase::Working(_)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

/// `uninstall.exe --import`: only the import panel, for the install the program sits in.
pub struct ImportApp {
    panel: ImportPanel,
}

impl ImportApp {
    pub fn new(ctx: &egui::Context, drives: &[Drive], install: &std::path::Path) -> Self {
        Self { panel: ImportPanel::new(ctx, drives, install) }
    }
}

impl eframe::App for ImportApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.panel.ui(ui));
        });
    }
}
