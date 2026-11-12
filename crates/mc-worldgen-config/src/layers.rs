//! The layers model (WG-LAYERS, `docs/extensions/worldgen/PRESETS-2.md` section 2): an ordered stack of layers replaces the node graph as the
//! user-facing way to shape ground and caves. A stack is **data** (`BandBiome::layers`, `ExtraCarver::cave_layers`); the generator compiles it
//! once into the node [`Graph`] of WG-T2 and runs the existing register program, so the evaluator, its speed and its exactness tests are shared.
//!
//! * **Terrain layers** ([`TerrainLayer`]) work per ground column: a kind (noise, curve, terraces, cliffs, interior rise, peak height, overhang,
//!   stamps, or an old graph), a blend mode, a strength, masks, a feather and a seed variant (`salt`). Value layers add their height offset to the
//!   stack below with their blend mode; modifier layers (terraces, peak height) reshape what is below them (strength and masks then lerp between
//!   the old and the new ground).
//! * **Default = no extra nodes.** A layer with blend Add, strength 1 and no masks compiles to exactly the nodes the classic shaping term has, so
//!   [`layers_from_shaping`] gives a stack whose graph is node for node the graph of `Graph::from_shaping` (tested with [`Graph::semantic_key`]).
//! * **Hidden layers** (`visible: false`) stay in the document and the hash, and are skipped by the compiler. Noise seed variants are explicit
//!   (`salt`), or `AUTO_SALT_BASE + 8 * index` while absent; a stamps layer's lattice is keyed by its index too, never by what is hidden.
//! * **Migration** (one way, no data loss): [`layers_from_shaping`], [`layers_from_graph`] (a chain it recognises exactly, else one `legacy_graph`
//!   layer that runs the graph as before), [`cave_layers_from_recipe`], [`cave_layers_from_graph`]. A graph conversion is only accepted when the
//!   compiled stack has the same [`Graph::semantic_key`] as the original, so a conversion can not change a single block.
//!
//! Masks and kinds that later slices fill in (ocean distance, regions, painted stamps) are in the types already; the validator refuses them until
//! their slice lands.

use crate::cave_kinds::{Combine, NoiseLayer, MAX_CAVE_LAYERS};
use crate::graph::{Domain, Graph, Node, NodeKind, SEED_BILLOW, SEED_CLIFF, SEED_CURVE, SEED_RIDGED, SEED_SUMMIT};
use crate::shaping::{BiomeShaping, Cliffs, CurveInput, CurvePoint, Easing, InteriorRise, NoiseTerm, SummitNoise, Terraces, MAX_CURVE_POINTS, MAX_INTERIOR};
use crate::stamps::StampScatter;

const WALL_WIDTH_F: f64 = crate::plateau::WALL_WIDTH as f64;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most layers in one stack (hidden ones count).
pub const MAX_LAYERS: usize = 24;
/// The most masks on one layer.
pub const MAX_LAYER_MASKS: usize = 4;
/// The most nodes / noise nodes a compiled stack may have (a hand-built graph is limited to 48 / 8).
pub const MAX_STACK_NODES: usize = 160;
pub const MAX_STACK_NOISES: usize = 16;
/// The most masks on one cave layer.
pub const MAX_CAVE_MASKS: usize = 2;
/// A noise whose layer names no `salt` uses the variant `AUTO_SALT_BASE + 8 * layer index + slot`.
pub const AUTO_SALT_BASE: u32 = 100_000;
/// The highest `salt`.
pub const MAX_SALT: u32 = 1_000_000;
/// The node id of the stamps node of layer `i` is `STAMP_NODE_BASE + i` (the id seeds the stamp lattice, so it must not move when a layer above is
/// hidden).
pub const STAMP_NODE_BASE: u16 = 2000;

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_true(b: &bool) -> bool {
    *b
}
fn yes() -> bool {
    true
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn one() -> f32 {
    1.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn two() -> i32 {
    2
}

/// How a layer joins the stack below it. The result is lerped from the old value to the blended one by `strength x mask`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerBlend {
    /// Adds the layer's blocks (strength scales them; -1..=1).
    #[default]
    Add,
    /// Takes the layer's blocks away (strength -1..=1).
    Subtract,
    /// Below x layer.
    Multiply,
    Max,
    Min,
    /// The layer's value replaces what is below (lerped by strength x mask).
    Replace,
    /// `a + b - a * b`.
    Screen,
}

impl LayerBlend {
    pub const ALL: [LayerBlend; 7] = [LayerBlend::Add, LayerBlend::Subtract, LayerBlend::Multiply, LayerBlend::Max, LayerBlend::Min, LayerBlend::Replace, LayerBlend::Screen];
}

/// How the masks of a layer are combined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskMode {
    #[default]
    Multiply,
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseShape {
    #[default]
    Plain,
    Ridged,
    Billow,
}

impl NoiseShape {
    fn index(self) -> f64 {
        match self {
            NoiseShape::Plain => 0.0,
            NoiseShape::Ridged => 1.0,
            NoiseShape::Billow => 2.0,
        }
    }
}

/// What a curve layer reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveSource {
    /// A noise (-1..1): input -> blocks. `warp` (WG-PRESETS-C, blocks, 0 = none): a domain warp of the noise as on a noise layer.
    Noise {
        scale: f32,
        octaves: i32,
        #[serde(default, skip_serializing_if = "is_zero")]
        warp: f32,
    },
    /// The height itself: the **height warp** (input y -> how many blocks the world is shifted up there before the terrain is shaped). Not a
    /// value layer: no blend, masks or strength.
    Y,
    /// The interior distance (blocks inside the biome, up to `cap`).
    Interior { cap: f32 },
    /// The offset the stack below has made at the column (blocks).
    HeightSoFar,
    /// Blocks from the nearest ocean column, up to `cap` (WG-REGION).
    OceanDistance { cap: f32 },
    /// A region field (`radial`, `edge`, `axis`, `along`, `inside`; `"2:edge"` = the second region definition only) (WG-REGION).
    Region { field: String },
}

/// A mask: a 0..1 factor per column that scales the layer's effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayerMask {
    /// The ground height so far (biome height + the offset below), blocks: 1 inside `min..=max`, easing to 0 over `fade` outside.
    Height { min: f32, max: f32, #[serde(default, skip_serializing_if = "is_zero")] fade: f32 },
    /// The slope of the offset below (per block of distance; the stack below must depend on the position alone: noise, curves, stamps).
    Slope { min: f32, max: f32, #[serde(default, skip_serializing_if = "is_zero")] fade: f32 },
    /// A noise patch: 0 below `threshold`, 1 above, over `fade` (noise units).
    Noise {
        scale: f32,
        #[serde(default = "two")]
        octaves: i32,
        #[serde(default)]
        threshold: f32,
        #[serde(default, skip_serializing_if = "is_zero")]
        fade: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        salt: Option<u32>,
    },
    /// Blocks inside the biome: 0 up to `start`, 1 from `full` (plus the layer's feather) on.
    Interior { start: f32, full: f32 },
    /// Reserved (WG-REGION): the share of other biomes.
    Biome { ids: Vec<i32>, #[serde(default, skip_serializing_if = "is_false")] share: bool },
    /// Blocks from the ocean: 1 inside `min..=max`, easing to 0 over `fade` outside (WG-REGION).
    OceanDistance { min: f32, max: f32, #[serde(default, skip_serializing_if = "is_zero")] fade: f32 },
    /// A region field in `min..=max` (see [`CurveSource::Region`]), easing to 0 over `fade` outside (WG-REGION).
    Region { field: String, min: f32, max: f32, #[serde(default, skip_serializing_if = "is_zero")] fade: f32 },
    /// Reserved (ST-LAYERS-UI): a painted stamp.
    Painted { stamp: String },
}

impl LayerMask {
    fn reserved(&self) -> Option<&'static str> {
        match self {
            LayerMask::Biome { .. } => Some("biome shares (a later slice)"),
            LayerMask::Painted { .. } => Some("painted masks (ST-LAYERS-UI)"),
            _ => None,
        }
    }
}

/// What a terrain layer does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayerKind {
    /// Fractal noise over the ground plane times the amplitude (blocks): plain keeps the sign, ridged and billow are 0..1. `warp` (WG-PRESETS-C,
    /// blocks, 0 = none) is a domain warp: the sampling position is pushed around by two noises of the same scale, so ridges bend and valleys
    /// meander instead of lying in the even lanes of plain fractal noise. Absent from the file and the hash at 0.
    Noise {
        shape: NoiseShape,
        scale: f32,
        octaves: i32,
        amplitude: f32,
        #[serde(default, skip_serializing_if = "is_zero")]
        warp: f32,
    },
    /// A curve through the points (input -> blocks); `y` input = the height warp.
    Curve {
        input: CurveSource,
        points: Vec<CurvePoint>,
        #[serde(default, skip_serializing_if = "is_false")]
        smooth: bool,
    },
    /// Snaps the stack below to steps (modifier; also flattens the noise on the treads like the classic term).
    Terraces(Terraces),
    /// A step in the ground along the contour of a noise.
    Cliffs(Cliffs),
    /// Lifts the ground the deeper inside the biome (the classic interior rise, with its summit crags).
    Rise(InteriorRise),
    /// Lifts the stack below until its crests reach `y` (modifier; adds the shortfall as roughness).
    Peak { y: i32 },
    /// More overhang (0..=2): how much stronger the positive 3D noise is.
    Overhang { amount: f32 },
    /// Sculpted stamps from the library, scattered on a lattice.
    Stamps { stamps: Vec<StampScatter> },
    /// A volcano cone around the centre of a region (WG-VOLC): a gradual rise, a crater bowl, gullies.
    Cone(crate::cone::ConeSpec),
    /// A mesa: a flat tableland with stepped flanks and canyons (WG-PRESETS-A, `plateau.rs`).
    Plateau(crate::plateau::PlateauSpec),
    /// An old WG-T2 node graph, evaluated as before.
    LegacyGraph { graph: Graph },
}

impl LayerKind {
    /// Modifiers reshape the stack below; the others add a value to it.
    pub fn is_modifier(&self) -> bool {
        matches!(self, LayerKind::Terraces(_) | LayerKind::Peak { .. } | LayerKind::Overhang { .. })
    }

    fn is_warp(&self) -> bool {
        matches!(self, LayerKind::Curve { input: CurveSource::Y, .. })
    }

    /// The title the Studio shows for a new layer of this kind.
    pub fn title(&self) -> &'static str {
        match self {
            LayerKind::Noise { .. } => "Noise",
            LayerKind::Curve { input: CurveSource::Y, .. } => "Height warp",
            LayerKind::Curve { .. } => "Curve",
            LayerKind::Terraces(_) => "Terraces",
            LayerKind::Cliffs(_) => "Cliffs",
            LayerKind::Rise(_) => "Interior rise",
            LayerKind::Peak { .. } => "Peak height",
            LayerKind::Overhang { .. } => "Overhang",
            LayerKind::Stamps { .. } => "Stamps",
            LayerKind::Cone(_) => "Volcano cone",
            LayerKind::Plateau(_) => "Plateau",
            LayerKind::LegacyGraph { .. } => "Legacy graph",
        }
    }
}

/// One layer of a terrain stack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainLayer {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    pub kind: LayerKind,
    #[serde(default, skip_serializing_if = "is_default_blend")]
    pub blend: LayerBlend,
    /// 0..=1 (-1..=1 for Add / Subtract).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<LayerMask>,
    #[serde(default, skip_serializing_if = "is_default_mode")]
    pub mask_mode: MaskMode,
    /// 1 - mask.
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert: bool,
    /// Blocks added to the fade of the layer's height masks and to the end of its interior masks.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub feather: f32,
    /// The seed variant of the layer's noise (`None` = `AUTO_SALT_BASE + 8 * index`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<u32>,
}

fn is_default_blend(b: &LayerBlend) -> bool {
    *b == LayerBlend::Add
}
fn is_default_mode(m: &MaskMode) -> bool {
    *m == MaskMode::Multiply
}

impl TerrainLayer {
    pub fn new(kind: LayerKind) -> Self {
        Self { name: String::new(), visible: true, kind, blend: LayerBlend::Add, strength: 1.0, masks: Vec::new(), mask_mode: MaskMode::Multiply, invert: false, feather: 0.0, salt: None }
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    pub fn with_salt(mut self, salt: u32) -> Self {
        self.salt = Some(salt);
        self
    }
}

/// Whether a stack changes the ground (some layer is visible): an all-hidden stack is the same as no stack.
pub fn is_active(layers: &[TerrainLayer]) -> bool {
    layers.iter().any(|l| l.visible)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// compile (terrain)

/// A compiled stack: the graph and which layer each node came from (for the validator's messages).
pub struct CompiledTerrain {
    pub graph: Graph,
    pub owner: BTreeMap<u16, usize>,
}

struct Cx {
    nodes: Vec<Node>,
    owner: BTreeMap<u16, usize>,
    next: u16,
    reserved: BTreeSet<u16>,
    layer: usize,
    errors: Vec<(usize, String)>,
}

impl Cx {
    fn new(reserved: BTreeSet<u16>) -> Self {
        Self { nodes: Vec::new(), owner: BTreeMap::new(), next: 0, reserved, layer: 0, errors: Vec::new() }
    }

    fn err(&mut self, m: impl Into<String>) {
        self.errors.push((self.layer, m.into()));
    }

    fn fresh(&mut self) -> u16 {
        loop {
            self.next += 1;
            if !self.reserved.contains(&self.next) {
                return self.next;
            }
        }
    }

    fn push(&mut self, id: u16, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)], curve: Vec<CurvePoint>) -> u16 {
        let mut n = Node::new(id, kind);
        n.p = p.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        n.inputs = inputs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        n.curve = curve;
        self.owner.insert(id, self.layer);
        self.nodes.push(n);
        id
    }

    fn add(&mut self, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]) -> u16 {
        let id = self.fresh();
        self.push(id, kind, p, inputs, Vec::new())
    }

    fn add_curve(&mut self, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)], curve: Vec<CurvePoint>) -> u16 {
        let id = self.fresh();
        self.push(id, kind, p, inputs, curve)
    }

    fn constant(&mut self, v: f64) -> u16 {
        self.add(NodeKind::Constant, &[("value", v)], &[])
    }

    fn bin(&mut self, kind: NodeKind, a: u16, b: u16) -> u16 {
        self.add(kind, &[], &[("a", a), ("b", b)])
    }

    fn mix(&mut self, a: u16, b: u16, mask: u16) -> u16 {
        self.add(NodeKind::Mix, &[], &[("a", a), ("b", b), ("mask", mask)])
    }
}

fn auto_salt(i: usize, slot: u32) -> u32 {
    AUTO_SALT_BASE + 8 * i as u32 + slot
}

/// The graph a terrain stack stands for. `Err` lists `(layer index, message)`. An all-hidden or empty stack compiles to a zero offset (callers
/// that want "no stack" check [`is_active`] first).
pub fn compile_terrain(layers: &[TerrainLayer]) -> Result<CompiledTerrain, Vec<(usize, String)>> {
    let visible: Vec<usize> = (0..layers.len()).filter(|&i| layers[i].visible).collect();
    // a lone, plain legacy graph runs verbatim (gap / damp / overhang sockets, height warp and all)
    if let [i] = visible[..] {
        let l = &layers[i];
        if let LayerKind::LegacyGraph { graph } = &l.kind {
            if l.blend == LayerBlend::Add && l.strength == 1.0 && l.masks.is_empty() {
                let owner = graph.nodes.iter().map(|n| (n.id, i)).collect();
                return Ok(CompiledTerrain { graph: graph.clone(), owner });
            }
        }
    }
    let mut reserved = BTreeSet::new();
    let mut legacy_seen = 0;
    for &i in &visible {
        if let LayerKind::LegacyGraph { graph } = &layers[i].kind {
            legacy_seen += 1;
            reserved.extend(graph.nodes.iter().map(|n| n.id));
        }
    }
    let mut cx = Cx::new(reserved);
    if legacy_seen > 1 {
        cx.layer = visible.iter().copied().filter(|&i| matches!(layers[i].kind, LayerKind::LegacyGraph { .. })).nth(1).unwrap_or(0);
        cx.err("only one legacy graph layer may be visible");
    }
    let mut acc: Option<u16> = None;
    let (mut gap, mut damp, mut over): (Option<u16>, Option<u16>, Option<u16>) = (None, None, None);
    let mut warp: Option<(Vec<CurvePoint>, bool)> = None;
    for &i in &visible {
        let l = &layers[i];
        cx.layer = i;
        let salt = |slot: u32| l.salt.unwrap_or_else(|| auto_salt(i, slot)) as f64;
        if l.kind.is_warp() {
            let LayerKind::Curve { points, smooth, .. } = &l.kind else { unreachable!() };
            if warp.is_some() {
                cx.err("only one height warp layer may be visible");
            }
            warp = Some((points.clone(), *smooth));
            continue;
        }
        let factor = mask_factor(&mut cx, l, i, acc);
        match &l.kind {
            LayerKind::Terraces(t) => {
                if damp.is_some() {
                    cx.err("only one terraces layer may be visible");
                }
                let h = acc.unwrap_or_else(|| cx.constant(0.0));
                let t_node = cx.add(NodeKind::Terrace, &[("step", t.step as f64), ("smoothness", t.smoothness as f64), ("world", 1.0)], &[("in", h)]);
                let d = cx.constant(1.0 - t.smoothness as f64);
                acc = Some(lerp_to(&mut cx, h, t_node, factor));
                damp = Some(scale_by(&mut cx, d, factor));
            }
            LayerKind::Peak { y } => {
                if gap.is_some() {
                    cx.err("only one peak height layer may be visible");
                }
                let h = acc.unwrap_or_else(|| cx.constant(0.0));
                let lift = cx.add(NodeKind::Peak, &[("y", *y as f64), ("out", 0.0)], &[("in", h)]);
                let g = cx.add(NodeKind::Peak, &[("y", *y as f64), ("out", 1.0)], &[("in", h)]);
                acc = Some(lerp_to(&mut cx, h, lift, factor));
                gap = Some(scale_by(&mut cx, g, factor));
            }
            LayerKind::Overhang { amount } => {
                if over.is_some() {
                    cx.err("only one overhang layer may be visible");
                }
                let o = cx.constant(*amount as f64);
                over = Some(scale_by(&mut cx, o, factor));
            }
            kind => {
                let Some(v) = value_node(&mut cx, kind, i, &salt, acc, &mut gap, &mut damp, &mut over, &mut warp) else { continue };
                acc = Some(blend_in(&mut cx, l.blend, acc, v, factor));
            }
        }
    }
    if !cx.errors.is_empty() {
        return Err(cx.errors);
    }
    let height = acc.unwrap_or_else(|| cx.constant(0.0));
    let mut inputs = vec![("height", height)];
    for (name, v) in [("gap", gap), ("damp", damp), ("overhang", over)] {
        if let Some(v) = v {
            inputs.push((name, v));
        }
    }
    let mut p = vec![("mode", 0.0)];
    let mut curve = Vec::new();
    if let Some((points, smooth)) = warp {
        if smooth {
            p.push(("warp_smooth", 1.0));
        }
        curve = points;
    }
    let id = cx.fresh();
    cx.layer = layers.len();
    cx.push(id, NodeKind::OutGround, &p, &inputs, curve);
    Ok(CompiledTerrain { graph: Graph::new(cx.nodes), owner: cx.owner })
}

/// The node of a value layer (its offset in blocks before blend, strength and mask). `None` after an error.
#[allow(clippy::too_many_arguments)]
fn value_node(
    cx: &mut Cx,
    kind: &LayerKind,
    i: usize,
    salt: &dyn Fn(u32) -> f64,
    acc: Option<u16>,
    gap: &mut Option<u16>,
    damp: &mut Option<u16>,
    over: &mut Option<u16>,
    warp: &mut Option<(Vec<CurvePoint>, bool)>,
) -> Option<u16> {
    Some(match kind {
        LayerKind::Noise { shape, scale, octaves, amplitude, warp } => {
            let mut p = vec![("shape", shape.index()), ("scale", *scale as f64), ("octaves", *octaves as f64), ("amplitude", *amplitude as f64), ("seed", salt(0))];
            // (the warp parameter only exists on the node when it is set: an unwarped layer compiles to the node it always did)
            if *warp > 0.0 {
                p.push(("warp", *warp as f64));
            }
            cx.add(NodeKind::Noise, &p, &[])
        }
        LayerKind::Curve { input, points, smooth } => {
            let src = match input {
                CurveSource::Noise { scale, octaves, warp } => {
                    let mut p = vec![("shape", 0.0), ("scale", *scale as f64), ("octaves", *octaves as f64), ("amplitude", 1.0), ("seed", salt(0))];
                    if *warp > 0.0 {
                        p.push(("warp", *warp as f64));
                    }
                    cx.add(NodeKind::Noise, &p, &[])
                }
                CurveSource::Interior { cap } => cx.add(NodeKind::InteriorDistance, &[("cap", *cap as f64)], &[]),
                CurveSource::HeightSoFar => acc.unwrap_or_else(|| cx.constant(0.0)),
                CurveSource::Y => unreachable!("the height warp is handled before"),
                CurveSource::OceanDistance { cap } => cx.add(NodeKind::OceanDistance, &[("cap", cap.clamp(4.0, MAX_INTERIOR) as f64)], &[]),
                CurveSource::Region { field } => match region_node(cx, field) {
                    Some(n) => n,
                    None => {
                        cx.err(format!("unknown region field \"{field}\" (use radial, edge, axis, along or inside, optionally as \"2:radial\")"));
                        return None;
                    }
                },
            };
            cx.add_curve(NodeKind::Curve, &[("smooth", f64::from(*smooth))], &[("in", src)], points.clone())
        }
        LayerKind::Cliffs(k) => {
            let n = cx.add(NodeKind::Noise, &[("shape", 0.0), ("scale", k.scale as f64), ("octaves", 2.0), ("amplitude", 1.0), ("seed", salt(0))], &[]);
            cx.add(NodeKind::Cliff, &[("threshold", k.threshold as f64), ("height", k.height as f64), ("sharpness", k.sharpness as f64)], &[("in", n)])
        }
        LayerKind::Rise(r) => {
            let cap = r.full.clamp(4.0, MAX_INTERIOR) as f64;
            let dist = cx.add(NodeKind::InteriorDistance, &[("cap", cap)], &[]);
            let mut inputs = vec![("dist", dist)];
            let easing = Easing::ALL.iter().position(|x| *x == r.easing).unwrap_or(1) as f64;
            let mut p = vec![("start", r.start as f64), ("full", r.full as f64), ("height", r.height as f64), ("easing", easing), ("sharpness", r.sharpness.filter(|s| *s > 0.0).unwrap_or(0.0) as f64)];
            if let Some(t) = &r.summit {
                let n = cx.add(NodeKind::Noise, &[("shape", 0.0), ("scale", t.scale as f64), ("octaves", t.octaves as f64), ("amplitude", 1.0), ("seed", salt(0))], &[]);
                inputs.push(("crags", n));
                p.push(("crag_amp", t.amplitude as f64));
                p.push(("crag_ridged", f64::from(t.ridged)));
            }
            let curve = if r.easing == Easing::Custom { r.curve.clone() } else { Vec::new() };
            cx.add_curve(NodeKind::Rise, &p, &inputs, curve)
        }
        LayerKind::Stamps { stamps } => {
            let id = STAMP_NODE_BASE + i as u16;
            if cx.reserved.contains(&id) {
                cx.err("a legacy graph uses the node ids a stamps layer needs (2000 and up)");
                return None;
            }
            let mut n = Node::new(id, NodeKind::Scatter);
            n.stamps = stamps.clone();
            cx.owner.insert(id, cx.layer);
            cx.nodes.push(n);
            id
        }
        LayerKind::Cone(c) => cx.add(
            NodeKind::Cone,
            &[
                ("region", c.region as f64),
                ("radius_lo", c.radius[0] as f64),
                ("radius_hi", c.radius[1] as f64),
                ("height_lo", c.height[0] as f64),
                ("height_hi", c.height[1] as f64),
                ("profile", c.profile as f64),
                ("crater_radius", c.crater_radius as f64),
                ("crater_depth", c.crater_depth as f64),
                ("gullies", c.gullies as f64),
                ("gully_depth", c.gully_depth as f64),
                ("roughness", c.roughness as f64),
            ],
            &[],
        ),
        LayerKind::Plateau(pl) => plateau_node(cx, pl, salt),
        LayerKind::LegacyGraph { graph } => return splice(cx, graph, gap, damp, over, warp),
        LayerKind::Terraces(_) | LayerKind::Peak { .. } | LayerKind::Overhang { .. } => unreachable!("modifiers are handled before"),
    })
}

/// The nodes of a plateau layer: `A(d) + B(d) * (top - steps)` with `d` the interior distance, minus the canyons.
fn plateau_node(cx: &mut Cx, pl: &crate::plateau::PlateauSpec, salt: &dyn Fn(u32) -> f64) -> u16 {
    let c = pl.curves();
    let dist = cx.add(NodeKind::InteriorDistance, &[("cap", (c.cap as f64).clamp(4.0, MAX_INTERIOR as f64))], &[]);
    let a = cx.add_curve(NodeKind::Curve, &[("smooth", 0.0)], &[("in", dist)], c.a);
    let b = cx.add_curve(NodeKind::Curve, &[("smooth", 0.0)], &[("in", dist)], c.b);
    let n = cx.add(NodeKind::Noise, &[("shape", 0.0), ("scale", pl.scale as f64), ("octaves", 2.0), ("amplitude", 1.0), ("seed", salt(0))], &[]);
    let top = cx.add(NodeKind::Remap, &[("in_lo", -0.7), ("in_hi", 0.7), ("out_lo", pl.level[0] as f64), ("out_hi", pl.level[1] as f64), ("clamp", 1.0)], &[("in", n)]);
    let sum = cx.constant(c.steps_sum as f64);
    let rest = cx.bin(NodeKind::Subtract, top, sum);
    let wall = cx.bin(NodeKind::Multiply, b, rest);
    let mut res = cx.bin(NodeKind::Add, a, wall);
    if let Some(e) = pl.erosion.filter(|e| e.amplitude > 0.0) {
        let r = cx.add(NodeKind::Noise, &[("shape", 1.0), ("scale", e.scale as f64), ("octaves", e.octaves as f64), ("amplitude", 1.0), ("seed", salt(1))], &[]);
        let m = cx.add(NodeKind::Remap, &[("in_lo", 0.80), ("in_hi", 0.95), ("out_lo", 0.0), ("out_hi", 1.0), ("clamp", 1.0)], &[("in", r)]);
        // (canyons only on the top and the wall, not on the lower terraces)
        let from = (pl.steps_width() as f64).max(1.0);
        let gate = cx.add(NodeKind::Remap, &[("in_lo", from), ("in_hi", from + WALL_WIDTH_F), ("out_lo", 0.0), ("out_hi", 1.0), ("clamp", 1.0)], &[("in", dist)]);
        let cut = cx.bin(NodeKind::Multiply, m, gate);
        let amp = cx.constant(e.amplitude as f64);
        let cut = cx.bin(NodeKind::Multiply, cut, amp);
        res = cx.bin(NodeKind::Subtract, res, cut);
    }
    res
}

/// Copies a legacy graph into the stack under its own node ids; returns its ground offset. Its extra outputs fill the stack's free sockets.
fn splice(cx: &mut Cx, g: &Graph, gap: &mut Option<u16>, damp: &mut Option<u16>, over: &mut Option<u16>, warp: &mut Option<(Vec<CurvePoint>, bool)>) -> Option<u16> {
    let Some(out) = g.output().filter(|o| o.kind == NodeKind::OutGround) else {
        cx.err("the graph has no ground output");
        return None;
    };
    let Some(&height) = out.inputs.get("height") else {
        cx.err("the graph's ground output has no height");
        return None;
    };
    for n in g.nodes.iter().filter(|n| !n.kind.is_output()) {
        cx.owner.insert(n.id, cx.layer);
        cx.nodes.push(n.clone());
    }
    for (sock, slot) in [("gap", gap), ("damp", damp), ("overhang", over)] {
        if let Some(&src) = out.inputs.get(sock) {
            if slot.is_some() {
                cx.err(format!("the graph's {sock} output clashes with another layer's"));
            } else {
                *slot = Some(src);
            }
        }
    }
    if !out.curve.is_empty() {
        if warp.is_some() {
            cx.err("the graph's height warp clashes with a height warp layer");
        } else {
            *warp = Some((out.curve.clone(), out.param("warp_smooth") == 1.0));
        }
    }
    Some(if out.param("mode") == 1.0 {
        let base = cx.add(NodeKind::BiomeHeight, &[], &[]);
        cx.bin(NodeKind::Subtract, height, base)
    } else {
        height
    })
}

/// A region-field node for `"radial"` / `"2:edge"`; `None` for a name that does not parse.
fn region_node(cx: &mut Cx, field: &str) -> Option<u16> {
    let (f, n) = crate::regions::RegionField::parse(field)?;
    Some(cx.add(NodeKind::RegionField, &[("field", f.index() as f64), ("region", n as f64)], &[]))
}

/// `1` when the layer is plain; else the strength x mask node.
fn mask_factor(cx: &mut Cx, l: &TerrainLayer, i: usize, acc: Option<u16>) -> Option<u16> {
    let mut m: Option<u16> = None;
    for (k, mk) in l.masks.iter().enumerate() {
        let node = match mk {
            LayerMask::Height { min, max, fade } => {
                let base = cx.add(NodeKind::BiomeHeight, &[], &[]);
                let ground = match acc {
                    Some(a) => cx.bin(NodeKind::Add, base, a),
                    None => base,
                };
                cx.add(NodeKind::HeightMask, &[("lo", *min as f64), ("hi", *max as f64), ("falloff", (*fade + l.feather) as f64)], &[("in", ground)])
            }
            LayerMask::Slope { min, max, fade } => {
                let src = acc.unwrap_or_else(|| cx.constant(0.0));
                cx.add(NodeKind::SlopeMask, &[("lo", *min as f64), ("hi", *max as f64), ("softness", *fade as f64)], &[("in", src)])
            }
            LayerMask::Noise { scale, octaves, threshold, fade, salt } => {
                let seed = salt.unwrap_or_else(|| auto_salt(i, 1 + k as u32)) as f64;
                let n = cx.add(NodeKind::Noise, &[("shape", 0.0), ("scale", *scale as f64), ("octaves", *octaves as f64), ("amplitude", 1.0), ("seed", seed)], &[]);
                cx.add(NodeKind::NoiseMask, &[("threshold", *threshold as f64), ("softness", (*fade as f64).max(0.0001))], &[("in", n)])
            }
            LayerMask::Interior { start, full } => {
                let cap = full.clamp(4.0, MAX_INTERIOR) as f64;
                let d = cx.add(NodeKind::InteriorDistance, &[("cap", cap)], &[]);
                cx.add(NodeKind::Remap, &[("in_lo", *start as f64), ("in_hi", (*full + l.feather) as f64), ("out_lo", 0.0), ("out_hi", 1.0), ("clamp", 1.0)], &[("in", d)])
            }
            LayerMask::OceanDistance { min, max, fade } => {
                let cap = (*max + *fade + l.feather + 4.0).clamp(4.0, MAX_INTERIOR) as f64;
                let d = cx.add(NodeKind::OceanDistance, &[("cap", cap)], &[]);
                cx.add(NodeKind::HeightMask, &[("lo", *min as f64), ("hi", *max as f64), ("falloff", (*fade + l.feather) as f64)], &[("in", d)])
            }
            LayerMask::Region { field, min, max, fade } => {
                let Some(f) = region_node(cx, field) else {
                    cx.err(format!("unknown region field \"{field}\" (use radial, edge, axis, along or inside, optionally as \"2:radial\")"));
                    continue;
                };
                cx.add(NodeKind::HeightMask, &[("lo", *min as f64), ("hi", *max as f64), ("falloff", (*fade + l.feather) as f64)], &[("in", f)])
            }
            other => {
                cx.err(format!("this mask arrives with a later slice: {}", other.reserved().unwrap_or("?")));
                continue;
            }
        };
        m = Some(match m {
            None => node,
            Some(prev) => cx.bin(
                match l.mask_mode {
                    MaskMode::Multiply => NodeKind::Multiply,
                    MaskMode::Min => NodeKind::Min,
                    MaskMode::Max => NodeKind::Max,
                },
                prev,
                node,
            ),
        });
    }
    if l.invert {
        if let Some(prev) = m {
            let one = cx.constant(1.0);
            m = Some(cx.bin(NodeKind::Subtract, one, prev));
        }
    }
    match (l.strength != 1.0, m) {
        (false, m) => m,
        (true, None) => Some(cx.constant(l.strength as f64)),
        (true, Some(m)) => {
            let s = cx.constant(l.strength as f64);
            Some(cx.bin(NodeKind::Multiply, m, s))
        }
    }
}

/// `v x f` (`v` when the factor is plain).
fn scale_by(cx: &mut Cx, v: u16, f: Option<u16>) -> u16 {
    match f {
        None => v,
        Some(f) => cx.bin(NodeKind::Multiply, v, f),
    }
}

/// `a` lerped to `b` by the factor (`b` when the factor is plain).
fn lerp_to(cx: &mut Cx, a: u16, b: u16, f: Option<u16>) -> u16 {
    match f {
        None => b,
        Some(f) => cx.mix(a, b, f),
    }
}

fn blend_in(cx: &mut Cx, blend: LayerBlend, acc: Option<u16>, v: u16, f: Option<u16>) -> u16 {
    match blend {
        LayerBlend::Add | LayerBlend::Subtract => {
            let term = scale_by(cx, v, f);
            match (blend, acc) {
                (LayerBlend::Add, None) => term,
                (LayerBlend::Add, Some(a)) => cx.bin(NodeKind::Add, a, term),
                (_, a) => {
                    let a = a.unwrap_or_else(|| cx.constant(0.0));
                    cx.bin(NodeKind::Subtract, a, term)
                }
            }
        }
        _ => {
            let a = acc.unwrap_or_else(|| cx.constant(0.0));
            let r = match blend {
                LayerBlend::Multiply => cx.bin(NodeKind::Multiply, a, v),
                LayerBlend::Max => cx.bin(NodeKind::Max, a, v),
                LayerBlend::Min => cx.bin(NodeKind::Min, a, v),
                LayerBlend::Replace => v,
                _ => {
                    let sum = cx.bin(NodeKind::Add, a, v);
                    let prod = cx.bin(NodeKind::Multiply, a, v);
                    cx.bin(NodeKind::Subtract, sum, prod)
                }
            };
            lerp_to(cx, a, r, f)
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// validation

fn range(out: &mut Vec<(String, String)>, path: String, label: &str, v: f64, lo: f64, hi: f64) {
    if !v.is_finite() || v < lo || v > hi {
        out.push((path, format!("{label} must be between {lo} and {hi} (got {v})")));
    }
}

fn int_range(out: &mut Vec<(String, String)>, path: String, label: &str, v: i32, lo: i32, hi: i32) {
    if v < lo || v > hi {
        out.push((path, format!("{label} must be between {lo} and {hi} (got {v})")));
    }
}

fn curve_problems(out: &mut Vec<(String, String)>, p: &str, points: &[CurvePoint], need: usize) {
    if points.len() < need {
        out.push((format!("{p}.points"), format!("needs at least {need} point{}", if need == 1 { "" } else { "s" })));
    }
    if points.len() > MAX_CURVE_POINTS {
        out.push((format!("{p}.points"), format!("at most {MAX_CURVE_POINTS} points")));
    }
    for (j, c) in points.iter().enumerate() {
        if !c.at.is_finite() || !c.offset.is_finite() || c.at.abs() > 1.0e5 || c.offset.abs() > 1.0e5 {
            out.push((format!("{p}.points[{j}]"), "must be finite numbers within +-100000".into()));
        }
    }
    if points.windows(2).any(|w| w[0].at > w[1].at) {
        out.push((format!("{p}.points"), "points must be sorted by 'at'".into()));
    }
}

fn salt_problem(out: &mut Vec<(String, String)>, p: String, salt: Option<u32>) {
    if salt.is_some_and(|s| s > MAX_SALT) {
        out.push((p, format!("the seed variant must be at most {MAX_SALT}")));
    }
}

/// The problems of a terrain stack as `(path, message)`; the paths start with `layers[i]`. `sea_level` and `max_height` are the config's `terrain` keys.
pub fn problems(layers: &[TerrainLayer], sea_level: i32, max_height: i32) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if layers.len() > MAX_LAYERS {
        out.push(("layers".into(), format!("at most {MAX_LAYERS} layers (got {})", layers.len())));
    }
    for (i, l) in layers.iter().enumerate() {
        let p = format!("layers[{i}]");
        if l.name.chars().count() > 48 {
            out.push((format!("{p}.name"), "at most 48 characters".into()));
        }
        let wide = matches!(l.blend, LayerBlend::Add | LayerBlend::Subtract) || l.kind.is_modifier();
        range(&mut out, format!("{p}.strength"), "strength", l.strength as f64, if wide { -1.0 } else { 0.0 }, 1.0);
        range(&mut out, format!("{p}.feather"), "feather", l.feather as f64, 0.0, 512.0);
        salt_problem(&mut out, format!("{p}.salt"), l.salt);
        if l.masks.len() > MAX_LAYER_MASKS {
            out.push((format!("{p}.masks"), format!("at most {MAX_LAYER_MASKS} masks")));
        }
        for (k, m) in l.masks.iter().enumerate() {
            let q = format!("{p}.masks[{k}]");
            match m {
                LayerMask::Height { min, max, fade } => {
                    range(&mut out, format!("{q}.min"), "min", *min as f64, -1.0e5, 1.0e5);
                    range(&mut out, format!("{q}.max"), "max", *max as f64, -1.0e5, 1.0e5);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 1.0e5);
                    if min > max {
                        out.push((q.clone(), format!("min ({min}) must not be above max ({max})")));
                    }
                }
                LayerMask::Slope { min, max, fade } => {
                    range(&mut out, format!("{q}.min"), "min", *min as f64, 0.0, 64.0);
                    range(&mut out, format!("{q}.max"), "max", *max as f64, 0.0, 64.0);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 64.0);
                    if min > max {
                        out.push((q.clone(), format!("min ({min}) must not be above max ({max})")));
                    }
                }
                LayerMask::Noise { scale, octaves, threshold, fade, salt } => {
                    range(&mut out, format!("{q}.scale"), "scale", *scale as f64, 16.0, 4096.0);
                    int_range(&mut out, format!("{q}.octaves"), "octaves", *octaves, 1, 6);
                    range(&mut out, format!("{q}.threshold"), "threshold", *threshold as f64, -1.0, 1.0);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 2.0);
                    salt_problem(&mut out, format!("{q}.salt"), *salt);
                }
                LayerMask::Interior { start, full } => {
                    range(&mut out, format!("{q}.start"), "start", *start as f64, 0.0, MAX_INTERIOR as f64);
                    range(&mut out, format!("{q}.full"), "full", *full as f64, 4.0, MAX_INTERIOR as f64);
                    if *full < *start + 4.0 {
                        out.push((format!("{q}.full"), "full must be at least 4 above start".into()));
                    }
                }
                LayerMask::OceanDistance { min, max, fade } => {
                    range(&mut out, format!("{q}.min"), "min", *min as f64, 0.0, MAX_INTERIOR as f64);
                    range(&mut out, format!("{q}.max"), "max", *max as f64, 0.0, MAX_INTERIOR as f64);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, MAX_INTERIOR as f64);
                    if min > max {
                        out.push((q.clone(), format!("min ({min}) must not be above max ({max})")));
                    }
                }
                LayerMask::Region { field, min, max, fade } => {
                    if crate::regions::RegionField::parse(field).is_none() {
                        out.push((format!("{q}.field"), format!("unknown region field \"{field}\" (radial, edge, axis, along or inside; \"2:radial\" = the second region only)")));
                    }
                    range(&mut out, format!("{q}.min"), "min", *min as f64, -1.0e5, 1.0e5);
                    range(&mut out, format!("{q}.max"), "max", *max as f64, -1.0e5, 1.0e5);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 1.0e5);
                    if min > max {
                        out.push((q.clone(), format!("min ({min}) must not be above max ({max})")));
                    }
                }
                other => out.push((q, format!("this mask arrives with a later slice: {}", other.reserved().unwrap_or("?")))),
            }
        }
        let k = format!("{p}.kind");
        match &l.kind {
            LayerKind::Noise { scale, octaves, amplitude, warp, .. } => {
                range(&mut out, format!("{k}.scale"), "scale", *scale as f64, 16.0, 4096.0);
                int_range(&mut out, format!("{k}.octaves"), "octaves", *octaves, 1, 6);
                range(&mut out, format!("{k}.amplitude"), "amplitude", *amplitude as f64, -512.0, 512.0);
                range(&mut out, format!("{k}.warp"), "warp", *warp as f64, 0.0, 128.0);
            }
            LayerKind::Curve { input, points, .. } => {
                match input {
                    CurveSource::Noise { scale, octaves, warp } => {
                        range(&mut out, format!("{k}.input.scale"), "scale", *scale as f64, 16.0, 4096.0);
                        int_range(&mut out, format!("{k}.input.octaves"), "octaves", *octaves, 1, 6);
                        range(&mut out, format!("{k}.input.warp"), "warp", *warp as f64, 0.0, 128.0);
                    }
                    CurveSource::Interior { cap } => range(&mut out, format!("{k}.input.cap"), "cap", *cap as f64, 4.0, MAX_INTERIOR as f64),
                    CurveSource::Y => {
                        if l.strength != 1.0 || !l.masks.is_empty() || l.blend != LayerBlend::Add {
                            out.push((p.clone(), "the height warp takes no blend, strength or masks".into()));
                        }
                    }
                    CurveSource::HeightSoFar => {}
                    CurveSource::OceanDistance { cap } => range(&mut out, format!("{k}.input.cap"), "cap", *cap as f64, 4.0, MAX_INTERIOR as f64),
                    CurveSource::Region { field } => {
                        if crate::regions::RegionField::parse(field).is_none() {
                            out.push((format!("{k}.input.field"), format!("unknown region field \"{field}\" (radial, edge, axis, along or inside; \"2:radial\" = the second region only)")));
                        }
                    }
                }
                curve_problems(&mut out, &k, points, 1);
            }
            LayerKind::Terraces(t) => {
                range(&mut out, format!("{k}.step"), "step", t.step as f64, 2.0, 64.0);
                range(&mut out, format!("{k}.smoothness"), "smoothness", t.smoothness as f64, 0.0, 1.0);
            }
            LayerKind::Cliffs(c) => {
                range(&mut out, format!("{k}.scale"), "scale", c.scale as f64, 16.0, 4096.0);
                range(&mut out, format!("{k}.height"), "height", c.height as f64, -256.0, 256.0);
                range(&mut out, format!("{k}.threshold"), "threshold", c.threshold as f64, 0.0, 1.0);
                range(&mut out, format!("{k}.sharpness"), "sharpness", c.sharpness as f64, 0.0, 1.0);
            }
            LayerKind::Rise(r) => {
                range(&mut out, format!("{k}.start"), "start", r.start as f64, 0.0, MAX_INTERIOR as f64);
                range(&mut out, format!("{k}.full"), "full", r.full as f64, 4.0, MAX_INTERIOR as f64);
                range(&mut out, format!("{k}.height"), "height", r.height as f64, -512.0, 512.0);
                if r.full < r.start + 4.0 {
                    out.push((format!("{k}.full"), "full must be at least 4 above start".into()));
                }
                if let Some(s) = r.sharpness {
                    range(&mut out, format!("{k}.sharpness"), "sharpness", s as f64, 0.0, 1.0);
                }
                if let Some(t) = &r.summit {
                    range(&mut out, format!("{k}.summit.scale"), "scale", t.scale as f64, 16.0, 4096.0);
                    range(&mut out, format!("{k}.summit.amplitude"), "amplitude", t.amplitude as f64, -512.0, 512.0);
                    int_range(&mut out, format!("{k}.summit.octaves"), "octaves", t.octaves, 1, 6);
                }
                if r.easing == Easing::Custom {
                    curve_problems(&mut out, &k, &r.curve, 1);
                }
            }
            LayerKind::Peak { y } => {
                int_range(&mut out, format!("{k}.y"), "peak y", *y, sea_level + 8, max_height.max(crate::types::VANILLA_MAX_HEIGHT));
            }
            LayerKind::Overhang { amount } => range(&mut out, format!("{k}.amount"), "amount", *amount as f64, 0.0, 2.0),
            LayerKind::Stamps { stamps } => {
                if stamps.is_empty() {
                    out.push((format!("{k}.stamps"), "a stamps layer needs at least one stamp entry".into()));
                }
                out.extend(crate::stamps::list_problems(&format!("{k}.stamps"), stamps));
            }
            LayerKind::Cone(c) => out.extend(c.problems(&k)),
            LayerKind::Plateau(pl) => out.extend(pl.problems(&k)),
            LayerKind::LegacyGraph { .. } => {}
        }
    }
    // (the singleton and clash checks, and everything the graph validator knows, come from the compile)
    match compile_terrain(layers) {
        Err(errs) => out.extend(errs.into_iter().map(|(i, m)| (format!("layers[{i}]"), m))),
        Ok(c) if is_active(layers) => {
            for (path, m) in c.graph.problems_limited(Domain::Terrain, MAX_STACK_NODES, MAX_STACK_NOISES) {
                let layer = path.strip_prefix("nodes[").and_then(|r| r.split(']').next()).and_then(|i| i.parse::<usize>().ok()).and_then(|i| c.graph.nodes.get(i)).and_then(|n| c.owner.get(&n.id)).copied();
                match layer {
                    Some(i) if i < layers.len() => out.push((format!("layers[{i}]"), m)),
                    _ => out.push(("layers".into(), m)),
                }
            }
        }
        Ok(_) => {}
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------------------
// converters: terrain

fn noise_kind(term: &NoiseTerm, shape: NoiseShape) -> LayerKind {
    LayerKind::Noise { shape, scale: term.scale, octaves: term.octaves, amplitude: term.amplitude, warp: 0.0 }
}

/// The stack that shapes the ground exactly as the classic `shaping` terms do, in the order `Shaping::apply_terms` runs them (interior rise,
/// ridged, billow, noise height curve, cliffs, peak height, terraces, overhang; the y height curve is the warp layer). The blend radius is not
/// a term: it stays on the biome's `shaping`. Empty when the shaping has no terms.
pub fn layers_from_shaping(sh: &BiomeShaping) -> Vec<TerrainLayer> {
    let mut v = Vec::new();
    if !sh.has_terms() {
        return v;
    }
    if let Some(r) = &sh.interior_rise {
        let mut r = r.clone();
        if r.easing != Easing::Custom {
            r.curve.clear();
        }
        let mut l = TerrainLayer::new(LayerKind::Rise(r.clone())).named("Interior rise");
        if r.summit.is_some() {
            l.salt = Some(SEED_SUMMIT as u32);
        }
        v.push(l);
    }
    if let Some(t) = &sh.ridged {
        v.push(TerrainLayer::new(noise_kind(t, NoiseShape::Ridged)).named("Ridged noise").with_salt(SEED_RIDGED as u32));
    }
    if let Some(t) = &sh.billow {
        v.push(TerrainLayer::new(noise_kind(t, NoiseShape::Billow)).named("Billow noise").with_salt(SEED_BILLOW as u32));
    }
    let mut warp = None;
    if let Some(hc) = &sh.height_curve {
        match hc.input {
            CurveInput::Noise => v.push(
                TerrainLayer::new(LayerKind::Curve { input: CurveSource::Noise { scale: hc.scale, octaves: hc.octaves, warp: 0.0 }, points: hc.points.clone(), smooth: hc.smooth })
                    .named("Noise curve")
                    .with_salt(SEED_CURVE as u32),
            ),
            CurveInput::Y => warp = Some(TerrainLayer::new(LayerKind::Curve { input: CurveSource::Y, points: hc.points.clone(), smooth: hc.smooth }).named("Height warp")),
        }
    }
    if let Some(k) = &sh.cliffs {
        v.push(TerrainLayer::new(LayerKind::Cliffs(*k)).named("Cliffs").with_salt(SEED_CLIFF as u32));
    }
    if let Some(y) = sh.peak_height {
        v.push(TerrainLayer::new(LayerKind::Peak { y }).named("Peak height"));
    }
    if let Some(t) = &sh.terraces {
        v.push(TerrainLayer::new(LayerKind::Terraces(*t)).named("Terraces"));
    }
    if let Some(o) = sh.overhang {
        v.push(TerrainLayer::new(LayerKind::Overhang { amount: o }).named("Overhang"));
    }
    v.extend(warp);
    v
}

fn legacy_layer(g: &Graph) -> TerrainLayer {
    TerrainLayer::new(LayerKind::LegacyGraph { graph: g.clone() }).named("Legacy graph")
}

/// Walks the graph's ground chain back into layers; `None` when the graph is not a chain this module knows. The caller checks the result.
fn recognise(g: &Graph) -> Option<Vec<TerrainLayer>> {
    let out = g.output().filter(|o| o.kind == NodeKind::OutGround)?;
    if out.param("mode") != 0.0 {
        return None;
    }
    let mut v = parse_height(g, *out.inputs.get("height")?, 0)?;
    if let Some(&o) = out.inputs.get("overhang") {
        let n = g.node(o).filter(|n| n.kind == NodeKind::Constant)?;
        v.push(TerrainLayer::new(LayerKind::Overhang { amount: n.param("value") as f32 }).named("Overhang"));
    }
    if !out.curve.is_empty() {
        v.push(TerrainLayer::new(LayerKind::Curve { input: CurveSource::Y, points: out.curve.clone(), smooth: out.param("warp_smooth") == 1.0 }).named("Height warp"));
    }
    Some(v)
}

fn parse_height(g: &Graph, id: u16, depth: usize) -> Option<Vec<TerrainLayer>> {
    if depth > 64 {
        return None;
    }
    let n = g.node(id)?;
    match n.kind {
        NodeKind::Add => {
            let mut v = parse_height(g, *n.inputs.get("a")?, depth + 1)?;
            v.push(parse_term(g, *n.inputs.get("b")?)?);
            Some(v)
        }
        NodeKind::Terrace if n.param("world") == 1.0 => {
            let mut v = parse_height(g, *n.inputs.get("in")?, depth + 1)?;
            v.push(TerrainLayer::new(LayerKind::Terraces(Terraces { step: n.param("step") as f32, smoothness: n.param("smoothness") as f32 })).named("Terraces"));
            Some(v)
        }
        NodeKind::Peak if n.param("out") == 0.0 => {
            let mut v = parse_height(g, *n.inputs.get("in")?, depth + 1)?;
            v.push(TerrainLayer::new(LayerKind::Peak { y: n.param("y") as i32 }).named("Peak height"));
            Some(v)
        }
        NodeKind::Constant if n.param("value") == 0.0 => Some(Vec::new()),
        _ => Some(vec![parse_term(g, id)?]),
    }
}

fn node_salt(n: &Node) -> u32 {
    n.opt("seed").map_or(1000 + n.id as u32, |s| s as u32)
}

/// A plain noise node (the source of a curve / cliffs / crags): its node.
fn plain_noise(g: &Graph, id: u16) -> Option<&Node> {
    g.node(id).filter(|n| n.kind == NodeKind::Noise && n.param("shape") == 0.0 && n.param("amplitude") == 1.0)
}

fn parse_term(g: &Graph, id: u16) -> Option<TerrainLayer> {
    let n = g.node(id)?;
    match n.kind {
        NodeKind::Noise => {
            let shape = match n.param("shape") as u8 {
                1 => NoiseShape::Ridged,
                2 => NoiseShape::Billow,
                _ => NoiseShape::Plain,
            };
            let warp = n.opt("warp").filter(|w| *w > 0.0).unwrap_or(0.0) as f32;
            Some(TerrainLayer::new(LayerKind::Noise { shape, scale: n.param("scale") as f32, octaves: n.param("octaves") as i32, amplitude: n.param("amplitude") as f32, warp }).with_salt(node_salt(n)))
        }
        NodeKind::Curve => {
            let src = plain_noise(g, *n.inputs.get("in")?)?;
            Some(
                TerrainLayer::new(LayerKind::Curve {
                    input: CurveSource::Noise { scale: src.param("scale") as f32, octaves: src.param("octaves") as i32, warp: src.opt("warp").filter(|w| *w > 0.0).unwrap_or(0.0) as f32 },
                    points: n.curve.clone(),
                    smooth: n.param("smooth") == 1.0,
                })
                    .with_salt(node_salt(src)),
            )
        }
        NodeKind::Cliff => {
            let src = plain_noise(g, *n.inputs.get("in")?)?;
            Some(
                TerrainLayer::new(LayerKind::Cliffs(Cliffs { scale: src.param("scale") as f32, height: n.param("height") as f32, threshold: n.param("threshold") as f32, sharpness: n.param("sharpness") as f32 }))
                    .with_salt(node_salt(src)),
            )
        }
        NodeKind::Rise => {
            let mut r = InteriorRise::new(n.param("start") as f32, n.param("full") as f32, n.param("height") as f32);
            r.easing = Easing::ALL.get(n.param("easing") as usize).copied()?;
            r.curve = n.curve.clone();
            let s = n.param("sharpness") as f32;
            r.sharpness = (s > 0.0).then_some(s);
            let mut salt = None;
            if let Some(&c) = n.inputs.get("crags") {
                let src = plain_noise(g, c)?;
                r.summit = Some(SummitNoise { ridged: n.param("crag_ridged") == 1.0, scale: src.param("scale") as f32, amplitude: n.param("crag_amp") as f32, octaves: src.param("octaves") as i32 });
                salt = Some(node_salt(src));
            }
            let mut l = TerrainLayer::new(LayerKind::Rise(r));
            l.salt = salt;
            Some(l)
        }
        _ => None,
    }
}

/// The layers a graph stands for: its chain as layers when the compiled stack has the very same [`Graph::semantic_key`] (so it generates the same
/// ground bit for bit), else one `legacy_graph` layer that runs the graph as it is.
pub fn layers_from_graph(g: &Graph) -> Vec<TerrainLayer> {
    if let Some(mut ls) = recognise(g) {
        // (salts equal to what the layer would get anyway are left out, so a converted stack reads cleanly)
        for (i, l) in ls.iter_mut().enumerate() {
            if l.salt == Some(auto_salt(i, 0)) {
                l.salt = None;
            }
        }
        if let (Ok(c), Some(want)) = (compile_terrain(&ls), g.semantic_key()) {
            if c.graph.semantic_key().as_deref() == Some(&want) {
                return ls;
            }
        }
    }
    vec![legacy_layer(g)]
}

// ---------------------------------------------------------------------------------------------------------------------------------
// cave layers

/// A mask on a cave layer: the layer's noise is multiplied by it before the threshold, so the layer is gone where the mask is 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum CaveMask {
    /// Rows of the carver's block array: 1 inside `min..=max`, easing to 0 over `fade` rows outside.
    Height { min: f32, max: f32, #[serde(default, skip_serializing_if = "is_zero")] fade: f32 },
    /// A smooth value noise 0..1 (the same noise the recipe layers use), `scale` blocks on every axis: 0 below `threshold`, 1 above, over `fade`.
    Noise {
        scale: f32,
        #[serde(default = "two")]
        octaves: i32,
        #[serde(default)]
        threshold: f32,
        #[serde(default, skip_serializing_if = "is_zero")]
        fade: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        salt: Option<u32>,
    },
}

/// One layer of a cave stack: a recipe [`NoiseLayer`] plus masks, a name and visibility. Carved where the combined field is above zero, as before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveLayer {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    pub layer: NoiseLayer,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<CaveMask>,
    /// The noise's seed variant (`None` = the layer's index in the stack, as in a recipe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<u32>,
}

impl CaveLayer {
    pub fn new(layer: NoiseLayer) -> Self {
        Self { name: String::new(), visible: true, layer, masks: Vec::new(), salt: None }
    }
}

/// The graph a cave stack stands for (the same graph `Graph::from_layers` makes of the visible layers; a hidden layer keeps its index as the
/// noise seed of the layers after it, so hiding does not reshuffle them). `Err` lists `(layer index, message)`.
pub fn compile_cave(layers: &[CaveLayer]) -> Result<Graph, Vec<(usize, String)>> {
    let mut cx = Cx::new(BTreeSet::new());
    let mut acc: Option<u16> = None;
    for (i, cl) in layers.iter().enumerate().filter(|(_, l)| l.visible) {
        cx.layer = i;
        let l = &cl.layer;
        let seed = cl.salt.unwrap_or(i as u32) as f64;
        let mut n = cx.add(NodeKind::Noise3, &[("scale_x", l.scale[0]), ("scale_y", l.scale[1]), ("scale_z", l.scale[2]), ("octaves", l.octaves as f64), ("warp", l.warp), ("seed", seed)], &[]);
        if l.ridge {
            n = cx.add(NodeKind::Ridge, &[], &[("in", n)]);
        }
        if l.fade_in.is_some() || l.fade_out.is_some() {
            let mut p = Vec::new();
            if let Some(f) = l.fade_in {
                p.push(("in_from", f.from as f64));
                p.push(("in_to", f.to as f64));
            }
            if let Some(f) = l.fade_out {
                p.push(("out_from", f.from as f64));
                p.push(("out_to", f.to as f64));
            }
            let f = cx.add(NodeKind::FadeY, &p, &[]);
            n = cx.bin(NodeKind::Multiply, n, f);
        }
        for (k, m) in cl.masks.iter().enumerate() {
            let mask = match m {
                CaveMask::Height { min, max, fade } => {
                    let y = cx.add(NodeKind::Position, &[("axis", 1.0)], &[]);
                    cx.add(NodeKind::HeightMask, &[("lo", *min as f64), ("hi", *max as f64), ("falloff", *fade as f64)], &[("in", y)])
                }
                CaveMask::Noise { scale, octaves, threshold, fade, salt } => {
                    let seed = salt.unwrap_or(1000 + 4 * i as u32 + k as u32) as f64;
                    let s = *scale as f64;
                    let nn = cx.add(NodeKind::Noise3, &[("scale_x", s), ("scale_y", s), ("scale_z", s), ("octaves", *octaves as f64), ("warp", 0.0), ("seed", seed)], &[]);
                    cx.add(NodeKind::NoiseMask, &[("threshold", *threshold as f64), ("softness", (*fade as f64).max(0.0001))], &[("in", nn)])
                }
            };
            n = cx.bin(NodeKind::Multiply, n, mask);
        }
        let thr = cx.constant(-((l.threshold as f32) as f64));
        let t = cx.bin(NodeKind::Add, n, thr);
        let gain = cx.constant((l.gain as f32) as f64);
        let f = cx.bin(NodeKind::Multiply, t, gain);
        acc = Some(match acc {
            None => f,
            Some(prev) => {
                let kind = match l.op {
                    Combine::Add => NodeKind::Add,
                    Combine::Min => NodeKind::Min,
                    Combine::Max => NodeKind::Max,
                    Combine::Subtract => NodeKind::Subtract,
                };
                cx.bin(kind, prev, f)
            }
        });
    }
    if !cx.errors.is_empty() {
        return Err(cx.errors);
    }
    let field = acc.unwrap_or_else(|| cx.constant(-1.0));
    let id = cx.fresh();
    cx.push(id, NodeKind::OutAir, &[], &[("field", field)], Vec::new());
    Ok(Graph::new(cx.nodes))
}

/// The cave stack of a recipe (the same field, per block and bit for bit).
pub fn cave_layers_from_recipe(recipe: &[NoiseLayer]) -> Vec<CaveLayer> {
    recipe.iter().map(|l| CaveLayer::new(l.clone())).collect()
}

/// The problems of a cave stack's masks, salts, sizes and compile as `(path under the carver, message)`; the per-layer noise ranges are the
/// validator's (the same as a recipe layer's).
pub fn cave_problems(layers: &[CaveLayer]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if layers.len() > MAX_CAVE_LAYERS {
        out.push(("cave_layers".into(), format!("at most {MAX_CAVE_LAYERS} layers (got {})", layers.len())));
    }
    for (i, l) in layers.iter().enumerate() {
        let p = format!("cave_layers[{i}]");
        if l.name.chars().count() > 48 {
            out.push((format!("{p}.name"), "at most 48 characters".into()));
        }
        salt_problem(&mut out, format!("{p}.salt"), l.salt);
        if l.masks.len() > MAX_CAVE_MASKS {
            out.push((format!("{p}.masks"), format!("at most {MAX_CAVE_MASKS} masks")));
        }
        for (k, m) in l.masks.iter().enumerate() {
            let q = format!("{p}.masks[{k}]");
            match m {
                CaveMask::Height { min, max, fade } => {
                    range(&mut out, format!("{q}.min"), "min", *min as f64, -64.0, 4096.0);
                    range(&mut out, format!("{q}.max"), "max", *max as f64, -64.0, 4096.0);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 4096.0);
                    if min > max {
                        out.push((q, format!("min ({min}) must not be above max ({max})")));
                    }
                }
                CaveMask::Noise { scale, octaves, threshold, fade, salt } => {
                    range(&mut out, format!("{q}.scale"), "scale", *scale as f64, 4.0, 1024.0);
                    int_range(&mut out, format!("{q}.octaves"), "octaves", *octaves, 1, 4);
                    range(&mut out, format!("{q}.threshold"), "threshold", *threshold as f64, 0.0, 1.0);
                    range(&mut out, format!("{q}.fade"), "fade", *fade as f64, 0.0, 1.0);
                    salt_problem(&mut out, format!("{q}.salt"), *salt);
                }
            }
        }
    }
    match compile_cave(layers) {
        Err(errs) => out.extend(errs.into_iter().map(|(i, m)| (format!("cave_layers[{i}]"), m))),
        Ok(g) => {
            if layers.iter().any(|l| l.visible) {
                out.extend(g.problems_limited(Domain::Cave, 96, MAX_STACK_NOISES).into_iter().map(|(_, m)| ("cave_layers".to_string(), m)));
            }
        }
    }
    out
}

/// Walks a cave graph made by `Graph::from_layers` back into layers; `None` for any other shape.
fn recognise_cave(g: &Graph) -> Option<Vec<CaveLayer>> {
    let out = g.output().filter(|o| o.kind == NodeKind::OutAir)?;
    let field = *out.inputs.get("field")?;
    let mut rev: Vec<(Combine, u16)> = Vec::new();
    let mut cur = field;
    loop {
        let n = g.node(cur)?;
        let op = match n.kind {
            NodeKind::Add => Combine::Add,
            NodeKind::Min => Combine::Min,
            NodeKind::Max => Combine::Max,
            NodeKind::Subtract => Combine::Subtract,
            _ => break,
        };
        rev.push((op, *n.inputs.get("b")?));
        cur = *n.inputs.get("a")?;
        if rev.len() > MAX_CAVE_LAYERS {
            return None;
        }
    }
    if g.node(cur)?.kind == NodeKind::Constant && rev.is_empty() {
        return Some(Vec::new());
    }
    let mut layers = vec![parse_cave_term(g, cur, Combine::Add)?];
    for (op, term) in rev.into_iter().rev() {
        layers.push(parse_cave_term(g, term, op)?);
    }
    for (i, l) in layers.iter_mut().enumerate() {
        if l.salt == Some(i as u32) {
            l.salt = None;
        }
    }
    Some(layers)
}

fn parse_cave_term(g: &Graph, id: u16, op: Combine) -> Option<CaveLayer> {
    let mul = g.node(id).filter(|n| n.kind == NodeKind::Multiply)?;
    let gain = g.node(*mul.inputs.get("b")?).filter(|n| n.kind == NodeKind::Constant)?.param("value");
    let sum = g.node(*mul.inputs.get("a")?).filter(|n| n.kind == NodeKind::Add)?;
    let thr = g.node(*sum.inputs.get("b")?).filter(|n| n.kind == NodeKind::Constant)?.param("value");
    let mut n = g.node(*sum.inputs.get("a")?)?;
    let (mut fade_in, mut fade_out) = (None, None);
    if n.kind == NodeKind::Multiply {
        let f = g.node(*n.inputs.get("b")?).filter(|f| f.kind == NodeKind::FadeY)?;
        let ramp = |a: &str, b: &str| Some(crate::cave_kinds::YFade { from: f.opt(a)? as i32, to: f.opt(b)? as i32 });
        fade_in = ramp("in_from", "in_to");
        fade_out = ramp("out_from", "out_to");
        n = g.node(*n.inputs.get("a")?)?;
    }
    let mut ridge = false;
    if n.kind == NodeKind::Ridge {
        ridge = true;
        n = g.node(*n.inputs.get("in")?)?;
    }
    if n.kind != NodeKind::Noise3 {
        return None;
    }
    let seed = n.opt("seed").map_or(100 + n.id as u32, |s| s as u32);
    let layer = NoiseLayer {
        scale: [n.param("scale_x"), n.param("scale_y"), n.param("scale_z")],
        octaves: n.param("octaves") as i32,
        threshold: -thr,
        gain,
        ridge,
        warp: n.param("warp"),
        op,
        fade_in,
        fade_out,
    };
    Some(CaveLayer { name: String::new(), visible: true, layer, masks: Vec::new(), salt: Some(seed) })
}

/// The cave layers a recipe graph stands for, when it is a recipe in graph form (the compiled stack has the very same [`Graph::semantic_key`]);
/// `None` = keep the graph.
pub fn cave_layers_from_graph(g: &Graph) -> Option<Vec<CaveLayer>> {
    let ls = recognise_cave(g)?;
    if ls.is_empty() {
        return None;
    }
    let want = g.semantic_key()?;
    (compile_cave(&ls).ok()?.semantic_key()? == want).then_some(ls)
}

impl crate::caves::ExtraCarver {
    /// The node graph that makes this recipe's field, when it has one: its `graph`, or the compiled `cave_layers`.
    pub fn field_graph(&self) -> Option<std::borrow::Cow<'_, Graph>> {
        if let Some(g) = &self.graph {
            return Some(std::borrow::Cow::Borrowed(g));
        }
        if self.cave_layers.iter().any(|l| l.visible) {
            return compile_cave(&self.cave_layers).ok().map(std::borrow::Cow::Owned);
        }
        None
    }

    /// Whether the carver's recipe field comes from a graph or cave layers (not from `recipe`).
    pub fn has_field_graph(&self) -> bool {
        self.graph.is_some() || !self.cave_layers.is_empty()
    }

    /// Turns a recipe (`recipe` layers) or a recipe graph that is a plain recipe into `cave_layers`. Returns whether anything changed; a graph that
    /// is not a recipe stays as it is.
    pub fn to_cave_layers(&mut self) -> bool {
        if self.kind != crate::caves::ExtraKind::Recipe || !self.cave_layers.is_empty() {
            return false;
        }
        if let Some(g) = &self.graph {
            if let Some(ls) = cave_layers_from_graph(g) {
                self.cave_layers = ls;
                self.graph = None;
                return true;
            }
            return false;
        }
        if self.recipe.is_empty() {
            return false;
        }
        self.cave_layers = cave_layers_from_recipe(&std::mem::take(&mut self.recipe));
        true
    }
}

impl crate::types::BandBiome {
    /// Whether a layer stack shapes the ground of the biome (some layer is visible).
    pub fn has_layers(&self) -> bool {
        is_active(&self.layers)
    }

    /// The graph that shapes the ground of this biome: its `graph`, or the compiled `layers`.
    pub fn terrain_graph(&self) -> Option<std::borrow::Cow<'_, Graph>> {
        if let Some(g) = &self.graph {
            return Some(std::borrow::Cow::Borrowed(g));
        }
        if self.has_layers() {
            return compile_terrain(&self.layers).ok().map(|c| std::borrow::Cow::Owned(c.graph));
        }
        None
    }

    /// Whether the biome has its own ground shape (classic terms, a graph or a layer stack).
    pub fn shapes_ground(&self) -> bool {
        self.graph.is_some() || self.has_layers() || self.shaping.is_some()
    }

    /// Migrates the biome to layers (one way): classic shaping terms and a graph become `layers` (a graph that is not a chain becomes one legacy
    /// graph layer); the blend radius stays on `shaping`. Returns whether anything changed.
    pub fn convert_to_layers(&mut self) -> bool {
        if !self.layers.is_empty() {
            return false;
        }
        if let Some(g) = self.graph.take() {
            self.layers = layers_from_graph(&g);
            return true;
        }
        let Some(sh) = &self.shaping else { return false };
        if !sh.has_terms() {
            return false;
        }
        self.layers = layers_from_shaping(sh);
        let rest = BiomeShaping { blend_radius: sh.blend_radius, ..Default::default() };
        self.shaping = rest.blend_radius.map(|_| rest);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::starter_caves;
    use crate::shaping::HeightCurve;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        fn f(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
        }
        fn i(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % (hi - lo + 1) as u64) as i32
        }
        fn chance(&mut self, p: f32) -> bool {
            self.f(0.0, 1.0) < p
        }
    }

    fn random_shaping(r: &mut Rng) -> BiomeShaping {
        let mut s = BiomeShaping::default();
        if r.chance(0.5) {
            s.ridged = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-30.0, 60.0), r.i(1, 5)));
        }
        if r.chance(0.5) {
            s.billow = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-20.0, 40.0), r.i(1, 4)));
        }
        if r.chance(0.5) {
            s.height_curve = Some(if r.chance(0.3) {
                HeightCurve { input: CurveInput::Y, scale: 100.0, octaves: 1, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: r.f(95.0, 120.0), offset: r.f(2.0, 15.0) }], smooth: r.chance(0.4) }
            } else {
                HeightCurve {
                    input: CurveInput::Noise,
                    scale: r.f(60.0, 500.0),
                    octaves: r.i(1, 4),
                    points: vec![CurvePoint { at: -1.0, offset: r.f(-15.0, 0.0) }, CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: r.f(5.0, 50.0) }],
                    smooth: r.chance(0.4),
                }
            });
        }
        if r.chance(0.5) {
            s.terraces = Some(Terraces { step: r.f(3.0, 24.0), smoothness: r.f(0.0, 1.0) });
        }
        if r.chance(0.5) {
            s.cliffs = Some(Cliffs { scale: r.f(60.0, 400.0), height: r.f(-30.0, 40.0), threshold: r.f(0.2, 0.8), sharpness: r.f(0.0, 1.0) });
        }
        if r.chance(0.5) {
            s.overhang = Some(r.f(0.0, 1.5));
        }
        if r.chance(0.5) {
            s.peak_height = Some(r.i(110, 200));
        }
        if r.chance(0.5) {
            let mut rise = InteriorRise::new(r.f(0.0, 30.0), 0.0, r.f(-20.0, 90.0));
            rise.full = rise.start + r.f(8.0, 120.0);
            rise.easing = Easing::ALL[r.i(0, 5) as usize];
            if r.chance(0.3) {
                rise.sharpness = Some(r.f(0.0, 1.0));
            }
            if r.chance(0.5) {
                rise.summit = Some(SummitNoise { ridged: r.chance(0.5), scale: r.f(30.0, 200.0), amplitude: r.f(-20.0, 30.0), octaves: r.i(1, 4) });
            }
            if r.chance(0.2) {
                rise.easing = Easing::Custom;
                rise.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 0.5, offset: 0.2 }, CurvePoint { at: 1.0, offset: 1.0 }];
            }
            s.interior_rise = Some(rise);
        }
        s
    }

    #[test]
    fn a_converted_shaping_compiles_to_the_graph_of_from_shaping() {
        let mut r = Rng(11);
        let mut with_terms = 0;
        for n in 0..500 {
            let s = random_shaping(&mut r);
            let layers = layers_from_shaping(&s);
            assert_eq!(problems(&layers, 63, 512), vec![], "case {n}: {s:?}");
            if !s.has_terms() {
                assert!(layers.is_empty());
                continue;
            }
            with_terms += 1;
            let c = compile_terrain(&layers).unwrap();
            assert_eq!(c.graph.semantic_key(), Graph::from_shaping(&s).semantic_key(), "case {n}: {s:?}");
            // json round trip
            let back: Vec<TerrainLayer> = serde_json::from_str(&serde_json::to_string(&layers).unwrap()).unwrap();
            assert_eq!(back, layers, "case {n}");
        }
        assert!(with_terms > 400, "{with_terms}");
    }

    #[test]
    fn a_graph_converts_to_layers_with_the_same_key_or_stays_a_legacy_layer() {
        let mut r = Rng(5);
        let (mut chains, mut legacy) = (0, 0);
        for n in 0..300 {
            let s = random_shaping(&mut r);
            if !s.has_terms() {
                continue;
            }
            let g = Graph::from_shaping(&s);
            let layers = layers_from_graph(&g);
            let c = compile_terrain(&layers).unwrap();
            assert_eq!(c.graph.semantic_key(), g.semantic_key(), "case {n}");
            if matches!(layers[..], [TerrainLayer { kind: LayerKind::LegacyGraph { .. }, .. }]) {
                legacy += 1;
            } else {
                chains += 1;
            }
        }
        // (graphs from the classic converter are chains: none should need the fallback)
        assert_eq!((chains > 250, legacy), (true, 0), "{chains} chains, {legacy} legacy");
        // a graph that is no chain (a mix of two noises) stays one legacy layer, and compiles to itself
        let free = crate::graph::starter_terrain("islands").unwrap();
        let layers = layers_from_graph(&free);
        assert!(matches!(&layers[..], [TerrainLayer { kind: LayerKind::LegacyGraph { .. }, .. }]));
        assert_eq!(compile_terrain(&layers).unwrap().graph, free);
        // a noise graph with no seed variant gets its id-based seed written into the layer
        let g = crate::graph::starter_terrain("mountains").unwrap();
        let ls = layers_from_graph(&g);
        assert!(matches!(&ls[..], [TerrainLayer { kind: LayerKind::Noise { .. }, salt: Some(1001), .. }]), "{ls:?}");
        assert_eq!(compile_terrain(&ls).unwrap().graph.semantic_key(), g.semantic_key());
    }

    #[test]
    fn defaults_leave_the_document_short_and_unknown_keys_are_refused() {
        let l = TerrainLayer::new(LayerKind::Peak { y: 150 });
        assert_eq!(serde_json::to_string(&l).unwrap(), r#"{"kind":{"type":"peak","y":150}}"#);
        let back: TerrainLayer = serde_json::from_str(r#"{"kind":{"type":"peak","y":150},"blend":"add","strength":1.0,"visible":true}"#).unwrap();
        assert_eq!(back, l);
        assert!(serde_json::from_str::<TerrainLayer>(r#"{"kind":{"type":"peak","y":150},"bogus":1}"#).is_err());
        assert!(serde_json::from_str::<TerrainLayer>(r#"{"kind":{"type":"peak","y":150,"bogus":1}}"#).is_err());
        let m = TerrainLayer { masks: vec![LayerMask::Height { min: 70.0, max: 120.0, fade: 8.0 }], blend: LayerBlend::Max, ..TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 128.0, octaves: 3, amplitude: 20.0, warp: 0.0 }) };
        let back: TerrainLayer = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn masks_blends_and_hidden_layers_compile() {
        let noise = |amp: f32| TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 3, amplitude: amp, warp: 0.0 });
        let plain = vec![noise(20.0).with_salt(7)];
        let mut hidden = vec![noise(5.0).with_salt(9), noise(20.0).with_salt(7)];
        hidden[0].visible = false;
        // (a hidden layer is skipped: the same graph up to the ids)
        assert_eq!(compile_terrain(&hidden).unwrap().graph.semantic_key(), compile_terrain(&plain).unwrap().graph.semantic_key());
        // all hidden = inactive
        assert!(!is_active(&[hidden[0].clone()]));
        // every blend and every mask kind validates
        for blend in LayerBlend::ALL {
            let mut l = noise(20.0);
            l.blend = blend;
            l.strength = 0.5;
            l.masks = vec![
                LayerMask::Height { min: 70.0, max: 120.0, fade: 8.0 },
                LayerMask::Noise { scale: 200.0, octaves: 2, threshold: 0.0, fade: 0.3, salt: None },
                LayerMask::Interior { start: 8.0, full: 64.0 },
            ];
            l.invert = true;
            l.feather = 4.0;
            let stack = vec![noise(3.0).with_salt(1), l];
            assert_eq!(problems(&stack, 63, 256), vec![], "{blend:?}");
        }
        // a slope mask over a noise-only stack is fine, over an interior rise it is refused
        let slope = |below: TerrainLayer| {
            let mut l = noise(10.0);
            l.masks = vec![LayerMask::Slope { min: 0.2, max: 1.0, fade: 0.1 }];
            vec![below, l]
        };
        assert_eq!(problems(&slope(noise(30.0)), 63, 256), vec![]);
        assert!(!problems(&slope(TerrainLayer::new(LayerKind::Rise(InteriorRise::new(0.0, 64.0, 30.0)))), 63, 256).is_empty());
    }

    #[test]
    fn the_validator_names_the_layer_and_refuses_clashes_and_reserved_parts() {
        let noise = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 3, amplitude: 20.0, warp: 0.0 });
        let mut bad = noise.clone();
        bad.kind = LayerKind::Noise { shape: NoiseShape::Plain, scale: 5.0, octaves: 9, amplitude: 20.0, warp: 0.0 };
        let p = problems(&[noise.clone(), bad], 63, 256);
        assert!(p.iter().any(|(path, _)| path == "layers[1].kind.scale") && p.iter().any(|(path, _)| path == "layers[1].kind.octaves"), "{p:?}");
        // two peaks, two terraces, two warps
        let peak = TerrainLayer::new(LayerKind::Peak { y: 120 });
        let p = problems(&[peak.clone(), peak], 63, 256);
        assert!(p.iter().any(|(path, m)| path == "layers[1]" && m.contains("only one peak")), "{p:?}");
        // reserved masks and inputs
        let mut r = noise.clone();
        r.masks = vec![LayerMask::Painted { stamp: "x".into() }];
        assert!(problems(&[r.clone()], 63, 256).iter().any(|(path, m)| path == "layers[0].masks[0]" && m.contains("later slice")));
        // the region and ocean distance masks are live (WG-REGION); a bad field name is named
        r.masks = vec![LayerMask::Region { field: "radial".into(), min: 0.0, max: 1.0, fade: 0.0 }, LayerMask::OceanDistance { min: 0.0, max: 64.0, fade: 8.0 }];
        assert_eq!(problems(&[r.clone()], 63, 256), vec![]);
        assert!(compile_terrain(&[r.clone()]).is_ok());
        r.masks = vec![LayerMask::Region { field: "nope".into(), min: 0.0, max: 1.0, fade: 0.0 }];
        assert!(problems(&[r], 63, 256).iter().any(|(path, _)| path == "layers[0].masks[0].field"));
        // too many layers, strength outside the range
        let many = vec![noise.clone(); MAX_LAYERS + 1];
        assert!(problems(&many, 63, 256).iter().any(|(path, _)| path == "layers"));
        let mut s = noise.clone();
        s.blend = LayerBlend::Max;
        s.strength = -0.5;
        assert!(problems(&[s], 63, 256).iter().any(|(path, _)| path == "layers[0].strength"));
        // a stack that needs more than the node budget is refused with a message
        let heavy = TerrainLayer { masks: vec![LayerMask::Noise { scale: 100.0, octaves: 1, threshold: 0.0, fade: 0.2, salt: None }; 4], ..noise.clone() };
        let big: Vec<TerrainLayer> = (0..MAX_LAYERS).map(|i| heavy.clone().with_salt(i as u32)).collect();
        assert!(problems(&big, 63, 256).iter().any(|(_, m)| m.contains("noise nodes") || m.contains("nodes")));
    }

    #[test]
    fn a_legacy_layer_splices_with_its_ids_and_a_lone_one_runs_verbatim() {
        let g = crate::graph::starter_terrain("islands").unwrap();
        let lone = vec![legacy_layer(&g)];
        assert_eq!(compile_terrain(&lone).unwrap().graph, g);
        assert_eq!(problems(&lone, 63, 256), vec![]);
        // with a layer above, the graph's nodes keep their ids and the stack validates
        let stack = vec![legacy_layer(&g), TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Billow, scale: 90.0, octaves: 2, amplitude: 6.0, warp: 0.0 })];
        let c = compile_terrain(&stack).unwrap();
        for n in g.nodes.iter().filter(|n| !n.kind.is_output()) {
            assert!(c.graph.node(n.id).is_some_and(|m| m == n), "node {} moved", n.id);
        }
        assert_eq!(problems(&stack, 63, 256), vec![]);
        // two visible legacy layers clash
        assert!(problems(&[legacy_layer(&g), legacy_layer(&g)], 63, 256).iter().any(|(_, m)| m.contains("only one legacy")));
    }

    #[test]
    fn cave_recipes_become_cave_layers_with_the_same_graph() {
        let mut a = NoiseLayer::blobs(24.0, 0.62);
        a.warp = 6.0;
        let mut b = NoiseLayer::blobs(18.0, 0.94);
        b.ridge = true;
        b.op = Combine::Max;
        b.fade_in = Some(crate::cave_kinds::YFade { from: 4, to: 20 });
        b.fade_out = Some(crate::cave_kinds::YFade { from: 40, to: 60 });
        let mut c = NoiseLayer::blobs(12.0, 0.7);
        c.op = Combine::Subtract;
        c.octaves = 1;
        c.gain = 3.0;
        for recipe in [vec![a.clone()], vec![a.clone(), b.clone()], vec![a, b, c]] {
            let layers = cave_layers_from_recipe(&recipe);
            assert_eq!(cave_problems(&layers), vec![]);
            assert_eq!(compile_cave(&layers).unwrap().semantic_key(), Graph::from_layers(&recipe).semantic_key());
            // and back from the graph
            let g = Graph::from_layers(&recipe);
            let back = cave_layers_from_graph(&g).expect("a recipe graph is recognised");
            assert_eq!(compile_cave(&back).unwrap().semantic_key(), g.semantic_key());
            assert_eq!(back.len(), recipe.len());
        }
        // the starter caves (a recipe graph) convert; a graph that is not a recipe does not
        assert!(cave_layers_from_graph(&starter_caves()).is_some());
        let mut e = crate::caves::ExtraCarver::new(crate::caves::ExtraKind::Recipe, true);
        let before = e.compiled_layers();
        assert!(e.to_cave_layers());
        assert!(e.recipe.is_empty() && e.cave_layers.len() == before.len());
        assert!(!e.to_cave_layers());
        // a hidden cave layer keeps the seeds of the others
        let two = cave_layers_from_recipe(&[NoiseLayer::blobs(24.0, 0.6), NoiseLayer::blobs(18.0, 0.9)]);
        let mut hid = two.clone();
        hid[0].visible = false;
        let only_second = compile_cave(&hid).unwrap();
        assert!(only_second.nodes.iter().any(|n| n.kind == NodeKind::Noise3 && n.param("seed") == 1.0));
        // masks compile and validate
        let mut m = two;
        m[1].masks = vec![CaveMask::Height { min: 10.0, max: 40.0, fade: 6.0 }, CaveMask::Noise { scale: 40.0, octaves: 2, threshold: 0.5, fade: 0.2, salt: None }];
        assert_eq!(cave_problems(&m), vec![]);
        m[1].masks.push(CaveMask::Height { min: 0.0, max: 1.0, fade: 0.0 });
        assert!(cave_problems(&m).iter().any(|(p, _)| p == "cave_layers[1].masks"));
    }
}
