//! Custom features in the Studio (the feature builder, `custom_features` in the config): one group per feature with its variants, the primitives of
//! each variant (kind, mode, size and offset ranges, yaw, noise, block mix), the variation block and the placement rules. Every edit is a
//! whole-feature `Op::Set` built from the parsed definition, so the document keeps what it does not name. The pure builders
//! (`add_feature_op`, `edit`, `preset_op`) are tested without a window.
//!
//! The block pickers list the common blocks by name and take any other id by number (the Studio has no full block name table yet).
//!
//! Beside the settings each feature shows its live 3D preview (`feature_preview.rs`): sample copies on the ground of its placement.

use egui::{self, Ui};
use mc_worldgen_config::custom_features::{
    library, presets, Axis, CustomFeature, FeatureVariant, MixEntry, PrimKind, PrimMode, Primitive, Replace, Spread, Water, Where, MAX_CUSTOM_FEATURES, MAX_FEATURE_MIX, MAX_FEATURE_PRIMITIVES, MAX_FEATURE_VARIANTS,
};
use serde_json::{json, Value};

use crate::model::get;
use crate::ui_pages::{Cx, Op};

const TIP_SIZE: &str = "The full width, height and depth of the primitive in blocks. Each copy draws its own size from the range (from .. to).";
const TIP_OFFSET: &str = "Where the centre sits relative to the anchor, in blocks. y = 0 is the first layer above the ground. Each copy draws its own.";
const TIP_YAW: &str = "Turns the primitive about the vertical axis, in degrees. Each copy draws its own angle from the range.";
const TIP_NOISE: &str = "How lumpy the surface is (0 = smooth, 1 = very rough). A blob is always at least 0.35.";
const TIP_CHANCE: &str = "The chance that this primitive is part of a copy. Use it for optional parts (a side lump, a branch).";
const TIP_MODE: &str = "Add puts blocks in. Carve cuts away the shape built so far (a hollow, a tunnel for an arch). Later primitives can fill it again.";
const TIP_MIX: &str = "What it is made of. With several blocks, each block of the shape rolls one of them by its weight (60 / 30 / 10 gives that share). Block 0 leaves gaps.";
const TIP_WEIGHT: &str = "How often this variant is picked, relative to the others of the feature.";
const TIP_ROTATE: &str = "Turn each copy by a random multiple of 90 degrees.";
const TIP_MIRROR: &str = "Mirror about half of the copies.";
const TIP_SCALE: &str = "Multiplies the sizes and offsets of the primitives. Each copy draws its own scale from the range.";
const TIP_EROSION: &str = "The chance that a block with an air neighbour is dropped after the build (0 = clean edges, 0.3 = weathered).";
const TIP_BIOMES: &str = "The biome of the anchor column must be one of these (none = any biome).";
const TIP_SPREAD: &str = "Lattice: at most one point per cell of the given size, accepted with the chance. Per chunk: a number of points in every chunk that passes the chance.";
const TIP_SPACING: &str = "Size of the lattice cell (blocks): at most one point per cell, so this sets how far apart copies can be.";
const TIP_CHANCE_CELL: &str = "The chance that a cell (a chunk, for per chunk) has points at all, before the placement tests remove some.";
const TIP_WHERE: &str = "On the ground, on the sea floor, on a cave floor, hanging from a cave ceiling (upside down), or floating above the ground. Cave features are made after the caves are carved.";
const TIP_SINK: &str = "Blocks the anchor sinks into the ground (negative lifts the copy off it). Each copy draws its own from the range.";
const TIP_HEIGHT: &str = "How far above the ground (or the sea) a floating copy hangs.";
const TIP_SLOPE: &str = "The steepest ground under the footprint: the biggest height difference (blocks) between 4-block grid columns. Surface and sea floor only.";
const TIP_WATER: &str = "Avoid: not where the ground is under water. Allow: anywhere. Only: only under water (the sea floor always is).";
const TIP_DEPTH: &str = "How deep the water over the ground may be, in blocks (for 'only in water' and the sea floor).";
const TIP_YRANGE: &str = "The y of the anchor must lie in this range. Use it to keep cave features near the surface or deep down.";
const TIP_CLUSTER: &str = "Makes a group of copies round each point: a count range and the radius (blocks) they are scattered in.";
const TIP_REPLACE: &str = "What a copy may overwrite. By default only air, water and plants: the ground stays, so a sunk copy looks embedded.";
const TIP_TOP: &str = "The top layer: a block of this primitive with nothing over it in the finished copy becomes one of these (grass on a mound, snow on a rock). Block 0 keeps the block as it is.";
const TIP_DRAPE: &str = "Every column of the copy is moved up or down to the ground of its own column (up to 6 blocks). For flat things: a flower patch, scree, a ring of mushrooms.";
const TIP_DRAPE_ON: &str = "A column is only written where its ground block is one of these (none = any ground).";
const TIP_FOOT: &str = "A column whose lowest block hangs over air or water is extended down by up to this many blocks, so the copy is rooted on uneven ground.";

/// The common blocks the pickers name.
pub const BLOCKS: &[(i32, &str)] = &[
    (1, "Stone"),
    (2, "Grass"),
    (3, "Dirt"),
    (4, "Cobblestone"),
    (5, "Planks"),
    (7, "Bedrock"),
    (12, "Sand"),
    (13, "Gravel"),
    (17, "Log"),
    (18, "Leaves"),
    (20, "Glass"),
    (24, "Sandstone"),
    (35, "Wool"),
    (41, "Gold block"),
    (42, "Iron block"),
    (43, "Double slab"),
    (45, "Bricks"),
    (48, "Mossy cobblestone"),
    (49, "Obsidian"),
    (57, "Diamond block"),
    (79, "Ice"),
    (80, "Snow block"),
    (82, "Clay"),
    (87, "Netherrack"),
    (89, "Glowstone"),
    (98, "Stone bricks"),
    (110, "Mycelium"),
    (112, "Nether brick"),
    (121, "End stone"),
    (159, "Stained clay"),
    (172, "Hardened clay"),
];

pub fn block_label(id: i32) -> String {
    if id == 0 {
        return "Air (gap)".into();
    }
    BLOCKS.iter().find(|b| b.0 == id).map_or_else(|| format!("Block {id}"), |b| format!("{} ({id})", b.1))
}

/// The edit that sets feature `i` after `change` (one that does not parse gives `None`).
#[cfg(test)]
pub fn edit(cur: &Value, i: usize, change: impl FnOnce(&mut CustomFeature)) -> Option<Op> {
    let path = format!("custom_features[{i}]");
    let mut f: CustomFeature = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    change(&mut f);
    Some(Op::Set(path, serde_json::to_value(&f).ok()?))
}

/// The salt of the feature entry `v` at list position `i` (what seeds its points): its own, else its position.
fn salt_of(v: &Value, i: usize) -> u64 {
    v.get("salt").and_then(Value::as_u64).unwrap_or(i as u64)
}

/// A salt no feature of the list has (one past the highest), for a feature that is added or copied: removing another feature never moves its
/// points, and two features never share a pattern.
pub fn next_salt(cur: &Value) -> u64 {
    arr_of(cur).iter().enumerate().map(|(i, v)| salt_of(v, i) + 1).max().unwrap_or(0)
}

fn arr_of(cur: &Value) -> &[Value] {
    get(cur, "custom_features").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The list without feature `i`. Every feature keeps its points: the ones after it get their position as an explicit salt first.
pub fn remove_feature_op(cur: &Value, i: usize) -> Op {
    let mut v = arr_of(cur).to_vec();
    if i < v.len() {
        v.remove(i);
        for (j, e) in v.iter_mut().enumerate().skip(i) {
            if let Some(o) = e.as_object_mut() {
                o.entry("salt").or_insert_with(|| json!(j as u64 + 1));
            }
        }
    }
    Op::Set("custom_features".into(), Value::Array(v))
}

/// The name of a copy of `name` ("... copy", kept within the 40 characters a feature name may have).
pub fn copy_name(name: &str) -> String {
    let stem: String = name.chars().take(40 - " copy".len()).collect();
    format!("{stem} copy")
}

/// `feature` appended to the list (with a salt of its own).
pub fn push_feature_op(cur: &Value, feature: &CustomFeature) -> Op {
    let mut v = get(cur, "custom_features").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut feature = feature.clone();
    feature.salt = Some(next_salt(cur));
    v.push(serde_json::to_value(&feature).unwrap_or(Value::Null));
    Op::Set("custom_features".into(), Value::Array(v))
}

/// A new blank feature (one sphere) at the end of the list.
pub fn add_feature_op(cur: &Value) -> Op {
    let n = get(cur, "custom_features").and_then(Value::as_array).map_or(0, Vec::len);
    let mut f = CustomFeature::new();
    f.name = format!("Feature {}", n + 1);
    push_feature_op(cur, &f)
}

/// A preset (by id) appended to the list.
pub fn preset_op(cur: &Value, id: &str) -> Option<Op> {
    let (_, f) = presets().into_iter().find(|p| p.0 == id)?;
    Some(push_feature_op(cur, &f))
}

fn range_f32(ui: &mut Ui, label: &str, r: &mut [f32; 2], lo: f32, hi: f32, speed: f64, tip: &str) {
    ui.label(label);
    ui.add(egui::DragValue::new(&mut r[0]).range(lo..=hi).speed(speed).prefix("from ")).on_hover_text(tip);
    ui.add(egui::DragValue::new(&mut r[1]).range(lo..=hi).speed(speed).prefix("to ")).on_hover_text(tip);
    if r[1] < r[0] {
        r[1] = r[0];
    }
}

fn range_i32(ui: &mut Ui, label: &str, r: &mut [i32; 2], lo: i32, hi: i32, tip: &str) {
    ui.label(label);
    ui.add(egui::DragValue::new(&mut r[0]).range(lo..=hi).prefix("from ")).on_hover_text(tip);
    ui.add(egui::DragValue::new(&mut r[1]).range(lo..=hi).prefix("to ")).on_hover_text(tip);
    if r[1] < r[0] {
        r[1] = r[0];
    }
}

fn block_combo(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, block: &mut i32) {
    egui::ComboBox::from_id_salt(salt).width(150.0).selected_text(block_label(*block)).show_ui(ui, |ui| {
        ui.selectable_value(block, 0, "Air (gap)");
        for (id, name) in BLOCKS {
            ui.selectable_value(block, *id, format!("{name} ({id})"));
        }
    });
    ui.add(egui::DragValue::new(block).range(0..=255).prefix("id ")).on_hover_text("Any other block id (0 = a gap).");
}

fn mix_editor(ui: &mut Ui, salt: &str, mix: &mut Vec<MixEntry>) {
    let total: f32 = mix.iter().map(|m| m.weight.max(0.0)).sum();
    let n = mix.len();
    let mut remove = None;
    for (k, m) in mix.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            block_combo(ui, (salt, "blk", k), &mut m.block);
            let mut meta = m.meta as i32;
            ui.add(egui::DragValue::new(&mut meta).range(0..=15).prefix("meta ")).on_hover_text("Block data (the wood type of a log, the colour of wool).");
            m.meta = meta as u8;
            ui.add(egui::DragValue::new(&mut m.weight).range(0.0..=1000.0).speed(0.5).prefix("weight ")).on_hover_text(TIP_MIX);
            if total > 0.0 {
                ui.weak(format!("{:.0} %", 100.0 * m.weight.max(0.0) / total));
            }
            if n > 1 && ui.small_button("x").on_hover_text("Remove this block from the mix").clicked() {
                remove = Some(k);
            }
        });
    }
    if let Some(k) = remove {
        mix.remove(k);
    }
    if mix.len() < MAX_FEATURE_MIX && ui.small_button("Add a block to the mix").on_hover_text(TIP_MIX).clicked() {
        mix.push(MixEntry::new(4, 0, 1.0));
    }
}

/// One primitive; returns what the row asks for (move up, move down, remove, duplicate).
fn primitive_editor(ui: &mut Ui, salt: &str, p: &mut Primitive, n: usize, k: usize) -> Option<RowAction> {
    let mut action = None;
    ui.group(|ui| {
        ui.horizontal(|ui| {
            ui.label(format!("{}.", k + 1));
            egui::ComboBox::from_id_salt((salt, "kind")).width(150.0).selected_text(p.kind.title()).show_ui(ui, |ui| {
                for kind in PrimKind::ALL {
                    ui.selectable_value(&mut p.kind, kind, kind.title());
                }
            });
            egui::ComboBox::from_id_salt((salt, "mode")).width(70.0).selected_text(if p.mode == PrimMode::Add { "Add" } else { "Carve" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut p.mode, PrimMode::Add, "Add");
                ui.selectable_value(&mut p.mode, PrimMode::Carve, "Carve");
            })
            .response
            .on_hover_text(TIP_MODE);
            if p.kind.has_axis() {
                egui::ComboBox::from_id_salt((salt, "axis")).width(110.0).selected_text(p.axis.title()).show_ui(ui, |ui| {
                    for a in Axis::ALL {
                        ui.selectable_value(&mut p.axis, a, a.title());
                    }
                })
                .response
                .on_hover_text("The axis of the cylinder, cone, line or ring. The size along it is its length (the thickness of a ring).");
            }
            if p.kind == PrimKind::Cone {
                ui.checkbox(&mut p.flip, "tip down").on_hover_text("The tip points to the low end instead of the high one (stalactites).");
            }
            if ui.add_enabled(k > 0, egui::Button::new("up").small()).clicked() {
                action = Some(RowAction::Up);
            }
            if ui.add_enabled(k + 1 < n, egui::Button::new("down").small()).clicked() {
                action = Some(RowAction::Down);
            }
            if ui.add_enabled(n < MAX_FEATURE_PRIMITIVES, egui::Button::new("copy").small()).clicked() {
                action = Some(RowAction::Copy);
            }
            if ui.add_enabled(n > 1, egui::Button::new("remove").small()).clicked() {
                action = Some(RowAction::Remove);
            }
        });
        ui.horizontal_wrapped(|ui| range_f32(ui, "size x", &mut p.size[0], 0.5, 24.0, 0.25, TIP_SIZE));
        ui.horizontal_wrapped(|ui| range_f32(ui, "size y", &mut p.size[1], 0.5, 24.0, 0.25, TIP_SIZE));
        ui.horizontal_wrapped(|ui| range_f32(ui, "size z", &mut p.size[2], 0.5, 24.0, 0.25, TIP_SIZE));
        ui.horizontal_wrapped(|ui| range_f32(ui, "offset x", &mut p.offset[0], -12.0, 12.0, 0.25, TIP_OFFSET));
        ui.horizontal_wrapped(|ui| range_f32(ui, "offset y", &mut p.offset[1], -12.0, 12.0, 0.25, TIP_OFFSET));
        ui.horizontal_wrapped(|ui| range_f32(ui, "offset z", &mut p.offset[2], -12.0, 12.0, 0.25, TIP_OFFSET));
        ui.horizontal_wrapped(|ui| {
            range_f32(ui, "yaw", &mut p.yaw, -360.0, 360.0, 1.0, TIP_YAW);
            ui.add(egui::DragValue::new(&mut p.noise).range(0.0..=1.0).speed(0.01).prefix("noise ")).on_hover_text(TIP_NOISE);
            ui.add(egui::DragValue::new(&mut p.chance).range(0.0..=1.0).speed(0.01).prefix("chance ")).on_hover_text(TIP_CHANCE);
        });
        ui.label("Material").on_hover_text(TIP_MIX);
        mix_editor(ui, &format!("{salt}-mix"), &mut p.material);
        let mut top_on = !p.top.is_empty();
        if ui.checkbox(&mut top_on, "Top layer").on_hover_text(TIP_TOP).changed() {
            if top_on {
                p.top = vec![MixEntry::new(2, 0, 1.0)];
            } else {
                p.top.clear();
            }
        }
        if !p.top.is_empty() {
            mix_editor(ui, &format!("{salt}-top"), &mut p.top);
        }
    });
    action
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowAction {
    Up,
    Down,
    Copy,
    Remove,
}

fn apply_row<T: Clone>(list: &mut Vec<T>, k: usize, a: RowAction) {
    match a {
        RowAction::Up if k > 0 => list.swap(k, k - 1),
        RowAction::Down if k + 1 < list.len() => list.swap(k, k + 1),
        RowAction::Copy => {
            let c = list[k].clone();
            list.insert(k + 1, c);
        }
        RowAction::Remove if list.len() > 1 => {
            list.remove(k);
        }
        _ => {}
    }
}

type Stats = Option<(usize, usize, usize, usize)>;

/// [`build_stats`], kept per feature (by its JSON text) so the page does not build every feature's sample copy on every frame.
fn sample_stats(f: &CustomFeature) -> Stats {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, Stats>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let Ok(key) = serde_json::to_string(f) else { return build_stats(f) };
    if let Some(s) = CACHE.with(|c| c.borrow().get(&key).copied()) {
        return s;
    }
    let s = build_stats(f);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 256 {
            c.clear();
        }
        c.insert(key, s);
    });
    s
}

/// The size of a sample copy of a feature: `(blocks, width, height, depth)` of the first of a few copies, a quick check that the shape builds.
fn build_stats(f: &CustomFeature) -> Stats {
    if f.variants.is_empty() {
        return None;
    }
    let g = mc_core::custom_feature::build_grid(f, 0, 12345);
    let n = g.count();
    if n == 0 {
        return Some((0, 0, 0, 0));
    }
    let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
    for (x, y, z, _, _) in g.blocks() {
        for (a, v) in [x, y, z].into_iter().enumerate() {
            lo[a] = lo[a].min(v);
            hi[a] = hi[a].max(v);
        }
    }
    Some((n, (hi[0] - lo[0] + 1) as usize, (hi[1] - lo[1] + 1) as usize, (hi[2] - lo[2] + 1) as usize))
}

fn variation_editor(ui: &mut Ui, e: &mut CustomFeature) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut e.variation.rotate, "rotate").on_hover_text(TIP_ROTATE);
        ui.checkbox(&mut e.variation.mirror, "mirror").on_hover_text(TIP_MIRROR);
        range_f32(ui, "scale", &mut e.variation.scale, 0.25, 3.0, 0.01, TIP_SCALE);
        ui.add(egui::DragValue::new(&mut e.variation.erosion).range(0.0..=1.0).speed(0.01).prefix("erosion ")).on_hover_text(TIP_EROSION);
    });
}

fn placement_editor(ui: &mut Ui, e: &mut CustomFeature, i: usize, biomes: &[(i64, String)]) {
    let pl = &mut e.placement;
    ui.horizontal(|ui| {
        ui.label("Biomes").on_hover_text(TIP_BIOMES);
        crate::surface::id_list_of(ui, biomes, ("cf-biomes", i), &mut pl.biomes);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Spread").on_hover_text(TIP_SPREAD);
        egui::ComboBox::from_id_salt(("cf-spread", i)).width(110.0).selected_text(if pl.spread == Spread::Lattice { "Lattice" } else { "Per chunk" }).show_ui(ui, |ui| {
            ui.selectable_value(&mut pl.spread, Spread::Lattice, "Lattice");
            ui.selectable_value(&mut pl.spread, Spread::PerChunk, "Per chunk");
        })
        .response
        .on_hover_text(TIP_SPREAD);
        if pl.spread == Spread::Lattice {
            ui.add(egui::DragValue::new(&mut pl.spacing).range(8..=1024).speed(1.0).prefix("spacing ").suffix(" blocks")).on_hover_text(TIP_SPACING);
        } else {
            let mut c = [pl.count[0] as i32, pl.count[1] as i32];
            range_i32(ui, "points", &mut c, 0, 16, "How many points each chunk gets.");
            pl.count = [c[0] as u32, c[1] as u32];
        }
        ui.add(egui::DragValue::new(&mut pl.chance).range(0.0..=1.0).speed(0.01).prefix("chance ")).on_hover_text(TIP_CHANCE_CELL);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Where").on_hover_text(TIP_WHERE);
        egui::ComboBox::from_id_salt(("cf-where", i)).width(160.0).selected_text(pl.place.title()).show_ui(ui, |ui| {
            for w in Where::ALL {
                ui.selectable_value(&mut pl.place, w, w.title());
            }
        })
        .response
        .on_hover_text(TIP_WHERE);
        range_i32(ui, "sink", &mut pl.sink, -16, 16, TIP_SINK);
    });
    if pl.place == Where::Floating {
        ui.horizontal_wrapped(|ui| range_i32(ui, "height above the ground", &mut pl.height, 0, 128, TIP_HEIGHT));
    }
    if !pl.place.is_cave() {
        ui.horizontal_wrapped(|ui| {
            let mut slope_on = pl.slope_max.is_some();
            ui.checkbox(&mut slope_on, "Slope limit").on_hover_text(TIP_SLOPE);
            let mut s = pl.slope_max.unwrap_or(3);
            ui.add_enabled(slope_on, egui::DragValue::new(&mut s).range(0..=64).suffix(" blocks"));
            pl.slope_max = slope_on.then_some(s);
            egui::ComboBox::from_id_salt(("cf-water", i)).width(110.0).selected_text(match pl.water {
                Water::Avoid => "avoid water",
                Water::Allow => "allow water",
                Water::Only => "only in water",
            }).show_ui(ui, |ui| {
                ui.selectable_value(&mut pl.water, Water::Avoid, "avoid water");
                ui.selectable_value(&mut pl.water, Water::Allow, "allow water");
                ui.selectable_value(&mut pl.water, Water::Only, "only in water");
            })
            .response
            .on_hover_text(TIP_WATER);
            if pl.effective_water() == Water::Only {
                range_i32(ui, "water depth", &mut pl.water_depth, 0, 128, TIP_DEPTH);
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        let mut on = pl.y_range.is_some();
        ui.checkbox(&mut on, "Height range").on_hover_text(TIP_YRANGE);
        let mut r = pl.y_range.unwrap_or([5, 60]);
        ui.add_enabled(on, egui::DragValue::new(&mut r[0]).range(-128..=511).prefix("from y "));
        ui.add_enabled(on, egui::DragValue::new(&mut r[1]).range(-128..=511).prefix("to y "));
        if r[1] < r[0] {
            r[1] = r[0];
        }
        pl.y_range = on.then_some(r);
    });
    ui.horizontal_wrapped(|ui| {
        let mut on = pl.cluster.is_some();
        ui.checkbox(&mut on, "Clusters").on_hover_text(TIP_CLUSTER);
        let mut c = pl.cluster.unwrap_or_default();
        let mut cnt = [c.count[0] as i32, c.count[1] as i32];
        ui.add_enabled_ui(on, |ui| {
            range_i32(ui, "copies", &mut cnt, 1, 12, TIP_CLUSTER);
            ui.add(egui::DragValue::new(&mut c.radius).range(0.0..=32.0).speed(0.25).prefix("radius ").suffix(" blocks")).on_hover_text(TIP_CLUSTER);
        });
        c.count = [cnt[0] as u32, cnt[1] as u32];
        pl.cluster = on.then_some(c);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("May overwrite").on_hover_text(TIP_REPLACE);
        egui::ComboBox::from_id_salt(("cf-replace", i)).width(180.0).selected_text(pl.replace.title()).show_ui(ui, |ui| {
            for r in [Replace::Soft, Replace::Ground, Replace::Anything] {
                ui.selectable_value(&mut pl.replace, r, r.title());
            }
        })
        .response
        .on_hover_text(TIP_REPLACE);
        ui.add(egui::DragValue::new(&mut pl.foot).range(0..=8).prefix("foot ").suffix(" blocks")).on_hover_text(TIP_FOOT);
    });
    if matches!(pl.place, Where::Surface | Where::SeaFloor) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut pl.drape, "Follow the ground").on_hover_text(TIP_DRAPE);
            if pl.drape {
                ui.label("only on").on_hover_text(TIP_DRAPE_ON);
                let mut remove = None;
                for (k, b) in pl.drape_on.iter_mut().enumerate() {
                    block_combo(ui, ("cf-drape-on", i, k), b);
                    *b = (*b).max(1);
                    if ui.small_button("x").on_hover_text("Remove this ground block").clicked() {
                        remove = Some(k);
                    }
                }
                if let Some(k) = remove {
                    pl.drape_on.remove(k);
                }
                if pl.drape_on.len() < 8 && ui.small_button("Add a ground block").on_hover_text(TIP_DRAPE_ON).clicked() {
                    pl.drape_on.push(2);
                }
            }
        });
    } else {
        pl.drape = false;
    }
    if !pl.drape {
        pl.drape_on.clear();
    }
}

/// The settings of one feature (name, variants, variation, placement); edits go into `e`.
fn feature_editor(ui: &mut Ui, e: &mut CustomFeature, i: usize, biomes: &[(i64, String)]) {
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(170.0).hint_text("name"));
        ui.checkbox(&mut e.hidden, "hidden").on_hover_text("A hidden feature stays in the document but is not generated.");
        if let Some((n, w, h, d)) = sample_stats(e) {
            ui.weak(format!("sample copy: {n} blocks, {w} x {h} x {d}"));
        }
    });
    let mut vrow: Option<(usize, RowAction)> = None;
    let nv = e.variants.len();
    for (vi, v) in e.variants.iter_mut().enumerate() {
        let title = format!("Variant {}{}", vi + 1, if v.name.is_empty() { String::new() } else { format!(": {}", v.name) });
        egui::CollapsingHeader::new(title).id_salt(("cf-variant", i, vi)).default_open(nv == 1 || vi == 0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut v.name).desired_width(120.0).hint_text("variant name"));
                ui.add(egui::DragValue::new(&mut v.weight).range(0.0..=1000.0).speed(0.1).prefix("weight ")).on_hover_text(TIP_WEIGHT);
                if ui.add_enabled(vi > 0, egui::Button::new("up").small()).clicked() {
                    vrow = Some((vi, RowAction::Up));
                }
                if ui.add_enabled(vi + 1 < nv, egui::Button::new("down").small()).clicked() {
                    vrow = Some((vi, RowAction::Down));
                }
                if ui.add_enabled(nv < MAX_FEATURE_VARIANTS, egui::Button::new("copy").small()).clicked() {
                    vrow = Some((vi, RowAction::Copy));
                }
                if ui.add_enabled(nv > 1, egui::Button::new("remove").small()).clicked() {
                    vrow = Some((vi, RowAction::Remove));
                }
            });
            let np = v.primitives.len();
            let mut prow: Option<(usize, RowAction)> = None;
            for (k, p) in v.primitives.iter_mut().enumerate() {
                if let Some(a) = primitive_editor(ui, &format!("cf{i}-{vi}-{k}"), p, np, k) {
                    prow = Some((k, a));
                }
            }
            if let Some((k, a)) = prow {
                apply_row(&mut v.primitives, k, a);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Add");
                for kind in PrimKind::ALL {
                    if ui.add_enabled(np < MAX_FEATURE_PRIMITIVES, egui::Button::new(kind.title()).small()).clicked() {
                        v.primitives.push(Primitive::new(kind));
                    }
                }
            });
        });
    }
    if let Some((vi, a)) = vrow {
        apply_row(&mut e.variants, vi, a);
    }
    if ui.add_enabled(nv < MAX_FEATURE_VARIANTS, egui::Button::new("Add a variant").small()).on_hover_text("Another shape of the same feature; each copy picks one by weight.").clicked() {
        e.variants.push(FeatureVariant::new(vec![Primitive::new(PrimKind::Sphere)]));
    }
    ui.collapsing("Variation", |ui| variation_editor(ui, e));
    ui.collapsing("Where it stands", |ui| placement_editor(ui, e, i, biomes));
}

/// A feature group at least this wide shows its preview beside the settings (narrower: above them).
const WIDE: f32 = 720.0;

/// The "Custom features" block of the placement page.
pub fn features_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    // (an entry that does not parse keeps its place, so every row edits the feature it shows)
    let list: Vec<Option<CustomFeature>> = get(cx.cur, "custom_features").and_then(Value::as_array).map(|a| a.iter().map(|v| serde_json::from_value(v.clone()).ok()).collect()).unwrap_or_default();
    let column = crate::surface::column_biomes(cx.cur);
    let all = crate::surface::all_biomes(cx.cur);
    crate::vertical::collapsing_open(ui, "Custom features (feature builder: boulders, rock piles, fallen logs, arches...)", "sec-custom-features", |ui| {
        ui.weak("Build a feature from shapes (spheres, boxes, cylinders, cones, lines, blobs), give the sizes as ranges so every copy differs, and scatter it with placement rules. Copies are pure functions of the seed, so one across a chunk border is whole.");
        for (i, f) in list.iter().enumerate() {
            let Some(f) = f else {
                ui.group(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Custom feature {}: this entry could not be read (a newer or hand-edited file?). It is kept as it is.", i + 1));
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this feature").small()).clicked() {
                        ops.push(remove_feature_op(cx.cur, i));
                    }
                });
                continue;
            };
            let mut e = f.clone();
            // (a biome the feature already names stays in its list, so it can be taken out)
            let mut biomes = column.clone();
            biomes.extend(all.iter().filter(|(id, _)| e.placement.biomes.contains(&(*id as i32)) && !column.iter().any(|(c, _)| c == id)).map(|(id, n)| (*id, format!("{n} (never a column biome)"))));
            ui.group(|ui| {
                let preview_id = egui::Id::new(("feature-preview", i));
                if ui.available_width() >= WIDE {
                    // the settings on the left, the live preview beside them
                    let pw = (ui.available_width() * 0.38).clamp(260.0, 520.0);
                    ui.horizontal_top(|ui| {
                        let sw = (ui.available_width() - pw - ui.spacing().item_spacing.x * 3.0).max(240.0);
                        ui.vertical(|ui| {
                            ui.set_width(sw);
                            ui.add_enabled_ui(!cx.read_only, |ui| feature_editor(ui, &mut e, i, &biomes));
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.set_width(pw);
                            crate::feature_preview::panel(ui, preview_id, &e);
                        });
                    });
                } else {
                    egui::CollapsingHeader::new("Preview").id_salt(("cf-preview", i)).default_open(true).show(ui, |ui| crate::feature_preview::panel(ui, preview_id, &e));
                    ui.add_enabled_ui(!cx.read_only, |ui| feature_editor(ui, &mut e, i, &biomes));
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this feature").small()).clicked() {
                        ops.push(remove_feature_op(cx.cur, i));
                    }
                    crate::parts_ui::export_button(ui, crate::parts::Kind::Feature, &crate::parts::named(crate::parts::Kind::Feature, &f.name, i));
                    if ui.add_enabled(!cx.read_only && list.len() < MAX_CUSTOM_FEATURES, egui::Button::new("Duplicate").small()).clicked() {
                        let mut copy = f.clone();
                        copy.name = copy_name(&copy.name);
                        ops.push(push_feature_op(cx.cur, &copy));
                    }
                });
                for p in cx.issues.iter().filter(|p| p.path.starts_with(&format!("custom_features[{i}]"))) {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{}: {}", p.path, p.message));
                }
            });
            if e != *f {
                if let Ok(v) = serde_json::to_value(&e) {
                    ops.push(Op::Set(format!("custom_features[{i}]"), v));
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            let room = !cx.read_only && list.len() < MAX_CUSTOM_FEATURES;
            if ui.add_enabled(room, egui::Button::new("Add a feature")).on_hover_text("A blank feature with one sphere.").clicked() {
                ops.push(add_feature_op(cx.cur));
            }
            ui.label("or start from the library");
            // one list per shelf of the library; hovering an entry shows what it is
            let lib = library();
            let mut groups: Vec<&'static str> = Vec::new();
            for p in &lib {
                if !groups.contains(&p.group) {
                    groups.push(p.group);
                }
            }
            ui.add_enabled_ui(room, |ui| {
                for g in groups {
                    egui::ComboBox::from_id_salt(("cf-library", g)).selected_text(g).show_ui(ui, |ui| {
                        for p in lib.iter().filter(|p| p.group == g) {
                            if ui.selectable_label(false, p.feature.name.as_str()).on_hover_text(p.about).clicked() {
                                if let Some(op) = preset_op(cx.cur, p.id) {
                                    ops.push(op);
                                }
                            }
                        }
                    });
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn add_preset_and_edit_keep_the_document_valid() {
        let cur = json!({});
        let Op::Set(path, v) = add_feature_op(&cur) else { panic!() };
        assert_eq!(path, "custom_features");
        let cur = json!({ "custom_features": v });
        let op = edit(&cur, 0, |f| f.placement.chance = 0.25).unwrap();
        let Op::Set(p, v) = op else { panic!() };
        assert_eq!(p, "custom_features[0]");
        let f: CustomFeature = serde_json::from_value(v).unwrap();
        assert_eq!(f.placement.chance, 0.25);
        assert!(edit(&cur, 3, |_| {}).is_none());
        let mut all = vec![f];
        for (id, _) in presets() {
            let Some(Op::Set(_, Value::Array(list))) = preset_op(&json!({}), id) else { panic!("{id}") };
            all.push(serde_json::from_value(list[0].clone()).unwrap());
        }
        assert!(preset_op(&cur, "nope").is_none());
        // (the library holds more features than one config may: a config's worth at a time)
        for part in all.chunks(MAX_CUSTOM_FEATURES) {
            let g = mc_worldgen_config::GenConfig { custom_features: part.to_vec(), ..Default::default() };
            let issues = mc_worldgen_config::validate(&g);
            assert!(issues.is_empty(), "{issues:?}");
        }
    }

    #[test]
    fn rows_move_copy_and_remove_but_never_empty_a_list() {
        let mut v = vec![1, 2, 3];
        apply_row(&mut v, 2, RowAction::Up);
        assert_eq!(v, [1, 3, 2]);
        apply_row(&mut v, 0, RowAction::Down);
        assert_eq!(v, [3, 1, 2]);
        apply_row(&mut v, 0, RowAction::Up);
        assert_eq!(v, [3, 1, 2]);
        apply_row(&mut v, 1, RowAction::Copy);
        assert_eq!(v, [3, 1, 1, 2]);
        apply_row(&mut v, 3, RowAction::Remove);
        assert_eq!(v, [3, 1, 1]);
        let mut one = vec![9];
        apply_row(&mut one, 0, RowAction::Remove);
        assert_eq!(one, [9]);
    }

    #[test]
    fn the_sample_check_and_the_block_names() {
        let (n, w, h, d) = sample_stats(&CustomFeature::new()).unwrap();
        // (the second call comes from the cache and is the same)
        assert_eq!(sample_stats(&CustomFeature::new()), build_stats(&CustomFeature::new()));
        assert!(n > 5 && w >= 2 && h >= 2 && d >= 2);
        let mut empty = CustomFeature::new();
        empty.variants.clear();
        assert!(sample_stats(&empty).is_none());
        assert_eq!(block_label(0), "Air (gap)");
        assert_eq!(block_label(48), "Mossy cobblestone (48)");
        assert_eq!(block_label(99), "Block 99");
        assert!(library().iter().all(|p| !p.feature.name.is_empty() && !p.about.is_empty()));
    }

    #[test]
    fn a_feature_shows_its_live_preview_beside_or_above_its_settings() {
        use crate::feature_preview::FeaturePreview;
        use std::sync::{Arc, Mutex};
        let Some(Op::Set(_, list)) = preset_op(&json!({}), "mossy_boulder") else { panic!() };
        let (cur, vanilla) = (json!({ "custom_features": list }), json!({}));
        let cx = Cx { cur: &cur, vanilla: &vanilla, issues: &[], read_only: false, focus_ore: None, reg_names: &[] };
        let ctx = egui::Context::default();
        for narrow in [false, true] {
            let mut ops = Vec::new();
            crate::ui_pages::test_frame(&ctx, |ui| {
                if narrow {
                    ui.set_max_width(400.0);
                }
                features_section(ui, &cx, &mut ops);
            });
            assert!(ops.is_empty(), "drawing the section (narrow {narrow}) edits nothing: {:?}", ops.len());
        }
        let state: Option<Arc<Mutex<FeaturePreview>>> = ctx.data_mut(|d| d.get_temp(egui::Id::new(("feature-preview", 0usize))));
        let state = state.expect("the preview keeps its state");
        let p = state.lock().unwrap();
        assert_eq!(p.view.grown, 1, "grown once, the second frame shows the same feature");
        assert!(p.view.scene.grew >= 1);
    }
}

#[cfg(test)]
mod salt_tests {
    use super::*;

    fn list(v: &Value) -> Vec<Value> {
        get(v, "custom_features").and_then(Value::as_array).cloned().unwrap_or_default()
    }

    fn apply(cur: &mut Value, op: impl FnOnce(&Value) -> Op) {
        let Op::Set(p, v) = op(cur) else { panic!("a Set") };
        crate::model::set(cur, &p, v).unwrap();
    }

    #[test]
    fn a_new_feature_gets_a_free_salt_and_removing_one_pins_the_later_ones() {
        let mut cur = json!({});
        for _ in 0..3 {
            apply(&mut cur, add_feature_op);
        }
        let salts = |c: &Value| list(c).iter().map(|v| v.get("salt").and_then(Value::as_u64)).collect::<Vec<_>>();
        assert_eq!(salts(&cur), [Some(0), Some(1), Some(2)]);
        // a pack made before the salt: no keys, the position seeds the points
        let mut old = json!({"custom_features": [{"name": "a"}, {"name": "b"}, {"name": "c"}]});
        assert_eq!(next_salt(&old), 3);
        apply(&mut old, |c| remove_feature_op(c, 0));
        let names: Vec<String> = list(&old).iter().map(|v| v["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["b", "c"]);
        assert_eq!(salts(&old), [Some(1), Some(2)], "b and c keep the points they had at positions 1 and 2");
        // a feature added after that does not take a salt in use
        apply(&mut old, add_feature_op);
        assert_eq!(salts(&old), [Some(1), Some(2), Some(3)]);
        // removing the last one or one out of range changes nothing else
        let before = list(&old);
        apply(&mut old, |c| remove_feature_op(c, 9));
        assert_eq!(list(&old), before);
        apply(&mut cur, |c| remove_feature_op(c, 2));
        assert_eq!(salts(&cur), [Some(0), Some(1)]);
    }

    #[test]
    fn a_copy_name_stays_within_the_name_limit() {
        assert_eq!(copy_name("rock"), "rock copy");
        let long = "x".repeat(40);
        let c = copy_name(&long);
        assert!(c.chars().count() <= 40 && c.ends_with(" copy"), "{c}");
    }
}
