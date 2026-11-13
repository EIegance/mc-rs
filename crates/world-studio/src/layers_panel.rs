//! ST-LAYERS-UI: the Layers panel. The ground of a surface biome and the recipe of a cave carver are stacks of layers (`BandBiome.layers`,
//! `ExtraCarver.cave_layers`, see `mc-worldgen-config/src/layers.rs`); this module edits them like an image editor does: a list (the layer
//! applied last on top), an eye per layer, drag to reorder, add / duplicate / delete, a name, a blend mode, a strength slider, masks with a
//! small picture each, and the numbers of the layer's kind under a plain-language strip that says what the kind does.
//!
//! It replaces the node graph editor (`graph_ui.rs`, removed). A document that still holds a graph is offered the migration once when it opens
//! (convert to layers, or keep the graph as one Legacy layer); the graph data type and its evaluator stay, so old files generate as before.
//!
//! Every edit is an [`Op::Set`] on the document (a whole-list set for add / duplicate / delete / reorder, a single value for a slider), so the
//! undo history, the validator and the hash work as for every other field. The functions that build the edits are pure; the drawing calls them.
//! Reordering, duplicating and deleting pin the noise seed of every layer that changes position (`salt`), so a layer keeps its look when it moves.

use egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use mc_worldgen_config::layers::{AUTO_SALT_BASE, MAX_CAVE_MASKS};
use mc_worldgen_config::{
    cave_layers_from_graph, layers_from_graph, BandBiome, BiomeShaping, CaveLayer, CaveMask, Cliffs, Combine, CurvePoint, CurveSource, Easing, ExtraCarver, GenConfig, InteriorRise, LayerBlend, LayerKind, LayerMask, MaskMode, NoiseLayer,
    NoiseShape, SummitNoise, Terraces, TerrainLayer, MAX_CAVE_LAYERS, MAX_CURVE_POINTS, MAX_LAYERS,
};
use serde_json::{json, Value};

use crate::knob_preview as kp;
use crate::model::get;
use crate::schema::Kind;
use crate::ui_pages::{control_ex, Cx, Op};

macro_rules! to_json {
    ($v:expr) => {
        serde_json::from_str::<Value>(&serde_json::to_string(&$v).expect("serialises")).expect("parses")
    };
}

const ROW_H: f32 = 36.0;
const THUMB_PX: f32 = 28.0;
/// The most masks a terrain layer takes (the validator's limit).
const MAX_MASKS: usize = mc_worldgen_config::layers::MAX_LAYER_MASKS;

// ---------------------------------------------------------------------------------------------------------------------------------
// where a stack lives

/// The object of the document that holds a stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    /// `band_biomes[2]`, `carvers.extra[1]`, `deep.carvers.extra[0]`.
    pub path: String,
    /// Terrain layers of a biome (else the cave layers of a carver).
    pub terrain: bool,
    /// Terrain: the biome id. Caves: the carver's index in its list.
    pub biome: i32,
}

impl Stack {
    pub fn biome(cur: &Value, i: usize) -> Option<Self> {
        let id = get(cur, &format!("band_biomes[{i}].id"))?.as_i64()? as i32;
        Some(Self { path: format!("band_biomes[{i}]"), terrain: true, biome: id })
    }

    pub fn carver(root: &str, i: usize) -> Self {
        Self { path: format!("{root}[{i}]"), terrain: false, biome: i as i32 }
    }

    pub fn field(&self) -> &'static str {
        if self.terrain {
            "layers"
        } else {
            "cave_layers"
        }
    }

    pub fn list_path(&self) -> String {
        format!("{}.{}", self.path, self.field())
    }

    pub fn layer_path(&self, j: usize) -> String {
        format!("{}[{j}]", self.list_path())
    }

    pub fn max(&self) -> usize {
        if self.terrain {
            MAX_LAYERS
        } else {
            MAX_CAVE_LAYERS
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// pure edits of a stack

/// What both kinds of layer share, so one set of list edits serves the two stacks.
pub trait Item: Clone {
    /// The layers of a document value (`None` when it does not parse).
    fn list_from(v: &Value) -> Option<Vec<Self>>;
    /// A list of layers as the document stores it.
    fn list_to(l: &[Self]) -> Value;
    fn name(&self) -> &str;
    fn name_mut(&mut self) -> &mut String;
    fn visible(&self) -> bool;
    /// The title when the layer has no name.
    fn title(&self) -> String;
    /// The second line of its row.
    fn subtitle(&self) -> String;
    /// The layer moved from stack position `old` to `new`: it keeps the noise it had (the seed variants default to the position).
    fn repin(&mut self, old: usize, new: usize);

    fn shown_name(&self) -> String {
        if self.name().is_empty() {
            self.title()
        } else {
            self.name().to_string()
        }
    }
}

fn auto(i: usize, slot: u32) -> u32 {
    AUTO_SALT_BASE + 8 * i as u32 + slot
}

fn uses_salt(k: &LayerKind) -> bool {
    matches!(k, LayerKind::Noise { .. } | LayerKind::Cliffs(_) | LayerKind::Rise(_) | LayerKind::Curve { input: CurveSource::Noise { .. }, .. })
}

impl Item for TerrainLayer {
    fn list_from(v: &Value) -> Option<Vec<Self>> {
        serde_json::from_value(v.clone()).ok()
    }
    fn list_to(l: &[Self]) -> Value {
        to_json!(l)
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn name_mut(&mut self) -> &mut String {
        &mut self.name
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn title(&self) -> String {
        self.kind.title().to_string()
    }
    fn subtitle(&self) -> String {
        if matches!(self.kind, LayerKind::Curve { input: CurveSource::Y, .. }) {
            return format!("{}  (before everything)", self.kind.title());
        }
        let blend = if self.kind.is_modifier() { "Modifier" } else { kp::blend_title(self.blend) };
        let masks = if self.masks.is_empty() { String::new() } else { format!(", {} mask{}", self.masks.len(), if self.masks.len() == 1 { "" } else { "s" }) };
        format!("{}  {}  {:.0} %{}", self.kind.title(), blend, self.strength * 100.0, masks)
    }
    fn repin(&mut self, old: usize, new: usize) {
        if old == new {
            return;
        }
        if uses_salt(&self.kind) {
            let own = self.salt.unwrap_or_else(|| auto(old, 0));
            self.salt = (own != auto(new, 0)).then_some(own);
        }
        for (k, m) in self.masks.iter_mut().enumerate() {
            if let LayerMask::Noise { salt, .. } = m {
                let own = salt.unwrap_or_else(|| auto(old, 1 + k as u32));
                *salt = (own != auto(new, 1 + k as u32)).then_some(own);
            }
        }
    }
}

impl Item for CaveLayer {
    fn list_from(v: &Value) -> Option<Vec<Self>> {
        serde_json::from_value(v.clone()).ok()
    }
    fn list_to(l: &[Self]) -> Value {
        to_json!(l)
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn name_mut(&mut self) -> &mut String {
        &mut self.name
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn title(&self) -> String {
        if self.layer.ridge { "Ridged noise" } else { "Noise" }.to_string()
    }
    fn subtitle(&self) -> String {
        let n = &self.layer;
        let op = match n.op {
            Combine::Add => "Add",
            Combine::Min => "Both",
            Combine::Max => "Either",
            Combine::Subtract => "Cut away",
        };
        format!("{}  scale {:.0}, above {:.2}{}", op, n.scale[0], n.threshold, if self.masks.is_empty() { String::new() } else { format!(", {} mask{}", self.masks.len(), if self.masks.len() == 1 { "" } else { "s" }) })
    }
    fn repin(&mut self, old: usize, new: usize) {
        if old == new {
            return;
        }
        let own = self.salt.unwrap_or(old as u32);
        self.salt = (own != new as u32).then_some(own);
        for (k, m) in self.masks.iter_mut().enumerate() {
            if let CaveMask::Noise { salt, .. } = m {
                let own = salt.unwrap_or(1000 + 4 * old as u32 + k as u32);
                *salt = (own != 1000 + 4 * new as u32 + k as u32).then_some(own);
            }
        }
    }
}

/// The stack of the document (empty when the key is absent).
pub fn read<T: Item>(cur: &Value, st: &Stack) -> Vec<T> {
    get(cur, &st.list_path()).and_then(T::list_from).unwrap_or_default()
}

/// The edit that puts `list` on the owner.
pub fn write<T: Item>(st: &Stack, list: &[T]) -> Op {
    Op::Set(st.list_path(), T::list_to(list))
}

/// Rebuilds a list from `(old position, layer)` pairs; every layer that moved keeps its noise.
fn reindex<T: Item>(order: Vec<(usize, T)>) -> Vec<T> {
    order
        .into_iter()
        .enumerate()
        .map(|(new, (old, mut t))| {
            t.repin(old, new);
            t
        })
        .collect()
}

/// Appends a layer (on top of the stack). Returns its position.
pub fn add_layer<T: Item>(list: &mut Vec<T>, l: T) -> usize {
    list.push(l);
    list.len() - 1
}

/// A copy of layer `j` right above it (same noise). Returns the copy's position.
pub fn duplicate_layer<T: Item>(list: &mut Vec<T>, j: usize) -> Option<usize> {
    if j >= list.len() {
        return None;
    }
    let mut copy = list[j].clone();
    if !copy.name().is_empty() {
        let n = format!("{} copy", copy.name());
        *copy.name_mut() = n.chars().take(48).collect();
    }
    let mut order: Vec<(usize, T)> = std::mem::take(list).into_iter().enumerate().collect();
    order.insert(j + 1, (j, copy));
    *list = reindex(order);
    Some(j + 1)
}

/// Removes layer `j`.
pub fn delete_layer<T: Item>(list: &mut Vec<T>, j: usize) -> bool {
    if j >= list.len() {
        return false;
    }
    let mut order: Vec<(usize, T)> = std::mem::take(list).into_iter().enumerate().collect();
    order.remove(j);
    *list = reindex(order);
    true
}

/// Moves layer `from` to position `to` (the others shift).
pub fn move_layer<T: Item>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= list.len() || to >= list.len() || from == to {
        return false;
    }
    let mut order: Vec<(usize, T)> = std::mem::take(list).into_iter().enumerate().collect();
    let x = order.remove(from);
    order.insert(to, x);
    *list = reindex(order);
    true
}

/// The ways to start a terrain layer: (key, label, one line).
pub const TERRAIN_KINDS: &[(&str, &str, &str)] = &[
    ("noise", "Noise (hills)", "Smooth random hills and valleys"),
    ("ridged", "Ridged noise (mountains)", "Sharp crests like a mountain range"),
    ("billow", "Billow noise (rolling)", "Soft round humps"),
    ("curve", "Curve of a noise", "Decide how tall each noise value becomes"),
    ("interior_curve", "Curve by distance from the edge", "Height by how deep inside the biome"),
    ("rise", "Interior rise", "A mountain that grows toward the middle of the biome"),
    ("cliffs", "Cliffs", "A high and a low level with a cliff between"),
    ("terraces", "Terraces", "Flat steps like rice terraces"),
    ("peak", "Peak height", "Make the crests reach a height"),
    ("overhang", "Overhang", "Ledges and arches"),
    ("warp", "Height warp", "Push the ground up or down by its height"),
    ("stamps", "Stamps", "Sculpted shapes from the library"),
    ("cone", "Volcano cone", "A volcano around a region's centre: a gradual cone with a crater"),
    ("plateau", "Plateau (mesa)", "A flat tableland with stepped flanks and canyons"),
];

/// A new terrain layer of the named kind with usable starting numbers.
pub fn new_terrain_layer(key: &str) -> Option<TerrainLayer> {
    let pts = |v: &[(f32, f32)]| v.iter().map(|&(at, offset)| CurvePoint { at, offset }).collect::<Vec<_>>();
    let noise = |shape, name: &str, scale, octaves, amp| TerrainLayer::new(LayerKind::Noise { shape, scale, octaves, amplitude: amp, warp: 0.0 }).named(name);
    Some(match key {
        "noise" => noise(NoiseShape::Plain, "Hills", 256.0, 3, 24.0),
        "ridged" => noise(NoiseShape::Ridged, "Mountains", 320.0, 4, 60.0),
        "billow" => noise(NoiseShape::Billow, "Rolling hills", 200.0, 3, 20.0),
        "curve" => TerrainLayer::new(LayerKind::Curve { input: CurveSource::Noise { scale: 320.0, octaves: 2, warp: 0.0 }, points: pts(&[(-1.0, -8.0), (0.0, 0.0), (1.0, 24.0)]), smooth: true }).named("Curve"),
        "interior_curve" => TerrainLayer::new(LayerKind::Curve { input: CurveSource::Interior { cap: 128.0 }, points: pts(&[(0.0, 0.0), (64.0, 16.0), (128.0, 48.0)]), smooth: true }).named("Edge to middle"),
        "rise" => TerrainLayer::new(LayerKind::Rise(InteriorRise::new(8.0, 96.0, 48.0))).named("Rise"),
        "cliffs" => TerrainLayer::new(LayerKind::Cliffs(Cliffs { scale: 400.0, height: 24.0, threshold: 0.5, sharpness: 0.8 })).named("Cliffs"),
        "terraces" => TerrainLayer::new(LayerKind::Terraces(Terraces { step: 8.0, smoothness: 0.25 })).named("Terraces"),
        "peak" => TerrainLayer::new(LayerKind::Peak { y: 110 }).named("Peak height"),
        "overhang" => TerrainLayer::new(LayerKind::Overhang { amount: 1.0 }).named("Overhang"),
        "warp" => TerrainLayer::new(LayerKind::Curve { input: CurveSource::Y, points: pts(&[(0.0, 0.0), (256.0, 0.0)]), smooth: false }).named("Height warp"),
        "stamps" => TerrainLayer::new(LayerKind::Stamps { stamps: Vec::new() }).named("Stamps"),
        "plateau" => TerrainLayer::new(LayerKind::Plateau(mc_worldgen_config::PlateauSpec::default())).named("Plateau"),
        "cone" => TerrainLayer::new(LayerKind::Cone(mc_worldgen_config::ConeSpec { region: 1, ..Default::default() })).named("Volcano cone"),
        _ => return None,
    })
}

/// A new cave layer (the first one starts the cave; later ones are "both").
pub fn new_cave_layer(first: bool) -> CaveLayer {
    let mut n = NoiseLayer::blobs(24.0, 0.6);
    n.op = if first { Combine::Add } else { Combine::Min };
    CaveLayer::new(n)
}

/// The layers of a starter graph (`mountains`, `mesa`, `islands`).
pub fn starter_layers(name: &str) -> Option<Vec<TerrainLayer>> {
    Some(layers_from_graph(&mc_worldgen_config::graph::starter_terrain(name)?))
}

pub const TERRAIN_STARTERS: &[(&str, &str)] = &[("mountains", "Mountains"), ("mesa", "Mesa"), ("islands", "Islands")];

/// The default mask of a type (`height`, `slope`, `noise`, `interior`, `ocean`, `region`).
pub fn new_mask(key: &str) -> Option<LayerMask> {
    Some(match key {
        "height" => LayerMask::Height { min: 70.0, max: 200.0, fade: 16.0 },
        "slope" => LayerMask::Slope { min: 0.5, max: 4.0, fade: 0.25 },
        "noise" => LayerMask::Noise { scale: 256.0, octaves: 2, threshold: 0.0, fade: 0.3, salt: None },
        "interior" => LayerMask::Interior { start: 0.0, full: 64.0 },
        "ocean" => LayerMask::OceanDistance { min: 0.0, max: 48.0, fade: 16.0 },
        "region" => LayerMask::Region { field: "inside".into(), min: 0.5, max: 1.0, fade: 0.25 },
        _ => return None,
    })
}

pub const MASK_KINDS: &[(&str, &str)] = &[("height", "Height"), ("slope", "Slope"), ("noise", "Noise patches"), ("interior", "Distance from the edge"), ("ocean", "Distance from the sea"), ("region", "Region")];

fn mask_title(m: &LayerMask) -> &'static str {
    match m {
        LayerMask::Height { .. } => "Height",
        LayerMask::Slope { .. } => "Slope",
        LayerMask::Noise { .. } => "Noise patches",
        LayerMask::Interior { .. } => "Distance from the edge",
        LayerMask::Biome { .. } => "Biome",
        LayerMask::OceanDistance { .. } => "Distance from the sea",
        LayerMask::Region { .. } => "Region",
        LayerMask::Painted { .. } => "Painted",
    }
}

/// The edit that appends a mask to layer `j` of a terrain stack (at most four).
pub fn add_mask_edit(cur: &Value, st: &Stack, j: usize, key: &str) -> Option<Op> {
    let m = new_mask(key)?;
    let mut ms: Vec<LayerMask> = serde_json::from_value(get(cur, &format!("{}.masks", st.layer_path(j))).cloned().unwrap_or(json!([]))).ok()?;
    if ms.len() >= MAX_MASKS {
        return None;
    }
    ms.push(m);
    Some(Op::Set(format!("{}.masks", st.layer_path(j)), to_json!(ms)))
}

/// The edit that removes mask `k` of layer `j`.
pub fn remove_mask_edit(cur: &Value, st: &Stack, j: usize, k: usize) -> Option<Op> {
    let path = format!("{}.masks", st.layer_path(j));
    let mut ms: Vec<Value> = get(cur, &path)?.as_array()?.clone();
    if k >= ms.len() {
        return None;
    }
    ms.remove(k);
    Some(Op::Set(path, Value::Array(ms)))
}

/// The edit that appends a cave mask (`height` or `noise`) to cave layer `j` (at most two); `rows` is the carver's `(min_y, max_y)`.
pub fn add_cave_mask_edit(cur: &Value, st: &Stack, j: usize, key: &str, rows: (i32, i32)) -> Option<Op> {
    let m = match key {
        "height" => CaveMask::Height { min: rows.0 as f32, max: rows.1 as f32, fade: 4.0 },
        "noise" => CaveMask::Noise { scale: 24.0, octaves: 2, threshold: 0.5, fade: 0.2, salt: None },
        _ => return None,
    };
    let path = format!("{}.masks", st.layer_path(j));
    let mut ms: Vec<CaveMask> = serde_json::from_value(get(cur, &path).cloned().unwrap_or(json!([]))).ok()?;
    if ms.len() >= MAX_CAVE_MASKS {
        return None;
    }
    ms.push(m);
    Some(Op::Set(path, to_json!(ms)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// migration of node graphs

/// How a graph is carried over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Migrate {
    /// A chain becomes layers (the very same terrain); a graph that is not a chain becomes one Legacy layer.
    Convert,
    /// The whole graph becomes one Legacy layer.
    KeepLegacy,
}

/// How many objects of the document still hold a node graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub biomes: usize,
    /// Recipe carvers with a graph.
    pub carvers: usize,
}

impl Pending {
    pub fn any(&self) -> bool {
        self.biomes + self.carvers > 0
    }
}

const CARVER_ROOTS: [&str; 2] = ["carvers.extra", "deep.carvers.extra"];

fn list(cur: &Value, path: &str) -> Vec<Value> {
    get(cur, path).and_then(Value::as_array).cloned().unwrap_or_default()
}

pub fn pending(cur: &Value) -> Pending {
    let biomes = list(cur, "band_biomes").iter().filter(|b| b.get("graph").is_some()).count();
    let carvers = CARVER_ROOTS.iter().map(|r| list(cur, r).iter().filter(|c| c.get("graph").is_some()).count()).sum();
    Pending { biomes, carvers }
}

/// The edit that moves biome `idx` from its graph to layers. `None` when it has no graph.
pub fn migrate_biome_edit(cur: &Value, idx: usize, how: Migrate) -> Option<Op> {
    let path = format!("band_biomes[{idx}]");
    let mut b: BandBiome = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    b.graph.as_ref()?;
    match how {
        Migrate::Convert => {
            b.convert_to_layers();
        }
        Migrate::KeepLegacy => {
            let g = b.graph.take()?;
            b.layers = vec![TerrainLayer::new(LayerKind::LegacyGraph { graph: g }).named("Legacy graph")];
        }
    }
    Some(Op::Set(path, to_json!(b)))
}

/// The edit that turns recipe carver `root[i]` into cave layers (its recipe, or its graph when that is a plain recipe). `None` when it cannot.
pub fn migrate_carver_edit(cur: &Value, root: &str, i: usize) -> Option<Op> {
    let path = format!("{root}[{i}]");
    let mut c: ExtraCarver = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    c.to_cave_layers().then(|| Op::Set(path, to_json!(c)))
}

/// Every graph of the document moved as `how` says, as one undo step. Carvers whose graph is not a plain recipe stay as they are (they still
/// carve the same cells).
pub fn migrate_all(cur: &Value, how: Migrate) -> Option<Op> {
    let mut edits = Vec::new();
    for (i, b) in list(cur, "band_biomes").iter().enumerate() {
        if b.get("graph").is_some() {
            if let Some(Op::Set(p, v)) = migrate_biome_edit(cur, i, how) {
                edits.push((p, v));
            }
        }
    }
    for root in CARVER_ROOTS {
        for (i, c) in list(cur, root).iter().enumerate() {
            if c.get("graph").is_some() {
                if let Some(Op::Set(p, v)) = migrate_carver_edit(cur, root, i) {
                    edits.push((p, v));
                }
            }
        }
    }
    (!edits.is_empty()).then(|| Op::Many(edits, "layers-migrate".into()))
}

/// The edit that turns a biome's classic shaping terms into layers (the terrain stays the same).
pub fn convert_shaping_edit(cur: &Value, idx: usize) -> Option<Op> {
    let path = format!("band_biomes[{idx}]");
    let mut b: BandBiome = serde_json::from_value(get(cur, &path)?.clone()).ok()?;
    if b.graph.is_some() || !b.convert_to_layers() {
        return None;
    }
    Some(Op::Set(path, to_json!(b)))
}

/// The edit that replaces Legacy layer `j` by the layers its graph stands for. `None` when the graph is not a chain (it stays one layer).
pub fn convert_legacy_edit(cur: &Value, st: &Stack, j: usize) -> Option<Op> {
    let layers: Vec<TerrainLayer> = read(cur, st);
    let LayerKind::LegacyGraph { graph } = &layers.get(j)?.kind else { return None };
    let conv = layers_from_graph(graph);
    if conv.len() == 1 && matches!(conv[0].kind, LayerKind::LegacyGraph { .. }) {
        return None;
    }
    // (only when the graph is the whole stack: converted layers are numbered from the bottom, which pins their seeds as the graph had them)
    if layers.len() != 1 {
        return None;
    }
    Some(write(st, &conv))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// solo (Studio-only state: the 3D view shows one layer)

#[derive(Clone, Debug, PartialEq)]
struct Solo {
    owner: String,
    layer: usize,
}

fn solo_id() -> egui::Id {
    egui::Id::new("layers-solo")
}

fn solo(ctx: &egui::Context) -> Option<Solo> {
    ctx.data(|d| d.get_temp::<Option<Solo>>(solo_id())).flatten()
}

fn set_solo(ctx: &egui::Context, s: Option<Solo>) {
    ctx.data_mut(|d| d.insert_temp(solo_id(), s));
}

/// A text that changes with the solo (part of the 3D view's change key).
pub fn solo_tag(ctx: &egui::Context) -> String {
    solo(ctx).map(|s| format!("+solo:{}:{}", s.owner, s.layer)).unwrap_or_default()
}

fn index_in(owner: &str, prefix: &str) -> Option<usize> {
    owner.strip_prefix(prefix)?.strip_suffix(']')?.parse().ok()
}

/// The config the 3D view shows while a layer is soloed: every other layer of that stack hidden. `None` = show the config as it is.
pub fn solo_config(ctx: &egui::Context, gen: &GenConfig) -> Option<GenConfig> {
    let s = solo(ctx)?;
    let mut c = gen.clone();
    if let Some(i) = index_in(&s.owner, "band_biomes[") {
        for (j, l) in c.band_biomes.get_mut(i)?.layers.iter_mut().enumerate() {
            l.visible = j == s.layer;
        }
    } else if let Some(i) = index_in(&s.owner, "carvers.extra[") {
        for (j, l) in c.carvers.extra.get_mut(i)?.cave_layers.iter_mut().enumerate() {
            l.visible = j == s.layer;
        }
    } else {
        let i = index_in(&s.owner, "deep.carvers.extra[")?;
        for (j, l) in c.deep.carvers.extra.get_mut(i)?.cave_layers.iter_mut().enumerate() {
            l.visible = j == s.layer;
        }
    }
    Some(c)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: helpers

fn palette(ui: &Ui) -> crate::theme::Palette {
    crate::theme::palette(ui.visuals().dark_mode)
}

fn selected_id(st: &Stack) -> egui::Id {
    egui::Id::new(("layers-selected", st.path.as_str(), st.terrain))
}

fn selected(ui: &Ui, st: &Stack, n: usize) -> usize {
    let s = ui.data(|d| d.get_temp::<usize>(selected_id(st))).unwrap_or(usize::MAX);
    if s < n {
        s
    } else {
        n.saturating_sub(1)
    }
}

fn select(ui: &Ui, st: &Stack, j: usize) {
    ui.data_mut(|d| d.insert_temp(selected_id(st), j));
}

/// One labelled control row of the properties grid: a number, a switch or a choice at `path`, shown with `default` while the document leaves
/// the key out. Problems of the validator at that path colour the box and are listed under it.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, label: &str, tip: &str, kind: Kind, default: Value) {
    let cur = get(cx.cur, path).cloned().filter(|v| !v.is_null()).unwrap_or(default);
    let bad: Vec<&mc_worldgen_config::Issue> = cx.issues.iter().filter(|i| i.path == path).collect();
    ui.horizontal(|ui| {
        ui.label(label).on_hover_text(tip);
        knob_help(ui, cx, path, label, kind, &cur);
    });
    ui.vertical(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            if let Some(v) = control_ex(ui, path, kind, &cur, !bad.is_empty(), true) {
                ops.push(Op::Set(path.to_string(), v));
            }
        })
        .response
        .on_hover_text(tip);
        for b in bad {
            ui.colored_label(ui.visuals().error_fg_color, &b.message);
        }
    });
    ui.end_row();
}

/// ST-ONBOARD, "what does this do": a small `?` after the label of a number in a terrain layer; hovering it shows what the layer adds to the ground at
/// a lower, the current and a higher value (the real generator, 24 x 24 windows on a shared grey range, cached; not remade while a slider drags).
fn knob_help(ui: &mut Ui, cx: &Cx, path: &str, label: &str, kind: Kind, cur: &Value) {
    let (lo, hi, whole) = match kind {
        Kind::Float { lo, hi, .. } => (lo, hi, false),
        Kind::Int { lo, hi } => (f64::from(lo), f64::from(hi), true),
        _ => return,
    };
    let (Some((i, j, leaf)), Some(c)) = (kp::parse_knob_path(path), cur.as_f64()) else { return };
    let help = ui.add(egui::Label::new(RichText::new("?").small().weak()).sense(Sense::hover())).on_hover_cursor(egui::CursorIcon::Help);
    help.on_hover_ui(|ui| {
        let Some(st) = Stack::biome(cx.cur, i) else { return };
        let Some(layer_json) = get(cx.cur, &st.layer_path(j)) else { return };
        let vals = kp::knob_values(c, lo, hi, whole);
        ui.label(RichText::new(format!("What \"{label}\" does")).strong());
        let key = kp::key_of(&[path, &layer_json.to_string(), &format!("{vals:?}"), &base_key(cx.cur, &st), &get(cx.cur, &format!("{}.layers", st.path)).map(|v| v.to_string()).unwrap_or_default()]);
        let cache = kp::Cache::of(ui.ctx());
        let dragging = ui.input(|i| i.pointer.any_down());
        let tex = cache.get_many(ui.ctx(), "knob-strip", key, !dragging, || {
            let Some(gen) = serde_json::from_value::<GenConfig>(cx.cur.clone()).ok() else { return vec![None; 3] };
            let layers: Vec<TerrainLayer> = serde_json::from_value(get(cx.cur, &format!("{}.layers", st.path)).cloned().unwrap_or_default()).unwrap_or_default();
            match kp::knob_images(&gen, st.biome, &layers, j, leaf, vals, whole) {
                Some(imgs) => imgs.into_iter().collect(),
                None => vec![None; 3],
            }
        });
        let p = palette(ui);
        ui.horizontal(|ui| {
            for (k, name) in ["lower", "now", "higher"].into_iter().enumerate() {
                ui.vertical(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(84.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, Color32::from_gray(40));
                    if let Some(Some(t)) = tex.get(k) {
                        ui.painter().image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    ui.painter().rect_stroke(r, 2.0, Stroke::new(if k == 1 { 2.0 } else { 1.0 }, if k == 1 { p.accent } else { p.border }), egui::StrokeKind::Inside);
                    let v = vals[k];
                    ui.label(RichText::new(format!("{name}: {}", if whole { format!("{v:.0}") } else { format!("{v:.2}") })).small());
                });
            }
        });
        ui.label(RichText::new("Light = the layer raises the ground, dark = lowers it. About 380 x 380 blocks, the biome's own height; the layers above it are left out.").small().color(p.weak));
    });
}

fn fk(lo: f64, hi: f64) -> Kind {
    Kind::Float { lo, hi, open_lo: false }
}

fn ik(lo: i32, hi: i32) -> Kind {
    Kind::Int { lo, hi }
}

fn help_strip(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    egui::Frame::NONE.fill(p.raised).stroke(Stroke::new(1.0, p.border)).corner_radius(3.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).small().color(p.weak));
    });
}

fn draw_eye(painter: &egui::Painter, c: Pos2, r: f32, on: bool, col: Color32) {
    let s = Stroke::new(1.3, col);
    painter.line_segment([c + Vec2::new(-r, 0.0), c + Vec2::new(0.0, -r * 0.7)], s);
    painter.line_segment([c + Vec2::new(0.0, -r * 0.7), c + Vec2::new(r, 0.0)], s);
    painter.line_segment([c + Vec2::new(-r, 0.0), c + Vec2::new(0.0, r * 0.7)], s);
    painter.line_segment([c + Vec2::new(0.0, r * 0.7), c + Vec2::new(r, 0.0)], s);
    if on {
        painter.circle_filled(c, r * 0.38, col);
    } else {
        painter.circle_stroke(c, r * 0.38, s);
    }
}

/// The problems the validator found under `prefix` (a layer's path).
fn issues_under<'a>(cx: &'a Cx, prefix: &str) -> Vec<&'a mc_worldgen_config::Issue> {
    cx.issues.iter().filter(|i| i.path == prefix || i.path.strip_prefix(prefix).is_some_and(|r| r.starts_with('.') || r.starts_with('['))).collect()
}

/// A lazily parsed copy of the document as a `GenConfig` (the previews need one; most frames do not).
struct LazyGen<'a> {
    cur: &'a Value,
    cell: std::cell::OnceCell<Option<GenConfig>>,
}

impl<'a> LazyGen<'a> {
    fn new(cur: &'a Value) -> Self {
        Self { cur, cell: std::cell::OnceCell::new() }
    }
    fn get(&self) -> Option<&GenConfig> {
        self.cell.get_or_init(|| serde_json::from_value(self.cur.clone()).ok()).as_ref()
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: the list

enum Act {
    Select(usize),
    Duplicate(usize),
    Delete(usize),
    Move(usize, usize),
    Visible(usize, bool),
    Solo(usize),
}

/// The toolbar, the add menu and the list of layers (top = applied last). Pushes the edits; returns nothing, the selection is kept in egui's
/// memory. `add` draws the add menu's entries and returns the layer to add.
#[allow(clippy::too_many_arguments)]
fn list_ui<T: Item>(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, layers: &[T], thumbs: &[Option<egui::TextureHandle>], add: &mut dyn FnMut(&mut Ui, &[T]) -> Option<T>) {
    let n = layers.len();
    let sel = selected(ui, st, n);
    let p = palette(ui);
    let mut act: Option<Act> = None;
    let mut added: Option<T> = None;
    let editable = !cx.read_only;
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(editable && n < st.max(), |ui| {
            ui.menu_button("+ Add layer", |ui| {
                if let Some(l) = add(ui, layers) {
                    added = Some(l);
                    ui.close();
                }
            });
        });
        let has = n > 0 && sel < n;
        if ui.add_enabled(editable && has && n < st.max(), egui::Button::new("Duplicate")).on_hover_text("A copy right above the selected layer, with the same noise").clicked() {
            act = Some(Act::Duplicate(sel));
        }
        if ui.add_enabled(editable && has, egui::Button::new("Delete")).on_hover_text("Remove the selected layer (Undo brings it back)").clicked() {
            act = Some(Act::Delete(sel));
        }
        if ui.add_enabled(editable && has && sel + 1 < n, egui::Button::new("Up")).on_hover_text("Apply the selected layer later (move it up the list)").clicked() {
            act = Some(Act::Move(sel, sel + 1));
        }
        if ui.add_enabled(editable && has && sel > 0, egui::Button::new("Down")).on_hover_text("Apply the selected layer earlier (move it down the list)").clicked() {
            act = Some(Act::Move(sel, sel - 1));
        }
    });
    if n == 0 {
        ui.add_space(4.0);
        ui.weak("No layers yet. Add one with \"+ Add layer\".");
        if let Some(l) = added {
            let mut v = layers.to_vec();
            let at = add_layer(&mut v, l);
            ops.push(write(st, &v));
            select(ui, st, at);
        }
        return;
    }
    ui.add_space(2.0);
    ui.label(RichText::new("The list reads like an image editor: the top layer is applied last. Drag the grip to reorder; Alt+click the eye shows that layer alone in the 3D view.").small().color(p.weak));
    ui.add_space(2.0);

    let drag_id = egui::Id::new(("layers-drag", st.path.as_str(), st.terrain));
    let mut rects: Vec<(usize, Rect)> = Vec::with_capacity(n);
    let width = ui.available_width();
    let soloed = solo(ui.ctx()).filter(|s| s.owner == st.path).map(|s| s.layer);
    let alt = ui.input(|i| i.modifiers.alt);
    let mut drag_started: Option<usize> = None;
    let mut drag_over = false;
    let mut released = false;
    for d in 0..n {
        let j = n - 1 - d;
        let l = &layers[j];
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::hover());
        rects.push((j, rect));
        let id = egui::Id::new(("layer-row", st.path.as_str(), st.terrain, j));
        let body = ui.interact(rect, id.with("body"), Sense::click());
        let grip = Rect::from_min_size(rect.min, Vec2::new(16.0, ROW_H));
        let grip_r = ui.interact(grip, id.with("grip"), Sense::drag());
        let eye_rect = Rect::from_min_size(rect.min + Vec2::new(18.0, 0.0), Vec2::new(24.0, ROW_H));
        let eye = ui.interact(eye_rect, id.with("eye"), Sense::click());
        let painter = ui.painter();
        let is_sel = j == sel;
        let bg = if is_sel {
            p.accent.gamma_multiply(0.35)
        } else if body.hovered() {
            p.raised
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, 3.0, bg);
        if is_sel {
            painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(2.0, ROW_H)), 0.0, p.accent);
        }
        // the grip: six dots
        let gc = grip.center();
        for (dx, dy) in [(-2.5, -5.0), (2.5, -5.0), (-2.5, 0.0), (2.5, 0.0), (-2.5, 5.0), (2.5, 5.0)] {
            painter.circle_filled(gc + Vec2::new(dx, dy), 1.1, if grip_r.hovered() { p.text } else { p.weak });
        }
        let vis = l.visible();
        let eye_col = if soloed == Some(j) { p.accent } else if vis { p.text } else { p.weak.gamma_multiply(0.6) };
        draw_eye(painter, eye_rect.center(), 6.0, vis, eye_col);
        // the picture
        let tr = Rect::from_min_size(rect.min + Vec2::new(46.0, (ROW_H - THUMB_PX) / 2.0), Vec2::splat(THUMB_PX));
        painter.rect_filled(tr, 2.0, Color32::from_gray(40));
        if let Some(Some(t)) = thumbs.get(j) {
            if vis {
                painter.image(t.id(), tr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }
        painter.rect_stroke(tr, 2.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let tx = rect.min.x + 46.0 + THUMB_PX + 8.0;
        let text_col = if vis { p.text } else { p.weak };
        let galley_w = (rect.max.x - tx - 18.0).max(40.0);
        let name = painter.layout(l.shown_name(), egui::FontId::proportional(13.0), text_col, galley_w);
        let sub = painter.layout(l.subtitle(), egui::FontId::proportional(10.5), p.weak, galley_w);
        painter.galley(Pos2::new(tx, rect.min.y + 3.0), name, text_col);
        painter.galley(Pos2::new(tx, rect.min.y + 19.0), sub, p.weak);
        let bad = !issues_under(cx, &st.layer_path(j)).is_empty();
        if bad {
            painter.text(Pos2::new(rect.max.x - 10.0, rect.center().y), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(15.0), p.warn);
        }
        if body.clicked() {
            act = Some(Act::Select(j));
        }
        if eye.clicked() && editable {
            act = Some(if alt { Act::Solo(j) } else { Act::Visible(j, !vis) });
        }
        eye.on_hover_text("Show / hide the layer. Alt+click: show only this layer in the 3D view.");
        if grip_r.drag_started() && editable {
            drag_started = Some(j);
        }
        if grip_r.dragged() {
            drag_over = true;
        }
        if grip_r.drag_stopped() {
            released = true;
        }
        body.context_menu(|ui| {
            if ui.add_enabled(editable && n < st.max(), egui::Button::new("Duplicate")).clicked() {
                act = Some(Act::Duplicate(j));
                ui.close();
            }
            if ui.add_enabled(editable, egui::Button::new("Delete")).clicked() {
                act = Some(Act::Delete(j));
                ui.close();
            }
            if ui.add_enabled(editable && j + 1 < n, egui::Button::new("Move up")).clicked() {
                act = Some(Act::Move(j, j + 1));
                ui.close();
            }
            if ui.add_enabled(editable && j > 0, egui::Button::new("Move down")).clicked() {
                act = Some(Act::Move(j, j - 1));
                ui.close();
            }
            if ui.button("Show only this layer in 3D").clicked() {
                act = Some(Act::Solo(j));
                ui.close();
            }
        });
    }
    // drag and drop: remember the layer picked up, draw the drop line, move it on release
    if let Some(j) = drag_started {
        ui.data_mut(|d| d.insert_temp(drag_id, j));
    }
    let from = ui.data(|d| d.get_temp::<usize>(drag_id));
    if let Some(from) = from {
        if drag_over || released {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if let Some(&(t, r)) = rects.iter().min_by(|a, b| (a.1.center().y - pos.y).abs().total_cmp(&(b.1.center().y - pos.y).abs())) {
                    let y = if t > from { r.top() } else { r.bottom() };
                    if t != from {
                        ui.painter().line_segment([Pos2::new(r.left(), y), Pos2::new(r.right(), y)], Stroke::new(2.0, p.accent));
                    }
                    if released {
                        if t != from {
                            act = Some(Act::Move(from, t));
                        }
                        ui.data_mut(|d| d.remove_temp::<usize>(drag_id));
                    }
                }
            }
        }
        if released {
            ui.data_mut(|d| d.remove_temp::<usize>(drag_id));
        }
    }
    if let Some(s) = soloed {
        let name = layers.get(s).map(|l| l.shown_name()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.colored_label(p.accent, format!("Showing only \"{name}\" in the 3D view."));
            if ui.small_button("Show all").clicked() {
                set_solo(ui.ctx(), None);
            }
        });
    }

    // apply
    if let Some(l) = added {
        let mut v = layers.to_vec();
        let at = add_layer(&mut v, l);
        ops.push(write(st, &v));
        select(ui, st, at);
        return;
    }
    let Some(act) = act else { return };
    match act {
        Act::Select(j) => select(ui, st, j),
        Act::Visible(j, on) => ops.push(Op::Set(format!("{}.visible", st.layer_path(j)), json!(on))),
        Act::Solo(j) => {
            let now = solo(ui.ctx());
            let me = Solo { owner: st.path.clone(), layer: j };
            set_solo(ui.ctx(), if now.as_ref() == Some(&me) { None } else { Some(me) });
        }
        Act::Duplicate(j) => {
            let mut v = layers.to_vec();
            if let Some(at) = duplicate_layer(&mut v, j) {
                ops.push(write(st, &v));
                select(ui, st, at);
            }
        }
        Act::Delete(j) => {
            let mut v = layers.to_vec();
            if delete_layer(&mut v, j) {
                ops.push(write(st, &v));
                select(ui, st, j.saturating_sub(1).min(v.len().saturating_sub(1)));
            }
        }
        Act::Move(from, to) => {
            let mut v = layers.to_vec();
            if move_layer(&mut v, from, to) {
                ops.push(write(st, &v));
                select(ui, st, to);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: the curve widget

/// A small plot of a layer's curve: drag a point, double-click empty space to add one, double-click a point to remove it. Edits the whole `points`
/// list (one `Set` per frame while dragging, which the editor merges into one undo step).
fn curve_widget(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, points: &[CurvePoint], smooth: bool, noise: bool) {
    let pts: Vec<(f64, f64)> = points.iter().map(|p| (p.at as f64, p.offset as f64)).collect();
    let ax = crate::curve_ui::axes_for(noise, &pts);
    let size = Vec2::new(ui.available_width().min(320.0), 120.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let plot = crate::curve_ui::Plot { rect, ax };
    let p = palette(ui);
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, p.bg);
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let zero = plot.screen_of(ax.x0, 0.0).y;
    if zero > rect.top() && zero < rect.bottom() {
        painter.line_segment([Pos2::new(rect.left(), zero), Pos2::new(rect.right(), zero)], Stroke::new(1.0, p.border));
    }
    for (a, b, bad) in crate::curve_ui::polyline(noise, &pts, smooth, &ax) {
        painter.line_segment([plot.screen_of(a.0, a.1), plot.screen_of(b.0, b.1)], Stroke::new(1.8, if bad { p.error } else { p.accent }));
    }
    for q in &pts {
        painter.circle_filled(plot.screen_of(q.0, q.1), 4.0, p.text);
    }
    let drag_key = egui::Id::new(("curve-drag", path));
    let write_pts = |v: &[(f64, f64)], ops: &mut Vec<Op>| {
        let pts: Vec<CurvePoint> = v.iter().map(|q| CurvePoint { at: q.0 as f32, offset: q.1 as f32 }).collect();
        ops.push(Op::Set(path.to_string(), to_json!(pts)));
    };
    if cx.read_only {
        return;
    }
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let hit = crate::curve_ui::hit_point(&plot, &pts, pos, 9.0);
            ui.data_mut(|d| d.insert_temp(drag_key, hit));
        }
    }
    if resp.dragged() {
        if let (Some(Some(i)), Some(pos)) = (ui.data(|d| d.get_temp::<Option<usize>>(drag_key)), resp.interact_pointer_pos()) {
            let want = plot.world_of(pos);
            let to = crate::curve_ui::drag_target_snap(&pts, i, want, noise, true);
            if (to.0 - pts[i].0).abs() > 1e-9 || (to.1 - pts[i].1).abs() > 1e-9 {
                let mut v = pts.clone();
                v[i] = to;
                write_pts(&v, ops);
            }
        }
    }
    if resp.double_clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if let Some(i) = crate::curve_ui::hit_point(&plot, &pts, pos, 9.0) {
                if pts.len() > 1 {
                    let mut v = pts.clone();
                    v.remove(i);
                    write_pts(&v, ops);
                }
            } else if pts.len() < MAX_CURVE_POINTS {
                if let Some((at, q)) = crate::curve_ui::insert_target(&pts, plot.world_of(pos), noise) {
                    let mut v = pts.clone();
                    v.insert(at, q);
                    write_pts(&v, ops);
                }
            }
        }
    }
    resp.on_hover_text("Drag a point. Double-click empty space to add a point, double-click a point to remove it.");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: terrain properties

const SHAPES: &[(&str, &str)] = &[("plain", "Plain (hills and valleys)"), ("ridged", "Ridged (sharp crests)"), ("billow", "Billow (round humps)")];
const EASINGS: &[(&str, &str)] =
    &[("linear", "Linear"), ("smoothstep", "Smooth"), ("ease_in", "Ease in"), ("ease_out", "Ease out"), ("ease_in_out", "Ease in and out"), ("exponential", "Exponential"), ("custom", "Custom curve")];
const REGION_FIELDS: &[(&str, &str)] = &[("radial", "Radial (0 centre, 1 edge)"), ("edge", "Distance to the edge"), ("axis", "Across the long axis"), ("along", "Along the long axis"), ("inside", "Inside (soft 0..1)")];
const BLENDS: &[(&str, &str)] =
    &[("add", "Add"), ("subtract", "Subtract"), ("multiply", "Multiply"), ("max", "Highest of both"), ("min", "Lowest of both"), ("replace", "Replace"), ("screen", "Screen")];
const INPUTS: &[(&str, &str)] = &[("noise", "A noise"), ("interior", "Distance from the biome's edge"), ("height_so_far", "The height built so far"), ("ocean_distance", "Distance from the sea"), ("region", "A region value")];

fn blend_key(b: LayerBlend) -> &'static str {
    BLENDS[LayerBlend::ALL.iter().position(|x| *x == b).unwrap_or(0)].0
}

fn input_key(i: &CurveSource) -> &'static str {
    match i {
        CurveSource::Noise { .. } => "noise",
        CurveSource::Y => "y",
        CurveSource::Interior { .. } => "interior",
        CurveSource::HeightSoFar => "height_so_far",
        CurveSource::OceanDistance { .. } => "ocean_distance",
        CurveSource::Region { .. } => "region",
    }
}

fn input_default(key: &str) -> Value {
    match key {
        "noise" => json!({"type": "noise", "scale": 320.0, "octaves": 2}),
        "interior" => json!({"type": "interior", "cap": 128.0}),
        "height_so_far" => json!({"type": "height_so_far"}),
        "ocean_distance" => json!({"type": "ocean_distance", "cap": 96.0}),
        "region" => json!({"type": "region", "field": "radial"}),
        _ => json!({"type": "y"}),
    }
}

fn choice_ref(opts: &'static [(&'static str, &'static str)]) -> Kind {
    Kind::Choice(opts)
}

/// The rows of a terrain layer's kind.
fn kind_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, j: usize, l: &TerrainLayer) {
    let k = format!("{}.kind", st.layer_path(j));
    let mut grid = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui, &mut Vec<Op>)| {
        egui::Grid::new(("layer-kind-grid", st.path.as_str(), j)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| f(ui, ops));
    };
    match &l.kind {
        LayerKind::Noise { .. } => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.shape"), "Shape", "Plain makes hills and valleys, ridged sharp crests, billow round humps.", choice_ref(SHAPES), json!("plain"));
            row(ui, cx, ops, &format!("{k}.scale"), "Scale (blocks)", "Wavelength of the largest bumps. Each further octave halves it.", fk(16.0, 4096.0), json!(256.0));
            row(ui, cx, ops, &format!("{k}.octaves"), "Detail (octaves)", "How many finer layers of bumps are added (1 to 6).", ik(1, 6), json!(3));
            row(ui, cx, ops, &format!("{k}.amplitude"), "Height (blocks)", "How far the noise moves the ground at full strength; negative digs.", fk(-512.0, 512.0), json!(24.0));
            row(ui, cx, ops, &format!("{k}.warp"), "Warp (blocks)", "Domain warp: pushes the noise about by up to this many blocks, so ridges bend and valleys meander instead of lying in even lanes. 0 = none.", fk(0.0, 128.0), json!(0.0));
        }),
        LayerKind::Curve { input, points, smooth } => {
            let warp = matches!(input, CurveSource::Y);
            if !warp {
                grid(ui, &mut |ui, ops| {
                    ui.label("Reads").on_hover_text("What the curve takes as its input.");
                    let cur = input_key(input);
                    let label = INPUTS.iter().find(|x| x.0 == cur).map_or(cur, |x| x.1);
                    ui.add_enabled_ui(!cx.read_only, |ui| {
                        egui::ComboBox::from_id_salt(("curve-input", st.path.as_str(), j)).selected_text(label).show_ui(ui, |ui| {
                            for (key, text) in INPUTS {
                                if ui.selectable_label(cur == *key, *text).clicked() && cur != *key {
                                    ops.push(Op::Set(format!("{k}.input"), input_default(key)));
                                }
                            }
                        });
                    });
                    ui.end_row();
                    match input {
                        CurveSource::Noise { .. } => {
                            row(ui, cx, ops, &format!("{k}.input.scale"), "Scale (blocks)", "Wavelength of the largest bumps of the noise.", fk(16.0, 4096.0), json!(320.0));
                            row(ui, cx, ops, &format!("{k}.input.octaves"), "Detail (octaves)", "Finer layers of bumps (1 to 6).", ik(1, 6), json!(2));
                            row(ui, cx, ops, &format!("{k}.input.warp"), "Warp (blocks)", "Domain warp: pushes the noise about by up to this many blocks, so its lines meander. 0 = none.", fk(0.0, 128.0), json!(0.0));
                        }
                        CurveSource::Interior { .. } | CurveSource::OceanDistance { .. } => {
                            row(ui, cx, ops, &format!("{k}.input.cap"), "Furthest distance (blocks)", "The curve's right end: distances beyond this count as this.", fk(4.0, 512.0), json!(128.0));
                        }
                        CurveSource::Region { field } => region_field_row(ui, cx, ops, &format!("{k}.input.field"), field),
                        _ => {}
                    }
                });
            }
            ui.label(RichText::new(if warp { "Curve (input: height y, output: blocks moved up)" } else { "Curve (input to blocks of height)" }).small());
            let noise_axis = matches!(input, CurveSource::Noise { .. });
            curve_widget(ui, cx, ops, &format!("{k}.points"), points, *smooth, noise_axis);
            ui.horizontal(|ui| {
                let mut s = *smooth;
                if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut s, "Smooth")).on_hover_text("Join the points with a smooth curve instead of straight lines.").changed() {
                    ops.push(Op::Set(format!("{k}.smooth"), json!(s)));
                }
            });
            egui::CollapsingHeader::new("Points as numbers").id_salt(("curve-nums", st.path.as_str(), j)).default_open(false).show(ui, |ui| {
                let mut pts = points.clone();
                let mut changed = false;
                let mut remove = None;
                for (i, p) in pts.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!cx.read_only, |ui| {
                            changed |= ui.add(egui::DragValue::new(&mut p.at).speed(if noise_axis { 0.01 } else { 1.0 }).prefix("at ")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut p.offset).speed(0.5).prefix("blocks ")).changed();
                            if ui.small_button("x").on_hover_text("Remove this point").clicked() && points.len() > 1 {
                                remove = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = remove {
                    pts.remove(i);
                    changed = true;
                }
                if changed {
                    ops.push(Op::Set(format!("{k}.points"), to_json!(pts)));
                }
            });
        }
        LayerKind::Terraces(_) => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.step"), "Step height (blocks)", "The height of one step (2 to 64).", fk(2.0, 64.0), json!(8.0));
            row(ui, cx, ops, &format!("{k}.smoothness"), "Smoothness", "0 = flat treads and sheer risers, 1 = no terracing left. Also how much of the terrain's own bumps survive on the treads.", fk(0.0, 1.0), json!(0.25));
        }),
        LayerKind::Cliffs(_) => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.scale"), "Scale (blocks)", "Wavelength of the cliff noise: how far apart the cliff lines wind.", fk(16.0, 4096.0), json!(400.0));
            row(ui, cx, ops, &format!("{k}.height"), "Drop (blocks)", "How high the step is; negative flips high and low.", fk(-256.0, 256.0), json!(24.0));
            row(ui, cx, ops, &format!("{k}.threshold"), "Where the cliff lies", "0.5 = half the land on each level; lower = more high ground.", fk(0.0, 1.0), json!(0.5));
            row(ui, cx, ops, &format!("{k}.sharpness"), "Sharpness", "0 = a gentle slope, 1 = a sheer face.", fk(0.0, 1.0), json!(0.8));
        }),
        LayerKind::Rise(r) => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.start"), "Starts at (blocks in)", "The distance from the biome's edge where the rise begins.", fk(0.0, 512.0), json!(8.0));
            row(ui, cx, ops, &format!("{k}.full"), "Full at (blocks in)", "The distance from the edge where the full height is reached (at least 4 more than the start).", fk(4.0, 512.0), json!(96.0));
            row(ui, cx, ops, &format!("{k}.height"), "Height (blocks)", "How far the ground is lifted at the full rise.", fk(-512.0, 512.0), json!(48.0));
            row(ui, cx, ops, &format!("{k}.easing"), "Shape of the slope", "How the rise eases in between start and full.", choice_ref(EASINGS), json!("smoothstep"));
            row(ui, cx, ops, &format!("{k}.sharpness"), "Steep summit", "0 = an even slope; towards 1 the flanks stay low and the last stretch is steep.", fk(0.0, 1.0), json!(0.0));
            ui.label("Crags").on_hover_text("A noise on the summit that grows with the rise.");
            let mut on = r.summit.is_some();
            ui.add_enabled_ui(!cx.read_only, |ui| {
                if ui.checkbox(&mut on, "Rough summit").changed() {
                    ops.push(Op::Set(format!("{k}.summit"), if on { to_json!(SummitNoise { ridged: true, scale: 96.0, amplitude: 16.0, octaves: 3 }) } else { Value::Null }));
                }
            });
            ui.end_row();
            if r.summit.is_some() {
                row(ui, cx, ops, &format!("{k}.summit.ridged"), "  Ridged", "Sharp crests instead of round humps.", Kind::Bool, json!(true));
                row(ui, cx, ops, &format!("{k}.summit.scale"), "  Scale (blocks)", "Wavelength of the crags.", fk(16.0, 4096.0), json!(96.0));
                row(ui, cx, ops, &format!("{k}.summit.amplitude"), "  Height (blocks)", "Crag height at the full rise.", fk(-512.0, 512.0), json!(16.0));
                row(ui, cx, ops, &format!("{k}.summit.octaves"), "  Detail (octaves)", "Finer layers (1 to 6).", ik(1, 6), json!(3));
            }
            if r.easing == Easing::Custom {
                ui.label("");
                ui.weak("The custom curve is edited in the document (JSON) for now.");
                ui.end_row();
            }
        }),
        LayerKind::Peak { .. } => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.y"), "Crests reach y", "The height the highest crests are stretched up to (needs a terrain height limit above it).", ik(70, 1024), json!(110));
        }),
        LayerKind::Overhang { .. } => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.amount"), "Amount", "0 = vanilla, 2 = a lot of overhangs.", fk(0.0, 2.0), json!(1.0));
        }),
        LayerKind::Cone(_) => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.region"), "Region (0 = any)", "Which region (1 = the first on the Regions page) the volcano stands in; its centre is the volcano's. 0 = whichever region the ground lies in.", ik(0, 12), json!(1));
            row(ui, cx, ops, &format!("{k}.radius[0]"), "Smallest foot radius (blocks)", "The radius of the foot of the smallest volcano. A small region draws a small volcano.", fk(24.0, 2000.0), json!(190.0));
            row(ui, cx, ops, &format!("{k}.radius[1]"), "Largest foot radius (blocks)", "The radius of the foot of the largest volcano.", fk(24.0, 2000.0), json!(280.0));
            row(ui, cx, ops, &format!("{k}.height[0]"), "Lowest rim (blocks)", "How high the crater rim stands over the ground, lowest volcano.", fk(8.0, 480.0), json!(105.0));
            row(ui, cx, ops, &format!("{k}.height[1]"), "Highest rim (blocks)", "How high the crater rim stands over the ground, highest volcano (the world must be taller than the sea level plus this).", fk(8.0, 480.0), json!(150.0));
            row(ui, cx, ops, &format!("{k}.profile"), "Slope curve", "1 = a straight cone. More = steep near the top and easing out into the plain in a gradual rise (1.7 is natural).", fk(1.0, 3.0), json!(1.7));
            row(ui, cx, ops, &format!("{k}.crater_radius"), "Crater radius (blocks)", "The radius of the crater bowl at the top.", fk(2.0, 400.0), json!(26.0));
            row(ui, cx, ops, &format!("{k}.crater_depth"), "Crater depth (blocks)", "How far the crater floor lies under the rim.", fk(0.0, 300.0), json!(34.0));
            row(ui, cx, ops, &format!("{k}.gullies"), "Gullies", "Grooves running down the flanks (0 = none).", ik(0, 40), json!(14));
            row(ui, cx, ops, &format!("{k}.gully_depth"), "Gully depth (blocks)", "How deep the grooves are.", fk(0.0, 40.0), json!(5.0));
            row(ui, cx, ops, &format!("{k}.roughness"), "Roughness", "0 = a round foot; more = a lopsided, irregular one.", fk(0.0, 0.4), json!(0.12));
        }),
        LayerKind::Plateau(_) => grid(ui, &mut |ui, ops| {
            row(ui, cx, ops, &format!("{k}.level[0]"), "Lowest top (blocks)", "The height of the flat top over the biome's base ground, lowest place.", fk(8.0, 400.0), json!(38.0));
            row(ui, cx, ops, &format!("{k}.level[1]"), "Highest top (blocks)", "The height of the flat top over the base ground, highest place.", fk(8.0, 400.0), json!(58.0));
            row(ui, cx, ops, &format!("{k}.cliff_sharpness"), "Cliff sharpness", "0 = ramps, 1 = sheer risers with flat treads.", fk(0.0, 1.0), json!(0.85));
            row(ui, cx, ops, &format!("{k}.scale"), "Level wavelength (blocks)", "How far apart the high and low mesa tops are.", fk(64.0, 4096.0), json!(640.0));
            ui.label("");
            ui.weak("The lower terraces and the canyons are edited in the document (JSON) for now.");
            ui.end_row();
        }),
        LayerKind::Stamps { .. } => {
            let owner = st.biome.max(0) as u64;
            crate::stamps_ui::scatter_section(ui, ("layer-stamps", st.path.as_str(), j), !cx.read_only, cx.cur, &format!("{k}.stamps"), true, owner, 0, ops);
        }
        LayerKind::LegacyGraph { graph } => {
            ui.label(format!("{} nodes, kept as they were.", graph.nodes.len()));
            let can = convert_legacy_edit(cx.cur, st, j);
            ui.horizontal(|ui| {
                if ui.add_enabled(can.is_some() && !cx.read_only, egui::Button::new("Convert to layers")).on_hover_text("Turns the graph into layers that make the very same terrain. Available when the graph is a plain chain and the only layer.").clicked() {
                    ops.extend(can);
                }
            });
            if convert_legacy_edit(cx.cur, st, j).is_none() {
                ui.weak("This graph cannot be turned into layers one to one (or other layers sit next to it); it keeps working as it is.");
            }
        }
    }
}

fn region_field_row(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, field: &str) {
    if field.contains(':') {
        // "2:radial" (the second region only): a text box
        ui.label("Region value").on_hover_text("radial, edge, axis, along or inside; \"2:radial\" = the second region only.");
        let mut s = field.to_string();
        if ui.add_enabled(!cx.read_only, egui::TextEdit::singleline(&mut s).desired_width(120.0)).changed() {
            ops.push(Op::Set(path.to_string(), json!(s)));
        }
        ui.end_row();
    } else {
        row(ui, cx, ops, path, "Region value", "Which number of the region is read.", choice_ref(REGION_FIELDS), json!(field));
    }
}

fn mask_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, q: &str, m: &LayerMask) {
    egui::Grid::new(("mask-grid", q)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| match m {
        LayerMask::Height { .. } => {
            row(ui, cx, ops, &format!("{q}.min"), "From (blocks)", "Lowest ground height where the layer shows.", fk(-1.0e5, 1.0e5), json!(70.0));
            row(ui, cx, ops, &format!("{q}.max"), "To (blocks)", "Highest ground height where the layer shows.", fk(-1.0e5, 1.0e5), json!(200.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade (blocks)", "How far outside the range the layer fades out.", fk(0.0, 1.0e5), json!(0.0));
        }
        LayerMask::Slope { .. } => {
            row(ui, cx, ops, &format!("{q}.min"), "Flattest", "The gentlest slope where the layer shows (0 = flat).", fk(0.0, 64.0), json!(0.5));
            row(ui, cx, ops, &format!("{q}.max"), "Steepest", "The steepest slope where the layer shows (1 = 45 degrees).", fk(0.0, 64.0), json!(4.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade", "How soft the limits are.", fk(0.0, 64.0), json!(0.0));
        }
        LayerMask::Noise { .. } => {
            row(ui, cx, ops, &format!("{q}.scale"), "Patch size (blocks)", "Wavelength of the largest patches.", fk(16.0, 4096.0), json!(256.0));
            row(ui, cx, ops, &format!("{q}.octaves"), "Detail (octaves)", "Finer patches (1 to 6).", ik(1, 6), json!(2));
            row(ui, cx, ops, &format!("{q}.threshold"), "Threshold", "The noise must be above this: higher = fewer, smaller patches.", fk(-1.0, 1.0), json!(0.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade", "How soft the patch edges are.", fk(0.0, 2.0), json!(0.0));
        }
        LayerMask::Interior { .. } => {
            row(ui, cx, ops, &format!("{q}.start"), "Nothing up to (blocks in)", "No layer closer to the biome's edge than this.", fk(0.0, 512.0), json!(0.0));
            row(ui, cx, ops, &format!("{q}.full"), "Fully there from (blocks in)", "The distance from the edge where the layer is fully there (at least 4 more than the start).", fk(4.0, 512.0), json!(64.0));
        }
        LayerMask::OceanDistance { .. } => {
            row(ui, cx, ops, &format!("{q}.min"), "From (blocks)", "Nearest distance from the sea where the layer shows.", fk(0.0, 512.0), json!(0.0));
            row(ui, cx, ops, &format!("{q}.max"), "To (blocks)", "Furthest distance from the sea where the layer shows.", fk(0.0, 512.0), json!(48.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade (blocks)", "How far outside the range the layer fades out.", fk(0.0, 512.0), json!(0.0));
        }
        LayerMask::Region { field, .. } => {
            region_field_row(ui, cx, ops, &format!("{q}.field"), field);
            row(ui, cx, ops, &format!("{q}.min"), "From", "Lowest value of the region number where the layer shows.", fk(-1.0e5, 1.0e5), json!(0.5));
            row(ui, cx, ops, &format!("{q}.max"), "To", "Highest value where the layer shows.", fk(-1.0e5, 1.0e5), json!(1.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade", "How far outside the range the layer fades out.", fk(0.0, 1.0e5), json!(0.0));
        }
        LayerMask::Biome { .. } | LayerMask::Painted { .. } => {
            ui.weak("This mask type is not available yet; remove it.");
            ui.end_row();
        }
    });
}

fn strength_row(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, v: f32, wide: bool) {
    let (lo, hi) = if wide { (-1.0, 1.0) } else { (0.0, 1.0) };
    let mut x = v as f64;
    let r = ui.add_enabled(
        !cx.read_only,
        egui::Slider::new(&mut x, lo..=hi)
            .custom_formatter(|n, _| format!("{:.0} %", n * 100.0))
            .custom_parser(|s| s.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|p| p / 100.0)),
    );
    if r.changed() {
        ops.push(Op::Set(path.to_string(), json!(x)));
    }
    r.on_hover_text("How much of the layer is applied: 100 % = fully. Negative values (Add / Subtract) turn the layer upside down.");
}

#[allow(clippy::too_many_arguments)]
fn terrain_props(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, j: usize, l: &TerrainLayer, gen: &LazyGen) {
    let lp = st.layer_path(j);
    let p = palette(ui);
    help_strip(ui, kp::kind_help(&l.kind));
    for i in issues_under(cx, &lp) {
        ui.colored_label(p.warn, format!("{}: {}", i.path.strip_prefix(&lp).unwrap_or(&i.path).trim_start_matches('.'), i.message));
    }
    let warp = matches!(l.kind, LayerKind::Curve { input: CurveSource::Y, .. });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Name");
        let mut name = l.name.clone();
        if ui.add_enabled(!cx.read_only, egui::TextEdit::singleline(&mut name).hint_text(l.kind.title()).desired_width(180.0)).changed() {
            ops.push(Op::Set(format!("{lp}.name"), json!(name.chars().take(48).collect::<String>())));
        }
    });
    if !warp {
        let modifier = l.kind.is_modifier();
        if !modifier {
            ui.horizontal(|ui| {
                ui.label("Blend");
                let cur = blend_key(l.blend);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    egui::ComboBox::from_id_salt(("blend", st.path.as_str(), j)).selected_text(kp::blend_title(l.blend)).show_ui(ui, |ui| {
                        for (key, b) in BLENDS.iter().map(|x| x.0).zip(LayerBlend::ALL) {
                            if ui.selectable_label(cur == key, kp::blend_title(b)).on_hover_text(kp::blend_help(b)).clicked() && cur != key {
                                ops.push(Op::Set(format!("{lp}.blend"), json!(key)));
                            }
                        }
                    });
                });
            });
            ui.label(RichText::new(kp::blend_help(l.blend)).small().color(p.weak));
        }
        ui.horizontal(|ui| {
            ui.label("Strength");
            strength_row(ui, cx, ops, &format!("{lp}.strength"), l.strength, matches!(l.blend, LayerBlend::Add | LayerBlend::Subtract) || modifier);
        });
    }
    ui.add_space(4.0);
    kind_rows(ui, cx, ops, st, j, l);
    if warp {
        return;
    }
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Masks ({})", l.masks.len())).strong()).on_hover_text("A mask limits where the layer works: only at some heights, on slopes, in patches ... Several masks are combined as the mode below says.");
    let cache = kp::Cache::of(ui.ctx());
    let dragging = ui.input(|i| i.pointer.any_down());
    for (k, m) in l.masks.iter().enumerate() {
        let q = format!("{lp}.masks[{k}]");
        egui::Frame::NONE.stroke(Stroke::new(1.0, p.border)).corner_radius(3.0).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // the mask's own picture
                let key = kp::key_of(&[&st.path, &serde_json::to_string(m).unwrap_or_default(), &l.feather.to_string(), &j.to_string(), &k.to_string(), &base_key(cx.cur, st)]);
                let tex = cache.get(ui.ctx(), &format!("mask-{}-{j}-{k}", st.path), key, !dragging, || {
                    let v = kp::mask_values(gen.get()?, st.biome, m, j, k, l.feather)?;
                    Some(kp::grey_image(&v, Some((0.0, 1.0))))
                });
                let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, Color32::from_gray(40));
                if let Some(t) = tex {
                    ui.painter().image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                ui.vertical(|ui| {
                    ui.label(RichText::new(mask_title(m)).strong());
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                        ops.extend(remove_mask_edit(cx.cur, st, j, k));
                    }
                });
            });
            ui.label(RichText::new(kp::mask_help(m)).small().color(p.weak));
            mask_rows(ui, cx, ops, &q, m);
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(!cx.read_only && l.masks.len() < MAX_MASKS, |ui| {
            ui.menu_button("+ Add mask", |ui| {
                for (key, label) in MASK_KINDS {
                    if ui.button(*label).clicked() {
                        ops.extend(add_mask_edit(cx.cur, st, j, key));
                        ui.close();
                    }
                }
                ui.add_enabled(false, egui::Button::new("Biome (not available yet)"));
                ui.add_enabled(false, egui::Button::new("Painted (not available yet)"));
            });
        });
    });
    if !l.masks.is_empty() {
        egui::Grid::new(("mask-opts", st.path.as_str(), j)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            if l.masks.len() > 1 {
                let modes: &'static [(&'static str, &'static str)] = &[("multiply", "All of them (multiply)"), ("min", "The weakest of them"), ("max", "Any of them (the strongest)")];
                let cur = match l.mask_mode {
                    MaskMode::Multiply => json!("multiply"),
                    MaskMode::Min => json!("min"),
                    MaskMode::Max => json!("max"),
                };
                row(ui, cx, ops, &format!("{lp}.mask_mode"), "Masks work", "How several masks are combined.", Kind::Choice(modes), cur);
            }
            row(ui, cx, ops, &format!("{lp}.invert"), "Invert the masks", "The layer works where the masks say no.", Kind::Bool, json!(false));
            row(ui, cx, ops, &format!("{lp}.feather"), "Soften edges (blocks)", "Added to the fade of the height, distance and region masks and to the end of the edge mask.", fk(0.0, 512.0), json!(0.0));
        });
    }
    egui::CollapsingHeader::new("Advanced").id_salt(("layer-adv", st.path.as_str(), j)).default_open(false).show(ui, |ui| {
        egui::Grid::new(("layer-adv-grid", st.path.as_str(), j)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            row(
                ui,
                cx,
                ops,
                &format!("{lp}.salt"),
                "Seed variant",
                "Which random pattern the layer's noise uses. A layer keeps its pattern when it moves; change this for a different one.",
                ik(0, 1_000_000),
                json!(l.salt.unwrap_or_else(|| auto(j, 0))),
            );
        });
    });
}

/// What the previews of a biome depend on besides its layers (its height numbers and the world's terrain knobs), as text.
fn base_key(cur: &Value, st: &Stack) -> String {
    let b = get(cur, &st.path);
    format!(
        "{}|{}|{}|{}",
        b.and_then(|b| b.get("base_height")).map(|v| v.to_string()).unwrap_or_default(),
        b.and_then(|b| b.get("height_variation")).map(|v| v.to_string()).unwrap_or_default(),
        get(cur, "terrain").map(|v| v.to_string()).unwrap_or_default(),
        st.biome
    )
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: the sections

fn migration_banner(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, text: &str, convert: Option<Op>, legacy: Option<Op>) {
    let p = palette(ui);
    egui::Frame::NONE.fill(p.warn.gamma_multiply(0.14)).stroke(Stroke::new(1.0, p.warn)).corner_radius(3.0).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(text);
        ui.horizontal_wrapped(|ui| {
            if let Some(op) = convert {
                if ui.add_enabled(!cx.read_only, egui::Button::new("Convert to layers")).on_hover_text("The terrain stays exactly the same (one undo step).").clicked() {
                    ops.push(op);
                }
            }
            if let Some(op) = legacy {
                if ui.add_enabled(!cx.read_only, egui::Button::new("Keep as one Legacy layer")).on_hover_text("The whole graph becomes one layer that runs as before.").clicked() {
                    ops.push(op);
                }
            }
        });
    });
}

/// The "Layers" section under a surface biome's rows.
pub fn terrain_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, sel: usize) {
    let Some(st) = Stack::biome(cx.cur, sel) else { return };
    let Some(biome) = get(cx.cur, &st.path) else { return };
    let has_graph = biome.get("graph").is_some();
    let terms = biome.get("shaping").and_then(|s| serde_json::from_value::<BiomeShaping>(s.clone()).ok()).is_some_and(|s| s.has_terms());
    let layers: Vec<TerrainLayer> = read(cx.cur, &st);
    let title = if layers.is_empty() { "Layers".to_string() } else { format!("Layers ({})", layers.len()) };
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("layers-sec", sel)).default_open(!layers.is_empty() || has_graph).show(ui, |ui| {
        if has_graph {
            migration_banner(
                ui,
                cx,
                ops,
                "This biome is still shaped by a node graph. The node editor is gone: convert it to layers (the terrain stays the same), or keep the whole graph as one Legacy layer.",
                migrate_biome_edit(cx.cur, sel, Migrate::Convert),
                migrate_biome_edit(cx.cur, sel, Migrate::KeepLegacy),
            );
            return;
        }
        if terms && layers.is_empty() {
            ui.weak("The ground of this biome is shaped by the fixed fields above (the shaping toolkit). Turn them into layers to reorder, mask and blend them; the terrain stays the same.");
            if ui.add_enabled(!cx.read_only, egui::Button::new("Convert shaping to layers")).on_hover_text("One undo step").clicked() {
                ops.extend(convert_shaping_edit(cx.cur, sel));
            }
            return;
        }
        if layers.is_empty() {
            ui.weak("Layers shape the ground of this biome like layers in an image editor: noise for hills, a curve for the height profile, terraces, cliffs, masks to decide where. Start with one, or from a ready-made set.");
            ui.horizontal_wrapped(|ui| {
                ui.menu_button("Start from ...", |ui| {
                    for (key, label) in TERRAIN_STARTERS {
                        if ui.add_enabled(!cx.read_only, egui::Button::new(*label)).clicked() {
                            if let Some(ls) = starter_layers(key) {
                                ops.push(write(&st, &ls));
                                select(ui, &st, ls.len().saturating_sub(1));
                            }
                            ui.close();
                        }
                    }
                });
            });
        }
        terrain_stack(ui, cx, ops, &st, layers);
    });
}

fn terrain_stack(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, layers: Vec<TerrainLayer>) {
    let gen = LazyGen::new(cx.cur);
    let ctx = ui.ctx().clone();
    // the pictures of the rows (one evaluation per layer, only when something changed)
    let thumbs = if layers.is_empty() {
        Vec::new()
    } else {
        let cache = kp::Cache::of(&ctx);
        let key = kp::key_of(&[&serde_json::to_string(&layers).unwrap_or_default(), &base_key(cx.cur, st)]);
        let dragging = ui.input(|i| i.pointer.any_down());
        cache.get_many(&ctx, &format!("rows-{}", st.path), key, !dragging, || {
            let Some(g) = gen.get() else { return Vec::new() };
            let prefix = kp::prefix_values(g, st.biome, &layers);
            (0..layers.len()).map(|j| kp::contribution(&prefix, j).map(|v| kp::grey_image(&v, None))).collect()
        })
    };
    let mut add = |ui: &mut Ui, _: &[TerrainLayer]| -> Option<TerrainLayer> {
        let mut out = None;
        for (key, label, hint) in TERRAIN_KINDS {
            if ui.button(*label).on_hover_text(*hint).clicked() {
                out = new_terrain_layer(key);
            }
        }
        out
    };
    list_ui(ui, cx, ops, st, &layers, &thumbs, &mut add);
    if layers.is_empty() {
        return;
    }
    let sel = selected(ui, st, layers.len());
    ui.add_space(6.0);
    ui.separator();
    ui.label(RichText::new(format!("Layer: {}", layers[sel].shown_name())).strong());
    terrain_props(ui, cx, ops, st, sel, &layers[sel], &gen);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing: cave layers

const CAVE_COMBINES: &[(&str, &str)] = crate::caves2_ui::COMBINES;

fn cave_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, j: usize, rows: (i32, i32)) {
    let lp = st.layer_path(j);
    let n = format!("{lp}.layer");
    egui::Grid::new(("cave-grid", st.path.as_str(), j)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        if j > 0 {
            row(ui, cx, ops, &format!("{n}.op"), "Combine with the layers below", "Add: the fields are summed. Both: carved only where both are above zero. Either: where either is. Cut away: pillars and walls where this layer is above zero.", Kind::Choice(CAVE_COMBINES), json!("add"));
        }
        for (a, axis) in ["x", "y", "z"].iter().enumerate() {
            row(ui, cx, ops, &format!("{n}.scale[{a}]"), &format!("Size {axis} (blocks)"), "Blocks per noise feature along this axis. A tall y size makes columns, a short one makes layers.", fk(4.0, 512.0), json!(24.0));
        }
        row(ui, cx, ops, &format!("{n}.octaves"), "Detail (octaves)", "Layers of detail; each has half the size and half the weight of the one before.", ik(1, 4), json!(2));
        row(ui, cx, ops, &format!("{n}.threshold"), "Threshold", "The noise (0 to 1) must be above this to count; higher = fewer, smaller holes.", fk(-1.0, 2.0), json!(0.6));
        row(ui, cx, ops, &format!("{n}.gain"), "Gain", "Strength of this layer when it is combined (a big gain makes it win over the others).", fk(0.01, 64.0), json!(1.0));
        row(ui, cx, ops, &format!("{n}.ridge"), "Ridge", "Use the thin surface where the noise is 0.5 instead of its high parts: sheets and winding tunnels instead of blobs.", Kind::Bool, json!(false));
        row(ui, cx, ops, &format!("{n}.warp"), "Warp (blocks)", "Looks the noise up this many blocks away, in a smooth random direction. Makes tunnels wind.", fk(0.0, 64.0), json!(0.0));
    });
    for (key, label) in [("fade_in", "Weak low down, full higher up"), ("fade_out", "Full low down, gone higher up")] {
        let cur = get(cx.cur, &format!("{n}.{key}")).cloned().unwrap_or(Value::Null);
        let mut on = !cur.is_null();
        if ui.add_enabled(!cx.read_only, egui::Checkbox::new(&mut on, label)).changed() {
            let (lo, hi) = rows;
            let (a, b) = if key == "fade_in" { (lo, lo + (hi - lo) / 4) } else { (hi - (hi - lo) / 4, hi) };
            ops.push(crate::caves2_ui::fade_edit(&format!("{n}.{key}"), on.then_some((a, b.max(a + 1)))));
        }
        if !cur.is_null() {
            egui::Grid::new(("cave-fade", st.path.as_str(), j, key)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                row(ui, cx, ops, &format!("{n}.{key}.from"), "  from row", "The ramp starts here.", ik(-64, 576), json!(0));
                row(ui, cx, ops, &format!("{n}.{key}.to"), "  to row", "The ramp ends here.", ik(-64, 576), json!(0));
            });
        }
    }
}

fn cave_mask_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, q: &str, m: &CaveMask) {
    egui::Grid::new(("cave-mask-grid", q)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| match m {
        CaveMask::Height { .. } => {
            row(ui, cx, ops, &format!("{q}.min"), "From row", "Lowest row where the layer is there.", fk(-64.0, 576.0), json!(8.0));
            row(ui, cx, ops, &format!("{q}.max"), "To row", "Highest row where the layer is there.", fk(-64.0, 576.0), json!(60.0));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade (rows)", "How far outside the range the layer fades out.", fk(0.0, 576.0), json!(0.0));
        }
        CaveMask::Noise { .. } => {
            row(ui, cx, ops, &format!("{q}.scale"), "Patch size (blocks)", "Size of the patches on every axis.", fk(4.0, 512.0), json!(24.0));
            row(ui, cx, ops, &format!("{q}.octaves"), "Detail (octaves)", "Finer patches.", ik(1, 4), json!(2));
            row(ui, cx, ops, &format!("{q}.threshold"), "Threshold", "The noise (0 to 1) must be above this.", fk(-1.0, 2.0), json!(0.5));
            row(ui, cx, ops, &format!("{q}.fade"), "Fade", "How soft the edges are.", fk(0.0, 2.0), json!(0.0));
        }
    });
}

fn cave_props(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, st: &Stack, j: usize, l: &CaveLayer, rows: (i32, i32)) {
    let lp = st.layer_path(j);
    let p = palette(ui);
    help_strip(ui, kp::CAVE_HELP);
    for i in issues_under(cx, &lp) {
        ui.colored_label(p.warn, format!("{}: {}", i.path.strip_prefix(&lp).unwrap_or(&i.path).trim_start_matches('.'), i.message));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Name");
        let mut name = l.name.clone();
        if ui.add_enabled(!cx.read_only, egui::TextEdit::singleline(&mut name).hint_text(l.title()).desired_width(180.0)).changed() {
            ops.push(Op::Set(format!("{lp}.name"), json!(name.chars().take(48).collect::<String>())));
        }
    });
    ui.add_space(4.0);
    cave_rows(ui, cx, ops, st, j, rows);
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Masks ({})", l.masks.len())).strong()).on_hover_text("A mask switches the layer off in some rows or patches.");
    for (k, m) in l.masks.iter().enumerate() {
        let q = format!("{lp}.masks[{k}]");
        egui::Frame::NONE.stroke(Stroke::new(1.0, p.border)).corner_radius(3.0).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let height = matches!(m, CaveMask::Height { .. });
            ui.horizontal(|ui| {
                ui.label(RichText::new(if height { "Height" } else { "Noise patches" }).strong());
                if ui.add_enabled(!cx.read_only, egui::Button::new("Remove").small()).clicked() {
                    let path = format!("{lp}.masks");
                    if let Some(mut ms) = get(cx.cur, &path).and_then(Value::as_array).cloned() {
                        ms.remove(k);
                        ops.push(Op::Set(path, Value::Array(ms)));
                    }
                }
            });
            ui.label(RichText::new(kp::cave_mask_help(height)).small().color(p.weak));
            cave_mask_rows(ui, cx, ops, &q, m);
        });
    }
    ui.add_enabled_ui(!cx.read_only && l.masks.len() < MAX_CAVE_MASKS, |ui| {
        ui.menu_button("+ Add mask", |ui| {
            for (key, label) in [("height", "Height"), ("noise", "Noise patches")] {
                if ui.button(label).clicked() {
                    ops.extend(add_cave_mask_edit(cx.cur, st, j, key, rows));
                    ui.close();
                }
            }
        });
    });
    egui::CollapsingHeader::new("Advanced").id_salt(("cave-adv", st.path.as_str(), j)).default_open(false).show(ui, |ui| {
        egui::Grid::new(("cave-adv-grid", st.path.as_str(), j)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            row(ui, cx, ops, &format!("{lp}.salt"), "Seed variant", "Which random pattern the layer's noise uses. A layer keeps its pattern when it moves.", ik(0, 1_000_000), json!(l.salt.unwrap_or(j as u32)));
        });
    });
}

/// The layers part of a recipe carver's editor. `true` = it drew the carver's recipe (the caller skips its own recipe editor). A plain recipe
/// (no layers yet) gets a button that turns it into layers and returns `false`.
pub fn cave_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) -> bool {
    let st = Stack::carver(root, i);
    let Some(carver) = get(cx.cur, &st.path) else { return false };
    let has_graph = carver.get("graph").is_some();
    let layers: Vec<CaveLayer> = read(cx.cur, &st);
    let rows = (carver.get("min_y").and_then(Value::as_i64).unwrap_or(8) as i32, carver.get("max_y").and_then(Value::as_i64).unwrap_or(60) as i32);
    if has_graph && layers.is_empty() {
        let g: Option<mc_worldgen_config::Graph> = carver.get("graph").and_then(|g| serde_json::from_value(g.clone()).ok());
        let convertible = g.as_ref().is_some_and(|g| cave_layers_from_graph(g).is_some());
        migration_banner(
            ui,
            cx,
            ops,
            if convertible {
                "This recipe is still a node graph. The node editor is gone: convert it to layers (the same caves), or leave it as it is."
            } else {
                "This recipe is an old node graph that is not a plain stack of noise layers. It cannot be edited here any more; it keeps carving the same cells."
            },
            migrate_carver_edit(cx.cur, root, i),
            None,
        );
        return true;
    }
    if layers.is_empty() {
        ui.horizontal(|ui| {
            if ui.add_enabled(!cx.read_only, egui::Button::new("Edit as layers")).on_hover_text("Turns the recipe into cave layers with masks and an eye per layer. The same cells are carved (one undo step).").clicked() {
                ops.extend(migrate_carver_edit(cx.cur, root, i));
            }
        });
        return false;
    }
    egui::CollapsingHeader::new(RichText::new(format!("Cave layers ({})", layers.len())).strong()).id_salt((root, "cave-layers", i)).default_open(true).show(ui, |ui| {
        let mut add = |ui: &mut Ui, cur: &[CaveLayer]| -> Option<CaveLayer> {
            let mut out = None;
            if ui.button("Noise layer").on_hover_text("A new noise layer on top of the stack").clicked() {
                out = Some(new_cave_layer(cur.is_empty()));
            }
            out
        };
        list_ui(ui, cx, ops, &st, &layers, &[], &mut add);
        let sel = selected(ui, &st, layers.len());
        ui.add_space(6.0);
        ui.separator();
        ui.label(RichText::new(format!("Layer: {}", layers[sel].shown_name())).strong());
        cave_props(ui, cx, ops, &st, sel, &layers[sel], rows);
    });
    true
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the one-time prompt

/// What the user answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Convert,
    KeepLegacy,
    Later,
}

/// The window that offers the migration when a document with node graphs opens. `None` while it waits for an answer.
pub fn prompt(ctx: &egui::Context, p: Pending, read_only: bool) -> Option<Answer> {
    let mut out = None;
    egui::Window::new("This document uses node graphs").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_max_width(460.0);
        let mut what = Vec::new();
        if p.biomes > 0 {
            what.push(format!("{} biome{} shaped", p.biomes, if p.biomes == 1 { "" } else { "s" }));
        }
        if p.carvers > 0 {
            what.push(format!("{} cave recipe{}", p.carvers, if p.carvers == 1 { "" } else { "s" }));
        }
        ui.label(format!("{} by a node graph. The Studio now edits the ground and the caves with layers instead of nodes.", what.join(" and ")));
        ui.add_space(4.0);
        ui.label("Convert to layers: the terrain and the caves stay exactly the same; a graph that is more than a simple stack becomes one Legacy layer.");
        ui.label("Keep as Legacy layers: every graph becomes one layer that runs as before.");
        ui.weak("Both are one undo step. Nothing changes if you choose Later (the graphs keep working; each biome shows the choice again).");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!read_only, egui::Button::new("Convert to layers")).clicked() {
                out = Some(Answer::Convert);
            }
            if ui.add_enabled(!read_only, egui::Button::new("Keep as Legacy layers")).clicked() {
                out = Some(Answer::KeepLegacy);
            }
            if ui.button("Later").clicked() {
                out = Some(Answer::Later);
            }
        });
    });
    out
}

#[cfg(test)]
mod tests;
