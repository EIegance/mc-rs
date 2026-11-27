//! The Content tab (ST-3): the content packs of the profile's world (`<server>/<level-name>/content/`), as lists you can order: add from the
//! library (`<manager folder>/packs/`, and the old `worldgen-packs/`), add a file, switch a pack off, remove one (with what that means first), put
//! the previous state back. The format and the rules are `mc-content`. A running server reads the folder when it starts; the World Studio's
//! "Publish" is the way to change a running server.

use crate::view::ProfileView;
use eframe::egui::{self, RichText};
use mc_content::library::{self, LibraryEntry};
use mc_content::world;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct State {
    /// The world folder the lists were read for.
    loaded_for: Option<PathBuf>,
    stale: bool,
    packs: Vec<Used>,
    warnings: Vec<String>,
    /// A pack's world gen part that the world has not taken over yet (it is taken over when the server starts).
    worldgen_note: Option<String>,
    /// Chunk blending of the world: the status line and whether it is fine (a world without a `worldgen/` folder has none).
    blend: Option<(String, bool)>,
    backups: usize,
    lib: Vec<LibraryEntry>,
    lib_pick: usize,
    message: Option<(bool, String)>,
    confirm: Option<String>,
    /// RM-8: a remote server's copy of the content folder (see `ui_content_remote`): where it really is, shown instead of the cache folder.
    remote: Option<String>,
}

struct Used {
    file: String,
    name: String,
    version: String,
    summary: String,
    enabled: bool,
    active: bool,
    pending_restart: bool,
    removal: Vec<String>,
}

impl State {
    /// RM-8: an action of this frame changed the folder (the remote page then sends the change to the host).
    pub(crate) fn acted(&self) -> bool {
        self.stale
    }

    /// RM-8: read the folder again at the next frame (the remote page replaced its files).
    pub(crate) fn refresh(&mut self) {
        self.stale = true;
    }

    pub(crate) fn say_error(&mut self, text: String) {
        self.message = Some((false, text));
        self.stale = true;
    }

    pub(crate) fn message(&self) -> Option<(bool, &str)> {
        self.message.as_ref().map(|(ok, t)| (*ok, t.as_str()))
    }

    pub(crate) fn set_remote(&mut self, label: Option<String>) {
        self.remote = label;
    }

    /// Read the world's packs and the library again.
    pub fn reload(&mut self, world_dir: &Path, app_dir: &Path) {
        self.packs.clear();
        self.warnings.clear();
        self.worldgen_note = None;
        // (a remote server's world stays on the host: its chunks are not here, so there is no blend state to show)
        self.blend = if self.remote.is_some() { None } else { world::blend_status(world_dir).map(|b| (b.line(), b.is_fine())) };
        match world::open(world_dir) {
            Ok(Some(c)) => {
                self.packs = c
                    .packs
                    .iter()
                    .map(|p| Used {
                        file: p.file.clone(),
                        name: p.pack.manifest.name.clone(),
                        version: p.pack.manifest.version.clone(),
                        summary: p.pack.summary().describe(),
                        enabled: p.enabled,
                        active: p.active(),
                        pending_restart: p.pending_restart,
                        removal: c.removal_notes(&p.file),
                    })
                    .collect();
                self.warnings = c.warnings.clone();
                self.worldgen_note = c.worldgen_pending().map(|p| match &self.remote {
                    Some(_) => format!("{}: its world gen settings are applied by the host's server the next time it starts (restart a running server).", p.pack.manifest.name),
                    None => worldgen_note(&p.pack.manifest.name, world_dir.join("worldgen").is_dir()),
                });
            }
            Ok(None) => {}
            Err(e) => self.warnings.push(e),
        }
        self.backups = world::backup_names(world_dir).len();
        self.lib = library::list(app_dir, 200).entries;
        self.lib_pick = self.lib_pick.min(self.lib.len().saturating_sub(1));
        self.loaded_for = Some(world_dir.to_path_buf());
        self.stale = false;
    }
}

/// What the Content tab says about a world gen part that waits for the next server start.
fn worldgen_note(pack: &str, has_folder: bool) -> String {
    if has_folder {
        format!("{pack}: its world gen settings become the world's active world gen the next time the server starts (restart a running server). Chunks that exist keep their terrain above y 0 (their Deep, if the world is deep & tall, is made from the pack the first time it is needed); new chunks use the pack and blend into the old ones.")
    } else {
        format!("{pack}: at the next server start (restart a running server) the server makes a backup of the world (a .zip next to the world folder), turns custom world gen on for it at its own height - no deep & tall upgrade needed - and applies this pack. Chunks that exist keep their terrain; new chunks use the pack and blend into the old ones. A pack's Deep (below the bedrock) needs a deep & tall world: use Upgrade to deep & tall world first.")
    }
}

fn say(state: &mut State, r: Result<String, String>) {
    state.message = Some(match r {
        Ok(t) => (true, t),
        Err(e) => (false, e),
    });
    state.stale = true;
}

pub fn content_tab(ui: &mut egui::Ui, view: &mut ProfileView, app_dir: &Path, running: bool, world_busy: bool) {
    if world_busy {
        // (a restore / copy / upgrade is writing the world folder: pack changes would land in the half-done world)
        ui.add_space(6.0);
        ui.colored_label(ui.visuals().warn_fg_color, "A world task (restore, upgrade, backup or copy) is running on this server's world: the packs can be changed when it is done.");
        return;
    }
    let world_dir = view.dir.join(view.level_name());
    if view.content.stale || view.content.loaded_for.as_deref() != Some(world_dir.as_path()) {
        view.content.reload(&world_dir, app_dir);
    }
    let enabled_setting = view.props.get("content-packs").is_none_or(|v| !v.eq_ignore_ascii_case("false"));
    let state = &mut view.content;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.label(RichText::new("Content packs").strong());
        ui.label("Packs add world generation settings (and later entities, structures and loot) to this server's world. Players who join get the packs automatically.");
        match &state.remote {
            Some(place) => ui.weak(format!("Content folder on the host - {place}")),
            None => ui.weak(format!("World folder: {}", world::folder(&world_dir).display())),
        };
        if !enabled_setting {
            ui.colored_label(ui.visuals().warn_fg_color, "content-packs is false in server.properties: the server ignores this folder. Turn it on in Extensions.");
        }
        if running {
            ui.colored_label(ui.visuals().warn_fg_color, "The server is running: it reads the packs when it starts. Use the World Studio's Publish to change a running server.");
        }
        ui.add_space(6.0);

        ui.strong("Packs in this world (applied in order, a later pack wins on the same id)");
        if state.packs.is_empty() {
            ui.weak("None.");
        }
        let n = state.packs.len();
        let mut action: Option<Result<String, String>> = None;
        let mut confirm = state.confirm.clone();
        egui::Grid::new("content-rows").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
            for (i, p) in state.packs.iter().enumerate() {
                let label = RichText::new(format!("{} {}", p.name, p.version));
                ui.label(if p.active { label.strong() } else { label.weak() });
                let mut note = p.summary.clone();
                // (the state is shown as a word; the button beside it names the action, so "Off" never reads as the pack's state)
                if !p.enabled {
                    note.push_str("  (switched off)");
                } else if !p.active {
                    note.push_str("  (needs another pack)");
                } else {
                    note.push_str("  (in use)");
                }
                if p.pending_restart {
                    note.push_str("  (shows after a restart)");
                }
                ui.weak(note);
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("Up").small()).clicked() {
                        action = Some(world::move_pack(&world_dir, &p.file, -1).map(|()| format!("Moved {}.", p.file)));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("Down").small()).clicked() {
                        action = Some(world::move_pack(&world_dir, &p.file, 1).map(|()| format!("Moved {}.", p.file)));
                    }
                    let (label, tip) = if p.enabled { ("Switch off", "The pack is in use. Click to keep the file but not use it.") } else { ("Switch on", "The pack is switched off. Click to use it again.") };
                    if ui.small_button(label).on_hover_text(tip).clicked() {
                        action = Some(world::set_enabled(&world_dir, &p.file, !p.enabled).map(|()| format!("{} is {}.", p.file, if p.enabled { "off" } else { "on" })));
                    }
                    if ui.small_button("Remove").clicked() {
                        confirm = Some(p.file.clone());
                    }
                });
                ui.end_row();
            }
        });
        if let Some(file) = confirm.clone() {
            match state.packs.iter().find(|p| p.file == file) {
                Some(p) => {
                    ui.group(|ui| {
                        ui.strong(format!("Remove {}?", p.name));
                        for line in &p.removal {
                            ui.label(line);
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Remove it (backup first)").clicked() {
                                action = Some(world::remove_pack(&world_dir, &file).map(|_| format!("Removed {file}; a backup was made.")));
                                confirm = None;
                            }
                            if ui.button("Keep it").clicked() {
                                confirm = None;
                            }
                        });
                    });
                }
                None => confirm = None,
            }
        }
        state.confirm = confirm;

        ui.add_space(8.0);
        ui.strong("Add");
        if state.lib.is_empty() {
            ui.weak("The library is empty: put .mcsp files in the packs folder next to this program (old .mcwg files in worldgen-packs are listed too).");
        } else {
            ui.horizontal(|ui| {
                let current = state.lib.get(state.lib_pick).map_or(String::new(), |l| format!("{} {}", l.name, l.version));
                egui::ComboBox::from_id_salt("content-lib").width(260.0).selected_text(current).show_ui(ui, |ui| {
                    for (i, l) in state.lib.iter().enumerate() {
                        ui.selectable_value(&mut state.lib_pick, i, format!("{} {}  ({})", l.name, l.version, l.summary.describe()));
                    }
                });
                if ui.button("Add from library").clicked() {
                    if let Some(l) = state.lib.get(state.lib_pick) {
                        action = Some(std::fs::read(&l.path).map_err(|e| e.to_string()).and_then(|b| world::add_pack(&world_dir, &b)).map(|r| format!("{} {} ({}).", if r.replaced { "Updated" } else { "Added" }, r.name, r.summary.describe())));
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button("Add a pack file ...").clicked() {
                if let Some(path) = rfd::FileDialog::new().set_title("Pick a content pack").add_filter("Content pack", &["mcsp", "mcwg"]).pick_file() {
                    action = Some(std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| world::add_pack(&world_dir, &b)).map(|r| format!("{} {} ({}).", if r.replaced { "Updated" } else { "Added" }, r.name, r.summary.describe())));
                }
            }
            let tip = format!("Put the content folder back as it was before the last change ({} backup{} kept)", state.backups, if state.backups == 1 { "" } else { "s" });
            if ui.add_enabled(state.backups > 0, egui::Button::new("Restore previous")).on_hover_text(tip).clicked() {
                action = Some(world::restore_latest(&world_dir).map(|b| format!("Restored the backup {b}.")));
            }
        });
        if let Some(r) = action {
            say(state, r);
        }
        if let Some((ok, text)) = &state.message {
            let color = if *ok { crate_ok(ui) } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        if let Some(note) = &state.worldgen_note {
            ui.add_space(4.0);
            ui.label(note);
        }
        if let Some((line, fine)) = state.blend.clone() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if fine {
                    ui.weak(line);
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, line);
                }
                let tip = if running { "Stop the server first." } else { "Records the chunks that exist now as the old land the active world gen blends into. Use it when blending is off." };
                if ui.add_enabled(!running, egui::Button::new("Re-take blend frontier").small()).on_hover_text(tip).clicked() {
                    say(state, world::retake_frontier(&world_dir));
                }
            });
        }
        for w in &state.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, w);
        }
    });
}

fn crate_ok(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgb(130, 210, 90)
    } else {
        egui::Color32::from_rgb(40, 130, 40)
    }
}
