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
    /// Made by World Studio (its `created_by`): the pack this Studio updates when it has no id of its own yet.
    pub studio: bool,
}

/// What the page asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum PackAction {
    Export,
    /// Build the pack from the page and add it to the opened world (and take over its world gen).
    Apply,
    /// Build the pack from the page's content only (the world gen of the editor is left out) and publish it to the connected server: the Loot page's
    /// button.
    PublishContent,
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

/// The running apply: its answer channel, and the pages' fingerprints it saves when the answer is good.
type ApplyTask = (std::sync::mpsc::Receiver<Result<String, String>>, Option<crate::live::Gens>);

pub struct PackPage {
    pub name: String,
    /// The pack's id; empty = made from the name until a build fixes it. Stays when the name changes: a renamed config updates the pack.
    pub id: String,
    /// The world / server the id was last looked for in (see [`PackPage::adopt`]).
    adopt_key: String,
    /// What the texts were when the page was last saved (see [`PackPage::dirty`]).
    base_fp: u64,
    /// An apply to a world that runs on a worker thread (a backup of every pack and a world gen takeover take seconds): its answer, and whether
    /// a good answer means the pages are saved.
    task: Option<ApplyTask>,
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
        let mut p = Self {
            name: String::new(),
            id: String::new(),
            adopt_key: String::new(),
            base_fp: 0,
            task: None,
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
        };
        p.base_fp = p.fingerprint();
        p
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
                    studio: p.pack.manifest.created_by.starts_with("World Studio"),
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
                    studio: s(p, "created_by").starts_with("World Studio"),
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
            id: self.id.trim().to_string(),
            name: self.name.trim().to_string(),
            author: self.author.trim().to_string(),
            description: self.description.trim().to_string(),
            version: self.version.trim().to_string(),
            needs: Vec::new(),
        }
    }

    /// Run an apply to the world `folder` on a worker thread; [`poll_task`](Self::poll_task) brings the answer.
    /// `saves`: the pages' fingerprints at this moment when a good answer saves the pages (what is edited while the worker runs stays modified).
    pub fn start_apply(&mut self, folder: PathBuf, bytes: Vec<u8>, merge: Option<Vec<mc_content::pack::Section>>, saves: Option<crate::live::Gens>) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(apply_pack_to_world(&folder, &bytes, merge.as_deref()));
        });
        self.task = Some((rx, saves));
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// The answer of the apply that was running, once (and whether it saved the pages).
    pub fn poll_task(&mut self) -> Option<(Result<String, String>, Option<crate::live::Gens>)> {
        let (rx, saves) = self.task.as_ref()?;
        let saves = *saves;
        match rx.try_recv() {
            Ok(r) => {
                self.task = None;
                Some((r, saves))
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.task = None;
                Some((Err("the apply stopped without an answer".into()), saves))
            }
        }
    }

    /// The id the pack gets: the one fixed or typed, else the name's.
    pub fn effective_id(&self) -> String {
        if self.id.trim().is_empty() {
            mc_content::pack::slugify(&self.name)
        } else {
            self.id.trim().to_string()
        }
    }

    pub fn fingerprint(&self) -> u64 {
        self.fingerprint_as(&self.id)
    }

    /// The fingerprint the page will have once its id is `id` (a build fixes an empty id to the one it made the pack with).
    pub fn fingerprint_as(&self, id: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&self.name, &self.author, &self.version, &self.description, self.include_worldgen, self.include_preview, id).hash(&mut h);
        h.finish()
    }

    /// Saved as it was when `fp` was taken: edits made since stay modified.
    pub fn mark_saved_at(&mut self, fp: u64) {
        self.base_fp = fp;
    }

    /// For the tests of the callers: an apply that already has its answer.
    #[cfg(test)]
    pub fn fake_task(&mut self, answer: Result<String, String>, saves: Option<crate::live::Gens>) {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(answer).unwrap();
        self.task = Some((rx, saves));
    }

    /// The texts were changed since the page was last saved (exported, applied, published).
    pub fn dirty(&self) -> bool {
        self.fingerprint() != self.base_fp
    }

    pub fn mark_saved(&mut self) {
        self.base_fp = self.fingerprint();
    }

    /// The texts of the recovery draft (`name`, `id`, `author`, `version`, `description`, `include_worldgen`, `include_preview`): modified against a
    /// fresh page, as they were when the draft was written.
    pub fn restore_texts(&mut self, v: &serde_json::Value) {
        let text = |k: &str| v.get(k).and_then(serde_json::Value::as_str).map(str::to_string);
        let flag = |k: &str| v.get(k).and_then(serde_json::Value::as_bool);
        let fresh = PackPage::default().base_fp;
        self.name = text("name").unwrap_or_default();
        self.id = text("id").unwrap_or_default();
        self.author = text("author").unwrap_or_default();
        self.version = text("version").unwrap_or_else(|| "1".into());
        self.description = text("description").unwrap_or_default();
        self.include_worldgen = flag("include_worldgen").unwrap_or(true);
        self.include_preview = flag("include_preview").unwrap_or(true);
        self.base_fp = fresh;
    }

    /// The name follows the config's name until the person types another (done every frame, not only while the page is shown: the Loot page's
    /// publish builds from this page too).
    pub fn sync_name(&mut self, cfg_name: &str) {
        if self.name.trim().is_empty() || self.name == self.named_for {
            let clean = !self.dirty();
            self.name = cfg_name.to_string();
            self.named_for = cfg_name.to_string();
            if clean {
                self.mark_saved();
            }
        }
    }

    /// Read the world's packs when another world opened.
    pub fn ensure_rows(&mut self, world: Option<&Path>) {
        if self.rows_for.as_deref() != world {
            self.refresh(world);
        }
    }

    /// A pack with no id of its own yet takes the id of the pack World Studio made earlier in the opened world or on the connected server, when
    /// there is exactly one: the Studio then updates it, whatever the config is called today (Studio audit 1115: a renamed config added a second
    /// pack). Looks once per world / server.
    pub fn adopt(&mut self, live: Option<&Value>) {
        let key = format!("{:?}|{}", self.rows_for, live.is_some_and(|v| v.get("packs").is_some()));
        if key == self.adopt_key {
            return;
        }
        self.adopt_key = key;
        if !self.id.trim().is_empty() {
            return;
        }
        let on_server = live.map(live_rows).unwrap_or_default();
        let mut ids: Vec<String> = self.rows.iter().chain(on_server.iter()).filter(|r| r.studio).map(|r| r.id.clone()).collect();
        ids.sort();
        ids.dedup();
        if let [only] = ids.as_slice() {
            let clean = !self.dirty();
            self.id = only.clone();
            if clean {
                self.mark_saved();
            }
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
        self.ensure_rows(env.world);
        self.sync_name(env.cfg_name);
        let dark = ui.visuals().dark_mode;
        let p = crate::theme::palette(dark);
        crate::theme::heading(ui, "Pack");
        ui.label("A pack holds what you made: the world gen of the editor now, and later the entities, structures and loot of the other pages. Share it as a file, add it to a world, or publish it to a server.");
        ui.add_space(4.0);

        crate::theme::section(ui, p, "This pack");
        egui::Grid::new("pack-meta").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(300.0).char_limit(mc_content::pack::MAX_NAME)).on_hover_text("What the pack is called in lists. Its id (below) is made from it the first time");
            ui.end_row();
            ui.label("Pack id");
            ui.add(egui::TextEdit::singleline(&mut self.id).desired_width(300.0).char_limit(32).hint_text(mc_content::pack::slugify(&self.name))).on_hover_text("What the pack is known by: its content gets names like id:tower. It stays when you rename the config, so publishing again updates the same pack. Type the id of a pack in the world to update that one; empty = made from the name");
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
        let can_build = !self.name.trim().is_empty() && (env.valid || !self.include_worldgen) && self.task.is_none();
        if self.task.is_some() {
            ui.weak("Working on the world ...");
        }
        if !env.valid && self.include_worldgen {
            ui.colored_label(ui.visuals().error_fg_color, "The config has problems: fix them first, or leave the world gen out of the pack.");
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can_build, egui::Button::new("Export ...")).on_hover_text("Write the pack as an .mcsp file (to share, or to put in the packs folder of the game)").clicked() {
                out = Some(PackAction::Export);
            }
            if ui.button("Export parts ...").on_hover_text("Pick single pieces of this pack (a biome, a structure, a loot table ...) and write them with what they need into a .mcpart file").clicked() {
                crate::parts_ui::request(ui.ctx(), crate::parts_ui::Request::Export(Vec::new()));
            }
            if ui.add_enabled(!env.read_only, egui::Button::new("Import parts ...")).on_hover_text("Add the pieces of a .mcpart file to this pack").clicked() {
                crate::parts_ui::request(ui.ctx(), crate::parts_ui::Request::Import);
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
            // (a worker is writing this folder: nothing else may move, switch off or remove its packs meanwhile)
            self.list(ui, env.read_only || self.task.is_some(), false, &mut out);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!env.read_only && self.task.is_none(), egui::Button::new("Add a pack file ...")).on_hover_text("Add an .mcsp (or an old .mcwg) to this world; a backup is made first").clicked() {
                    out = Some(PackAction::AddFile);
                }
                let tip = format!("Put the content folder back as it was before the last change ({} backup{} kept)", self.backups, if self.backups == 1 { "" } else { "s" });
                if ui.add_enabled(!env.read_only && self.backups > 0 && self.task.is_none(), egui::Button::new("Restore previous")).on_hover_text(tip).clicked() {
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
pub fn apply_pack_to_world(folder: &Path, bytes: &[u8], merge: Option<&[mc_content::pack::Section]>) -> Result<String, String> {
    ensure_closed(folder)?;
    let report = match merge {
        Some(replace) => mc_content::world::add_pack_merging(folder, bytes, replace)?,
        None => mc_content::world::add_pack(folder, bytes)?,
    };
    let mut text = format!("{} {} ({}).", if report.replaced { "Updated" } else { "Added" }, report.name, report.summary.describe());
    // STUDIO-P13: when taking over the world gen fails, the pack goes back out (nothing half done stays installed)
    match take_over_worldgen(folder, &report, &mut text) {
        Ok(()) => {}
        Err(e) => {
            return Err(match mc_content::world::undo_add(folder, &report) {
                Ok(()) => format!("Nothing was changed: {e}"),
                Err(u) => format!("{e} (the pack could not be taken out again: {u}; the backup is in the content folder)"),
            })
        }
    }
    if let Some(b) = &report.backup {
        text.push_str(&format!(" Backup: {}", b.display()));
    }
    Ok(text)
}

/// The world gen half of [`apply_pack_to_world`], after the pack is in the folder.
fn take_over_worldgen(folder: &Path, _report: &mc_content::world::AddReport, text: &mut String) -> Result<(), String> {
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
    Ok(())
}

/// The pack of an opened world with this id, or why there is none (the pages' "load from this world" take one pack's entries only: the entries of
/// another pack would be copied into this one and made twice).
pub fn pack_in(c: &mc_content::WorldContent, id: &str) -> Result<(), String> {
    if c.active().any(|p| p.pack.manifest.id == id) {
        return Ok(());
    }
    let ids: Vec<String> = c.active().map(|p| format!("\"{}\"", p.pack.manifest.id)).collect();
    Err(if ids.is_empty() {
        "This world has no content packs.".into()
    } else {
        format!("This world has no pack with the id \"{id}\" (it has {}). Type one of those ids as the Pack id on the Pack page, then load.", ids.join(", "))
    })
}

/// What a page's pack entries are, as one number for "changed since saved": 0 for nothing, else a hash of the names and bytes (an error counts by
/// its text, so a page that cannot build is not "clean").
pub fn fingerprint(entries: Result<std::collections::BTreeMap<String, Vec<u8>>, String>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match entries {
        Ok(m) if m.is_empty() => return 0,
        Ok(m) => {
            for (k, v) in &m {
                k.hash(&mut h);
                v.hash(&mut h);
            }
        }
        Err(e) => e.hash(&mut h),
    }
    h.finish().max(1)
}

/// The bytes of the page's pack: the draft's world gen (when included), the preview picture (when given) and the texts.
///
/// `worldgen`: false leaves the world gen out whatever the page's checkbox says (the Loot page's publish must not make the editor's draft the
/// server's active world gen).
pub fn build_pack(page: &PackPage, cfg: &mc_worldgen_config::WorldgenConfig, preview: Option<Vec<u8>>, structures: std::collections::BTreeMap<String, Vec<u8>>, worldgen: bool) -> Result<mc_content::ContentPack, String> {
    let mut extra = structures;
    if let (true, Some(png)) = (page.include_preview, preview) {
        extra.insert(mc_content::pack::PREVIEW.to_string(), png);
    }
    mc_content::ContentPack::build(&page.meta(), &format!("World Studio {}", crate::VERSION), (page.include_worldgen && worldgen).then_some(cfg), extra).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio_row(id: &str, studio: bool) -> Row {
        Row { file: format!("10-{id}.mcsp"), id: id.into(), name: id.into(), version: "1".into(), summary: String::new(), enabled: true, active: true, pending_restart: false, size: 1, removal: Vec::new(), studio }
    }

    /// S1: the texts that come back from the recovery draft are modified work; a draft of a fresh page is not.
    #[test]
    fn restored_pack_texts_count_as_modified_unless_they_are_the_default() {
        let mut p = PackPage::default();
        p.restore_texts(&serde_json::json!({"name": "Mine", "id": "mine", "author": "me", "version": "2", "description": "d", "include_worldgen": false}));
        assert!(p.dirty() && p.name == "Mine" && !p.include_worldgen && p.include_preview);
        p.mark_saved();
        assert!(!p.dirty());
        let mut q = PackPage::default();
        q.restore_texts(&serde_json::json!({}));
        assert!(!q.dirty(), "nothing in the draft: nothing modified");
    }

    #[test]
    fn the_pack_id_stays_when_the_config_is_renamed_and_is_adopted_from_the_worlds_studio_pack() {
        let mut p = PackPage::default();
        p.sync_name("MinecraftU");
        assert_eq!(p.effective_id(), "minecraftu");
        assert!(!p.dirty(), "the name following the config is not an edit");
        // a build fixes the id (the app stores it); a renamed config then updates the same pack
        p.id = p.effective_id();
        p.mark_saved();
        p.sync_name("test");
        assert_eq!(p.name, "test");
        let pack = build_pack(&p, &mc_worldgen_config::WorldgenConfig::vanilla(), None, Default::default(), false).unwrap();
        assert_eq!(pack.manifest.id, "minecraftu");
        assert!(!pack.summary().worldgen, "the loot page's publish leaves the editor's world gen out");
        // a fresh Studio session: the world's one Studio pack gives its id; two of them (or none) do not
        let mut q = PackPage::default();
        q.sync_name("Another");
        q.rows = vec![studio_row("minecraftu", true), studio_row("hand_made", false)];
        q.adopt(None);
        assert_eq!(q.id, "minecraftu");
        let mut r = PackPage { rows: vec![studio_row("a", true), studio_row("b", true)], ..PackPage::default() };
        r.adopt(None);
        assert!(r.id.is_empty());
    }

    #[test]
    fn a_page_with_edits_is_not_a_clean_page() {
        assert_eq!(fingerprint(Ok(Default::default())), 0);
        let one = std::collections::BTreeMap::from([("loot/a.json".to_string(), b"{}".to_vec())]);
        let two = std::collections::BTreeMap::from([("loot/a.json".to_string(), b"{\"x\":1}".to_vec())]);
        assert_ne!(fingerprint(Ok(one.clone())), 0);
        assert_ne!(fingerprint(Ok(one.clone())), fingerprint(Ok(two)));
        assert_eq!(fingerprint(Ok(one.clone())), fingerprint(Ok(one)));
        assert_ne!(fingerprint(Err("bad".into())), 0);
    }

    #[test]
    fn an_open_world_is_not_touched_by_a_content_action() {
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(&world).unwrap();
        mc_core::worldgen_upgrade::touch_session_lock(&world);
        let e = apply_pack_to_world(&world, b"not even a pack", None).unwrap_err();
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
        let pack = build_pack(&page, &cfg, None, Default::default(), true).unwrap();
        let text = apply_pack_to_world(&world, &pack.to_bytes().unwrap(), None).unwrap();
        assert!(text.starts_with("Added") && text.contains("Version 1 is active"), "{text}");
        let store = mc_worldgen_config::WorldGenStore::open(&world).unwrap().unwrap();
        assert_eq!(store.active_stamp().config, cfg.content_hash());
        let (rows, warnings, backups) = world_rows(&world);
        assert_eq!((rows.len(), warnings.len(), backups), (1, 0, 0));
        assert!(rows[0].summary.contains("world gen") && rows[0].active);
        // applying it again changes nothing (the same pack, the same config)
        let again = apply_pack_to_world(&world, &pack.to_bytes().unwrap(), None).unwrap();
        assert!(again.starts_with("Updated"), "{again}");
        assert_eq!(mc_worldgen_config::WorldGenStore::open(&world).unwrap().unwrap().versions().len(), 2);
    }
}
