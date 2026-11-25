//! INST polish: the launcher's first-run offer to import an old portable install. When this install was made by the setup, has no worlds yet and an
//! old portable install (the personal zip, unpacked somewhere) is found, the Play page offers "Import worlds and settings from <path>?" with
//! Import / Not now / Never. The finding and the copying are INST-5's (`portable-import`, the setup's own code); the old folder is only ever read.
//!
//! - Import: copies what the setup's import page ticks by default into `<install>\data` (nothing existing is overwritten); the launcher then
//!   offers a restart, because its settings, profiles and options are read at the start.
//! - Not now: hides the offer until the launcher is started again (it is asked again then, while the install still has no worlds).
//! - Never: remembers it in `data\import-prompt.json`; the offer does not come back. (`uninstall.exe --import` still imports by hand.)
//!
//! The logic (what is offered, the choice among several old installs, the flag file) has no window code and is tested with a fake machine.

use eframe::egui;
use portable_import::{self as import, CopyReport, Found};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use crate::theme;

pub const FLAG_FILE: &str = "import-prompt.json";

#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Eq)]
#[serde(default)]
struct Flags {
    never: bool,
}

/// What the search needs to know about the PC (replaced by a fake in the tests).
pub trait Machine: Send + Sync {
    /// Roots of the fixed (local) drives.
    fn fixed_drives(&self) -> Vec<PathBuf>;
    fn home(&self) -> Option<PathBuf>;
}

/// The PC the launcher runs on.
pub struct RealMachine;

impl Machine for RealMachine {
    fn fixed_drives(&self) -> Vec<PathBuf> {
        import::with_usual_drives(&fixed_drive_roots())
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).filter(|p| p.is_dir())
    }
}

#[cfg(windows)]
fn fixed_drive_roots() -> Vec<PathBuf> {
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_FIXED: u32 = 3;
    (b'A'..=b'Z')
        .filter_map(|l| {
            let root = format!("{}:\\", l as char);
            let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the function only reads it.
            (unsafe { GetDriveTypeW(wide.as_ptr()) } == DRIVE_FIXED).then(|| PathBuf::from(root))
        })
        .collect()
}

#[cfg(not(windows))]
fn fixed_drive_roots() -> Vec<PathBuf> {
    Vec::new()
}

fn flags(data: &Path) -> Flags {
    std::fs::read_to_string(data.join(FLAG_FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Remembers that the user does not want the offer (best effort).
pub fn set_never(data: &Path) {
    if let Ok(t) = serde_json::to_string(&Flags { never: true }) {
        let _ = std::fs::create_dir_all(data);
        let _ = std::fs::write(data.join(FLAG_FILE), t);
    }
}

/// Whether the Rust client's saves folder holds any world.
pub fn has_worlds(data: &Path) -> bool {
    std::fs::read_dir(data.join("client-rust").join("saves")).map(|mut rd| rd.next().is_some()).unwrap_or(false)
}

/// The data folder to import into when the offer applies: `install` was made by the setup, the user did not say Never and there are no worlds yet.
pub fn offer_target(install: &Path) -> Option<PathBuf> {
    let data = mc_update::suite::installed_data_dir(install)?;
    (!flags(&data).never && !has_worlds(&data)).then_some(data)
}

/// The old portable install to offer, among all that are found: the ones with worlds first, then the most to copy. None when there is none.
pub fn find_best(install: &Path, m: &dyn Machine) -> Option<Found> {
    let drives = m.fixed_drives();
    let home = m.home();
    let roots = import::default_search_roots(&drives, home.as_deref());
    let found = import::find_portable_installs(&roots, &[install.to_path_buf()]);
    found
        .iter()
        .map(|p| import::describe(p))
        .filter(|f| f.items.iter().any(|i| i.selected))
        .max_by_key(|f| {
            let worlds = f.items.iter().any(|i| i.selected && i.label.starts_with("Worlds"));
            (worlds, f.items.iter().filter(|i| i.selected).map(|i| i.bytes).sum::<u64>())
        })
}

/// The sum of what Import copies.
pub fn selected_bytes(f: &Found) -> u64 {
    f.items.iter().filter(|i| i.selected).map(|i| i.bytes).sum()
}

enum State {
    /// Not asked (not a setup install, Never, worlds exist, screenshot mode) or answered Not now.
    Off,
    Searching(Receiver<Option<Found>>),
    Offer(Found),
    Importing(Receiver<CopyReport>),
    Done(CopyReport),
}

pub struct ImportPrompt {
    data: Option<PathBuf>,
    state: State,
    cancel: Arc<AtomicBool>,
    /// (bytes done, bytes total) of the running copy.
    progress: Arc<(AtomicU64, AtomicU64)>,
}

impl ImportPrompt {
    /// Starts the search in the background when the offer applies to `install` (`enabled` false = never, for the screenshot mode).
    pub fn new(install: &Path, enabled: bool, ctx: &egui::Context, machine: Arc<dyn Machine>) -> Self {
        let mut me = Self { data: None, state: State::Off, cancel: Arc::new(AtomicBool::new(false)), progress: Arc::new((AtomicU64::new(0), AtomicU64::new(0))) };
        let Some(data) = enabled.then(|| offer_target(install)).flatten() else { return me };
        let (tx, rx) = mpsc::channel();
        let (inst, ctx) = (install.to_path_buf(), ctx.clone());
        let spawned = std::thread::Builder::new().name("import-search".into()).spawn(move || {
            let _ = tx.send(find_best(&inst, machine.as_ref()));
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            me.state = State::Searching(rx);
            me.data = Some(data);
        }
        me
    }

    #[cfg(test)]
    fn state_name(&self) -> &'static str {
        match self.state {
            State::Off => "off",
            State::Searching(_) => "searching",
            State::Offer(_) => "offer",
            State::Importing(_) => "importing",
            State::Done(_) => "done",
        }
    }

    /// Picks up the finished search or copy (once per frame).
    pub fn tick(&mut self) {
        self.state = match std::mem::replace(&mut self.state, State::Off) {
            State::Searching(rx) => match rx.try_recv() {
                Ok(found) => found.map_or(State::Off, State::Offer),
                Err(mpsc::TryRecvError::Empty) => State::Searching(rx),
                Err(mpsc::TryRecvError::Disconnected) => State::Off,
            },
            State::Importing(rx) => match rx.try_recv() {
                Ok(rep) => State::Done(rep),
                Err(mpsc::TryRecvError::Empty) => State::Importing(rx),
                Err(mpsc::TryRecvError::Disconnected) => State::Done(CopyReport { failed: vec!["the import stopped unexpectedly".into()], ..Default::default() }),
            },
            other => other,
        };
    }

    /// The copy runs: Play and the like wait.
    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Importing(_))
    }

    fn start_import(&mut self, ctx: &egui::Context) {
        let (State::Offer(found), Some(data)) = (std::mem::replace(&mut self.state, State::Off), self.data.clone()) else { return };
        self.cancel.store(false, Ordering::Relaxed);
        self.progress.0.store(0, Ordering::Relaxed);
        self.progress.1.store(selected_bytes(&found), Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let (cancel, progress, ctx) = (self.cancel.clone(), self.progress.clone(), ctx.clone());
        let items = found.items.clone();
        let spawned = std::thread::Builder::new().name("import-copy".into()).spawn(move || {
            let rep = import::copy(&items, &data, &cancel, &mut |done, total| {
                progress.0.store(done, Ordering::Relaxed);
                progress.1.store(total, Ordering::Relaxed);
                ctx.request_repaint();
            });
            let _ = tx.send(rep);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.state = State::Importing(rx);
        } else {
            self.state = State::Offer(found);
        }
    }

    /// Draws the offer on the Play page (nothing while there is none). True when the launcher should restart (the user pressed Restart after an import).
    pub fn banner(&mut self, ui: &mut egui::Ui) -> bool {
        let mut restart = false;
        let mut start = false;
        let mut never = false;
        let mut not_now = false;
        match &self.state {
            State::Off | State::Searching(_) => return false,
            State::Offer(f) => {
                ui.add_space(6.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.strong(format!("Import worlds and settings from {}?", f.root.display()));
                    let list: Vec<String> = f.items.iter().filter(|i| i.selected).map(|i| format!("{} ({})", i.label, crate::suite_ctl::size_text(i.bytes))).collect();
                    ui.weak(format!("An older install was found. This copies {}. The old folder is not changed.", list.join(", ")));
                    ui.horizontal(|ui| {
                        start = theme::big_button(ui, "Import", 120.0, true, true).clicked();
                        not_now = ui.button("Not now").on_hover_text("Asks again the next time the launcher starts.").clicked();
                        never = ui.button("Never").on_hover_text("Does not ask again. The Windows start menu's uninstall.exe --import can still do it.").clicked();
                    });
                });
            }
            State::Importing(_) => {
                ui.add_space(6.0);
                let (done, total) = (self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed));
                let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                ui.strong("Importing...");
                ui.add(egui::ProgressBar::new(frac.clamp(0.0, 1.0)).text(format!("{} of {}", crate::suite_ctl::size_text(done), crate::suite_ctl::size_text(total))).desired_width(ui.available_width().min(520.0)));
                if ui.button("Cancel").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            }
            State::Done(rep) => {
                ui.add_space(6.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.colored_label(theme::ok(ui), format!("Imported {} file(s), {}. {} already there were kept.", rep.files_copied, crate::suite_ctl::size_text(rep.bytes_copied), rep.skipped_existing));
                    for (from, to) in rep.renamed_worlds.iter().take(5) {
                        ui.label(format!("The world \"{from}\" was already here: imported as \"{to}\"."));
                    }
                    for f in rep.failed.iter().take(5) {
                        ui.colored_label(theme::err(ui), f);
                    }
                    if rep.failed.len() > 5 {
                        ui.weak(format!("... and {} more problem(s).", rep.failed.len() - 5));
                    }
                    ui.weak("Restart the launcher to use the imported settings and profiles.");
                    ui.horizontal(|ui| {
                        restart = theme::big_button(ui, "Restart now", 140.0, true, true).clicked();
                        if ui.button("Later").clicked() {
                            not_now = true;
                        }
                    });
                });
            }
        }
        if start {
            let ctx = ui.ctx().clone();
            self.start_import(&ctx);
        }
        if never {
            if let Some(d) = &self.data {
                set_never(d);
            }
            self.state = State::Off;
        }
        if not_now {
            self.state = State::Off;
        }
        restart
    }
}

#[cfg(test)]
#[path = "import_prompt_tests.rs"]
mod tests;
