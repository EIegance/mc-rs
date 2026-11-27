//! The Structures page (ST-4): your own village houses and standalone structures from MCEdit `.schematic` files.
//!
//! Import a schematic, say where it goes (a house the village generator places along its roads with a weight and a maximum per village, or a
//! structure on its own grid / chance in chosen biomes) and see it: a turntable of the piece on this page, and the real thing placed in the
//! 3D preview (a village with the house forced in, or the structure at the middle of the area), made by the server's own placement code
//! (`mc_core::structure::custom`), so what the preview shows is what the server builds for that seed. The structures go into the pack
//! (`structures/<name>.json` + `.schematic`) when the Pack page exports, applies or publishes. A region of an opened world can be exported back
//! to a `.schematic`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui::{self, Color32};
use mc_content::structures::{self as st, Air, Kind, RarityMode, Rotation, Side, StructureDef, YMode};
use mc_core::schematic::Schematic;
use mc_core::schematic_sponge as sponge;
use mc_core::structure::custom::CustomStructures;

use crate::camera::CamMode;
use crate::region_pick::{self, RegionPick};
use crate::view3d::{self, CustomSpec, Force, View3d};

/// One structure of the pack being made.
pub struct Item {
    /// The file name (without extension) in the pack: `tall_house`.
    pub name: String,
    pub def: StructureDef,
    /// The schematic file as it goes into the pack (normalised gzip NBT).
    pub file: Vec<u8>,
    pub schem: Schematic,
}

/// A schematic that was read but uses blocks 1.6.4 does not have: waiting for "import anyway".
struct Pending {
    name: String,
    schem: Schematic,
    unknown: Vec<(u16, usize)>,
}

/// What the page needs of the app.
pub struct Env<'a> {
    /// The opened world: its folder, seed and generator (for the region export and "load from this world").
    pub world: Option<(&'a Path, i64, &'a str)>,
    pub read_only: bool,
    /// The id of the pack this Studio session builds (the pack page's): "load from this world" takes this pack's structures only.
    pub pack_id: &'a str,
}

/// A region capture in flight: its answer channel and the file it goes to (none = into the list).
type Capture = (std::sync::mpsc::Receiver<Result<Schematic, String>>, Option<PathBuf>);

pub struct StructuresPage {
    pub items: Vec<Item>,
    sel: Option<usize>,
    msg: Option<(bool, String)>,
    pending: Option<Pending>,
    turn: f32,
    spin: bool,
    /// The region export form: its corners are the coordinate fields and the box picked in the 3D view.
    export: RegionPick,
    /// The person asked to pick the box in the 3D view: the app switches the preview to it.
    want_3d: bool,
    /// Counts edits: the placed set is rebuilt when it changes.
    rev: u64,
    built: Option<(u64, Arc<CustomStructures>, Vec<String>)>,
    /// The faces of the turntable picture, for the selected item at a revision.
    faces: Option<(usize, u64, Vec<Face>)>,
    bio_text: String,
    bio_for: Option<usize>,
    pub bed: StructureBed,
    base_fp: u64,
    /// Loaded from the pack with the Pack page's id: a publish takes the page's structures as the whole of the pack's.
    pub from_pack: bool,
    /// Files of the world's pack that the page could not read (a structure of a newer format, a schematic that does not read): kept as they are and
    /// written back, so the section replace of an apply / publish does not delete them.
    kept: BTreeMap<String, Vec<u8>>,
    /// The pack id the placed set's keys carry (`<id>:<name>`, as the server names them: the decay and the grid are salted by the key).
    key_id: String,
    /// A region capture on a worker thread (up to thousands of chunks): the answer, and where the schematic goes.
    capture: Option<Capture>,
}

impl Default for StructuresPage {
    fn default() -> Self {
        StructuresPage {
            items: Vec::new(),
            sel: None,
            msg: None,
            pending: None,
            turn: 0.6,
            spin: true,
            export: RegionPick::default(),
            want_3d: false,
            rev: 0,
            built: None,
            faces: None,
            bio_text: String::new(),
            bio_for: None,
            bed: StructureBed::new(),
            base_fp: 0,
            from_pack: false,
            kept: BTreeMap::new(),
            key_id: String::new(),
            capture: None,
        }
    }
}

fn unique_name(items: &[Item], wanted: &str) -> String {
    let base = st::name_from(wanted);
    let taken = |n: &str| items.iter().any(|i| i.name == n);
    if !taken(&base) {
        return base;
    }
    (2..).map(|k| format!("{base}_{k}")).find(|n| !taken(n)).expect("a free name")
}

impl StructuresPage {
    /// The entries to add to the pack: `structures/<name>.json` and `.schematic` of every structure. `Err`: the first structure that is not valid.
    pub fn pack_entries(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut out = self.kept.clone();
        for i in &self.items {
            i.def.validate(Some((i.schem.width, i.schem.height, i.schem.length))).map_err(|e| format!("structure {}: {e}", i.name))?;
            out.extend(st::pack_entries(&i.name, &i.def, &i.file).map_err(|e| format!("structure {}: {e}", i.name))?);
        }
        Ok(out)
    }

    /// What the recovery draft keeps: as [`Self::pack_entries`], but a structure that is not valid is left out alone (not the whole page).
    pub fn draft_entries(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = self.kept.clone();
        for i in &self.items {
            if i.def.validate(Some((i.schem.width, i.schem.height, i.schem.length))).is_ok() {
                if let Ok(m) = st::pack_entries(&i.name, &i.def, &i.file) {
                    out.extend(m);
                }
            }
        }
        out
    }

    /// The structures as the server places them (and what is wrong with the ones left out). Rebuilt when something changed.
    pub fn placed_set(&mut self) -> (Arc<CustomStructures>, Vec<String>) {
        if self.built.as_ref().is_none_or(|b| b.0 != self.rev) {
            let id = if self.key_id.is_empty() { "studio" } else { self.key_id.as_str() };
            let key = |i: &Item| format!("{id}:{}", i.name);
            let keys: Vec<String> = self.items.iter().map(key).collect();
            let (cs, problems) = mc_core::structure::custom::build_from_files(self.items.iter().zip(&keys).map(|(i, k)| (k.as_str(), &i.def, i.file.as_slice())));
            self.built = Some((self.rev, Arc::new(cs), problems));
        }
        let b = self.built.as_ref().expect("built");
        (b.1.clone(), b.2.clone())
    }

    /// The structure the 3D tab shows placed: the selected one, with the whole set around it.
    pub fn spec(&mut self) -> Option<CustomSpec> {
        let (set, _) = self.placed_set();
        if set.is_empty() {
            return None;
        }
        let sel = self.sel.and_then(|i| self.items.get(i))?;
        let key = format!("{}:{}", if self.key_id.is_empty() { "studio" } else { self.key_id.as_str() }, sel.name);
        let village = sel.def.kind == Kind::Village;
        Some(CustomSpec { set, key: Some(key), village })
    }

    /// The region export box for the 3D view to show and set (only while the export form is open).
    pub fn pick_mut(&mut self) -> Option<&mut RegionPick> {
        self.export.open.then_some(&mut self.export)
    }

    /// Whether the page asked for the 3D view (once).
    pub fn take_want_3d(&mut self) -> bool {
        std::mem::take(&mut self.want_3d)
    }

    /// The id of the pack the structures go into: the placed set is keyed by it, as the server keys them.
    pub fn set_pack_id(&mut self, id: &str) {
        if self.key_id != id {
            self.key_id = id.to_string();
            self.rev += 1;
            self.built = None;
        }
    }

    fn touch(&mut self) {
        self.rev += 1;
        self.faces = None;
    }

    /// What the page would write into a pack, as one number (0: nothing).
    pub fn fingerprint(&self) -> u64 {
        crate::content_ui::fingerprint(self.pack_entries())
    }

    /// Edits since the page was last saved or loaded from a pack.
    pub fn dirty(&self) -> bool {
        self.fingerprint() != self.base_fp
    }

    pub fn mark_saved(&mut self) {
        self.base_fp = self.fingerprint();
    }

    /// Saved as it was when `fp` ([`Self::fingerprint`]) was taken: edits made since stay modified.
    pub fn mark_saved_at(&mut self, fp: u64) {
        self.base_fp = fp;
    }

    /// A page restored from the recovery draft: what it holds is not in any file, so it stays modified (a page with nothing on it stays clean).
    pub fn mark_unsaved(&mut self) {
        let fp = self.fingerprint();
        if fp != 0 {
            self.base_fp = fp.wrapping_add(1);
        }
    }

    /// Add the structures of the world's pack `pack_id` (the ones the page does not have yet).
    pub fn load_from_world(&mut self, folder: &Path, pack_id: &str) -> Result<String, String> {
        let Some(c) = mc_content::world::open(folder)? else { return Err("This world has no content packs.".into()) };
        crate::content_ui::pack_in(&c, pack_id)?;
        let clean = !self.dirty();
        let (list, problems) = st::from_content(&c);
        let prefix = format!("{pack_id}:");
        let mut added = 0;
        for (_, e) in list.into_iter().filter(|(k, _)| k.starts_with(&prefix)) {
            let Ok(schem) = Schematic::read(&e.schematic) else { continue };
            let name = unique_name(&self.items, &e.name);
            self.items.push(Item { name, def: e.def, file: e.schematic, schem });
            added += 1;
        }
        let mut unread = 0;
        for lp in c.active().filter(|p| p.pack.manifest.id == pack_id) {
            unread += self.keep_unread(&lp.pack.entries);
        }
        self.touch();
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
        self.from_pack = true;
        if clean {
            self.mark_saved();
        }
        let kept_note = if unread == 0 { String::new() } else { format!(" {unread} structure{} could not be read and stay in the pack as {} {}.", if unread == 1 { "" } else { "s" }, if unread == 1 { "it" } else { "they" }, if unread == 1 { "is" } else { "are" }) };
        Ok(format!("Loaded {added} structure{} from the world's pack.{kept_note}{}", if added == 1 { "" } else { "s" }, if problems.is_empty() { String::new() } else { format!(" ({} problem{} - see the server log)", problems.len(), if problems.len() == 1 { "" } else { "s" }) }))
    }

    /// Keeps the files of the structures of a loaded pack that the page holds no item for (the definition or the schematic did not read): an export
    /// writes them back unchanged. How many structures are new.
    fn keep_unread(&mut self, entries: &BTreeMap<String, Vec<u8>>) -> usize {
        let mut names = std::collections::BTreeSet::new();
        for (path, data) in entries {
            let Some(rest) = path.strip_prefix("structures/") else { continue };
            let Some(name) = rest.strip_suffix(".json").or_else(|| rest.strip_suffix(".schematic")) else { continue };
            if !self.items.iter().any(|i| i.name == name) && self.kept.insert(path.clone(), data.clone()).is_none() {
                names.insert(name.to_string());
            }
        }
        names.len()
    }

    /// Parts import (`.mcpart`): add structures that were checked and renamed by the import plan. The problems of the ones that could not be added.
    pub fn add_imported(&mut self, list: Vec<(String, StructureDef, Vec<u8>)>) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, def, file) in list {
            match Schematic::read(&file) {
                Ok(schem) => self.items.push(Item { name, def, file, schem }),
                Err(e) => problems.push(format!("the structure {name} has no readable schematic: {e}")),
            }
        }
        self.touch();
        if self.sel.is_none() && !self.items.is_empty() {
            self.sel = Some(0);
        }
        problems
    }

    /// Takes back what [`Self::add_imported`] added.
    pub fn remove_imported(&mut self, added: &[(String, StructureDef, Vec<u8>)]) {
        self.items.retain(|i| !added.iter().any(|(n, d, f)| *n == i.name && *d == i.def && *f == i.file));
        self.sel = self.sel.filter(|i| *i < self.items.len()).or(if self.items.is_empty() { None } else { Some(0) });
        self.touch();
    }

    /// Read a schematic file and add it (or, with blocks 1.6.4 does not have, ask).
    fn import(&mut self, path: &Path) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext == "litematic" || ext == "nbt" {
            self.msg = Some((false, format!("A .{ext} file is not supported yet: export it from your editor as an MCEdit .schematic or a Sponge .schem (WorldEdit: //schem save, or MCEdit / Amulet export).")));
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) if b.len() <= 4 << 20 => b,
            Ok(b) => {
                self.msg = Some((false, format!("{} is {} bytes; a structure file may be at most 4 MiB.", path.display(), b.len())));
                return;
            }
            Err(e) => {
                self.msg = Some((false, format!("{}: {e}", path.display())));
                return;
            }
        };
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("structure").to_string();
        if ext == "schem" {
            self.import_sponge(path, &name, &bytes);
            return;
        }
        let schem = match Schematic::read(&bytes) {
            Ok(s) => s,
            Err(e) => {
                self.msg = Some((false, format!("{}: {e}", path.display())));
                return;
            }
        };
        let unknown: Vec<(u16, usize)> = schem.unknown_ids().into_iter().collect();
        if unknown.is_empty() {
            self.add(&name, schem);
        } else {
            self.pending = Some(Pending { name, schem, unknown });
        }
    }

    /// A Sponge `.schem`, converted to 1.6.4 blocks now (the pack keeps the `.schematic`). Block states with no 1.6.4 block are air, and
    /// the note says how many of each.
    fn import_sponge(&mut self, path: &Path, name: &str, bytes: &[u8]) {
        let imp = match sponge::read(bytes) {
            Ok(i) => i,
            Err(e) => {
                self.msg = Some((false, format!("{}: {e}", path.display())));
                return;
            }
        };
        let total: usize = imp.unknown.values().sum();
        let listed: Vec<String> = imp.unknown.iter().take(8).map(|(state, n)| format!("{state} x{n}")).collect();
        let more = imp.unknown.len().saturating_sub(listed.len());
        self.add(name, imp.schematic);
        if total > 0 {
            let warn = format!(
                " Warning: {total} block{} with no 1.6.4 block made air: {}{}.",
                if total == 1 { "" } else { "s" },
                listed.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            );
            if let Some((_, m)) = self.msg.as_mut() {
                m.push_str(&warn);
            }
        }
    }

    pub(crate) fn add(&mut self, name: &str, schem: Schematic) {
        let mut def = StructureDef { title: name.to_string(), ..StructureDef::default() };
        // a big schematic is a structure, a house-sized one a village piece
        if schem.width > st::MAX_VILLAGE_SIDE || schem.length > st::MAX_VILLAGE_SIDE || schem.height > st::MAX_VILLAGE_HEIGHT {
            def.kind = Kind::Standalone;
        }
        let file = schem.write();
        let n = unique_name(&self.items, name);
        let note = match def.validate(Some((schem.width, schem.height, schem.length))) {
            Ok(()) => format!("Imported {n}: {} x {} x {} blocks, {} not air.", schem.width, schem.height, schem.length, schem.non_air()),
            Err(e) => format!("Imported {n}, but it needs a change: {e}"),
        };
        self.items.push(Item { name: n, def, file, schem });
        self.sel = Some(self.items.len() - 1);
        self.msg = Some((true, note));
        self.touch();
    }

    /// The page. Returns true when the person asked to see the selected structure placed in the 3D preview.
    pub fn show(&mut self, ui: &mut egui::Ui, env: &Env) -> bool {
        let mut want_preview = false;
        crate::theme::heading(ui, "Structures");
        ui.label("Your own village houses and structures, made of 1.6.4 blocks, from MCEdit .schematic files. They go into the pack when the Pack page exports, applies or publishes.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!env.read_only, egui::Button::new("Import a schematic...")).on_hover_text("Pick an MCEdit .schematic or a Sponge .schem file (WorldEdit, MCEdit, Amulet). Block ids above 173 are refused (or turned into air if you say so); Sponge block states with no 1.6.4 block become air, with a warning").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("Import a schematic").add_filter("Schematic (MCEdit, Sponge)", &["schematic", "schem"]).pick_file() {
                    self.import(&p);
                }
            }
            if let Some((folder, _, _)) = env.world {
                if ui.button("Load from this world's packs").on_hover_text("Add the structures of the world's pack with this pack's id (the Pack page), to change them").clicked() {
                    self.msg = Some(match self.load_from_world(folder, env.pack_id) {
                        Ok(t) => (true, t),
                        Err(e) => (false, e),
                    });
                }
            }
            if ui.button(if self.export.open { "Hide the region export" } else { "Export a region of the world..." }).on_hover_text("Save a box of the opened world as a .schematic, to edit in MCEdit or to add here").clicked() {
                self.export.open = !self.export.open;
                if !self.export.open {
                    self.export.picking = false;
                }
            }
        });
        if let Some((ok, text)) = &self.msg {
            let color = if *ok { ui.visuals().text_color() } else { ui.visuals().error_fg_color };
            ui.colored_label(color, text);
        }
        self.pending_box(ui);
        if self.export.open {
            self.export_box(ui, env);
        }
        ui.separator();
        if self.items.is_empty() {
            ui.weak("No structure yet. Import a schematic to add a house to the villages, or a structure of your own.");
            return false;
        }
        // the list
        for (i, it) in self.items.iter().enumerate() {
            let kind = if it.def.kind == Kind::Village { "village house" } else { "standalone" };
            let text = format!("{}   ({kind}, {} x {} x {})", it.name, it.schem.width, it.schem.height, it.schem.length);
            if ui.selectable_label(self.sel == Some(i), text).clicked() {
                self.sel = Some(i);
            }
        }
        let (_, problems) = self.placed_set();
        for p in &problems {
            ui.colored_label(ui.visuals().error_fg_color, p);
        }
        let Some(sel) = self.sel.filter(|&i| i < self.items.len()) else {
            self.sel = None;
            return false;
        };
        ui.separator();
        let mut changed = false;
        let mut remove = false;
        {
            let it = &mut self.items[sel];
            if self.bio_for != Some(sel) {
                self.bio_for = Some(sel);
                self.bio_text = extra_biome_text(&it.def.standalone.biomes);
            }
            crate::theme::heading(ui, &it.name);
            changed |= edit_item(ui, it, &mut self.bio_text, env.read_only);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Show it placed in the 3D preview").on_hover_text("Switch the preview to the Structures tab: a village with this house forced in, or this structure at the middle of the area, generated by the server's own code").clicked() {
                    want_preview = true;
                }
                if ui.button("Save the schematic as...").on_hover_text("Write the schematic file (as imported)").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title("Save the schematic").add_filter("MCEdit schematic", &["schematic"]).set_file_name(format!("{}.schematic", it.name)).save_file() {
                        self.msg = Some(match std::fs::write(&p, &it.file) {
                            Ok(()) => (true, format!("Saved {}.", p.display())),
                            Err(e) => (false, format!("{}: {e}", p.display())),
                        });
                    }
                }
                crate::parts_ui::export_button(ui, crate::parts::Kind::Structure, &it.name);
                if ui.add_enabled(!env.read_only, egui::Button::new("Remove")).on_hover_text("Take it out of the pack being made (worlds that already built it keep what they built)").clicked() {
                    remove = true;
                }
            });
        }
        if changed {
            self.touch();
        }
        if remove {
            self.items.remove(sel);
            self.sel = if self.items.is_empty() { None } else { Some(sel.min(self.items.len() - 1)) };
            self.touch();
            return want_preview;
        }
        self.turntable(ui, sel);
        want_preview
    }

    fn pending_box(&mut self, ui: &mut egui::Ui) {
        let Some(p) = &self.pending else { return };
        let (name, unknown) = (p.name.clone(), p.unknown.clone());
        let list: Vec<String> = unknown.iter().take(12).map(|(id, n)| format!("{id} (x{n})")).collect();
        let mut choice = None;
        ui.group(|ui| {
            ui.colored_label(ui.visuals().error_fg_color, format!("{name} uses blocks that 1.6.4 does not have: ids {}{}.", list.join(", "), if unknown.len() > 12 { ", ..." } else { "" }));
            ui.label("They can become air, which leaves holes where they were.");
            ui.horizontal(|ui| {
                if ui.button("Import, those blocks become air").clicked() {
                    choice = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(false);
                }
            });
        });
        match choice {
            Some(true) => {
                let Pending { name, mut schem, .. } = self.pending.take().expect("pending");
                let n = schem.clear_unknown();
                self.add(&name, schem);
                if let Some((true, t)) = &mut self.msg {
                    t.push_str(&format!(" {n} unknown block{} became air.", if n == 1 { "" } else { "s" }));
                }
            }
            Some(false) => self.pending = None,
            None => {}
        }
    }

    /// Capture a box on a worker thread (the window stays alive while the chunks are generated); [`poll_capture`](Self::poll_capture) takes the answer.
    fn start_capture(&mut self, folder: &Path, seed: i64, generator: &str, a: (i32, i32, i32), b: (i32, i32, i32), to_file: Option<PathBuf>) {
        let (folder, generator) = (folder.to_path_buf(), generator.to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(capture_region(&folder, seed, &generator, a, b));
        });
        self.capture = Some((rx, to_file));
        self.msg = Some((true, "Reading the box from the world (unexplored chunks are generated first) ...".into()));
    }

    fn poll_capture(&mut self, ctx: &egui::Context) {
        let Some((rx, dest)) = self.capture.as_ref() else { return };
        let answer = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the export stopped without an answer".into()),
        };
        let dest = dest.clone();
        self.capture = None;
        match (answer, dest) {
            (Ok(s), Some(p)) => {
                self.msg = Some(match std::fs::write(&p, s.write()) {
                    Ok(()) => (true, format!("Exported {} x {} x {} blocks to {}.", s.width, s.height, s.length, p.display())),
                    Err(e) => (false, format!("{}: {e}", p.display())),
                });
            }
            (Ok(s), None) => self.add("region", s),
            (Err(e), _) => self.msg = Some((false, e)),
        }
    }

    fn export_box(&mut self, ui: &mut egui::Ui, env: &Env) {
        self.poll_capture(ui.ctx());
        let busy = self.capture.is_some();
        // the box may reach as far down and up as the opened world does (a deep & tall world), not only 0..255
        let (lo, hi) = env.world.and_then(|(f, _, _)| mc_worldgen_config::WorldBounds::load(f).ok()).map_or((0, 255), |b| (b.min_y, b.max_y - 1));
        ui.group(|ui| {
            ui.label("Export a box of the opened world as a .schematic (both corners are included).");
            let drag = |ui: &mut egui::Ui, label: &str, v: &mut (i32, i32, i32)| -> bool {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let mut c = ui.add(egui::DragValue::new(&mut v.0).prefix("x ").speed(1.0)).changed();
                    c |= ui.add(egui::DragValue::new(&mut v.1).prefix("y ").range(lo..=hi).speed(1.0)).changed();
                    c |= ui.add(egui::DragValue::new(&mut v.2).prefix("z ").speed(1.0)).changed();
                    c
                })
                .inner
            };
            ui.horizontal_wrapped(|ui| {
                let on = self.export.picking;
                if ui.selectable_label(on, if on { "Picking in the 3D view" } else { "Pick in the 3D view" }).on_hover_text("Click a surface in the 3D view for the first corner and another for the opposite one; then drag a face handle or press the arrow keys to move the selected face. The fields below follow").clicked() {
                    self.export.picking = !on;
                    self.want_3d = !on;
                }
                if self.export.defined() && ui.button("Clear the box").on_hover_text("Forget the picked box (the numbers stay)").clicked() {
                    self.export.clear();
                }
            });
            if self.export.picking {
                ui.weak(match self.export.stage {
                    region_pick::Stage::First => "Click a surface in the 3D view: the first corner.",
                    region_pick::Stage::Second => "Click another surface: the opposite corner (the box follows the pointer).",
                    region_pick::Stage::Adjust => "Drag a coloured handle to move a face, or select one and press the arrow keys (Up / Right / PageUp add, Down / Left / PageDown remove; Shift = 8). Click a surface to start a new box, Esc to clear.",
                });
            }
            let moved = drag(ui, "First corner", &mut self.export.from) | drag(ui, "Opposite corner", &mut self.export.to);
            if moved {
                self.export.set_manual();
            }
            let (a, b) = (self.export.from, self.export.to);
            let size = ((a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1, (a.2 - b.2).abs() + 1);
            ui.weak(format!("{} x {} x {} blocks. Chunks the world has not explored are generated from its seed.", size.0, size.1, size.2));
            match env.world {
                None => {
                    ui.weak("Open a world folder to export from it.");
                }
                Some((folder, seed, generator)) => {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, egui::Button::new("Export to a file...")).clicked() {
                            if let Some(p) = rfd::FileDialog::new().set_title("Export the region").add_filter("MCEdit schematic", &["schematic"]).set_file_name("region.schematic").save_file() {
                                self.start_capture(folder, seed, generator, a, b, Some(p));
                            }
                        }
                        if ui.add_enabled(!env.read_only && !busy, egui::Button::new("Add it here as a structure")).on_hover_text("Capture the box straight into the list").clicked() {
                            self.start_capture(folder, seed, generator, a, b, None);
                        }
                    });
                }
            }
        });
    }

    fn turntable(&mut self, ui: &mut egui::Ui, sel: usize) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.spin, "Spin").on_hover_text("Turn the picture of the structure slowly. The front (entrance) faces you at the start");
            ui.add(egui::Slider::new(&mut self.turn, 0.0..=std::f32::consts::TAU).show_value(false)).on_hover_text("Turn the structure by hand");
            ui.weak("simplified blocks (stairs, doors and plants are cubes)");
        });
        if self.spin {
            self.turn = (self.turn + ui.ctx().input(|i| i.stable_dt) * 0.5) % std::f32::consts::TAU;
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        if self.faces.as_ref().is_none_or(|f| f.0 != sel || f.1 != self.rev) {
            let canonical = self.items[sel].schem.rotated(self.items[sel].def.entrance.turns_to_north());
            self.faces = Some((sel, self.rev, build_faces(&canonical)));
        }
        let faces = &self.faces.as_ref().expect("faces").2;
        let dims = {
            let s = &self.items[sel].schem;
            let e = self.items[sel].def.entrance.turns_to_north();
            if e % 2 == 1 { (s.length, s.height, s.width) } else { (s.width, s.height, s.length) }
        };
        draw_faces(ui, faces, dims, self.turn);
    }
}

/// The edit controls of one structure; true when anything changed.
fn edit_item(ui: &mut egui::Ui, it: &mut Item, bio_text: &mut String, read_only: bool) -> bool {
    let mut changed = false;
    ui.add_enabled_ui(!read_only, |ui| {
        let row = |ui: &mut egui::Ui, label: &str, tip: &str, add: &mut dyn FnMut(&mut egui::Ui) -> bool| -> bool {
            let mut c = false;
            ui.horizontal(|ui| {
                ui.label(label).on_hover_text(tip);
                c = add(ui);
            });
            c
        };
        changed |= row(ui, "Name", "The file name in the pack (lower case letters, digits, _ and -). The structure is called pack_id:name in the world", &mut |ui| {
            let mut n = it.name.clone();
            let r = ui.add(egui::TextEdit::singleline(&mut n).desired_width(200.0).char_limit(48));
            if r.lost_focus() && n != it.name && !n.is_empty() {
                it.name = st::name_from(&n);
                return true;
            }
            false
        });
        changed |= row(ui, "Title", "A name for lists; free text", &mut |ui| ui.add(egui::TextEdit::singleline(&mut it.def.title).desired_width(200.0).char_limit(64)).changed());
        changed |= row(ui, "Kind", "A village house is placed by the village generator along the roads; a standalone structure is placed on its own", &mut |ui| {
            let mut c = false;
            c |= ui.selectable_value(&mut it.def.kind, Kind::Village, "Village house").on_hover_text("Placed along the village roads with its entrance towards the road").changed();
            c |= ui.selectable_value(&mut it.def.kind, Kind::Standalone, "Standalone").on_hover_text("Placed on its own: a grid of regions like temples, or a chance per chunk").changed();
            c
        });
        changed |= row(ui, "Entrance", "The face of the schematic with the front door: a village road meets it, and a standalone structure is turned at random around it. North is the low z side of the file", &mut |ui| {
            let mut c = false;
            egui::ComboBox::from_id_salt("st-entrance").selected_text(it.def.entrance.label()).show_ui(ui, |ui| {
                for s in Side::ALL {
                    c |= ui.selectable_value(&mut it.def.entrance, s, s.label()).changed();
                }
            });
            c
        });
        changed |= row(ui, "Air in the schematic", "Clear: air blocks remove what is there (a house with an empty inside). Keep: air blocks leave the terrain (scenery with a ragged outline)", &mut |ui| {
            let mut c = false;
            c |= ui.selectable_value(&mut it.def.air, Air::Clear, "Clears").changed();
            c |= ui.selectable_value(&mut it.def.air, Air::Keep, "Keeps the terrain").changed();
            c
        });
        ui.collapsing("Terrain fit", |ui| {
            changed |= row(ui, "Foundation", "Fill the columns under the first layer with a block down to the ground (over air and water)", &mut |ui| {
                let mut c = ui.checkbox(&mut it.def.fit.foundation, "").changed();
                if it.def.fit.foundation {
                    c |= ui.add(egui::DragValue::new(&mut it.def.fit.foundation_block).range(1..=173).speed(0.2)).on_hover_text("Block id of the foundation: 4 cobblestone, 3 dirt, 1 stone, 98 stone bricks").changed();
                    ui.weak(crate::schema::block_name(it.def.fit.foundation_block as i64));
                }
                c
            });
            changed |= row(ui, "Clear above", "Remove trees and hills that stick up into the structure's footprint above it", &mut |ui| ui.checkbox(&mut it.def.fit.clear_above, "").changed());
            changed |= row(ui, "Sink", "How many layers of the schematic lie below the ground level (0: the first layer is the floor, on the ground)", &mut |ui| ui.add(egui::DragValue::new(&mut it.def.fit.sink).range(0..=64).suffix(" layers")).changed());
        });
        if it.def.kind == Kind::Village {
            ui.collapsing("Village", |ui| {
                changed |= row(ui, "Weight", "How likely this house is among the village's buildings. Vanilla: small house 4, church 20, library 20, farmer's house 3, butcher 15, farms 3, smithy 15, large house 8", &mut |ui| ui.add(egui::DragValue::new(&mut it.def.village.weight).range(1..=1000)).changed());
                changed |= row(ui, "Most per village", "A random number in this range is the most houses of this kind a village gets (vanilla houses: for example 2 to 4 small houses)", &mut |ui| {
                    let v = &mut it.def.village;
                    let mut c = ui.add(egui::DragValue::new(&mut v.max_min).range(0..=64).prefix("from ")).changed();
                    c |= ui.add(egui::DragValue::new(&mut v.max_max).range(0..=64).prefix("to ")).changed();
                    if v.max_max < v.max_min {
                        v.max_max = v.max_min;
                    }
                    c
                });
                changed |= row(ui, "Replaces", "Take the place of a vanilla house: its weight and maximum are used, the vanilla house is not built any more", &mut |ui| {
                    let mut c = false;
                    let shown = st::VANILLA_PIECES.iter().find(|p| p.0 == it.def.village.replaces).map_or("Nothing (an extra house)", |p| p.1);
                    egui::ComboBox::from_id_salt("st-replaces").selected_text(shown).show_ui(ui, |ui| {
                        c |= ui.selectable_value(&mut it.def.village.replaces, String::new(), "Nothing (an extra house)").changed();
                        for (key, label) in st::VANILLA_PIECES {
                            c |= ui.selectable_value(&mut it.def.village.replaces, key.to_string(), label).changed();
                        }
                    });
                    c
                });
                changed |= row(ui, "Villagers", "Villagers that live in it, and their profession (0 farmer, 1 librarian, 2 priest, 3 smith, 4 butcher)", &mut |ui| {
                    let mut c = ui.add(egui::DragValue::new(&mut it.def.village.villagers).range(0..=8)).changed();
                    c |= ui.add(egui::DragValue::new(&mut it.def.village.profession).range(0..=4).prefix("profession ")).changed();
                    c
                });
                changed |= row(ui, "Desert swap", "In a desert village logs and cobblestone become sandstone, planks smooth sandstone and stairs sandstone stairs, like the vanilla houses", &mut |ui| ui.checkbox(&mut it.def.village.desert_swap, "").changed());
                ui.weak(odds_text_village(&it.def));
            });
        } else {
            ui.collapsing("Where it is built", |ui| {
                let s = &mut it.def.standalone;
                changed |= row(ui, "Rarity", "A grid of regions (like temples: at most one per region) or a chance for every chunk", &mut |ui| {
                    let mut c = ui.selectable_value(&mut s.rarity, RarityMode::Grid, "Grid of regions").changed();
                    c |= ui.selectable_value(&mut s.rarity, RarityMode::Chance, "Chance per chunk").changed();
                    c
                });
                if s.rarity == RarityMode::Grid {
                    changed |= row(ui, "Region size", "One structure per region of this many chunks (vanilla temples: 32)", &mut |ui| ui.add(egui::DragValue::new(&mut s.spacing).range(2..=1000).suffix(" chunks")).changed());
                    changed |= row(ui, "Gap to the edge", "The structure's chunk is at least this far from the region's far edge (vanilla temples: 8). Must be less than the region size", &mut |ui| {
                        let c = ui.add(egui::DragValue::new(&mut s.separation).range(0..=999).suffix(" chunks")).changed();
                        if s.separation >= s.spacing {
                            s.separation = s.spacing - 1;
                        }
                        c
                    });
                }
                changed |= row(ui, if s.rarity == RarityMode::Grid { "Chance per region" } else { "Chance per chunk" }, "1 = every region has one (grid); for a chance per chunk, 0.002 is about one in 500 chunks", &mut |ui| {
                    ui.add(egui::DragValue::new(&mut s.chance).range(0.0..=1.0).speed(0.001).max_decimals(5)).changed()
                });
                changed |= row(ui, "Height", "On the ground, on the sea level (the foundation reaches the sea floor), or underground in a range of y", &mut |ui| {
                    let mut c = ui.selectable_value(&mut s.y_mode, YMode::Surface, "On the ground").changed();
                    c |= ui.selectable_value(&mut s.y_mode, YMode::SeaLevel, "On the sea").changed();
                    c |= ui.selectable_value(&mut s.y_mode, YMode::Underground, "Underground").changed();
                    c
                });
                if s.y_mode == YMode::Underground {
                    changed |= row(ui, "Underground range", "The structure's lowest layer is placed at a random y in this range (it stays inside it)", &mut |ui| {
                        let mut c = ui.add(egui::DragValue::new(&mut s.y_min).range(1..=250).prefix("from y ")).changed();
                        c |= ui.add(egui::DragValue::new(&mut s.y_max).range(1..=250).prefix("to y ")).changed();
                        if s.y_max < s.y_min {
                            s.y_max = s.y_min;
                        }
                        c
                    });
                }
                changed |= row(ui, "Rotation", "Random: any of the four turns (the entrance faces any way); fixed: as in the file", &mut |ui| {
                    let mut c = ui.selectable_value(&mut s.rotation, Rotation::Random, "Random").changed();
                    c |= ui.selectable_value(&mut s.rotation, Rotation::Fixed, "Fixed").changed();
                    c |= ui.checkbox(&mut s.mirror, "Mirror at random").on_hover_text("Also flip it left to right half of the time").changed();
                    c
                });
                ui.label("Biomes (none ticked = every biome)").on_hover_text("The biome at the middle of the structure's chunk must be one of these");
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in StructureDef::vanilla_biomes() {
                        let mut on = s.biomes.contains(id);
                        if ui.checkbox(&mut on, *name).changed() {
                            if on {
                                s.biomes.push(*id);
                            } else {
                                s.biomes.retain(|b| b != id);
                            }
                            *bio_text = extra_biome_text(&s.biomes);
                            changed = true;
                        }
                    }
                });
                changed |= row(ui, "Custom biome ids", "Ids of your own biomes (40 and up), separated by commas", &mut |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut *bio_text).desired_width(160.0));
                    if r.changed() {
                        let vanilla: Vec<i32> = StructureDef::vanilla_biomes().iter().map(|b| b.0).collect();
                        s.biomes.retain(|b| vanilla.contains(b));
                        for part in bio_text.split(',') {
                            if let Ok(n) = part.trim().parse::<i32>() {
                                if (0..=255).contains(&n) && !s.biomes.contains(&n) {
                                    s.biomes.push(n);
                                }
                            }
                        }
                        return true;
                    }
                    false
                });
                ui.weak(odds_text_standalone(&it.def));
            });
        }
        changed |= row(ui, "Loot table", "Empty: the chests keep the items of the schematic. A name (for example villages_plus:smith_chest): the chests start empty and are filled by that loot table (make it on the Loot page)", &mut |ui| {
            ui.add(egui::TextEdit::singleline(&mut it.def.loot_table).desired_width(220.0).char_limit(128)).changed()
        });
    });
    match it.def.validate(Some((it.schem.width, it.schem.height, it.schem.length))) {
        Ok(()) => {
            ui.weak(format!("{} x {} x {} blocks (width x height x length), {} not air, {} block entities.", it.schem.width, it.schem.height, it.schem.length, it.schem.non_air(), it.schem.tile_entities.len()));
        }
        Err(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }
    changed
}

fn extra_biome_text(biomes: &[i32]) -> String {
    let vanilla: Vec<i32> = StructureDef::vanilla_biomes().iter().map(|b| b.0).collect();
    biomes.iter().filter(|b| !vanilla.contains(b)).map(|b| b.to_string()).collect::<Vec<_>>().join(", ")
}

/// How often a village house comes up, in words.
pub fn odds_text_village(def: &StructureDef) -> String {
    let v = &def.village;
    if v.replaces.is_empty() {
        let share = v.weight as f64 / (91.0 + v.weight as f64) * 100.0;
        format!("An extra house: about {share:.0} in 100 of the buildings a village picks are this one (vanilla weights add up to 91), until it has {} to {} of them.", v.max_min, v.max_max)
    } else {
        let label = st::VANILLA_PIECES.iter().find(|p| p.0 == v.replaces).map_or("", |p| p.1);
        format!("Takes the place of the vanilla {}: its weight and its maximum per village, so villages have your house where they would have had that one.", label.to_lowercase())
    }
}

/// How often a standalone structure comes up, in words.
pub fn odds_text_standalone(def: &StructureDef) -> String {
    let s = &def.standalone;
    match s.rarity {
        RarityMode::Grid => {
            let chunks = (s.spacing as f64).powi(2) / s.chance.max(1e-9);
            format!("At most one per {0} x {0} chunks, about one per {1:.0} chunks in a fitting biome.", s.spacing, chunks)
        }
        RarityMode::Chance => {
            if s.chance <= 0.0 {
                "Never (chance 0).".to_string()
            } else {
                format!("About one chunk in {:.0} has one (before the biome check).", 1.0 / s.chance)
            }
        }
    }
}

/// A box of a saved world as a schematic.
pub fn capture_region(folder: &Path, seed: i64, generator: &str, a: (i32, i32, i32), b: (i32, i32, i32)) -> Result<Schematic, String> {
    use mc_core::world::{ChunkSource, World};
    let ty = crate::blend_preview::generator_type(generator)?;
    let mut world = World::new(true);
    // chunks nobody has visited are generated the way the server would: the world's active config, its blend frontier and its height / depth
    let setup = mc_core::worldgen_ext::WorldGenSetup::open(folder)?;
    let config = setup.as_ref().map_or_else(|| Arc::new(mc_worldgen_config::GenConfig::vanilla(ty)), |w| w.config.clone());
    let mut source = ChunkSource::with_config(seed, ty, false, config);
    if let Some(w) = &setup {
        source.gen_stamp = Some(w.stamp.clone());
        source.set_blend(w.blend.clone());
        world.set_bounds(w.bounds);
        if w.bounds.min_y < 0 {
            world.enable_deep_generation();
        }
    }
    world.source = Some(Box::new(source));
    world.storage = Some(mc_core::world::storage::RegionStorage::new_server(folder));
    world.seed_unpinned(seed);
    Schematic::capture(&mut world, a, b)
}

// ------------------------------------------------------------------------------------------------------------------------------ turntable

struct Face {
    /// The four corners (x, y, z).
    c: [[f32; 3]; 4],
    /// The outward normal in x / z (0, 0 for a top face).
    n: [f32; 2],
    rgba: [u8; 4],
}

/// A rough colour of a block (map colour table, with the common blocks done by hand).
fn block_rgb(id: u16, meta: u8) -> [u8; 4] {
    let c = |r: u8, g: u8, b: u8| [r, g, b, 255];
    match id {
        1 => c(125, 125, 125),
        2 => c(106, 163, 59),
        3 => c(134, 96, 67),
        4 => c(122, 122, 122),
        5 => match meta & 3 {
            1 => c(104, 78, 47),
            2 => c(200, 190, 140),
            3 => c(150, 108, 72),
            _ => c(160, 130, 78),
        },
        8 | 9 => [48, 88, 200, 150],
        12 => c(222, 214, 160),
        13 => c(130, 125, 125),
        17 => c(104, 82, 50),
        18 => c(58, 120, 42),
        20 | 102 => [190, 225, 240, 90],
        24 => c(216, 205, 150),
        35 => {
            const W: [[u8; 3]; 16] = [
                [233, 236, 236],
                [240, 118, 19],
                [189, 68, 179],
                [58, 175, 217],
                [248, 198, 39],
                [112, 185, 25],
                [237, 141, 172],
                [62, 68, 71],
                [142, 142, 134],
                [21, 137, 145],
                [137, 50, 184],
                [53, 57, 157],
                [114, 71, 40],
                [84, 109, 27],
                [160, 39, 34],
                [20, 21, 25],
            ];
            let w = W[(meta & 15) as usize];
            c(w[0], w[1], w[2])
        }
        41 => c(250, 238, 77),
        42 => c(220, 220, 220),
        43 | 44 => c(160, 160, 160),
        45 => c(150, 97, 83),
        47 => c(150, 120, 70),
        48 => c(90, 120, 90),
        49 => c(20, 18, 30),
        50 | 75 | 76 => c(255, 210, 90),
        53 | 134 | 135 | 136 => c(160, 130, 78),
        54 | 146 => c(160, 114, 42),
        58 => c(130, 90, 50),
        61 | 62 => c(110, 110, 110),
        64 | 71 => c(140, 108, 58),
        65 => c(150, 110, 60),
        67 | 109 => c(122, 122, 122),
        85 | 107 => c(143, 111, 63),
        98 => c(121, 121, 121),
        101 => c(150, 150, 150),
        _ => {
            let (r, g, b) = match mc_core::block::by_id(id as i32).map_or(0, |b| b.material.props().map_color) {
                1 => (127, 178, 56),
                2 => (247, 233, 163),
                3 => (167, 167, 167),
                4 => (255, 0, 0),
                5 => (160, 160, 255),
                6 => (167, 167, 167),
                7 => (0, 124, 0),
                8 => (255, 255, 255),
                9 => (164, 168, 184),
                10 => (183, 106, 47),
                11 => (112, 112, 112),
                12 => (64, 64, 255),
                13 => (104, 83, 50),
                _ => (150, 150, 150),
            };
            c(r, g, b)
        }
    }
}

/// Blocks drawn as a small cube instead of a full one, and by how much each side is pulled in.
fn inset(id: u16) -> f32 {
    match id {
        50 | 75 | 76 | 6 | 31 | 32 | 37 | 38 | 39 | 40 | 55 | 59 | 83 | 104 | 105 | 141 | 142 => 0.38,
        65 | 66 | 27 | 28 | 157 | 63 | 68 | 70 | 72 | 106 | 69 | 77 | 143 | 131 | 96 => 0.3,
        85 | 101 | 102 | 107 | 113 => 0.28,
        _ => 0.0,
    }
}

fn clear(id: u16) -> bool {
    id == 0 || inset(id) > 0.0 || matches!(id, 8 | 9 | 10 | 11 | 20 | 18 | 53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 | 44 | 126 | 64 | 71 | 54 | 146 | 26 | 78 | 92)
}

fn build_faces(s: &Schematic) -> Vec<Face> {
    let (w, h, l) = (s.width as i32, s.height as i32, s.length as i32);
    let at = |x: i32, y: i32, z: i32| -> u16 {
        if x < 0 || y < 0 || z < 0 || x >= w || y >= h || z >= l {
            0
        } else {
            s.blocks[s.index(x as usize, y as usize, z as usize)]
        }
    };
    let mut out = Vec::new();
    for y in 0..h {
        for z in 0..l {
            for x in 0..w {
                let id = at(x, y, z);
                if id == 0 {
                    continue;
                }
                let meta = s.data[s.index(x as usize, y as usize, z as usize)];
                let rgba = block_rgb(id, meta);
                let ins = inset(id);
                let (x0, x1, y0, y1, z0, z1) = (x as f32 + ins, x as f32 + 1.0 - ins, y as f32, y as f32 + 1.0 - if ins > 0.0 { ins * 0.4 } else { 0.0 }, z as f32 + ins, z as f32 + 1.0 - ins);
                let dirs: [((i32, i32, i32), [f32; 2]); 5] = [((1, 0, 0), [1.0, 0.0]), ((-1, 0, 0), [-1.0, 0.0]), ((0, 0, 1), [0.0, 1.0]), ((0, 0, -1), [0.0, -1.0]), ((0, 1, 0), [0.0, 0.0])];
                for (d, n) in dirs {
                    let nb = at(x + d.0, y + d.1, z + d.2);
                    let exposed = ins > 0.0 || nb == 0 || (clear(nb) && nb != id);
                    if !exposed {
                        continue;
                    }
                    let c = match d {
                        (1, 0, 0) => [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                        (-1, 0, 0) => [[x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]],
                        (0, 0, 1) => [[x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]],
                        (0, 0, -1) => [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                        _ => [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                    };
                    out.push(Face { c, n, rgba });
                }
            }
        }
    }
    out
}

/// Draw the faces as an orthographic view from 30 degrees above, the structure turned by `angle` about its middle. At angle 0 the entrance (the
/// north face) looks at the viewer.
fn draw_faces(ui: &mut egui::Ui, faces: &[Face], dims: (usize, usize, usize), angle: f32) {
    let width = ui.available_width().clamp(260.0, 520.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, width * 0.72), egui::Sense::hover());
    let dark = ui.visuals().dark_mode;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, if dark { Color32::from_rgb(34, 40, 52) } else { Color32::from_rgb(196, 214, 236) });
    let (w, h, l) = (dims.0 as f32, dims.1 as f32, dims.2 as f32);
    let half_diag = ((w * w + l * l).sqrt()) * 0.5;
    let k = (rect.width().min(rect.height() * 1.15) / (half_diag * 2.0 + h * 0.8 + 2.0)).max(1.0);
    let (sa, ca) = (angle + std::f32::consts::PI).sin_cos();
    let (cx, cz) = (w / 2.0, l / 2.0);
    let centre = egui::pos2(rect.center().x, rect.center().y + h * 0.35 * k);
    let project = |p: &[f32; 3]| -> (egui::Pos2, f32) {
        let (dx, dz) = (p[0] - cx, p[2] - cz);
        let rx = dx * ca - dz * sa;
        let rz = dx * sa + dz * ca;
        (egui::pos2(centre.x + rx * k, centre.y + (rz * 0.5 - p[1] * 0.866) * k), rz * 0.866 + p[1] * 0.5)
    };
    // visible faces, far to near
    let mut order: Vec<(f32, usize)> = Vec::with_capacity(faces.len());
    for (i, f) in faces.iter().enumerate() {
        let nrz = f.n[0] * sa + f.n[1] * ca;
        if f.n != [0.0, 0.0] && nrz <= 0.001 {
            continue;
        }
        let mid = [(f.c[0][0] + f.c[2][0]) / 2.0, (f.c[0][1] + f.c[2][1]) / 2.0, (f.c[0][2] + f.c[2][2]) / 2.0];
        order.push((project(&mid).1, i));
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mesh = egui::Mesh::default();
    for (_, i) in order {
        let f = &faces[i];
        let shade = if f.n == [0.0, 0.0] { 1.0 } else { 0.55 + 0.3 * (f.n[0] * sa + f.n[1] * ca).clamp(0.0, 1.0) + 0.1 * (f.n[0] * ca - f.n[1] * sa).abs() };
        let col = Color32::from_rgba_unmultiplied((f.rgba[0] as f32 * shade).min(255.0) as u8, (f.rgba[1] as f32 * shade).min(255.0) as u8, (f.rgba[2] as f32 * shade).min(255.0) as u8, f.rgba[3]);
        let base = mesh.vertices.len() as u32;
        for p in &f.c {
            mesh.colored_vertex(project(p).0, col);
        }
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.text(rect.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP, "front", egui::FontId::proportional(11.0), Color32::from_gray(160));
}

// ------------------------------------------------------------------------------------------------------------------------------ the 3D tab

/// What the app hands the Structures tab of the preview dock.
pub struct BedInput<'a> {
    pub gen: &'a mc_worldgen_config::GenConfig,
    pub hash: &'a str,
    pub valid: bool,
    pub cfg: &'a mc_worldgen_config::WorldgenConfig,
    pub map_seed: i64,
}

/// The preview dock's Structures tab: the 3D view with the selected structure placed by the server's own code: a village (plains or desert) with
/// the house forced in, or the standalone structure at the middle of the area.
pub struct StructureBed {
    v3: View3d,
    biome: i32,
    seed: Option<i64>,
    shown_kind: Option<Kind>,
}

impl StructureBed {
    pub fn new() -> Self {
        let mut v3 = View3d::new();
        v3.set_area(15, 9, 25);
        v3.set_iso_scale(0.8);
        v3.set_camera(CamMode::Iso);
        StructureBed { v3, biome: 1, seed: None, shown_kind: None }
    }

    pub fn settled(&self) -> bool {
        self.v3.settled()
    }

    /// Draws with the Studio's shared 3D look (the far terrain switch included).
    pub fn sync_look(&mut self, shared: &crate::vk3d::ViewLook) {
        self.v3.set_shared_look(shared);
    }

    pub fn progress(&self) -> Option<(String, usize, usize)> {
        self.v3.progress()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, spec: Option<CustomSpec>, inp: &BedInput) {
        let seed = self.seed.unwrap_or(inp.map_seed);
        let Some(spec) = spec else {
            ui.weak("Select a structure on the Structures page (import a schematic first) to see it placed here.");
            return;
        };
        let village = spec.village;
        let kind = if village { Kind::Village } else { Kind::Standalone };
        if self.shown_kind != Some(kind) {
            // a village needs room (its houses reach 112 blocks from the well); a lone structure a few chunks
            self.shown_kind = Some(kind);
            self.v3.set_area(if village { 17 } else { 9 }, 9, 25);
            if village && !matches!(self.biome, 1 | 2) {
                self.biome = 1;
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Biome");
            let name = |id: i32| crate::schema::biome_name(id as i64);
            egui::ComboBox::from_id_salt("st-bed-biome").width(150.0).selected_text(name(self.biome)).show_ui(ui, |ui| {
                let list: Vec<(i32, &str)> = if village { vec![(1, "Plains"), (2, "Desert")] } else { StructureDef::vanilla_biomes().to_vec() };
                for (id, n) in list {
                    ui.selectable_value(&mut self.biome, id, n);
                }
            });
            ui.label("Seed");
            let mut s = seed;
            if ui.add(egui::DragValue::new(&mut s).speed(1000.0)).on_hover_text("The world seed the terrain comes from; any number").changed() {
                self.seed = Some(s);
            }
            if ui.small_button("Another seed").clicked() {
                self.seed = Some(crate::builder::next_seed(seed));
            }
            if self.seed.is_some() && ui.small_button("Map's seed").clicked() {
                self.seed = None;
            }
        });
        ui.weak(if village {
            "A village with this house forced in (it is far more likely than in a real village, so you can judge it), over the seed's terrain made into one biome."
        } else {
            "The structure at the middle of the area, made by the same code the server uses. A real world places it by its rarity setting."
        });
        self.v3.set_force(Some(Force { biome: self.biome, radius: crate::builder::EVERYWHERE }));
        self.v3.set_custom(Some(spec));
        let vin = view3d::Input { gen: inp.gen, hash: inp.hash, valid: inp.valid, seed, pick: None, map_centre: (0, 0), ore_focus: None, cfg: inp.cfg, real: None, gizmo: None };
        self.v3.show(ui, &vin, None);
        if self.v3.progress().is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Schematic {
        let mut s = Schematic::new(5, 4, 6);
        for z in 0..6 {
            for x in 0..5 {
                s.set(x, 0, z, 4, 0);
            }
        }
        s.set(2, 1, 0, 64, 0);
        s.set(2, 2, 0, 64, 8);
        s
    }

    #[test]
    fn importing_adds_a_valid_default_village_house_and_the_pack_gets_both_files() {
        let mut page = StructuresPage::default();
        page.add("Tall House", tiny());
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name, "tall_house");
        assert_eq!(page.items[0].def.kind, Kind::Village);
        let entries = page.pack_entries().unwrap();
        assert!(entries.contains_key("structures/tall_house.json") && entries.contains_key("structures/tall_house.schematic"));
        // a second one with the same name gets another
        page.add("Tall House", tiny());
        assert_eq!(page.items[1].name, "tall_house_2");
        // the pack built from them reads back as the same structures
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "P".into(), ..Default::default() }, "test", None, page.pack_entries().unwrap()).unwrap();
        let (list, problems) = st::read_pack(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(list.len(), 2);
        assert_eq!(Schematic::read(&list[0].schematic).unwrap().blocks, tiny().blocks);
    }

    #[test]
    fn a_huge_schematic_becomes_a_standalone_structure_and_a_bad_def_stops_the_pack() {
        let mut page = StructuresPage::default();
        page.add("big", Schematic::new(60, 10, 60));
        assert_eq!(page.items[0].def.kind, Kind::Standalone);
        page.items[0].def.standalone.separation = 500;
        assert!(page.pack_entries().unwrap_err().contains("separation"));
    }

    #[test]
    fn the_placed_set_follows_the_edits_and_names_the_ones_left_out() {
        let mut page = StructuresPage::default();
        let (set, problems) = page.placed_set();
        assert!(set.is_empty() && problems.is_empty());
        page.add("hut", tiny());
        let (set, _) = page.placed_set();
        assert_eq!(set.items.len(), 1);
        assert_eq!(set.items[0].key, "studio:hut");
        let spec = page.spec().expect("the selected structure");
        assert!(spec.village && spec.key.as_deref() == Some("studio:hut"));
        // an edit makes a new set
        let fp = set.fingerprint();
        page.items[0].def.village.weight = 99;
        page.touch();
        assert_ne!(page.placed_set().0.fingerprint(), fp);
    }

    #[test]
    fn the_odds_are_told_in_words() {
        let mut d = StructureDef::default();
        assert!(odds_text_village(&d).contains("about 10 in 100"), "{}", odds_text_village(&d));
        d.village.replaces = "smithy".into();
        assert!(odds_text_village(&d).contains("smithy"));
        d.kind = Kind::Standalone;
        assert!(odds_text_standalone(&d).contains("24 x 24"));
        d.standalone.rarity = RarityMode::Chance;
        d.standalone.chance = 0.002;
        assert!(odds_text_standalone(&d).contains("500"));
    }

    #[test]
    fn the_turntable_has_faces_and_draws_without_a_window() {
        let faces = build_faces(&tiny());
        assert!(faces.len() > 30, "the floor's tops and the door's sides: {}", faces.len());
        let ctx = egui::Context::default();
        crate::ui_pages::test_frame(&ctx, |ui| {
            draw_faces(ui, &faces, (5, 4, 6), 0.7);
        });
        // an empty schematic draws nothing and does not crash
        let none = build_faces(&Schematic::new(2, 2, 2));
        assert!(none.is_empty());
    }

    #[test]
    fn the_page_draws_empty_and_with_a_structure() {
        let ctx = egui::Context::default();
        let mut page = StructuresPage::default();
        for _ in 0..2 {
            crate::ui_pages::test_frame(&ctx, |ui| {
                page.show(ui, &Env { world: None, read_only: false, pack_id: "" });
            });
            if page.items.is_empty() {
                page.add("hut", tiny());
                page.export.open = true;
            }
        }
        assert_eq!(page.items.len(), 1);
    }

    #[test]
    fn a_region_of_a_saved_world_exports_to_a_schematic_that_reads_back() {
        // a world folder with one saved chunk holding a block we know
        let tmp = tempfile::tempdir().unwrap();
        {
            use mc_core::world::{ChunkSource, World};
            let mut w = World::new(true);
            w.source = Some(Box::new(ChunkSource::new(11, mc_core::biome_layer::WorldGeneratorType::Default, false)));
            w.storage = Some(mc_core::world::storage::RegionStorage::new_server(tmp.path()));
            w.seed_unpinned(11);
            w.load_chunk(0, 0);
            w.set_block_with_metadata(3, 100, 4, 67, 2, 2);
            w.set_block_with_metadata(4, 100, 4, 53, 1, 2);
            w.set_block_with_metadata(5, 101, 5, 54, 2, 2);
            w.save_all_chunks().unwrap();
        }
        let s = capture_region(tmp.path(), 11, "default", (3, 100, 4), (5, 101, 5)).unwrap();
        assert_eq!((s.width, s.height, s.length), (3, 2, 2));
        assert_eq!(s.get(0, 0, 0), (67, 2));
        assert_eq!(s.get(1, 0, 0), (53, 1));
        assert_eq!(s.get(2, 1, 1).0, 54);
        assert_eq!(s.tile_entities.len(), 1, "the chest is a block entity");
        assert_eq!(mc_core::schematic::tile_pos(&s.tile_entities[0]), Some((2, 1, 1)));
        let back = Schematic::read(&s.write()).unwrap();
        assert_eq!(back.blocks, s.blocks);
        assert!(capture_region(tmp.path(), 11, "default", (0, 0, 0), (5000, 10, 5)).is_err());
    }

    #[test]
    fn a_region_of_unexplored_land_is_what_the_worlds_own_config_and_height_make() {
        let custom = tempfile::tempdir().unwrap();
        let plain = tempfile::tempdir().unwrap();
        let mut cfg = mc_worldgen_config::WorldgenConfig::vanilla();
        cfg.gen.terrain.sea_level = 90;
        mc_worldgen_config::WorldGenStore::create(custom.path(), &cfg).unwrap();
        mc_worldgen_config::WorldBounds { min_y: 0, max_y: 384 }.save(custom.path()).unwrap();
        let a = capture_region(custom.path(), 5, "default", (0, 0, 0), (15, 120, 15)).unwrap();
        let b = capture_region(plain.path(), 5, "default", (0, 0, 0), (15, 120, 15)).unwrap();
        assert_ne!(a.blocks, b.blocks, "the world's config generates, not the vanilla one");
        // the box may reach above 255 in a tall world, and is cut at the vanilla top in a vanilla one
        assert_eq!(capture_region(custom.path(), 5, "default", (0, 300, 0), (1, 310, 1)).unwrap().height, 11);
        assert!(capture_region(plain.path(), 5, "default", (0, 300, 0), (1, 310, 1)).is_err());
    }

    #[test]
    fn the_export_box_is_the_coordinate_fields_and_the_3d_pick_is_offered_only_while_the_form_is_open() {
        let ctx = egui::Context::default();
        let mut page = StructuresPage::default();
        assert!(page.pick_mut().is_none() && !page.take_want_3d());
        page.export.open = true;
        page.export.picking = true;
        page.export.click((4, 70, 9));
        page.export.click((1, 64, 12));
        // the corners the 3D view set are the numbers the export reads
        assert_eq!((page.export.from, page.export.to), ((4, 70, 9), (1, 64, 12)));
        assert_eq!(page.export.size(), (4, 7, 4));
        page.export.nudge(region_pick::Face::XMax, 2);
        assert_eq!(page.export.normalized(), ((1, 64, 9), (6, 70, 12)));
        for _ in 0..2 {
            crate::ui_pages::test_frame(&ctx, |ui| {
                page.show(ui, &Env { world: None, read_only: false, pack_id: "" });
            });
        }
        assert!(page.pick_mut().is_some());
        // the page asks for the 3D view once, when the pick button is pressed
        page.want_3d = true;
        assert!(page.take_want_3d() && !page.take_want_3d());
        page.export.open = false;
        assert!(page.pick_mut().is_none());
    }

    #[test]
    fn a_structure_that_does_not_read_is_kept_and_written_back_unchanged() {
        let mut page = StructuresPage::default();
        page.add("Tall House", tiny());
        let mut entries = page.pack_entries().unwrap();
        // a definition of a newer format, and one whose schematic does not read
        let future = br#"{"format": 99}"#.to_vec();
        entries.insert("structures/future.json".into(), future.clone());
        entries.insert("structures/future.schematic".into(), tiny_bytes(&page));
        let good_def = entries["structures/tall_house.json"].clone();
        entries.insert("structures/no_schem.json".into(), good_def.clone());
        entries.insert("structures/no_schem.schematic".into(), b"garbage".to_vec());
        let pack = mc_content::ContentPack::build(&mc_content::Meta { name: "Deep Mobs".into(), ..Default::default() }, "test", None, entries).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let world = tmp.path().join("w");
        std::fs::create_dir_all(mc_content::world::packs_dir(&world)).unwrap();
        mc_content::pack::write_file(&mc_content::world::packs_dir(&world).join("10-deep.mcsp"), &pack).unwrap();
        let mut q = StructuresPage::default();
        let text = q.load_from_world(&world, "deep_mobs").unwrap();
        assert!(text.contains("2 structures could not be read"), "{text}");
        assert_eq!(q.items.len(), 1);
        assert!(!q.dirty());
        let out = q.pack_entries().unwrap();
        assert_eq!(out.get("structures/future.json"), Some(&future));
        assert_eq!(out.get("structures/no_schem.schematic").map(Vec::as_slice), Some(&b"garbage"[..]));
        assert_eq!(out.get("structures/no_schem.json"), Some(&good_def));
        assert!(out.contains_key("structures/tall_house.schematic"));
        assert!(q.draft_entries().contains_key("structures/future.json"));
    }

    fn tiny_bytes(page: &StructuresPage) -> Vec<u8> {
        page.items[0].file.clone()
    }
}
