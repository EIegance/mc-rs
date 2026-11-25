//! The Stamps page (WG-T3): the library of sculpted stamps (landforms, cave rooms, tunnel paths), the sculpt window, the PNG import, and the
//! scatter list editor that the surface biome page, the stamps carver and the graph `scatter` node share. The stamps themselves are plain data
//! (`mc_worldgen_config::stamps`); this file is the editor around them.
//!
//! * Studio library: `<studio data>/stamps/<name>.stamp` (the user's own stamps, kept between sessions). Every stamp is also registered in the
//!   process-wide stamp library, which the generator reads, so a config that refers to a stamp by sha previews at once.
//! * Sculpting works on a copy; Save writes the new bytes (a new sha) and, if asked, points the config's entries at it.
//! * Scatter markers: a scatter list can ask the seed map to draw its placements ([`set_markers`]).

use std::path::PathBuf;
use std::sync::Mutex;

use egui::{self, Color32, RichText, Ui};
use mc_worldgen_config::stamps::{self, PathPoint, Shape, Stamp, StampKind, StampRef, StampScatter};
use serde_json::Value;

use crate::sculpt::{self, Brush, HeightBrush, HeightPreset, Orbit, VolumeBrush, VolumePreset};
use crate::ui_pages::Op;

// ------------------------------------------------------------------------------------------------------------------------------ library

#[derive(Clone, Debug)]
pub struct Known {
    pub name: String,
    pub sha: String,
    pub kind: StampKind,
    /// Saved in the Studio's own folder (else it only came with the config / a pack).
    pub saved: bool,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
static LOADED: std::sync::Once = std::sync::Once::new();

/// Where the Studio keeps the user's stamps.
pub fn stamp_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MC_STUDIO_STAMPS") {
        return PathBuf::from(d);
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        return PathBuf::from(a).join("mc-world-studio").join("stamps");
    }
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join(".mc-world-studio").join("stamps");
    }
    PathBuf::from("stamps")
}

/// The folder inside the stamp folder that keeps every version of every stamp by its content (`<sha>.stamp`): a library name points at the newest,
/// but a saved config may still name an older one (Studio audit 1115: re-sculpting a stamp overwrote the bytes the old sha stood for).
const VERSIONS: &str = "versions";

/// Puts the kept versions in `dir` into the stamp library (not into the list the page shows). The count.
fn register_versions(dir: &std::path::Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir.join(VERSIONS)) else { return 0 };
    let mut n = 0;
    for p in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "stamp")) {
        if let Ok(bytes) = std::fs::read(&p) {
            n += usize::from(stamps::register(&bytes).is_ok());
        }
    }
    n
}

fn ensure_loaded() {
    LOADED.call_once(|| {
        register_versions(&stamp_dir());
        let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(rd) = std::fs::read_dir(stamp_dir()) {
            let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "stamp")).collect();
            files.sort();
            for p in files {
                let Some(name) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
                if !stamps::valid_name(&name) {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Ok(sha) = stamps::register(&bytes) {
                        if let Some(s) = stamps::lookup(&sha) {
                            k.push(Known { name, sha, kind: s.kind(), saved: true });
                        }
                    }
                }
            }
        }
    });
}

/// Every stamp the Studio knows (saved ones first), refreshed with the ones a config refers to.
pub fn known() -> Vec<Known> {
    ensure_loaded();
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Makes the stamps a config refers to known (they were registered by reading a pack or a world).
pub fn note_refs(doc: &Value) {
    ensure_loaded();
    let mut found = Vec::new();
    walk_refs(doc, "", &mut |_, name, sha| found.push((name.to_string(), sha.to_string())));
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    for (name, sha) in found {
        if k.iter().any(|x| x.sha == sha) {
            continue;
        }
        if let Some(s) = stamps::lookup(&sha) {
            k.push(Known { name, sha, kind: s.kind(), saved: false });
        }
    }
}

/// Every `{name, sha}` reference in the document with its path.
fn walk_refs(v: &Value, path: &str, f: &mut dyn FnMut(&str, &str, &str)) {
    match v {
        Value::Object(m) => {
            if let (Some(Value::String(name)), Some(Value::String(sha))) = (m.get("name"), m.get("sha")) {
                if m.len() == 2 {
                    f(path, name, sha);
                    return;
                }
            }
            for (k, x) in m {
                walk_refs(x, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, f);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk_refs(x, &format!("{path}[{i}]"), f);
            }
        }
        _ => {}
    }
}

/// The paths (`band_biomes[1].stamps[0].stamp`) that refer to a stamp by sha.
pub fn uses_of(doc: &Value, sha: &str) -> Vec<String> {
    let mut out = Vec::new();
    walk_refs(doc, "", &mut |p, _, s| {
        if s == sha {
            out.push(p.to_string());
        }
    });
    out
}

fn unique_name(base: &str) -> String {
    let mut clean: String = base.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '-' }).collect();
    clean.truncate(40);
    if clean.is_empty() {
        clean = "stamp".into();
    }
    let k = known();
    let mut name = clean.clone();
    let mut n = 2;
    while k.iter().any(|x| x.name == name) {
        name = format!("{clean}-{n}");
        n += 1;
    }
    name
}

/// Saves a stamp under `name` in the Studio folder and registers it. Returns the sha.
fn save(name: &str, stamp: &Stamp) -> Result<String, String> {
    ensure_loaded();
    let bytes = stamp.encode();
    let sha = stamps::register(&bytes)?;
    write_files(&stamp_dir(), name, &sha, &bytes)?;
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    match k.iter_mut().find(|x| x.name == name) {
        Some(x) => {
            x.sha = sha.clone();
            x.kind = stamp.kind();
            x.saved = true;
        }
        None => k.push(Known { name: name.to_string(), sha: sha.clone(), kind: stamp.kind(), saved: true }),
    }
    Ok(sha)
}

/// Parts import (`.mcpart`): keeps the stamp in the Studio's folder under a free name (`wanted`, else `wanted-2` ...) and registers it. A stamp
/// of the same content that is already saved is not saved again. Returns the name it is known by.
pub fn import_bytes(wanted: &str, bytes: &[u8]) -> Result<String, String> {
    ensure_loaded();
    let stamp = Stamp::decode(bytes)?;
    let sha = stamps::register(bytes)?;
    if let Some(k) = known().into_iter().find(|k| k.sha == sha && k.saved) {
        return Ok(k.name);
    }
    let name = unique_name(wanted);
    write_files(&stamp_dir(), &name, &sha, bytes)?;
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|x| x.sha != sha);
    k.push(Known { name: name.clone(), sha, kind: stamp.kind(), saved: true });
    Ok(name)
}

/// `<name>.stamp` (the newest under that name) and `versions/<sha>.stamp` (kept for good: configs name stamps by content).
fn write_files(dir: &std::path::Path, name: &str, sha: &str, bytes: &[u8]) -> Result<(), String> {
    let vdir = dir.join(VERSIONS);
    std::fs::create_dir_all(&vdir).map_err(|e| format!("{}: {e}", vdir.display()))?;
    let kept = vdir.join(format!("{sha}.stamp"));
    // (a file under this sha whose bytes are not the sha's is a write that was cut short: it is written again)
    let intact = std::fs::read(&kept).is_ok_and(|b| mc_worldgen_config::canonical::sha256_hex(&b) == sha);
    if !intact {
        mc_core::atomic_io::write_atomic(&kept, bytes).map_err(|e| format!("{}: {e}", kept.display()))?;
    }
    let path = dir.join(format!("{name}.stamp"));
    mc_core::atomic_io::write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn forget(name: &str) {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|x| x.name != name);
    let _ = std::fs::remove_file(stamp_dir().join(format!("{name}.stamp")));
}

// ------------------------------------------------------------------------------------------------------------------------------ markers

/// A scatter entry the seed map should draw the placements of.
#[derive(Clone, Debug)]
pub struct Marker {
    pub owner: u64,
    pub index: u32,
    pub entry: StampScatter,
}

static MARKERS: Mutex<Vec<Marker>> = Mutex::new(Vec::new());

pub fn set_markers(m: Vec<Marker>) {
    *MARKERS.lock().unwrap_or_else(|e| e.into_inner()) = m;
}

pub fn markers() -> Vec<Marker> {
    MARKERS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The circles to draw on the map for the markers inside the block box `[x0, z0, x1, z1]`: (centre x, centre z, radius, marker number).
pub fn marker_circles(seed: i64, bounds: [f64; 4]) -> Vec<(f64, f64, f64, usize)> {
    let mut out = Vec::new();
    for (mi, m) in markers().iter().enumerate() {
        let Some(st) = stamps::lookup(&m.entry.stamp.sha) else { continue };
        let reach = st.half_extent() * m.entry.scale[1] + m.entry.falloff;
        for p in stamps::placements(seed as u64, m.owner, m.index, &m.entry, reach, bounds) {
            out.push((p.x, p.z, st.half_extent() * p.scale, mi));
        }
        if out.len() > 20_000 {
            break;
        }
    }
    out
}

pub fn marker_color(i: usize) -> Color32 {
    [Color32::from_rgb(255, 120, 60), Color32::from_rgb(80, 200, 255), Color32::from_rgb(255, 230, 80), Color32::from_rgb(190, 120, 255)][i % 4]
}

// ------------------------------------------------------------------------------------------------------------------------------ scatter list editor

const ROTATIONS: [(&str, stamps::Rotation); 3] = [("Any angle", stamps::Rotation::Any), ("Quarter turns", stamps::Rotation::Quarter), ("As drawn", stamps::Rotation::Fixed)];
const BLENDS: [(&str, stamps::Blend); 3] = [("Add to the ground", stamps::Blend::Add), ("Only raise", stamps::Blend::Max), ("Only lower", stamps::Blend::Min)];

#[allow(clippy::too_many_arguments)]
fn num_row(ui: &mut Ui, edit: bool, label: &str, tip: &str, v: &mut f64, lo: f64, hi: f64, speed: f64) -> bool {
    ui.label(label).on_hover_text(tip);
    let c = ui.add_enabled(edit, egui::DragValue::new(v).speed(speed).range(lo..=hi).max_decimals(2)).on_hover_text(tip).changed();
    ui.end_row();
    c
}

/// Editor of a scatter list. `terrain` = heightfield stamps (else cave volumes and paths). `owner` / `first_index` number the placements (the
/// same numbers the generator uses; the map markers draw exactly what it places). Returns true when `list` changed.
pub fn scatter_rows(ui: &mut Ui, id: impl std::hash::Hash + Copy + std::fmt::Debug, edit: bool, list: &mut Vec<StampScatter>, terrain: bool, owner: u64, first_index: u32) -> bool {
    let mut changed = false;
    let k: Vec<Known> = known().into_iter().filter(|x| (x.kind == StampKind::Height) == terrain).collect();
    if list.is_empty() {
        ui.weak(if terrain {
            "No stamps scattered. A stamp is a landform you sculpted (a crater, a volcano, a mesa); the generator places copies on a lattice with the rarity, size, turn and height you set here."
        } else {
            "No stamps scattered. A stamp is a cave room or tunnel you sculpted; the generator places copies on a lattice."
        });
    }
    let mut remove = None;
    let mut preview = markers();
    for (i, s) in list.iter_mut().enumerate() {
        let pid = egui::Id::new((id, "stamp-entry", i));
        let missing = stamps::lookup(&s.stamp.sha).is_none();
        let head = RichText::new(format!("{}  every {} blocks, chance {:.0} %", s.stamp.name, s.spacing, s.chance * 100.0)).strong();
        egui::CollapsingHeader::new(head).id_salt(pid).default_open(true).show(ui, |ui| {
            if missing {
                ui.colored_label(ui.visuals().error_fg_color, "This stamp is not in the library (the generator skips it). Pick another or import the pack that has it.");
            }
            egui::Grid::new((pid, "grid")).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                ui.label("Stamp").on_hover_text("Which sculpted stamp to place.");
                egui::ComboBox::from_id_salt((pid, "pick")).selected_text(s.stamp.name.clone()).show_ui(ui, |ui| {
                    for x in &k {
                        if ui.selectable_label(x.sha == s.stamp.sha, &x.name).clicked() && edit {
                            s.stamp = StampRef { name: x.name.clone(), sha: x.sha.clone() };
                            changed = true;
                        }
                    }
                });
                ui.end_row();
                let mut sp = s.spacing as f64;
                changed |= num_row(ui, edit, "Spacing (blocks)", "One candidate per square of this many blocks (64 to 2048): smaller = more stamps.", &mut sp, 64.0, 2048.0, 8.0);
                s.spacing = sp.round() as u32;
                changed |= num_row(ui, edit, "Chance per square", "The share of squares that get a stamp (0 to 1).", &mut s.chance, 0.0, 1.0, 0.01);
                ui.label("Size").on_hover_text("Each copy is drawn at a size between these two multipliers (0.5 to 4). Heights do not change with the size; use the height factor.");
                ui.horizontal(|ui| {
                    changed |= ui.add_enabled(edit, egui::DragValue::new(&mut s.scale[0]).speed(0.02).range(0.5..=4.0).max_decimals(2)).changed();
                    ui.label("to");
                    changed |= ui.add_enabled(edit, egui::DragValue::new(&mut s.scale[1]).speed(0.02).range(0.5..=4.0).max_decimals(2)).changed();
                });
                ui.end_row();
                if s.scale[0] > s.scale[1] {
                    s.scale[1] = s.scale[0];
                }
                ui.label("Turn").on_hover_text("How a copy may be turned.");
                egui::ComboBox::from_id_salt((pid, "rot")).selected_text(ROTATIONS.iter().find(|r| r.1 == s.rotation).map_or("", |r| r.0)).show_ui(ui, |ui| {
                    for (label, r) in ROTATIONS {
                        if ui.selectable_label(s.rotation == r, label).clicked() && edit {
                            s.rotation = r;
                            changed = true;
                        }
                    }
                });
                ui.end_row();
                ui.label("Mirror").on_hover_text("Flip half of the copies.");
                changed |= ui.add_enabled(edit, egui::Checkbox::without_text(&mut s.mirror)).changed();
                ui.end_row();
                if terrain {
                    ui.label("Height factor").on_hover_text("Each copy's heights are multiplied by a number between these (-8 to 8). Negative turns a hill into a crater.");
                    ui.horizontal(|ui| {
                        changed |= ui.add_enabled(edit, egui::DragValue::new(&mut s.amplitude[0]).speed(0.02).range(-8.0..=8.0).max_decimals(2)).changed();
                        ui.label("to");
                        changed |= ui.add_enabled(edit, egui::DragValue::new(&mut s.amplitude[1]).speed(0.02).range(-8.0..=8.0).max_decimals(2)).changed();
                    });
                    ui.end_row();
                    if s.amplitude[0] > s.amplitude[1] {
                        s.amplitude[1] = s.amplitude[0];
                    }
                    ui.label("Combine").on_hover_text("How the stamp meets the ground: added to it, or only where it is higher / lower.");
                    egui::ComboBox::from_id_salt((pid, "blend")).selected_text(BLENDS.iter().find(|r| r.1 == s.blend).map_or("", |r| r.0)).show_ui(ui, |ui| {
                        for (label, b) in BLENDS {
                            if ui.selectable_label(s.blend == b, label).clicked() && edit {
                                s.blend = b;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    changed |= num_row(ui, edit, "Soften edge (blocks)", "Extra feather: the heights ease to 0 over this distance in from the stamp's edge.", &mut s.falloff, 0.0, 512.0, 1.0);
                }
            });
            ui.horizontal(|ui| {
                let on = preview.iter().any(|m| m.owner == owner && m.index == first_index + i as u32);
                if ui.selectable_label(on, "Show on the map").on_hover_text("Draws where this entry places its stamps on the seed map (circles the size of each copy).").clicked() {
                    preview.retain(|m| !(m.owner == owner && m.index == first_index + i as u32));
                    if !on {
                        preview.push(Marker { owner, index: first_index + i as u32, entry: s.clone() });
                    }
                }
                if ui.add_enabled(edit, egui::Button::new("Remove").small()).clicked() {
                    remove = Some(i);
                }
            });
        });
        // keep an open marker in step with the edits
        for m in preview.iter_mut().filter(|m| m.owner == owner && m.index == first_index + i as u32) {
            m.entry = s.clone();
        }
    }
    set_markers(preview);
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    ui.horizontal(|ui| {
        let free = k.first().cloned();
        let tip = if free.is_none() { "Make a stamp on the Stamps page first." } else { "Adds a stamp entry (every 256 blocks, half the squares)." };
        if ui.add_enabled(edit && free.is_some() && list.len() < stamps::MAX_SCATTERS, egui::Button::new("Add a stamp")).on_hover_text(tip).clicked() {
            if let Some(x) = free {
                list.push(StampScatter::new(StampRef { name: x.name, sha: x.sha }));
                changed = true;
            }
        }
    });
    changed
}

/// The owner number of the placements of the stamps carver at list position `i` (what the generator uses).
pub fn carver_owner(i: usize) -> u64 {
    0x1_0000 + i as u64
}

/// The scatter list of a document path (`band_biomes[2].stamps`) as ops.
#[allow(clippy::too_many_arguments)]
pub fn scatter_section(ui: &mut Ui, id: impl std::hash::Hash + Copy + std::fmt::Debug, edit: bool, doc: &Value, path: &str, terrain: bool, owner: u64, first_index: u32, ops: &mut Vec<Op>) {
    let mut list: Vec<StampScatter> = crate::model::get(doc, path).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    if scatter_rows(ui, id, edit, &mut list, terrain, owner, first_index) {
        ops.push(Op::Set(path.to_string(), serde_json::to_value(&list).unwrap_or(Value::Null)));
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the page

struct Thumb {
    sha: String,
    tex: egui::TextureHandle,
}

pub struct StampsPage {
    selected: Option<String>,
    thumbs: Vec<Thumb>,
    new_height: usize,
    new_volume: usize,
    new_side: usize,
    png_height: f64,
    png_cell: u8,
    rename: String,
    status: Option<(bool, String)>,
    sculpt: Option<Sculpt>,
    confirm_delete: bool,
}

impl Default for StampsPage {
    fn default() -> Self {
        Self { selected: None, thumbs: Vec::new(), new_height: 1, new_volume: 0, new_side: 64, png_height: 64.0, png_cell: 4, rename: String::new(), status: None, sculpt: None, confirm_delete: false }
    }
}

pub struct Env<'a> {
    pub read_only: bool,
    pub doc: &'a Value,
}

impl StampsPage {
    /// A sculpt window is open with strokes that were not saved.
    pub fn sculpt_dirty(&self) -> bool {
        self.sculpt.as_ref().is_some_and(|s| s.dirty)
    }

    fn thumb(&mut self, ctx: &egui::Context, sha: &str) -> Option<egui::TextureId> {
        if let Some(t) = self.thumbs.iter().find(|t| t.sha == sha) {
            return Some(t.tex.id());
        }
        let s = stamps::lookup(sha)?;
        let px = 56;
        let gray = sculpt::thumbnail(&s, px);
        let img = egui::ColorImage::from_gray([px, px], &gray);
        let tex = ctx.load_texture(format!("stamp-{sha}"), img, egui::TextureOptions::LINEAR);
        let id = tex.id();
        self.thumbs.push(Thumb { sha: sha.to_string(), tex });
        Some(id)
    }

    fn add_new(&mut self, base: &str, s: Stamp) {
        let name = unique_name(base);
        match save(&name, &s) {
            Ok(sha) => {
                self.selected = Some(name.clone());
                self.rename = name;
                self.status = Some((true, format!("Made a stamp ({}).", &sha[..8])));
            }
            Err(e) => self.status = Some((false, e)),
        }
    }

    /// Draws the page; returns edits to the document (the sculpt window's "point the uses at the new version").
    pub fn show(&mut self, ui: &mut Ui, env: &Env) -> Vec<Op> {
        let mut ops = Vec::new();
        note_refs(env.doc);
        let edit = !env.read_only;
        crate::theme::heading(ui, "Sculpted stamps");
        ui.label("Landforms and cave rooms you sculpt once and the generator scatters: a crater, a volcano, a mesa, a ridge on the surface; a hall or a tunnel under it. You never place them by hand. Each biome (Surface biomes page) and each stamps carver (Caves page) picks which stamps to scatter, how often, how big and how turned.");
        ui.add_space(6.0);
        let all = known();
        ui.horizontal_wrapped(|ui| {
            ui.label("New landform:");
            let h_names: Vec<&str> = HeightPreset::ALL.iter().map(|p| p.title()).collect();
            egui::ComboBox::from_id_salt("new-height").selected_text(h_names[self.new_height.min(5)]).show_ui(ui, |ui| {
                for (i, n) in h_names.iter().enumerate() {
                    ui.selectable_value(&mut self.new_height, i, *n);
                }
            });
            ui.add(egui::DragValue::new(&mut self.new_side).range(16..=128).suffix(" samples")).on_hover_text("Samples on a side (16 to 128). Each sample is 4 blocks, so 64 samples = a 256 block landform.");
            if ui.add_enabled(edit, egui::Button::new("New landform")).on_hover_text("A height stamp: raise, lower, smooth, flatten and pinch it in the 3D sculpt window.").clicked() {
                let p = HeightPreset::ALL[self.new_height.min(5)];
                self.add_new("landform", sculpt::new_height(p, self.new_side, 4, 40.0));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("New cave room:");
            let v_names: Vec<&str> = VolumePreset::ALL.iter().map(|p| p.title()).collect();
            egui::ComboBox::from_id_salt("new-volume").selected_text(v_names[self.new_volume.min(2)]).show_ui(ui, |ui| {
                for (i, n) in v_names.iter().enumerate() {
                    ui.selectable_value(&mut self.new_volume, i, *n);
                }
            });
            if ui.add_enabled(edit, egui::Button::new("New room")).on_hover_text("A volume stamp (32 cells a side, 1 block each): carve, fill and smooth it.").clicked() {
                let p = VolumePreset::ALL[self.new_volume.min(2)];
                self.add_new("room", sculpt::new_volume(p, 32, 1, 10.0));
            }
            if ui.add_enabled(edit, egui::Button::new("New tunnel")).on_hover_text("A path stamp: click points in 3D, give each a radius; the generator scatters the tunnel.").clicked() {
                self.add_new("tunnel", sculpt::new_path());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Import a height map:");
            ui.add(egui::DragValue::new(&mut self.png_height).range(8.0..=512.0).suffix(" blocks tall")).on_hover_text("The brightest pixel becomes this many blocks high; the darkest is 0.");
            let mut cell = self.png_cell as i32;
            ui.add(egui::DragValue::new(&mut cell).range(1..=16).suffix(" blocks per pixel")).on_hover_text("How many blocks one sample covers (the picture is shrunk to at most 128 x 128 samples).");
            self.png_cell = cell as u8;
            if ui.add_enabled(edit, egui::Button::new("Import PNG ...")).on_hover_text("A 16-bit (or 8-bit) greyscale picture from Gaea, World Machine or any painter becomes a landform.").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("PNG picture", &["png"]).pick_file() {
                    match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| sculpt::import_png(&b, self.png_height, self.png_cell)) {
                        Ok(s) => {
                            let base = path.file_stem().and_then(|s| s.to_str()).unwrap_or("heightmap").to_string();
                            self.add_new(&base, s);
                        }
                        Err(e) => self.status = Some((false, format!("Not imported: {e}"))),
                    }
                }
            }
        });
        if let Some((ok, m)) = &self.status {
            let c = if *ok { Color32::from_rgb(130, 210, 90) } else { ui.visuals().error_fg_color };
            ui.colored_label(c, m);
        }
        ui.separator();
        if all.is_empty() {
            ui.weak("No stamps yet. Make one above, then sculpt it.");
        }
        let ctx = ui.ctx().clone();
        let mut pick = None;
        for k in &all {
            let used = uses_of(env.doc, &k.sha).len();
            ui.horizontal(|ui| {
                if let Some(t) = self.thumb(&ctx, &k.sha) {
                    ui.image(egui::load::SizedTexture::new(t, egui::vec2(48.0, 48.0)));
                }
                let sel = self.selected.as_deref() == Some(k.name.as_str());
                ui.vertical(|ui| {
                    if ui.selectable_label(sel, RichText::new(&k.name).strong()).clicked() {
                        pick = Some(k.name.clone());
                    }
                    let dims = stamps::lookup(&k.sha).map(|s| s.dims()).unwrap_or((0, 0, 0));
                    let size = match k.kind {
                        StampKind::Height => format!("landform, {} x {} samples", dims.0, dims.1),
                        StampKind::Volume => format!("cave room, {}^3 cells", dims.0),
                        StampKind::Path => format!("tunnel, {} points", dims.0),
                    };
                    ui.weak(format!("{size}   used {used} time{}{}", if used == 1 { "" } else { "s" }, if k.saved { "" } else { "   (from the config; not in your library)" }));
                });
            });
        }
        if let Some(n) = pick {
            self.rename = n.clone();
            self.selected = Some(n);
            self.confirm_delete = false;
        }
        let Some(sel) = self.selected.clone().and_then(|n| all.iter().find(|k| k.name == n).cloned()) else { return ops };
        ui.separator();
        ui.label(RichText::new(format!("Stamp {}", sel.name)).strong());
        let used = uses_of(env.doc, &sel.sha);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(edit, egui::Button::new("Sculpt ...")).on_hover_text("Opens the sculpt window for this stamp.").clicked() {
                if let Some(s) = stamps::lookup(&sel.sha) {
                    self.sculpt = Some(Sculpt::new(sel.name.clone(), Some(sel.sha.clone()), (*s).clone()));
                }
            }
            if ui.add_enabled(edit, egui::Button::new("Duplicate")).on_hover_text("A copy under a new name.").clicked() {
                if let Some(s) = stamps::lookup(&sel.sha) {
                    self.add_new(&format!("{}-copy", sel.name), (*s).clone());
                }
            }
            if ui.add_enabled(edit && !sel.saved, egui::Button::new("Save to my library")).on_hover_text("Keeps a stamp that came with the config or a pack in the Studio's own folder.").clicked() {
                if let Some(s) = stamps::lookup(&sel.sha) {
                    if let Err(e) = save(&sel.name, &s) {
                        self.status = Some((false, e));
                    }
                }
            }
            crate::parts_ui::export_button(ui, crate::parts::Kind::Stamp, &sel.name);
            let can_delete = used.is_empty();
            if ui.add_enabled(edit && can_delete, egui::Button::new("Delete")).on_hover_text(if can_delete { "Removes the stamp from your library." } else { "In use: remove its entries first." }).clicked() {
                self.confirm_delete = true;
            }
            if self.confirm_delete {
                ui.colored_label(ui.visuals().warn_fg_color, "Delete it for good?");
                if ui.button("Yes, delete").clicked() {
                    forget(&sel.name);
                    self.selected = None;
                    self.confirm_delete = false;
                }
                if ui.button("No").clicked() {
                    self.confirm_delete = false;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add_enabled(edit && sel.saved, egui::TextEdit::singleline(&mut self.rename).desired_width(160.0));
            let ok = stamps::valid_name(&self.rename) && self.rename != sel.name && !all.iter().any(|k| k.name == self.rename);
            if ui.add_enabled(edit && sel.saved && ok, egui::Button::new("Rename")).on_hover_text("a-z 0-9 _ . - only. Entries that use the stamp keep working (they name it by its content).").clicked() {
                if let Some(s) = stamps::lookup(&sel.sha) {
                    forget(&sel.name);
                    let new = self.rename.clone();
                    if let Err(e) = save(&new, &s) {
                        self.status = Some((false, e));
                    } else {
                        // the entries show the new name
                        let mut edits = Vec::new();
                        for p in &used {
                            edits.push((format!("{p}.name"), Value::String(new.clone())));
                        }
                        if !edits.is_empty() {
                            ops.push(Op::Many(edits, "stamps:rename".into()));
                        }
                        self.selected = Some(new);
                    }
                }
            }
        });
        if used.is_empty() {
            ui.weak("Not used by any biome or carver yet. Add it on the Surface biomes page (a landform) or on a Stamps carver (a room or tunnel).");
        } else {
            ui.weak(format!("Used by: {}", used.iter().map(|p| p.trim_end_matches(".stamp").to_string()).collect::<Vec<_>>().join(", ")));
        }
        // the sculpt window
        if let Some(sc) = self.sculpt.as_mut() {
            match sc.window(ui.ctx(), edit) {
                SculptOut::None => {}
                SculptOut::Cancel => self.sculpt = None,
                SculptOut::Save { name, stamp, orig, update_uses } => {
                    // a new version that does not take over the old one's uses, while the old one is still used: a new name, so a pack
                    // never meets two stamps called alike
                    let still_used = orig.as_ref().is_some_and(|o| !uses_of(env.doc, o).is_empty());
                    let name = if !update_uses && still_used && all.iter().any(|k| k.name == name && Some(&k.sha) == orig.as_ref()) { unique_name(&name) } else { name };
                    match save(&name, &stamp) {
                        Ok(sha) => {
                            self.status = Some((true, format!("Saved {name} ({}).", &sha[..8])));
                            if let (true, Some(old)) = (update_uses, orig) {
                                let edits: Vec<(String, Value)> = uses_of(env.doc, &old).into_iter().map(|p| (format!("{p}.sha"), Value::String(sha.clone()))).collect();
                                if !edits.is_empty() {
                                    ops.push(Op::Many(edits, "stamps:update".into()));
                                }
                            }
                            self.selected = Some(name);
                        }
                        Err(e) => self.status = Some((false, e)),
                    }
                    self.sculpt = None;
                }
            }
        }
        ops
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the sculpt window

pub enum SculptOut {
    None,
    Cancel,
    Save { name: String, stamp: Stamp, orig: Option<String>, update_uses: bool },
}

struct Sculpt {
    name: String,
    orig: Option<String>,
    stamp: Stamp,
    undo: Vec<Shape>,
    redo: Vec<Shape>,
    orbit: Orbit,
    brush: Brush,
    h_brush: HeightBrush,
    v_brush: VolumeBrush,
    flat_to: f64,
    last_hit: Option<[f64; 3]>,
    stroking: bool,
    update_uses: bool,
    path_sel: Option<usize>,
    dragging_point: bool,
    dirty: bool,
    /// The surface voxels of a volume (cached while it is unchanged).
    surface: Vec<[f32; 3]>,
    surface_dirty: bool,
}

impl Sculpt {
    fn new(name: String, orig: Option<String>, stamp: Stamp) -> Self {
        let mut s = Sculpt {
            name,
            orig,
            undo: Vec::new(),
            redo: Vec::new(),
            orbit: Orbit::default(),
            brush: Brush::default(),
            h_brush: HeightBrush::Raise,
            v_brush: VolumeBrush::Carve,
            flat_to: 0.0,
            last_hit: None,
            stroking: false,
            update_uses: true,
            path_sel: None,
            dragging_point: false,
            dirty: false,
            surface: Vec::new(),
            surface_dirty: true,
            stamp,
        };
        let e = s.stamp.half_extent();
        s.orbit.dist = (e * 2.6).clamp(60.0, 900.0);
        s.brush.radius = (e * 0.18).clamp(6.0, 60.0);
        s
    }

    fn push_undo(&mut self) {
        self.undo.push(self.stamp.shape.clone());
        if self.undo.len() > 40 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn set_shape(&mut self, shape: Shape) {
        self.stamp = Stamp::new(shape);
        self.surface_dirty = true;
    }

    fn window(&mut self, ctx: &egui::Context, edit: bool) -> SculptOut {
        let mut out = SculptOut::None;
        let screen = ctx.content_rect();
        let mut open = true;
        egui::Window::new(format!("Sculpt: {}", self.name))
            .id(egui::Id::new("sculpt-window"))
            .open(&mut open)
            .collapsible(false)
            .movable(false)
            .fixed_rect(screen.shrink2(egui::vec2(60.0, 40.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // the left column: brush bar
                    ui.vertical(|ui| {
                        ui.set_width(210.0);
                        self.tools(ui, edit);
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        self.viewport(ui, edit);
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(edit, |ui| {
                        if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("Undo")).clicked() {
                            if let Some(s) = self.undo.pop() {
                                self.redo.push(self.stamp.shape.clone());
                                self.set_shape(s);
                            }
                        }
                        if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("Redo")).clicked() {
                            if let Some(s) = self.redo.pop() {
                                self.undo.push(self.stamp.shape.clone());
                                self.set_shape(s);
                            }
                        }
                    });
                    ui.checkbox(&mut self.update_uses, "Point the entries that use it at the new version").on_hover_text("Saving makes a new version of the stamp (a new content hash). Entries in the config name a version, so they keep the old one unless you update them here.");
                    if ui.add_enabled(edit, egui::Button::new(RichText::new("Save").strong())).clicked() {
                        out = SculptOut::Save { name: self.name.clone(), stamp: self.stamp.clone(), orig: self.orig.clone(), update_uses: self.update_uses };
                    }
                    if ui.button("Close without saving").clicked() {
                        out = SculptOut::Cancel;
                    }
                });
            });
        if !open {
            return SculptOut::Cancel;
        }
        out
    }

    fn tools(&mut self, ui: &mut Ui, edit: bool) {
        let kind = self.stamp.kind();
        ui.label(RichText::new(match kind {
            StampKind::Height => "Landform brushes",
            StampKind::Volume => "Cave room brushes",
            StampKind::Path => "Tunnel path",
        }).strong());
        match kind {
            StampKind::Height => {
                for b in HeightBrush::ALL {
                    ui.selectable_value(&mut self.h_brush, b, b.title()).on_hover_text(b.tip());
                }
            }
            StampKind::Volume => {
                for b in VolumeBrush::ALL {
                    ui.selectable_value(&mut self.v_brush, b, b.title()).on_hover_text(b.tip());
                }
            }
            StampKind::Path => {
                ui.weak("Click empty ground to add a point (at the height of the last one). Drag a point to move it; hold Shift to move it up and down. Click a point to give it a radius.");
            }
        }
        if kind != StampKind::Path {
            ui.add(egui::Slider::new(&mut self.brush.radius, 3.0..=80.0).text("Radius")).on_hover_text("Brush radius in blocks.");
            ui.add(egui::Slider::new(&mut self.brush.strength, 0.05..=1.0).text("Strength")).on_hover_text("How much one pass changes.");
            ui.add(egui::Slider::new(&mut self.brush.falloff, 0.0..=1.0).text("Falloff")).on_hover_text("0 = a hard-edged brush, 1 = soft all the way to the rim.");
            ui.checkbox(&mut self.brush.mirror_x, "Mirror X").on_hover_text("Paint the mirror image across the middle too.");
            ui.checkbox(&mut self.brush.mirror_z, "Mirror Z");
        } else if let Shape::Path { points } = &self.stamp.shape {
            if let Some(i) = self.path_sel.filter(|&i| i < points.len()) {
                let mut pts = points.clone();
                let mut changed = false;
                ui.label(format!("Point {} of {}", i + 1, pts.len()));
                changed |= ui.add_enabled(edit, egui::Slider::new(&mut pts[i].radius, 0.5..=16.0).text("Radius")).changed();
                ui.horizontal(|ui| {
                    if ui.add_enabled(edit && pts.len() > 1, egui::Button::new("Delete point")).clicked() {
                        pts.remove(i);
                        self.path_sel = None;
                        changed = true;
                    }
                });
                if changed {
                    self.push_undo();
                    self.set_shape(Shape::Path { points: pts });
                }
            } else {
                ui.weak(format!("{} of {} points", points.len(), stamps::MAX_PATH_POINTS));
            }
        }
        ui.separator();
        ui.label("Left drag: paint. Right drag (or Alt + left drag): turn the view. Scroll: zoom.").on_hover_text("The view orbits the middle of the stamp.");
        if ui.button("Reset view").clicked() {
            let e = self.stamp.half_extent();
            self.orbit = Orbit { dist: (e * 2.6).clamp(60.0, 900.0), ..Orbit::default() };
        }
        ui.separator();
        ui.label("Name");
        ui.weak(&self.name);
        if self.dirty {
            ui.weak("Unsaved changes.");
        }
    }

    fn viewport(&mut self, ui: &mut Ui, edit: bool) {
        let size = ui.available_size().max(egui::vec2(480.0, 360.0));
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(size.x.min(1400.0), (size.y - 44.0).max(300.0)), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_rgb(28, 32, 40));
        let vp = (rect.width(), rect.height());
        let alt = ui.input(|i| i.modifiers.alt);
        let shift = ui.input(|i| i.modifiers.shift);
        if resp.dragged_by(egui::PointerButton::Secondary) || (alt && resp.dragged_by(egui::PointerButton::Primary)) {
            let d = resp.drag_delta();
            self.orbit.orbit(d.x, d.y);
        }
        if resp.hovered() {
            let sc = crate::wheel::take(ui.ctx());
            if sc != 0.0 {
                self.orbit.zoom(sc);
            }
        }
        let local = |p: egui::Pos2| (p.x - rect.min.x, p.y - rect.min.y);
        let hover_ray = resp.hover_pos().map(|p| {
            let (sx, sy) = local(p);
            self.orbit.ray(sx, sy, vp)
        });
        let painting = edit && !alt && resp.dragged_by(egui::PointerButton::Primary);
        let started = edit && !alt && resp.drag_started_by(egui::PointerButton::Primary);
        let to_screen = |s: (f32, f32, f64)| egui::pos2(rect.min.x + s.0, rect.min.y + s.1);
        // ground grid for volumes and paths
        let kind = self.stamp.kind();
        if kind != StampKind::Height {
            let e = self.stamp.half_extent();
            let g = (e / 4.0).ceil().max(4.0) * 4.0;
            let mut a = -g;
            while a <= g + 0.1 {
                for (p0, p1) in [([a, 0.0, -g], [a, 0.0, g]), ([-g, 0.0, a], [g, 0.0, a])] {
                    if let (Some(s0), Some(s1)) = (self.orbit.project(p0, vp), self.orbit.project(p1, vp)) {
                        painter.line_segment([to_screen(s0), to_screen(s1)], egui::Stroke::new(1.0, Color32::from_gray(55)));
                    }
                }
                a += g / 4.0;
            }
        }
        let mut hit: Option<[f64; 3]> = None;
        match kind {
            StampKind::Height => {
                self.draw_height(&painter, rect, vp);
                if let Some((o, d)) = hover_ray {
                    hit = sculpt::pick_height(&self.stamp.shape, o, d);
                }
                self.paint_height(hit, started, painting, edit);
                if let Some(h) = hit {
                    self.ring(&painter, rect, vp, h);
                }
            }
            StampKind::Volume => {
                self.draw_volume(&painter, rect, vp);
                if let Some((o, d)) = hover_ray {
                    hit = Some(sculpt::pick_volume(&self.stamp, o, d));
                }
                self.paint_volume(hit, started, painting, edit);
                if let Some(h) = hit {
                    self.ring(&painter, rect, vp, h);
                }
            }
            StampKind::Path => {
                self.path_tool(ui, &painter, rect, vp, &resp, edit, shift, alt);
            }
        }
        if !painting && self.stroking {
            self.stroking = false;
            self.last_hit = None;
            match self.stamp.kind() {
                StampKind::Height => {
                    let mut sh = self.stamp.shape.clone();
                    sculpt::feather(&mut sh, 3);
                    self.stamp = Stamp::new(sh);
                }
                StampKind::Volume => {
                    let mut sh = self.stamp.shape.clone();
                    sculpt::seal(&mut sh);
                    self.set_shape(sh);
                }
                StampKind::Path => {}
            }
        }
    }

    fn ring(&self, painter: &egui::Painter, rect: egui::Rect, vp: (f32, f32), at: [f64; 3]) {
        let mut pts = Vec::new();
        for k in 0..=40 {
            let a = k as f64 / 40.0 * std::f64::consts::TAU;
            let (x, z) = (at[0] + self.brush.radius * a.cos(), at[2] + self.brush.radius * a.sin());
            let y = if self.stamp.kind() == StampKind::Height { sculpt::height_at(&self.stamp.shape, x, z).unwrap_or(at[1]) + 0.3 } else { at[1] };
            if let Some(s) = self.orbit.project([x, y, z], vp) {
                pts.push(egui::pos2(rect.min.x + s.0, rect.min.y + s.1));
            }
        }
        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, Color32::from_rgb(255, 220, 90))));
    }

    fn paint_height(&mut self, hit: Option<[f64; 3]>, started: bool, painting: bool, edit: bool) {
        let Some(h) = hit else { return };
        if !(edit && painting) {
            return;
        }
        if started || !self.stroking {
            self.push_undo();
            self.stroking = true;
            self.flat_to = h[1];
            self.last_hit = None;
        }
        let from = self.last_hit.unwrap_or(h);
        let dist = ((h[0] - from[0]).powi(2) + (h[2] - from[2]).powi(2)).sqrt();
        let step = (self.brush.radius * 0.3).max(1.0);
        let n = (dist / step).ceil().max(1.0) as usize;
        let mut shape = self.stamp.shape.clone();
        for i in 1..=n {
            let t = i as f64 / n as f64;
            sculpt::height_dab(&mut shape, self.h_brush, &self.brush, from[0] + (h[0] - from[0]) * t, from[2] + (h[2] - from[2]) * t, self.flat_to);
        }
        self.stamp = Stamp::new(shape);
        self.last_hit = Some(h);
    }

    fn paint_volume(&mut self, hit: Option<[f64; 3]>, started: bool, painting: bool, edit: bool) {
        let Some(h) = hit else { return };
        if !(edit && painting) {
            return;
        }
        if started || !self.stroking {
            self.push_undo();
            self.stroking = true;
            self.last_hit = None;
        }
        let from = self.last_hit.unwrap_or(h);
        let dist = ((h[0] - from[0]).powi(2) + (h[1] - from[1]).powi(2) + (h[2] - from[2]).powi(2)).sqrt();
        let step = (self.brush.radius * 0.5).max(1.0);
        if self.last_hit.is_some() && dist < step {
            return;
        }
        let n = (dist / step).ceil().max(1.0) as usize;
        let mut shape = self.stamp.shape.clone();
        for i in 1..=n {
            let t = i as f64 / n as f64;
            sculpt::volume_dab(&mut shape, self.v_brush, &self.brush, [from[0] + (h[0] - from[0]) * t, from[1] + (h[1] - from[1]) * t, from[2] + (h[2] - from[2]) * t]);
        }
        self.set_shape(shape);
        self.last_hit = Some(h);
    }

    fn draw_height(&self, painter: &egui::Painter, rect: egui::Rect, vp: (f32, f32)) {
        let Shape::Height { w, h, cell, unit, samples } = &self.stamp.shape else { return };
        let stride = (*w).max(*h).div_ceil(64).max(1);
        let (nx, nz) = ((*w - 1) / stride + 1, (*h - 1) / stride + 1);
        let idx = |i: usize, j: usize| ((j * stride).min(*h - 1)) * *w + (i * stride).min(*w - 1);
        let (mx, mz) = ((*w as f64 - 1.0) * 0.5, (*h as f64 - 1.0) * 0.5);
        let hi = samples.iter().map(|&v| v.abs()).max().unwrap_or(1).max(8) as f64 / *unit as f64;
        let pos = |i: usize, j: usize| {
            let k = idx(i, j);
            let (x, z) = ((i * stride).min(*w - 1) as f64, (j * stride).min(*h - 1) as f64);
            [(x - mx) * *cell as f64, samples[k] as f64 / *unit as f64, (z - mz) * *cell as f64]
        };
        let light = [0.4, 0.8, 0.35];
        let mut mesh = egui::Mesh::default();
        let mut vert = vec![None; nx * nz];
        for j in 0..nz {
            for i in 0..nx {
                let p = pos(i, j);
                let (l, r, u, d) = (pos(i.saturating_sub(1), j), pos((i + 1).min(nx - 1), j), pos(i, j.saturating_sub(1)), pos(i, (j + 1).min(nz - 1)));
                let n = {
                    let a = [r[0] - l[0], r[1] - l[1], r[2] - l[2]];
                    let b = [d[0] - u[0], d[1] - u[1], d[2] - u[2]];
                    let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
                    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-9);
                    // (the cross of x then z points down; flip it)
                    [-c[0] / len, -c[1] / len, -c[2] / len]
                };
                let lam = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
                let shade = 0.32 + 0.68 * lam;
                let t = (p[1] / hi).clamp(-1.0, 1.0);
                let base = if t >= 0.0 { [lerp(96.0, 190.0, t), lerp(150.0, 160.0, t), lerp(80.0, 130.0, t)] } else { [lerp(96.0, 70.0, -t), lerp(150.0, 100.0, -t), lerp(80.0, 140.0, -t)] };
                let color = Color32::from_rgb((base[0] * shade) as u8, (base[1] * shade) as u8, (base[2] * shade) as u8);
                if let Some(s) = self.orbit.project(p, vp) {
                    mesh.colored_vertex(egui::pos2(rect.min.x + s.0, rect.min.y + s.1), color);
                    vert[j * nx + i] = Some((mesh.vertices.len() - 1) as u32);
                }
            }
        }
        // back to front: the far cells first
        let eye = self.orbit.eye();
        let xs: Vec<usize> = if eye[0] > 0.0 { (0..nx - 1).collect() } else { (0..nx - 1).rev().collect() };
        let zs: Vec<usize> = if eye[2] > 0.0 { (0..nz - 1).collect() } else { (0..nz - 1).rev().collect() };
        for &j in &zs {
            for &i in &xs {
                if let (Some(a), Some(b), Some(c), Some(d)) = (vert[j * nx + i], vert[j * nx + i + 1], vert[(j + 1) * nx + i], vert[(j + 1) * nx + i + 1]) {
                    mesh.add_triangle(a, b, c);
                    mesh.add_triangle(b, d, c);
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    fn draw_volume(&mut self, painter: &egui::Painter, rect: egui::Rect, vp: (f32, f32)) {
        let Shape::Volume { n, cell, sd, .. } = &self.stamp.shape else { return };
        if self.surface_dirty {
            let n = *n;
            let m = (n - 1) as f32 * 0.5;
            let at = |x: usize, y: usize, z: usize| sd[(y * n + z) * n + x];
            self.surface.clear();
            for y in 1..n - 1 {
                for z in 1..n - 1 {
                    for x in 1..n - 1 {
                        if at(x, y, z) <= 0 && (at(x - 1, y, z) > 0 || at(x + 1, y, z) > 0 || at(x, y - 1, z) > 0 || at(x, y + 1, z) > 0 || at(x, y, z - 1) > 0 || at(x, y, z + 1) > 0) {
                            self.surface.push([(x as f32 - m) * *cell as f32, (y as f32 - m) * *cell as f32, (z as f32 - m) * *cell as f32]);
                        }
                    }
                }
            }
            self.surface_dirty = false;
        }
        let mut pts: Vec<(f64, egui::Pos2, f32)> = self
            .surface
            .iter()
            .filter_map(|p| {
                let s = self.orbit.project([p[0] as f64, p[1] as f64, p[2] as f64], vp)?;
                let k = (vp.1 as f64 * 0.5) / 25f64.to_radians().tan();
                Some((s.2, egui::pos2(rect.min.x + s.0, rect.min.y + s.1), (*cell as f64 * 0.75 * k / s.2).max(1.0) as f32))
            })
            .collect();
        pts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let d0 = self.orbit.dist;
        for (z, p, r) in pts {
            let t = (1.0 - (z - d0 * 0.6) / (d0 * 0.9)).clamp(0.2, 1.0) as f32;
            painter.circle_filled(p, r, Color32::from_rgba_unmultiplied((150.0 * t) as u8 + 40, (200.0 * t) as u8 + 20, (255.0 * t) as u8, 230));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn path_tool(&mut self, ui: &Ui, painter: &egui::Painter, rect: egui::Rect, vp: (f32, f32), resp: &egui::Response, edit: bool, shift: bool, alt: bool) {
        let Shape::Path { points } = &self.stamp.shape else { return };
        let mut pts = points.clone();
        let to = |s: (f32, f32, f64)| egui::pos2(rect.min.x + s.0, rect.min.y + s.1);
        // the tube
        let poly = self.stamp.path_poly();
        let line: Vec<egui::Pos2> = poly.iter().filter_map(|p| self.orbit.project([p[0], p[1], p[2]], vp).map(to)).collect();
        painter.add(egui::Shape::line(line, egui::Stroke::new(3.0, Color32::from_rgb(120, 190, 255))));
        let k = (vp.1 as f64 * 0.5) / 25f64.to_radians().tan();
        let mut screen = Vec::new();
        for (i, p) in pts.iter().enumerate() {
            if let Some(s) = self.orbit.project([p.x as f64, p.y as f64, p.z as f64], vp) {
                let r = (p.radius as f64 * k / s.2) as f32;
                let c = to(s);
                let sel = self.path_sel == Some(i);
                painter.circle_stroke(c, r.max(3.0), egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 190, 255, 120)));
                painter.circle_filled(c, 5.0, if sel { Color32::from_rgb(255, 220, 90) } else { Color32::WHITE });
                screen.push((i, c));
            }
        }
        if !edit || alt {
            return;
        }
        let near = |pos: egui::Pos2| screen.iter().map(|(i, c)| (*i, c.distance(pos))).filter(|(_, d)| *d < 10.0).min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)).map(|(i, _)| i);
        let pos = resp.interact_pointer_pos();
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.dragging_point = false;
            if let Some(i) = pos.and_then(near) {
                self.path_sel = Some(i);
                self.dragging_point = true;
                self.push_undo();
            }
        }
        if self.dragging_point && resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some(i), Some(p)) = (self.path_sel, pos) {
                if i < pts.len() {
                    let (sx, sy) = (p.x - rect.min.x, p.y - rect.min.y);
                    if shift {
                        // vertical: the pointer's height change moves the point up and down
                        let d = ui.input(|i| i.pointer.delta());
                        pts[i].y -= d.y * (self.orbit.dist as f32 / vp.1.max(1.0)) * 0.9;
                    } else {
                        // on the horizontal plane through the point
                        let (o, d) = self.orbit.ray(sx, sy, vp);
                        if d[1].abs() > 1e-4 {
                            let t = (pts[i].y as f64 - o[1]) / d[1];
                            if t > 0.0 {
                                pts[i].x = (o[0] + d[0] * t).clamp(-200.0, 200.0) as f32;
                                pts[i].z = (o[2] + d[2] * t).clamp(-200.0, 200.0) as f32;
                            }
                        }
                    }
                    pts[i].y = pts[i].y.clamp(-120.0, 120.0);
                    self.set_shape(Shape::Path { points: pts });
                }
            }
        } else if resp.clicked_by(egui::PointerButton::Primary) {
            if let Some(p) = pos {
                if let Some(i) = near(p) {
                    self.path_sel = Some(i);
                } else if pts.len() < stamps::MAX_PATH_POINTS {
                    let (sx, sy) = (p.x - rect.min.x, p.y - rect.min.y);
                    let (o, d) = self.orbit.ray(sx, sy, vp);
                    let y = pts.last().map_or(0.0, |l| l.y as f64);
                    if d[1].abs() > 1e-4 {
                        let t = (y - o[1]) / d[1];
                        if t > 0.0 {
                            self.push_undo();
                            let radius = pts.last().map_or(3.0, |l| l.radius);
                            pts.push(PathPoint { x: (o[0] + d[0] * t).clamp(-200.0, 200.0) as f32, y: y as f32, z: (o[2] + d[2] * t).clamp(-200.0, 200.0) as f32, radius });
                            self.path_sel = Some(pts.len() - 1);
                            self.set_shape(Shape::Path { points: pts });
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.dragging_point = false;
        }
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// S2: a short file under a sha's name (a write cut short) is written again instead of being kept for ever.
    #[test]
    fn a_torn_version_file_is_repaired_by_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"the stamp bytes".to_vec();
        let sha = mc_worldgen_config::canonical::sha256_hex(&bytes);
        std::fs::create_dir_all(dir.path().join(VERSIONS)).unwrap();
        let kept = dir.path().join(VERSIONS).join(format!("{sha}.stamp"));
        std::fs::write(&kept, &bytes[..4]).unwrap();
        write_files(dir.path(), "rock", &sha, &bytes).unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), bytes);
        assert_eq!(std::fs::read(dir.path().join("rock.stamp")).unwrap(), bytes);
        // an intact one is left alone, and no temporary file stays behind
        write_files(dir.path(), "rock", &sha, &bytes).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join(VERSIONS)).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "tmp")).collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn references_are_found_by_sha_with_their_paths() {
        let doc = json!({"band_biomes": [{"stamps": [{"stamp": {"name": "a", "sha": "x1"}, "spacing": 256}, {"stamp": {"name": "b", "sha": "x2"}}]}],
                         "carvers": {"extra": [{"stamps": [{"stamp": {"name": "a", "sha": "x1"}}]}]}});
        assert_eq!(uses_of(&doc, "x1"), vec!["band_biomes[0].stamps[0].stamp".to_string(), "carvers.extra[0].stamps[0].stamp".to_string()]);
        assert_eq!(uses_of(&doc, "x2").len(), 1);
        assert!(uses_of(&doc, "nope").is_empty());
    }

    #[test]
    fn a_re_sculpted_stamp_keeps_the_old_versions_bytes_for_a_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let old = sculpt::new_height(HeightPreset::Cone, 32, 4, 20.0);
        let new = sculpt::new_height(HeightPreset::Cone, 32, 4, 33.0);
        let (old_bytes, new_bytes) = (old.encode(), new.encode());
        let (old_sha, new_sha) = (mc_worldgen_config::canonical::sha256_hex(&old_bytes), mc_worldgen_config::canonical::sha256_hex(&new_bytes));
        assert_ne!(old_sha, new_sha);
        write_files(tmp.path(), "mesa", &old_sha, &old_bytes).unwrap();
        write_files(tmp.path(), "mesa", &new_sha, &new_bytes).unwrap();
        assert_eq!(std::fs::read(tmp.path().join("mesa.stamp")).unwrap(), new_bytes, "the name points at the newest");
        assert!(tmp.path().join(VERSIONS).join(format!("{old_sha}.stamp")).is_file(), "the old content is still there");
        // a restart: the library is read again, and both shas are loadable
        assert_eq!(register_versions(tmp.path()), 2);
        assert!(stamps::raw(&old_sha).is_some() && stamps::raw(&new_sha).is_some());
        assert_eq!(register_versions(&tmp.path().join("nothing")), 0);
    }

    #[test]
    fn marker_circles_follow_the_generators_placement() {
        let stamp = sculpt::new_height(HeightPreset::Cone, 32, 4, 20.0);
        let sha = stamps::register(&stamp.encode()).unwrap();
        let entry = StampScatter { spacing: 128, chance: 1.0, ..StampScatter::new(StampRef { name: "c".into(), sha }) };
        set_markers(vec![Marker { owner: 7, index: 0, entry: entry.clone() }]);
        let circles = marker_circles(99, [0.0, 0.0, 600.0, 600.0]);
        assert!(circles.len() >= 16, "{}", circles.len());
        let set = stamps::ScatterSet::new(99, 7, 0, std::slice::from_ref(&entry), stamps::Want::Height).unwrap();
        // a circle's centre is where the generator puts a stamp: the height there is the stamp's peak-ish
        let (cx, cz, _, _) = circles[circles.len() / 2];
        let mut out = vec![0.0];
        set.heights(cx, cz, 1, 1, 4.0, None, &mut out);
        assert!(out[0] > 5.0, "{}", out[0]);
        set_markers(Vec::new());
    }
}
