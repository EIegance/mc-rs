//! The "Worlds" (import world / player data) and "NBT viewer" tabs.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, Color32, RichText};
use mc_core::nbt::{Nbt, NbtCompound, TYPE_NAMES};

use crate::game::{Build, Layout, Side};
use crate::worlds::{self, Destination, Inspected, WorldFiles, WorldInfo};

const WARN: Color32 = Color32::from_rgb(230, 180, 60);
const ERR: Color32 = Color32::LIGHT_RED;
const OK: Color32 = Color32::from_rgb(110, 200, 110);

/// Run `f` on a worker thread; the result arrives on the returned channel and triggers a repaint.
fn background<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

// ------------------------------------------------------------------------------------------------ worlds

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Dest {
    /// The Rust port's single-player saves (`run/client-rust/saves`).
    #[default]
    RustPort,
    /// The selected build's single-player saves.
    SinglePlayer,
    /// The selected Java build's local server.
    Server,
}

/// What the Worlds tab asks the app to do.
pub enum WorldsAction {
    /// Start the Rust port on this save folder (in its saves).
    OpenInRust(String),
}

#[derive(Default)]
pub struct WorldsTab {
    loading: Option<Receiver<Result<(WorldFiles, WorldInfo), String>>>,
    current: Option<(WorldFiles, WorldInfo)>,
    dest: Dest,
    message: Option<Result<String, String>>,
    player_target: Option<PathBuf>,
    /// The folder name of the last world imported into the Rust port's saves (offered as "Open in Rust port").
    rust_folder: Option<String>,
}

impl WorldsTab {
    pub fn show(&mut self, ui: &mut egui::Ui, layout: &Layout, build: Build, username: &str) -> Option<WorldsAction> {
        let ctx = ui.ctx().clone();
        let mut action = None;
        if let Some(rx) = &self.loading {
            if let Ok(result) = rx.try_recv() {
                self.loading = None;
                match result {
                    Ok(w) => self.current = Some(w),
                    Err(e) => self.message = Some(Err(e)),
                }
            }
        }
        if build == Build::Rust && self.dest == Dest::Server {
            self.dest = Dest::RustPort;
        }

        ui.heading("Import a world");
        ui.label(
            "Worlds are inspected with the verified 1.6.4 NBT and region code, then copied byte-for-byte. \
             The source is never modified.",
        );
        ui.horizontal(|ui| {
            let busy = self.loading.is_some();
            if ui.add_enabled(!busy, egui::Button::new("Choose world folder…")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title("Select the world folder (contains level.dat)").pick_folder() {
                    self.start_loading(&ctx, move || WorldFiles::from_dir(&dir));
                }
            }
            if ui.add_enabled(!busy, egui::Button::new("Choose world .zip…")).clicked() {
                if let Some(zip) = rfd::FileDialog::new().add_filter("Zip archive", &["zip"]).pick_file() {
                    self.start_loading(&ctx, move || WorldFiles::from_zip(&zip));
                }
            }
            if busy {
                ui.spinner();
                ui.label("Reading and checking every chunk…");
            }
        });

        if let Some((files, info)) = &self.current {
            ui.separator();
            show_report(ui, files, info);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Import into:");
                ui.radio_value(&mut self.dest, Dest::RustPort, "Rust port saves");
                ui.radio_value(&mut self.dest, Dest::SinglePlayer, format!("single-player saves ({})", build.label()));
                ui.add_enabled_ui(build != Build::Rust, |ui| {
                    ui.radio_value(&mut self.dest, Dest::Server, format!("local server ({})", build.label()));
                });
            });
            let can_import = info.errors.is_empty();
            let button = ui.add_enabled(can_import, egui::Button::new("Import world"));
            if !info.errors.is_empty() {
                ui.colored_label(ERR, "This world cannot be used by 1.6.4 (see errors above).");
            }
            if button.clicked() {
                let dest = match self.dest {
                    Dest::RustPort => Destination::ClientSaves(layout.game_dir(Build::Rust, Side::Client)),
                    Dest::SinglePlayer => Destination::ClientSaves(layout.game_dir(build, Side::Client)),
                    Dest::Server => Destination::Server(layout.game_dir(build, Side::Server)),
                };
                let into_rust = dest_is_rust_saves(self.dest, build);
                self.message = Some(worlds::import(files, &dest).map(|p| {
                    self.player_target = Some(p.clone());
                    if into_rust {
                        self.rust_folder = p.file_name().map(|s| s.to_string_lossy().into_owned());
                    }
                    format!("Imported to {}", p.display())
                }));
            }
            if let Some(folder) = &self.rust_folder {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(format!("Open \"{folder}\" in the Rust port"))).clicked() {
                        action = Some(WorldsAction::OpenInRust(format!("play:{folder}")));
                    }
                    ui.weak("The Rust port reads the save from its own saves folder; the imported copy is what it changes.");
                });
            }
        }

        ui.separator();
        ui.heading("Import player data");
        ui.label("Copies a player .dat file into a world as players/<username>.dat (1.6.4 identifies players by name).");
        let targets = existing_worlds(layout, build);
        ui.horizontal(|ui| {
            ui.label("World:");
            let selected = self.player_target.as_ref().map_or("choose…".to_string(), |p| short(p));
            egui::ComboBox::from_id_salt("player_target").selected_text(selected).show_ui(ui, |ui| {
                for t in &targets {
                    ui.selectable_value(&mut self.player_target, Some(t.clone()), short(t));
                }
            });
            let enabled = self.player_target.is_some() && !username.is_empty();
            if ui.add_enabled(enabled, egui::Button::new(format!("Choose .dat for \"{username}\"…"))).clicked() {
                if let Some(file) = rfd::FileDialog::new().add_filter("Player data", &["dat"]).pick_file() {
                    let result = std::fs::read(&file)
                        .map_err(|e| e.to_string())
                        .and_then(|b| worlds::import_player(&b, self.player_target.as_ref().unwrap(), username));
                    self.message = Some(result.map(|p| format!("Player data written to {}", p.display())));
                }
            }
        });
        ui.weak("The username is the selected profile's name (Profiles tab).");

        if let Some(m) = &self.message {
            ui.separator();
            match m {
                Ok(s) => ui.colored_label(OK, s),
                Err(e) => ui.colored_label(ERR, e),
            };
        }
        action
    }

    fn start_loading(&mut self, ctx: &egui::Context, load: impl FnOnce() -> Result<WorldFiles, String> + Send + 'static) {
        self.current = None;
        self.message = None;
        self.rust_folder = None;
        self.loading = Some(background(ctx, move || {
            let files = load()?;
            let info = files.inspect();
            Ok((files, info))
        }));
    }
}

/// Whether an import destination is the Rust port's saves (directly, or the selected build being the Rust port).
fn dest_is_rust_saves(dest: Dest, build: Build) -> bool {
    dest == Dest::RustPort || (dest == Dest::SinglePlayer && build == Build::Rust)
}

fn short(p: &Path) -> String {
    let parts: Vec<String> = p.iter().rev().take(3).map(|s| s.to_string_lossy().into_owned()).collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// World folders (holding level.dat) in the selected build's single-player saves and server directory.
fn existing_worlds(layout: &Layout, build: Build) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let rust_saves = layout.game_dir(Build::Rust, Side::Client).join("saves");
    for dir in [layout.game_dir(build, Side::Client).join("saves"), layout.game_dir(build, Side::Server), rust_saves] {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                if e.path().join("level.dat").is_file() {
                    out.push(e.path());
                }
            }
        }
    }
    out.sort();
    out
}

fn show_report(ui: &mut egui::Ui, files: &WorldFiles, info: &WorldInfo) {
    egui::Grid::new("report").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        let row = |ui: &mut egui::Ui, k: &str, v: String| {
            ui.label(k);
            ui.label(v);
            ui.end_row();
        };
        row(ui, "Name", info.level_name());
        row(ui, "Folder", info.folder.clone());
        if let Some(l) = &info.level {
            row(ui, "Level data", format!("from {}", info.level_source));
            row(ui, "Seed", l.seed.to_string());
            row(ui, "Mode", format!("{}{}", l.game_mode_name(), if l.hardcore { " (hardcore)" } else { "" }));
            let generator = l.generator_name.as_ref().map_or_else(|| "default".to_string(), |g| g.to_string_lossy());
            row(ui, "Generator", generator);
            let anvil = if l.version == worlds::ANVIL_VERSION { " (Anvil, 1.6.4)" } else { "" };
            row(ui, "Format", format!("{}{anvil}", l.version));
            row(ui, "Spawn", format!("{}, {}, {}", l.spawn.0, l.spawn.1, l.spawn.2));
        }
        for d in &info.dimensions {
            let mut s = format!("{} region file(s), {} chunks", d.region_files, d.chunks);
            if d.regenerated_chunks > 0 {
                s += &format!(", {} regenerated by 1.6.4", d.regenerated_chunks);
            }
            if d.misplaced_chunks > 0 {
                s += &format!(", {} at the wrong position", d.misplaced_chunks);
            }
            row(ui, &d.name, s);
        }
        row(ui, "Players", if info.players.is_empty() { "none".into() } else { info.players.join(", ") });
        row(ui, "Size", format!("{} files, {:.1} MB", files.files.len(), files.total_bytes() as f64 / 1e6));
    });
    for w in &info.warnings {
        ui.colored_label(WARN, format!("⚠ {w}"));
    }
    for e in &info.errors {
        ui.colored_label(ERR, format!("✖ {e}"));
    }
    let rust = info.rust.lines();
    if !rust.is_empty() {
        ui.add_space(4.0);
        ui.strong("Rust port: what it can load");
        for l in rust {
            if l.contains("cannot") || l.contains("panics") || l.contains("dropped") {
                ui.colored_label(WARN, format!("• {l}"));
            } else {
                ui.label(format!("• {l}"));
            }
        }
    }
    if info.warnings.is_empty() && info.errors.is_empty() {
        ui.colored_label(OK, "✔ No problems found.");
    }
}

// ------------------------------------------------------------------------------------------------ NBT viewer

#[derive(Default)]
pub struct NbtTab {
    loading: Option<Receiver<Result<(PathBuf, Inspected), String>>>,
    current: Option<(PathBuf, Inspected)>,
    error: Option<String>,
}

/// Elements shown per list/array before truncating (the viewer stays responsive on huge chunks).
const MAX_ITEMS: usize = 300;

impl NbtTab {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(rx) = &self.loading {
            if let Ok(r) = rx.try_recv() {
                self.loading = None;
                match r {
                    Ok(v) => self.current = Some(v),
                    Err(e) => self.error = Some(e),
                }
            }
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(self.loading.is_none(), egui::Button::new("Open NBT / region file…")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("NBT and region files", &["dat", "dat_old", "nbt", "schematic", "mca", "mcr"])
                    .add_filter("All files", &["*"])
                    .pick_file()
                {
                    self.current = None;
                    self.error = None;
                    self.loading = Some(background(&ctx, move || worlds::open_for_viewing(&path).map(|i| (path, i))));
                }
            }
            if self.loading.is_some() {
                ui.spinner();
            }
            ui.weak("Read-only: files are never modified.");
        });
        if let Some(e) = &self.error {
            ui.colored_label(ERR, e);
        }
        let Some((path, inspected)) = &self.current else { return };
        ui.strong(path.display().to_string());
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| match inspected {
            Inspected::Nbt { compressed, name, root } => {
                ui.weak(if *compressed { "GZIP-compressed NBT" } else { "Uncompressed NBT" });
                compound(ui, &format!("\"{name}\""), root, "root", true);
            }
            Inspected::Region { chunks, warnings } => {
                for w in warnings {
                    ui.colored_label(WARN, format!("⚠ {w}"));
                }
                ui.weak(format!("{} chunk(s)", chunks.len()));
                for c in chunks {
                    let id = format!("chunk{}_{}", c.x, c.z);
                    match &c.result {
                        Ok(root) => compound(ui, &format!("Chunk ({}, {})", c.x, c.z), root, &id, false),
                        Err(e) => {
                            ui.colored_label(ERR, format!("Chunk ({}, {}): {e}", c.x, c.z));
                        }
                    }
                }
            }
        });
    }
}

fn compound(ui: &mut egui::Ui, label: &str, c: &NbtCompound, id: &str, open: bool) {
    egui::CollapsingHeader::new(RichText::new(format!("{label}  {{{} entries}}", c.len())))
        .id_salt(id)
        .default_open(open)
        .show(ui, |ui| {
            for (k, v) in c.iter() {
                tag(ui, &format!("\"{k}\""), v, &format!("{id}/{k}"));
            }
        });
}

fn tag(ui: &mut egui::Ui, name: &str, t: &Nbt, id: &str) {
    let type_name = TYPE_NAMES[t.type_id() as usize];
    match t {
        Nbt::Compound(c) => compound(ui, name, c, id, false),
        Nbt::List(l) => {
            egui::CollapsingHeader::new(format!(
                "{name}  [{} × {}]",
                l.elements.len(),
                TYPE_NAMES.get(l.elem_type() as usize).copied().unwrap_or("?")
            ))
            .id_salt(id)
            .show(ui, |ui| {
                for (i, e) in l.elements.iter().take(MAX_ITEMS).enumerate() {
                    tag(ui, &format!("[{i}]"), e, &format!("{id}/{i}"));
                }
                if l.elements.len() > MAX_ITEMS {
                    ui.weak(format!("… {} more", l.elements.len() - MAX_ITEMS));
                }
            });
        }
        Nbt::ByteArray(b) => {
            let preview: Vec<String> = b.iter().take(32).map(|v| (*v as i8).to_string()).collect();
            ui.label(format!("{name}: {type_name}[{}] {}{}", b.len(), preview.join(", "), if b.len() > 32 { ", …" } else { "" }));
        }
        Nbt::IntArray(v) => {
            let preview: Vec<String> = v.iter().take(32).map(|x| x.to_string()).collect();
            ui.label(format!("{name}: {type_name}[{}] {}{}", v.len(), preview.join(", "), if v.len() > 32 { ", …" } else { "" }));
        }
        Nbt::String(s) => {
            ui.label(format!("{name}: \"{s}\""));
        }
        Nbt::Byte(v) => {
            ui.label(format!("{name}: {v}b"));
        }
        Nbt::Short(v) => {
            ui.label(format!("{name}: {v}s"));
        }
        Nbt::Int(v) => {
            ui.label(format!("{name}: {v}"));
        }
        Nbt::Long(v) => {
            ui.label(format!("{name}: {v}L"));
        }
        Nbt::Float(v) => {
            ui.label(format!("{name}: {v}f"));
        }
        Nbt::Double(v) => {
            ui.label(format!("{name}: {v}d"));
        }
        Nbt::End => {
            ui.label(format!("{name}: END"));
        }
    }
}
