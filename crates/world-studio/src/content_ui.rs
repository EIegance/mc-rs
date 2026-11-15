//! The Pack page (ST-3): the content pack of this world. Export the draft (and, later, the entities, structures and loot of the other pages) as an
//! `.mcsp`; for an opened world folder add / order / remove its packs and **Apply** this one (a backup of the content folder first); for a connected
//! server **Publish** it (the server stores it, applies what is live-safe and offers it to the players who join). The format and the rules are
//! `mc-content`; this file is the page around it.

use std::path::{Path, PathBuf};

use egui::{self, RichText};
use serde_json::Value;

use crate::live::Live;

/// One pack of the world (or server), for the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub file: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub enabled: bool,
    pub active: bool,
    pub pending_restart: bool,
    pub size: u64,
    /// What removing it does (shown before).
    pub removal: Vec<String>,
}

/// What the page asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum PackAction {
    Export,
    /// Build the pack from the page and add it to the opened world (and take over its world gen).
    Apply,
    /// Add a pack file to the opened world.
    AddFile,
    Remove(String),
    Move(String, i32),
    Toggle(String, bool),
    Restore,
    /// Build the pack and publish it to the connected server.
    Publish,
    /// Publish a pack file to the connected server.
    PublishFile,
    RemoveLive(String),
}

pub struct PackPage {
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub include_worldgen: bool,
    pub include_preview: bool,
    /// The config name `name` was last copied from (a name the person typed is not overwritten).
    named_for: String,
    /// The world folder `rows` were read from, and the rows.
    rows_for: Option<PathBuf>,
    pub rows: Vec<Row>,
    pub warnings: Vec<String>,
    pub backups: usize,
    confirm_remove: Option<String>,
}

impl Default for PackPage {
    fn default() -> Self {
        Self {
            name: String::new(),
            author: String::new(),
            version: "1".into(),
            description: String::new(),
            include_worldgen: true,
            include_preview: true,
            named_for: String::new(),
            rows_for: None,
            rows: Vec::new(),
            warnings: Vec::new(),
            backups: 0,
            confirm_remove: None,
        }
    }
}

/// What the page needs to know each frame.
pub struct Env<'a> {
    pub cfg_name: &'a str,
    pub cfg_hash: &'a str,
    pub valid: bool,
    /// The opened world's folder.
    pub world: Option<&'a Path>,
    /// The game has the world open: it cannot be changed from here.
    pub read_only: bool,
    pub live: Option<&'a Live>,
}

/// The rows of a world's content folder.
pub fn world_rows(world: &Path) -> (Vec<Row>, Vec<String>, usize) {
    match mc_content::world::open(world) {
        Ok(Some(c)) => {
            let rows = c
                .packs
                .iter()
                .map(|p| Row {
                    file: p.file.clone(),
                    id: p.pack.manifest.id.clone(),
                    name: p.pack.manifest.name.clone(),
                    version: p.pack.manifest.version.clone(),
                    summary: p.pack.summary().describe(),
                    enabled: p.enabled,
                    active: p.active(),
                    pending_restart: p.pending_restart,
                    size: p.bytes.len() as u64,
                    removal: c.removal_notes(&p.file),
                })
                .collect();
            let backups = mc_content::world::backup_names(world).len();
            (rows, c.warnings.clone(), backups)
        }
        Ok(None) => (Vec::new(), Vec::new(), 0),
        Err(e) => (Vec::new(), vec![e], 0),
    }
}

/// The rows of a server's `content_info` answer.
pub fn live_rows(info: &Value) -> Vec<Row> {
    let s = |p: &Value, k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    info.get("packs")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| Row {
                    file: s(p, "file"),
                    id: s(p, "id"),
                    name: s(p, "name"),
                    version: s(p, "version"),
                    summary: s(p, "summary"),
                    enabled: p.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                    active: p.get("active").and_then(Value::as_bool).unwrap_or(true),
                    pending_restart: p.get("pending_restart").and_then(Value::as_bool).unwrap_or(false),
                    size: p.get("size").and_then(Value::as_u64).unwrap_or(0),
                    removal: Vec::new(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn size_text(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MiB", n as f64 / f64::from(1 << 20))
    } else {
        format!("{:.0} KiB", (n as f64 / 1024.0).max(1.0))
    }
}

impl PackPage {
    /// The texts as the manifest takes them.
    pub fn meta(&self) -> mc_content::Meta {
        mc_content::Meta {
            id: String::new(),
            name: self.name.trim().to_string(),
            author: self.author.trim().to_string(),
            description: self.description.trim().to_string(),
            version: self.version.trim().to_string(),
            needs: Vec::new(),
        }
    }

    /// Re-read the world's packs (after an action, or when another world opened).
    pub fn refresh(&mut self, world: Option<&Path>) {
        match world {
            Some(w) => {
                let (rows, warnings, backups) = world_rows(w);
                self.rows = rows;
                self.warnings = warnings;
                self.backups = backups;
                self.rows_for = Some(w.to_path_buf());
            }
            None => {
                self.rows.clear();
                self.warnings.clear();
                self.backups = 0;
                self.rows_for = None;
            }
        }
    }

    /// The page. Returns what the person clicked.
    pub fn show(&mut self, ui: &mut egui::Ui, env: &Env) -> Option<PackAction> {
        let mut out = None;
        if self.rows_for.as_deref() != env.world {
            self.refresh(env.world);
        }
        if self.name.trim().is_empty() || self.name == self.named_for {
            self.name = env.cfg_name.to_string();
            self.named_for = env.cfg_name.to_string();
        }
        let dark = ui.visuals().dark_mode;
        let p = crate::theme::palette(dark);
        crate::theme::heading(ui, "Pack");
        ui.label("A pack holds what you made: the world gen of the editor now, and later the entities, structures and loot of the other pages. Share it as a file, add it to a world, or publish it to a server.");
        ui.add_space(4.0);

        crate::theme::section(ui, p, "This pack");
        egui::Grid::new("pack-meta").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(300.0).char_limit(mc_content::pack::MAX_NAME)).on_hover_text("Also the pack's id (lower case letters, digits and underscores): content gets names like villages_plus:tower");
            ui.end_row();
            ui.label("Author");
            ui.add(egui::TextEdit::singleline(&mut self.author).desired_width(300.0).char_limit(mc_content::pack::MAX_AUTHOR));
            ui.end_row();
            ui.label("Version");
            ui.add(egui::TextEdit::singleline(&mut self.version).desired_width(120.0).char_limit(mc_content::pack::MAX_VERSION)).on_hover_text("Free text. A pack with the same name replaces the old one in a world, keeping its place and its ids");
            ui.end_row();
            ui.label("Description");
            ui.add(egui::TextEdit::multiline(&mut self.description).desired_width(300.0).desired_rows(2).char_limit(mc_content::pack::MAX_DESCRIPTION));
            ui.end_row();
        });
        ui.checkbox(&mut self.include_worldgen, format!("Include the world gen of the editor (config {})", env.cfg_hash)).on_hover_text("The pack's world gen part: the whole config and its custom biomes. Switch off for a pack of other content only");
        ui.checkbox(&mut self.include_preview, "Include a picture of the map").on_hover_text("The 2D map as it is now, shown to whoever looks at the pack");
        let can_build = !self.name.trim().is_empty() && (env.valid || !self.include_worldgen);
        if !env.valid && self.include_worldgen {
            ui.colored_label(ui.visuals().error_fg_color, "The config has problems: fix them first, or leave the world gen out of the pack.");
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can_build, egui::Button::new("Export ...")).on_hover_text("Write the pack as an .mcsp file (to share, or to put in the packs folder of the game)").clicked() {
                out = Some(PackAction::Export);
            }
            if env.world.is_some() {
                let tip = if env.read_only { "The game has this world open: close it first" } else { "Add this pack to the opened world and make its world gen the active config (a backup of the world's content folder is made first; \"Activate previous\" on the world gen undoes the config)" };
                if ui.add_enabled(can_build && !env.read_only, egui::Button::new("Apply to this world")).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                    out = Some(PackAction::Apply);
                }
            }
            if let Some(live) = env.live.filter(|l| l.status == crate::live::Status::Connected) {
                let tip = "Send this pack to the connected server: it stores it, applies the world gen at once for new chunks and offers it to players who join. What a client draws shows after the server restarts";
                if ui.add_enabled(can_build && live.pending == 0, egui::Button::new("Publish to server")).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                    out = Some(PackAction::Publish);
                }
            }
        });

        if let Some(world) = env.world {
            crate::theme::section(ui, p, "Packs in this world");
            ui.weak(format!("{}  (applied in this order, a later pack wins on the same id)", mc_content::world::folder(world).display()));
            self.list(ui, env.read_only, false, &mut out);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!env.read_only, egui::Button::new("Add a pack file ...")).on_hover_text("Add an .mcsp (or an old .mcwg) to this world; a backup is made first").clicked() {
                    out = Some(PackAction::AddFile);
                }
                let tip = format!("Put the content folder back as it was before the last change ({} backup{} kept)", self.backups, if self.backups == 1 { "" } else { "s" });
                if ui.add_enabled(!env.read_only && self.backups > 0, egui::Button::new("Restore previous")).on_hover_text(tip).clicked() {
                    out = Some(PackAction::Restore);
                }
            });
            for w in &self.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, w);
            }
        }

        if let Some(live) = env.live.filter(|l| l.status == crate::live::Status::Connected) {
            crate::theme::section(ui, p, "Packs on the server");
            let rows = live.content.as_ref().map(live_rows).unwrap_or_default();
            if rows.is_empty() {
                ui.weak("None yet.");
            }
            for r in &rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {}", r.name, r.version)).strong());
                    ui.weak(format!("{}  {}", r.summary, size_text(r.size)));
                    if r.pending_restart {
                        ui.colored_label(ui.visuals().warn_fg_color, "shows after a restart").on_hover_text("It changes something a client draws; players see it after the server restarts and they rejoin");
                    }
                    if ui.small_button("Remove").on_hover_text("Remove it from the server's world (a backup is made first; what the world built stays)").clicked() {
                        out = Some(PackAction::RemoveLive(r.file.clone()));
                    }
                });
            }
            if ui.add_enabled(live.pending == 0, egui::Button::new("Publish a pack file ...")).clicked() {
                out = Some(PackAction::PublishFile);
            }
        }
        if env.world.is_none() && env.live.is_none() {
            ui.add_space(6.0);
            ui.weak("Open a world folder (File > Open world) to add packs to it, or connect to a running server to publish.");
        }
        out
    }

    fn list(&mut self, ui: &mut egui::Ui, read_only: bool, _live: bool, out: &mut Option<PackAction>) {
        if self.rows.is_empty() {
            ui.weak("No packs. Apply this one, or add a file.");
            return;
        }
        let n = self.rows.len();
        let mut confirm = self.confirm_remove.clone();
        egui::Grid::new("pack-rows").num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
            for (i, r) in self.rows.iter().enumerate() {
                let label = RichText::new(format!("{} {}", r.name, r.version));
                ui.label(if r.active { label.strong() } else { label.weak() });
                let mut note = r.summary.clone();
                if !r.enabled {
                    note.push_str("  (off)");
                } else if !r.active {
                    note.push_str("  (needs another pack)");
                }
                ui.weak(format!("{note}  {}", size_text(r.size)));
                if r.pending_restart {
                    ui.colored_label(ui.visuals().warn_fg_color, "restart");
                } else {
                    ui.label("");
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!read_only && i > 0, egui::Button::new("Up").small()).clicked() {
                        *out = Some(PackAction::Move(r.file.clone(), -1));
                    }
                    if ui.add_enabled(!read_only && i + 1 < n, egui::Button::new("Down").small()).clicked() {
                        *out = Some(PackAction::Move(r.file.clone(), 1));
                    }
                    if ui.add_enabled(!read_only, egui::Button::new(if r.enabled { "Off" } else { "On" }).small()).on_hover_text("Keep the file but do not use it").clicked() {
                        *out = Some(PackAction::Toggle(r.file.clone(), !r.enabled));
                    }
                    if ui.add_enabled(!read_only, egui::Button::new("Remove").small()).clicked() {
                        confirm = Some(r.file.clone());
                    }
                });
                ui.end_row();
            }
        });
        if let Some(file) = confirm.clone() {
            if let Some(r) = self.rows.iter().find(|r| r.file == file) {
                ui.add_space(4.0);
                ui.group(|ui| {
                    ui.label(RichText::new(format!("Remove {}?", r.name)).strong());
                    for line in &r.removal {
                        ui.label(line);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Remove it (backup first)").clicked() {
                            *out = Some(PackAction::Remove(file.clone()));
                            confirm = None;
                        }
                        if ui.button("Keep it").clicked() {
                            confirm = None;
                        }
                    });
                });
            } else {
                confirm = None;
            }
        }
        self.confirm_remove = confirm;
    }
}

/// Every Studio action that writes into a world's content folder asks this first: a game or server that has the world open would later save its
/// own stale `lock.json` over the change, and the pack's world gen would be taken over at its next start.
pub fn ensure_closed(folder: &Path) -> Result<(), String> {
    match mc_core::worldgen_upgrade::world_in_use(folder, std::time::SystemTime::now()) {
        Some(why) => Err(format!("The world is open in a game or a server ({why}); close it first, then try again. Nothing was changed.")),
        None => Ok(()),
    }
}

/// Add a pack (bytes) to a CLOSED world and take over its world gen part: the pack goes into `content/packs/` (backup first, lock updated), and
/// when the world has a `worldgen/` folder the pack's config becomes a new active version (the same store path as the server's, so chunks made
/// later blend into the existing ones). The line for the status bar.
pub fn apply_pack_to_world(folder: &Path, bytes: &[u8]) -> Result<String, String> {
    ensure_closed(folder)?;
    let report = mc_content::world::add_pack(folder, bytes)?;
    let mut text = format!("{} {} ({}).", if report.replaced { "Updated" } else { "Added" }, report.name, report.summary.describe());
    let mut c = mc_content::world::open(folder)?.ok_or("the content folder vanished")?;
    if let Some(src) = c.worldgen_pending() {
        let (sha, pack) = (src.worldgen_key().unwrap_or_else(|| src.sha256.clone()), src.pack.clone());
        match mc_worldgen_config::WorldGenStore::open(folder).map_err(|e| e.to_string())? {
            None => text.push_str(" Its world gen is taken over when the world is opened next (single-player, or a server start): the game makes a backup of the world and turns custom world gen on for it at its own height first."),
            Some(store) => match mc_content::world::plan_worldgen(&pack, store.registry()).map_err(|e| e.to_string())? {
                None => {}
                Some(plan) => {
                    let applied = mc_core::worldgen_upgrade::apply_config(folder, &plan.config, false)?;
                    c.mark_worldgen_applied(Some(&sha));
                    text.push(' ');
                    text.push_str(&applied.summary());
                }
            },
        }
    }
    c.save()?;
    if let Some(b) = &report.backup {
        text.push_str(&format!(" Backup: {}", b.display()));
    }
    Ok(text)
}

/// The bytes of the page's pack: the draft's world gen (when included), the preview picture (when given) and the texts.
pub fn build_pack(page: &PackPage, cfg: &mc_worldgen_config::WorldgenConfig, preview: Option<Vec<u8>>, structures: std::collections::BTreeMap<String, Vec<u8>>) -> Result<mc_content::ContentPack, String> {
    let mut extra = structures;
    if let (true, Some(png)) = (page.include_preview, preview) {
        extra.insert(mc_content::pack::PREVIEW.to_string(), png);
    }
    mc_content::ContentPack::build(&page.meta(), &format!("World Studio {}", crate::VERSION), page.include_worldgen.then_some(cfg), extra).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_world_is_not_touched_by_a_content_action() {
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(&world).unwrap();
        mc_core::worldgen_upgrade::touch_session_lock(&world);
        let e = apply_pack_to_world(&world, b"not even a pack").unwrap_err();
        assert!(e.contains("close it first"), "{e}");
        assert!(ensure_closed(&world).is_err());
        assert!(!world.join("content").exists(), "nothing was written");
        // a world nobody has open passes (a lock an hour old is a leftover)
        let quiet = tmp.path().join("q");
        std::fs::create_dir_all(&quiet).unwrap();
        assert!(ensure_closed(&quiet).is_ok());
    }

    #[test]
    fn a_pack_applied_to_a_world_with_worldgen_takes_over_the_config_and_lists_in_the_rows() {
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(&world).unwrap();
        {
            use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
            let mut data = NbtCompound::new();
            data.put("LevelName", Nbt::String(mc_jvm::JString::from("w")));
            data.put("RandomSeed", Nbt::Long(5));
            data.put("version", Nbt::Int(19133));
            let mut root = NbtCompound::new();
            root.put("Data", Nbt::Compound(data));
            let bytes = nbt::write(&NamedCompound { name: mc_jvm::JString::new(), compound: root }).unwrap();
            std::fs::write(world.join("level.dat"), mc_core::compression::gzip_compress(&bytes)).unwrap();
        }
        mc_worldgen_config::WorldGenStore::create(&world, &mc_worldgen_config::WorldgenConfig::vanilla()).unwrap();
        let mut page = PackPage::default();
        let cfg = mc_worldgen_config::preset("rare-diamonds").unwrap();
        page.name = cfg.name.clone();
        let pack = build_pack(&page, &cfg, None, Default::default()).unwrap();
        let text = apply_pack_to_world(&world, &pack.to_bytes().unwrap()).unwrap();
        assert!(text.starts_with("Added") && text.contains("Version 1 is active"), "{text}");
        let store = mc_worldgen_config::WorldGenStore::open(&world).unwrap().unwrap();
        assert_eq!(store.active_stamp().config, cfg.content_hash());
        let (rows, warnings, backups) = world_rows(&world);
        assert_eq!((rows.len(), warnings.len(), backups), (1, 0, 0));
        assert!(rows[0].summary.contains("world gen") && rows[0].active);
        // applying it again changes nothing (the same pack, the same config)
        let again = apply_pack_to_world(&world, &pack.to_bytes().unwrap()).unwrap();
        assert!(again.starts_with("Updated"), "{again}");
        assert_eq!(mc_worldgen_config::WorldGenStore::open(&world).unwrap().unwrap().versions().len(), 2);
    }
}
