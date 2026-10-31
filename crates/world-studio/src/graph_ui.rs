//! The node graph editor (WG-T2): the Graph tab of a surface biome (terrain) and of a recipe carver (caves). A small node canvas (pan, zoom, drag
//! nodes and wires, box select, delete, duplicate, an add menu with search), a thumbnail on every node, an eye that shows one node in the 3D
//! preview, and the parameters of the selected node as rows.
//!
//! The graph is part of the document (`band_biomes[i].graph`, `carvers.extra[i].graph`); every edit is an [`Op::Set`] of the owning object, so
//! undo, the validator and the hash work as for every other field. The functions that edit a graph are pure (the tests run them through the real
//! `Editor`); the drawing only calls them.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use mc_worldgen_config::{CurvePoint, GenConfig, Graph, GraphDomain, GraphNode, NodeKind, MAX_GRAPH_NODES, MAX_NOISE_NODES};
use serde_json::Value;

use crate::model::get;
use crate::ui_pages::{Cx, Op};

/// The seed of the thumbnails (where the shapes lie in a world depends on its seed).
const PREVIEW_SEED: i64 = 20_261_029;
/// Samples along one side of a thumbnail.
const THUMB: usize = 24;
/// Blocks between two thumbnail samples (terrain: 24 samples cover 384 blocks).
const THUMB_STEP: f64 = 16.0;

macro_rules! to_json {
    ($v:expr) => {
        serde_json::from_str::<Value>(&serde_json::to_string(&$v).expect("serialises")).expect("parses")
    };
}

// ---------------------------------------------------------------------------------------------------------------------------------
// where a graph lives

/// The object of the document that holds a graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// `band_biomes[2]`, `carvers.extra[1]`, `deep.carvers.extra[0]`.
    pub path: String,
    pub domain: GraphDomain,
    /// Terrain: the biome id. Caves: the carver's index in its list (the seed of its noises).
    pub index: i32,
}

impl Owner {
    pub fn biome(cur: &Value, i: usize) -> Option<Self> {
        let id = get(cur, &format!("band_biomes[{i}].id"))?.as_i64()? as i32;
        Some(Self { path: format!("band_biomes[{i}]"), domain: GraphDomain::Terrain, index: id })
    }

    pub fn carver(root: &str, i: usize) -> Self {
        Self { path: format!("{root}[{i}]"), domain: GraphDomain::Cave, index: i as i32 }
    }

    fn graph_path(&self) -> String {
        format!("{}.graph", self.path)
    }
}

/// The graph of the owner, if it has one that parses.
pub fn read_graph(cur: &Value, o: &Owner) -> Option<Graph> {
    serde_json::from_value(get(cur, &o.graph_path())?.clone()).ok()
}

/// The `Set` that puts `g` (or no graph) on the owner.
pub fn write_graph(cur: &Value, o: &Owner, g: Option<&Graph>) -> Option<Op> {
    let mut obj = get(cur, &o.path)?.as_object()?.clone();
    match g {
        Some(g) => {
            obj.insert("graph".into(), to_json!(g));
        }
        None => {
            obj.remove("graph");
        }
    }
    Some(Op::Set(o.path.clone(), Value::Object(obj)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// pure edits of a graph

/// A node of `kind` with its parameters at their defaults (written out, so the rows can edit them) and a starting curve if it has one.
pub fn new_node(g: &Graph, kind: NodeKind) -> GraphNode {
    let mut n = GraphNode::new(g.next_id(), kind);
    for p in kind.spec().params.iter().filter(|p| !p.optional) {
        n.p.insert(p.key.to_string(), p.default);
    }
    if kind == NodeKind::Curve {
        n.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: 1.0 }];
    }
    if kind == NodeKind::Rise {
        n.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: 1.0 }];
    }
    n
}

/// Adds a node at a canvas position; `None` when a limit stops it (48 nodes, 8 noises, one output).
pub fn add_node(g: &mut Graph, kind: NodeKind, at: [i32; 2]) -> Option<u16> {
    if g.nodes.len() >= MAX_GRAPH_NODES || (kind.is_noise() && g.nodes.iter().filter(|n| n.kind.is_noise()).count() >= MAX_NOISE_NODES) || (kind.is_output() && g.output().is_some()) {
        return None;
    }
    let n = new_node(g, kind);
    let id = n.id;
    g.nodes.push(n);
    g.ui.insert(id.to_string(), at);
    Some(id)
}

/// Whether `from` depends on `on` (through any chain of inputs).
fn depends_on(g: &Graph, from: u16, on: u16) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from];
    while let Some(i) = stack.pop() {
        if i == on {
            return true;
        }
        if !seen.insert(i) {
            continue;
        }
        if let Some(n) = g.node(i) {
            stack.extend(n.inputs.values().copied());
        }
    }
    false
}

/// Connects the value of `from` to socket `socket` of `to`. `Err` says why not.
pub fn connect(g: &mut Graph, from: u16, to: u16, socket: &str) -> Result<(), String> {
    let (Some(src), Some(dst)) = (g.node(from), g.node(to)) else { return Err("no such node".into()) };
    if src.kind.is_output() {
        return Err("the output has no value to connect".into());
    }
    if from == to || depends_on(g, from, to) {
        return Err("that would make a loop".into());
    }
    if !dst.kind.spec().inputs.iter().any(|s| s.name == socket) {
        return Err("no such socket".into());
    }
    g.nodes.iter_mut().find(|n| n.id == to).expect("checked").inputs.insert(socket.to_string(), from);
    Ok(())
}

pub fn disconnect(g: &mut Graph, to: u16, socket: &str) {
    if let Some(n) = g.nodes.iter_mut().find(|n| n.id == to) {
        n.inputs.remove(socket);
    }
}

/// Deletes nodes (never the output) and the wires that came from them.
pub fn delete_nodes(g: &mut Graph, ids: &BTreeSet<u16>) {
    let gone: BTreeSet<u16> = ids.iter().copied().filter(|id| g.node(*id).is_some_and(|n| !n.kind.is_output())).collect();
    g.nodes.retain(|n| !gone.contains(&n.id));
    for n in &mut g.nodes {
        n.inputs.retain(|_, src| !gone.contains(src));
    }
    for id in &gone {
        g.ui.remove(&id.to_string());
    }
}

/// Copies nodes (not the output) 30 canvas units down and right; wires between copied nodes follow the copies, wires from other nodes stay.
/// Returns the new ids.
pub fn duplicate_nodes(g: &mut Graph, ids: &BTreeSet<u16>) -> Vec<u16> {
    let src: Vec<GraphNode> = g.nodes.iter().filter(|n| ids.contains(&n.id) && !n.kind.is_output()).cloned().collect();
    let room = MAX_GRAPH_NODES.saturating_sub(g.nodes.len());
    let noise_room = MAX_NOISE_NODES.saturating_sub(g.nodes.iter().filter(|n| n.kind.is_noise()).count());
    let mut map = BTreeMap::new();
    let mut made = Vec::new();
    let mut noises = 0;
    for n in src.iter().take(room) {
        if n.kind.is_noise() {
            if noises >= noise_room {
                continue;
            }
            noises += 1;
        }
        let id = g.next_id();
        let mut c = n.clone();
        c.id = id;
        let pos = g.position(n.id);
        g.ui.insert(id.to_string(), [pos[0] + 30, pos[1] + 30]);
        g.nodes.push(c);
        map.insert(n.id, id);
        made.push(id);
    }
    for id in &made {
        let n = g.nodes.iter_mut().find(|n| n.id == *id).expect("just pushed");
        for src in n.inputs.values_mut() {
            if let Some(m) = map.get(src) {
                *src = *m;
            }
        }
    }
    made
}

pub fn move_nodes(g: &mut Graph, ids: &BTreeSet<u16>, dx: i32, dy: i32) {
    for id in ids {
        let p = g.position(*id);
        g.ui.insert(id.to_string(), [p[0] + dx, p[1] + dy]);
    }
}

/// Sets (or, with `None`, removes) a parameter.
pub fn set_param(g: &mut Graph, id: u16, key: &str, value: Option<f64>) {
    if let Some(n) = g.nodes.iter_mut().find(|n| n.id == id) {
        match value {
            Some(v) => {
                n.p.insert(key.to_string(), v);
            }
            None => {
                n.p.remove(key);
            }
        }
    }
}

/// The graph shown by one node: the output reads `target` (the 3D preview's eye). `gain` scales a terrain value into blocks.
pub fn eye_graph(g: &Graph, target: u16, gain: f64) -> Option<Graph> {
    let mut e = g.clone();
    let tk = e.node(target)?.kind;
    if tk.is_output() {
        return None;
    }
    let terrain = e.output()?.kind == NodeKind::OutGround;
    let mut src = target;
    if terrain && gain != 1.0 {
        let c = new_node(&e, NodeKind::Constant);
        let cid = c.id;
        e.nodes.push(c);
        set_param(&mut e, cid, "value", Some(gain));
        let m = GraphNode { inputs: [("a".to_string(), target), ("b".to_string(), cid)].into_iter().collect(), ..new_node(&e, NodeKind::Multiply) };
        let mid = m.id;
        e.nodes.push(m);
        src = mid;
    }
    let out = e.nodes.iter_mut().find(|n| n.kind.is_output())?;
    out.inputs.clear();
    out.curve.clear();
    if terrain {
        out.inputs.insert("height".into(), src);
        out.p.insert("mode".into(), 0.0);
    } else {
        out.inputs.insert("field".into(), src);
    }
    Some(e)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// conversion

/// The biome object with its shaping turned into the equivalent graph (the blend radius stays a biome field). `None` when it already has a graph.
pub fn convert_biome(cur: &Value, o: &Owner) -> Option<Op> {
    if get(cur, &o.graph_path()).is_some() {
        return None;
    }
    let obj = get(cur, &o.path)?;
    let shaping: mc_worldgen_config::BiomeShaping = match obj.get("shaping") {
        Some(s) => serde_json::from_value(s.clone()).ok()?,
        None => Default::default(),
    };
    let g = Graph::from_shaping(&shaping);
    let mut obj = obj.as_object()?.clone();
    obj.insert("graph".into(), to_json!(g));
    match shaping.blend_radius {
        Some(r) => {
            obj.insert("shaping".into(), serde_json::json!({ "blend_radius": r }));
        }
        None => {
            obj.remove("shaping");
        }
    }
    Some(Op::Set(o.path.clone(), Value::Object(obj)))
}

/// The recipe carver with its layers turned into the equivalent graph.
pub fn convert_recipe(cur: &Value, o: &Owner) -> Option<Op> {
    if get(cur, &o.graph_path()).is_some() {
        return None;
    }
    let obj = get(cur, &o.path)?;
    let layers: Vec<mc_worldgen_config::NoiseLayer> = serde_json::from_value(obj.get("recipe")?.clone()).ok()?;
    let g = Graph::from_layers(&layers);
    let mut obj = obj.as_object()?.clone();
    obj.insert("graph".into(), to_json!(g));
    obj.insert("recipe".into(), Value::Array(Vec::new()));
    Some(Op::Set(o.path.clone(), Value::Object(obj)))
}

/// Back to the classic fields: the biome's shaping (the remembered one, with the blend radius the biome has now) or the carver's layers.
pub fn back_to_panels(cur: &Value, o: &Owner, shaping: Option<&Value>, layers: Option<&Value>) -> Option<Op> {
    let mut obj = get(cur, &o.path)?.as_object()?.clone();
    obj.remove("graph");
    if let Some(s) = shaping {
        obj.insert("shaping".into(), s.clone());
    }
    if let Some(l) = layers {
        obj.insert("recipe".into(), l.clone());
    }
    Some(Op::Set(o.path.clone(), Value::Object(obj)))
}

/// A graph of two empty-ish starting points for a biome with no shaping yet: the named starter.
pub fn starter_graph(domain: GraphDomain, name: &str) -> Option<Graph> {
    if domain == GraphDomain::Cave {
        return (name == "caverns").then(mc_worldgen_config::graph::starter_caves);
    }
    mc_worldgen_config::graph::starter_terrain(name)
}

pub const TERRAIN_STARTERS: &[(&str, &str)] = &[("mountains", "Mountains"), ("mesa", "Mesa"), ("islands", "Islands")];
pub const CAVE_STARTERS: &[(&str, &str)] = &[("caverns", "Caverns + noodles")];

/// The graph of the owner replaced by a starter (the owner's own limits apply: a biome with classic terms must convert first).
pub fn use_starter(cur: &Value, o: &Owner, name: &str) -> Option<Op> {
    let g = starter_graph(o.domain, name)?;
    write_graph(cur, o, Some(&g))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the eye

/// The node the 3D preview shows, if any: `(owner path, node id, gain)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Eye {
    pub owner: String,
    pub node: u16,
    pub gain: f64,
}

fn eye_id() -> egui::Id {
    egui::Id::new("graph-eye")
}

pub fn eye(ctx: &egui::Context) -> Option<Eye> {
    ctx.data(|d| d.get_temp::<Option<Eye>>(eye_id())).flatten()
}

pub fn set_eye(ctx: &egui::Context, e: Option<Eye>) {
    ctx.data_mut(|d| d.insert_temp(eye_id(), e));
}

/// A text that changes with the eye (part of the 3D view's change key).
pub fn eye_tag(ctx: &egui::Context) -> String {
    eye(ctx).map(|e| format!("+eye:{}:{}:{}", e.owner, e.node, e.gain)).unwrap_or_default()
}

/// The config the 3D view shows while an eye is on: the eyed graph's output reads that node. `None` = show the config as it is.
pub fn eye_config(ctx: &egui::Context, gen: &GenConfig) -> Option<GenConfig> {
    let e = eye(ctx)?;
    let mut c = gen.clone();
    let graph = if let Some(i) = e.owner.strip_prefix("band_biomes[").and_then(|r| r.strip_suffix(']')).and_then(|r| r.parse::<usize>().ok()) {
        c.band_biomes.get_mut(i)?.graph.as_mut()
    } else if let Some(i) = e.owner.strip_prefix("carvers.extra[").and_then(|r| r.strip_suffix(']')).and_then(|r| r.parse::<usize>().ok()) {
        c.carvers.extra.get_mut(i)?.graph.as_mut()
    } else if let Some(i) = e.owner.strip_prefix("deep.carvers.extra[").and_then(|r| r.strip_suffix(']')).and_then(|r| r.parse::<usize>().ok()) {
        c.deep.carvers.extra.get_mut(i)?.graph.as_mut()
    } else {
        None
    }?;
    *graph = eye_graph(graph, e.node, e.gain)?;
    Some(c)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

const NODE_W: f32 = 168.0;
const HEAD_H: f32 = 22.0;
const ROW_H: f32 = 18.0;
const THUMB_PX: f32 = 52.0;
const PORT_R: f32 = 5.0;

fn group_colour(group: &str, dark: bool) -> Color32 {
    let (r, g, b) = match group {
        "Inputs" => (90, 140, 200),
        "Noise" => (170, 120, 200),
        "Shape" => (200, 150, 70),
        "Combine" => (90, 170, 130),
        "Masks" => (200, 110, 130),
        _ => (200, 90, 70),
    };
    if dark {
        Color32::from_rgb(r, g, b)
    } else {
        Color32::from_rgb(r * 4 / 5, g * 4 / 5, b * 4 / 5)
    }
}

/// The interaction the canvas is in.
#[derive(Clone, Debug, Default)]
enum Mode {
    #[default]
    Idle,
    Pan,
    Move,
    /// Dragging a wire from an output port.
    Link(u16),
    /// A wire picked up from an input socket (the old connection is cut when it is dropped elsewhere).
    Relink {
        from: u16,
        to: u16,
        socket: String,
    },
    Box(Pos2),
}

#[derive(Clone)]
struct State {
    pan: Vec2,
    zoom: f32,
    sel: BTreeSet<u16>,
    mode: Mode,
    /// Canvas position of the last right click (where "add" puts a node).
    menu_at: Pos2,
    menu_node: Option<u16>,
    search: String,
    /// The graph while a drag is going on (applied to the document as it changes).
    thumbs: BTreeMap<u16, (egui::TextureHandle, f32, f32)>,
    thumbs_key: u64,
    thumbs_at: f64,
    fitted: bool,
    /// The part of a node drag (canvas units) that is not a whole unit yet.
    carry: Vec2,
}

fn hash_of(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn node_height(n: &GraphNode) -> f32 {
    let rows = n.kind.spec().inputs.len().max(1) as f32;
    HEAD_H + (rows * ROW_H).max(if n.kind.is_output() { 0.0 } else { THUMB_PX }) + 6.0
}

/// The screen rectangle of a node.
fn node_rect(origin: Pos2, st: &State, g: &Graph, n: &GraphNode) -> Rect {
    let p = g.position(n.id);
    Rect::from_min_size(origin + st.pan + Vec2::new(p[0] as f32, p[1] as f32) * st.zoom, Vec2::new(NODE_W, node_height(n)) * st.zoom)
}

fn input_port(rect: Rect, zoom: f32, row: usize) -> Pos2 {
    Pos2::new(rect.min.x, rect.min.y + (HEAD_H + ROW_H * (row as f32 + 0.5)) * zoom)
}

fn output_port(rect: Rect, zoom: f32) -> Pos2 {
    Pos2::new(rect.max.x, rect.min.y + (HEAD_H + THUMB_PX * 0.5) * zoom)
}

fn wire(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    let dx = ((b.x - a.x).abs() * 0.5).max(30.0);
    let shape = egui::epaint::CubicBezierShape::from_points_stroke([a, a + Vec2::new(dx, 0.0), b - Vec2::new(dx, 0.0), b], false, Color32::TRANSPARENT, stroke);
    painter.add(shape);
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

/// The values of every node of the graph over the thumbnail window.
fn thumbnails(gen: &GenConfig, o: &Owner, g: &Graph) -> BTreeMap<u16, Vec<f64>> {
    let mut out = BTreeMap::new();
    for n in g.nodes.iter().filter(|n| !n.kind.is_output()) {
        let v: Option<Vec<f64>> = if o.domain == GraphDomain::Terrain {
            mc_core::overworld::terrain_graph_preview(gen, PREVIEW_SEED, o.index, Some(n.id), 0.0, 0.0, THUMB, THUMB, THUMB_STEP)
        } else {
            let mid = gen_row_mid(gen, o);
            let f = mc_core::overworld::graph_slice(PREVIEW_SEED as u64, o.index as usize, g, Some(n.id), [0.0, mid, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 4.0], THUMB, THUMB, gen_rows(gen, o));
            (!f.is_empty()).then(|| f.into_iter().map(f64::from).collect())
        };
        if let Some(v) = v {
            out.insert(n.id, v);
        }
    }
    out
}

fn gen_rows(gen: &GenConfig, o: &Owner) -> (i32, i32) {
    let list = if o.path.starts_with("deep.") { &gen.deep.carvers.extra } else { &gen.carvers.extra };
    list.get(o.index as usize).map_or((8, 60), |e| (e.min_y, e.max_y))
}

fn gen_row_mid(gen: &GenConfig, o: &Owner) -> f64 {
    let list = if o.path.starts_with("deep.") { &gen.deep.carvers.extra } else { &gen.carvers.extra };
    list.get(o.index as usize).map_or(30.0, |e| (e.min_y + e.max_y) as f64 / 2.0)
}

fn grey_image(values: &[f64]) -> (egui::ColorImage, f32, f32) {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for &v in values {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if lo > hi {
        (lo, hi) = (0.0, 0.0);
    }
    let span = (hi - lo).max(1e-9);
    let px: Vec<u8> = values
        .iter()
        .map(|&v| {
            let t = if hi - lo < 1e-9 { 0.5 } else { ((v - lo) / span).clamp(0.0, 1.0) };
            (30.0 + 200.0 * t) as u8
        })
        .collect();
    (egui::ColorImage::from_gray([THUMB, THUMB], &px), lo as f32, hi as f32)
}

/// The graph editor of `o`: a toolbar, the canvas and the selected node's rows.
pub fn show(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, o: &Owner) {
    let Some(g) = read_graph(cx.cur, o) else {
        ui.weak("No graph.");
        return;
    };
    let sid = egui::Id::new(("graph-state", o.path.as_str()));
    let ctx = ui.ctx().clone();
    let mut st: State = ui.data(|d| d.get_temp(sid)).unwrap_or_else(|| State {
        pan: Vec2::new(10.0, 10.0),
        zoom: 1.0,
        sel: BTreeSet::new(),
        mode: Mode::Idle,
        menu_at: Pos2::ZERO,
        menu_node: None,
        search: String::new(),
        thumbs: BTreeMap::new(),
        thumbs_key: 0,
        thumbs_at: -1.0,
        fitted: false,
        carry: Vec2::ZERO,
    });
    let dark = ui.visuals().dark_mode;
    let mut next: Option<Graph> = None;
    let problems: Vec<(String, String)> = g.problems(o.domain);

    // toolbar
    ui.horizontal_wrapped(|ui| {
        let edit = !cx.read_only;
        ui.menu_button("Starters", |ui| {
            let list = if o.domain == GraphDomain::Terrain { TERRAIN_STARTERS } else { CAVE_STARTERS };
            for (key, label) in list {
                if ui.add_enabled(edit, egui::Button::new(*label)).on_hover_text("Replaces the graph by a few nodes to start from (one undo step)").clicked() {
                    ops.extend(use_starter(cx.cur, o, key));
                    ui.close();
                }
            }
        });
        if ui.small_button("Fit").on_hover_text("Show every node").clicked() {
            st.fitted = false;
        }
        if ui.small_button("100%").clicked() {
            st.zoom = 1.0;
        }
        let origin: Option<Origin> = ui.data(|d| d.get_temp(origin_id(&o.path)));
        if let Some((_, shaping, layers)) = origin.filter(|(og, _, _)| og.nodes == g.nodes) {
            if ui.add_enabled(edit, egui::Button::new("Back to panels").small()).on_hover_text("The graph is still exactly the conversion of the panels' fields: go back to them").clicked() {
                ops.extend(back_to_panels(cx.cur, o, shaping.as_ref(), layers.as_ref()));
            }
        }
        if ui.add_enabled(edit, egui::Button::new("Remove graph").small()).on_hover_text("Delete the graph (the biome / carver then has no shaping from it)").clicked() {
            ops.extend(write_graph(cx.cur, o, None));
        }
        let eye_now = eye(&ctx).filter(|e| e.owner == o.path);
        if let Some(e) = &eye_now {
            let mut gain = e.gain;
            if o.domain == GraphDomain::Terrain {
                ui.label("Eye gain:").on_hover_text("The eyed node's value is shown as blocks of height times this (a 0 to 1 mask needs about 40).");
                if ui.add(egui::DragValue::new(&mut gain).speed(0.5).range(-500.0..=500.0)).changed() {
                    set_eye(&ctx, Some(Eye { gain, ..e.clone() }));
                }
            }
            if ui.small_button("Eye off").clicked() {
                set_eye(&ctx, None);
            }
        }
    });
    ui.weak("Drag from a dot on a node's right edge to a socket on the left of another to connect; right click for the add menu; Delete removes the selection; Ctrl+D duplicates it. The eye shows a node in the 3D view.");
    for (p, m) in problems.iter().take(3) {
        ui.colored_label(ui.visuals().error_fg_color, format!("{p}: {m}"));
    }

    // thumbnails (recomputed at most every 150 ms while the graph changes)
    let key = {
        let mut copy = g.clone();
        copy.ui.clear();
        hash_of(&serde_json::to_string(&copy).unwrap_or_default()) ^ hash_of(&cx.cur.get("terrain").map(Value::to_string).unwrap_or_default())
    };
    let now = ui.input(|i| i.time);
    if (st.thumbs_key != key) && now - st.thumbs_at > 0.15 && problems.is_empty() {
        if let Ok(gen) = serde_json::from_value::<GenConfig>(cx.cur.clone()) {
            let vals = thumbnails(&gen, o, &g);
            st.thumbs.clear();
            for (id, v) in vals {
                let (img, lo, hi) = grey_image(&v);
                let tex = ctx.load_texture(format!("graph-thumb-{}-{id}", o.path), img, egui::TextureOptions::NEAREST);
                st.thumbs.insert(id, (tex, lo, hi));
            }
        }
        st.thumbs_key = key;
        st.thumbs_at = now;
    } else if st.thumbs_key != key {
        ctx.request_repaint_after(std::time::Duration::from_millis(160));
    }

    // canvas
    let size = Vec2::new(ui.available_width().max(300.0), 380.0);
    let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let rect = resp.rect;
    let origin = rect.min;
    if !st.fitted {
        st.fitted = true;
        fit(&mut st, &g, rect);
    }
    let (bg, grid) = if dark { (Color32::from_gray(24), Color32::from_gray(36)) } else { (Color32::from_gray(244), Color32::from_gray(222)) };
    painter.rect_filled(rect, 3.0, bg);
    let painter = painter.with_clip_rect(rect);
    let step = 32.0 * st.zoom;
    if step > 8.0 {
        let (ox, oy) = ((st.pan.x).rem_euclid(step), (st.pan.y).rem_euclid(step));
        let mut x = rect.min.x + ox;
        while x < rect.max.x {
            painter.line_segment([Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)], Stroke::new(1.0, grid));
            x += step;
        }
        let mut y = rect.min.y + oy;
        while y < rect.max.y {
            painter.line_segment([Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)], Stroke::new(1.0, grid));
            y += step;
        }
    }
    let rects: BTreeMap<u16, Rect> = g.nodes.iter().map(|n| (n.id, node_rect(origin, &st, &g, n))).collect();
    let pointer = ui.input(|i| i.pointer.hover_pos());

    // wires
    let wire_col = if dark { Color32::from_gray(150) } else { Color32::from_gray(100) };
    for n in &g.nodes {
        let spec = n.kind.spec();
        for (row, s) in spec.inputs.iter().enumerate() {
            if let Some(src) = n.inputs.get(s.name).and_then(|id| rects.get(id)) {
                let sel = st.sel.contains(&n.id);
                wire(&painter, output_port(*src, st.zoom), input_port(rects[&n.id], st.zoom, row), Stroke::new(if sel { 2.5 } else { 1.8 }, if sel { Color32::from_rgb(240, 200, 80) } else { wire_col }));
            }
        }
    }
    match &st.mode {
        Mode::Link(from) => {
            if let (Some(r), Some(p)) = (rects.get(from), pointer) {
                wire(&painter, output_port(*r, st.zoom), p, Stroke::new(2.0, Color32::from_rgb(240, 200, 80)));
            }
        }
        Mode::Relink { from, .. } => {
            if let (Some(r), Some(p)) = (rects.get(from), pointer) {
                wire(&painter, output_port(*r, st.zoom), p, Stroke::new(2.0, Color32::from_rgb(240, 200, 80)));
            }
        }
        _ => {}
    }

    // nodes
    let eye_now = eye(&ctx).filter(|e| e.owner == o.path);
    let text_col = ui.visuals().text_color();
    let mut eye_click: Option<u16> = None;
    let click_pos = if resp.clicked() { resp.interact_pointer_pos() } else { None };
    for n in &g.nodes {
        let r = rects[&n.id];
        if !r.intersects(rect) {
            continue;
        }
        let spec = n.kind.spec();
        let sel = st.sel.contains(&n.id);
        let z = st.zoom;
        let body = if dark { Color32::from_gray(44) } else { Color32::from_gray(255) };
        painter.rect_filled(r, 5.0 * z, body);
        let head = Rect::from_min_size(r.min, Vec2::new(r.width(), HEAD_H * z));
        painter.rect_filled(head, 5.0 * z, group_colour(spec.group, dark));
        painter.rect_stroke(r, 5.0 * z, Stroke::new(if sel { 2.5 } else { 1.0 }, if sel { Color32::from_rgb(240, 200, 80) } else { Color32::from_gray(90) }), egui::StrokeKind::Inside);
        if z > 0.55 {
            painter.text(head.min + Vec2::new(6.0 * z, HEAD_H * 0.5 * z), egui::Align2::LEFT_CENTER, spec.title, egui::FontId::proportional(12.0 * z), Color32::WHITE);
        }
        let bad = problems.iter().any(|(p, _)| p.starts_with(&format!("nodes[{}]", g.nodes.iter().position(|x| x.id == n.id).unwrap_or(usize::MAX))));
        if bad {
            painter.circle_filled(head.right_center() - Vec2::new(30.0 * z, 0.0), 4.0 * z, Color32::from_rgb(230, 70, 60));
        }
        // the eye
        if !n.kind.is_output() {
            let ec = head.right_center() - Vec2::new(12.0 * z, 0.0);
            let on = eye_now.as_ref().is_some_and(|e| e.node == n.id);
            draw_eye(&painter, ec, 7.0 * z, on, Color32::WHITE);
            if let Some(p) = click_pos {
                if (p - ec).length() < 9.0 * z.max(0.8) {
                    eye_click = Some(n.id);
                }
            }
        }
        // sockets
        for (row, s) in spec.inputs.iter().enumerate() {
            let pc = input_port(r, z, row);
            let connected = n.inputs.contains_key(s.name);
            painter.circle(pc, PORT_R * z, if connected { Color32::from_rgb(240, 200, 80) } else { bg }, Stroke::new(1.5, if s.required && !connected { Color32::from_rgb(230, 70, 60) } else { Color32::from_gray(150) }));
            if z > 0.55 {
                painter.text(pc + Vec2::new(9.0 * z, 0.0), egui::Align2::LEFT_CENTER, s.label, egui::FontId::proportional(11.0 * z), text_col);
            }
        }
        if !n.kind.is_output() {
            let pc = output_port(r, z);
            painter.circle(pc, PORT_R * z, Color32::from_rgb(120, 190, 240), Stroke::new(1.5, Color32::from_gray(200)));
            // the thumbnail
            let tr = Rect::from_min_size(Pos2::new(r.max.x - (THUMB_PX + 8.0) * z, r.min.y + (HEAD_H + 2.0) * z), Vec2::splat(THUMB_PX * z));
            if let Some((tex, lo, hi)) = st.thumbs.get(&n.id) {
                painter.image(tex.id(), tr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                if z > 0.7 {
                    painter.text(tr.right_bottom() - Vec2::new(2.0, 1.0), egui::Align2::RIGHT_BOTTOM, format!("{lo:.3}..{hi:.3}").replace(".000", ""), egui::FontId::proportional(8.0 * z), Color32::from_rgb(255, 255, 160));
                }
            } else {
                painter.rect_filled(tr, 2.0, Color32::from_gray(60));
            }
        }
    }
    if let Some(id) = eye_click {
        let on = eye_now.as_ref().is_some_and(|e| e.node == id);
        set_eye(&ctx, if on { None } else { Some(Eye { owner: o.path.clone(), node: id, gain: eye_now.as_ref().map_or(1.0, |e| e.gain) }) });
    }

    // box
    if let (Mode::Box(a), Some(p)) = (&st.mode, pointer) {
        let b = Rect::from_two_pos(*a, p);
        painter.rect_filled(b, 0.0, Color32::from_rgba_unmultiplied(240, 200, 80, 30));
        painter.rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_rgb(240, 200, 80)), egui::StrokeKind::Inside);
    }

    // hit tests
    let zoom = st.zoom;
    let hit_node = |p: Pos2| g.nodes.iter().rev().find(|n| rects[&n.id].contains(p)).map(|n| n.id);
    let hit_out = |p: Pos2| g.nodes.iter().rev().find(|n| !n.kind.is_output() && (output_port(rects[&n.id], zoom) - p).length() < 9.0 * zoom.max(0.8)).map(|n| n.id);
    let hit_in = |p: Pos2| -> Option<(u16, &'static str)> {
        for n in g.nodes.iter().rev() {
            for (row, s) in n.kind.spec().inputs.iter().enumerate() {
                if (input_port(rects[&n.id], zoom, row) - p).length() < 9.0 * zoom.max(0.8) {
                    return Some((n.id, s.name));
                }
            }
        }
        None
    };
    let edit = !cx.read_only;
    let mut changed: Option<Graph> = None;
    let start = ui.input(|i| i.pointer.press_origin());
    if resp.drag_started_by(egui::PointerButton::Primary) {
        if let Some(p) = start {
            if edit && hit_out(p).is_some() {
                st.mode = Mode::Link(hit_out(p).expect("checked"));
            } else if let Some((to, sock)) = hit_in(p).filter(|_| edit) {
                match g.node(to).and_then(|n| n.inputs.get(sock)) {
                    Some(&from) => st.mode = Mode::Relink { from, to, socket: sock.to_string() },
                    None => st.mode = Mode::Idle,
                }
            } else if let Some(id) = hit_node(p) {
                if !st.sel.contains(&id) {
                    if !ui.input(|i| i.modifiers.shift) {
                        st.sel.clear();
                    }
                    st.sel.insert(id);
                }
                st.carry = Vec2::ZERO;
                st.mode = if edit { Mode::Move } else { Mode::Pan };
            } else if ui.input(|i| i.modifiers.shift) {
                st.mode = Mode::Box(p);
            } else {
                st.mode = Mode::Pan;
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Middle) {
        st.pan += resp.drag_delta();
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        let d = resp.drag_delta();
        match &st.mode {
            Mode::Pan => st.pan += d,
            Mode::Move if edit => {
                // (whole canvas units only; the rest waits in `carry` for the next frame)
                st.carry += d / st.zoom;
                let (ix, iy) = (st.carry.x.trunc(), st.carry.y.trunc());
                st.carry -= Vec2::new(ix, iy);
                let mut c = g.clone();
                move_nodes(&mut c, &st.sel, ix as i32, iy as i32);
                if c.ui != g.ui {
                    changed = Some(c);
                }
            }
            _ => {}
        }
    }
    if resp.drag_stopped() {
        let mode = std::mem::take(&mut st.mode);
        match mode {
            Mode::Link(from) => {
                if let Some((to, sock)) = pointer.and_then(hit_in) {
                    let mut c = g.clone();
                    if connect(&mut c, from, to, sock).is_ok() {
                        changed = Some(c);
                    }
                }
            }
            Mode::Relink { from, to, socket } => {
                let mut c = g.clone();
                match pointer.and_then(hit_in) {
                    Some((t2, s2)) => {
                        disconnect(&mut c, to, &socket);
                        if connect(&mut c, from, t2, s2).is_err() {
                            c = g.clone();
                        }
                    }
                    None => disconnect(&mut c, to, &socket),
                }
                if c != g {
                    changed = Some(c);
                }
            }
            Mode::Box(a) => {
                if let Some(p) = pointer {
                    let b = Rect::from_two_pos(a, p);
                    st.sel = g.nodes.iter().filter(|n| b.intersects(rects[&n.id])).map(|n| n.id).collect();
                }
            }
            _ => {}
        }
    }
    if resp.clicked() && eye_click.is_none() {
        if let Some(p) = click_pos {
            if let Some((to, sock)) = hit_in(p).filter(|_| edit) {
                // (a click on a connected socket cuts the wire)
                let mut c = g.clone();
                disconnect(&mut c, to, sock);
                if c != g {
                    changed = Some(c);
                }
            } else if let Some(id) = hit_node(p) {
                if ui.input(|i| i.modifiers.shift) {
                    if !st.sel.remove(&id) {
                        st.sel.insert(id);
                    }
                } else {
                    st.sel = [id].into_iter().collect();
                }
            } else {
                st.sel.clear();
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            st.menu_at = p;
            st.menu_node = hit_node(p);
            if let Some(id) = st.menu_node {
                if !st.sel.contains(&id) {
                    st.sel = [id].into_iter().collect();
                }
            }
            st.search.clear();
        }
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            if let Some(p) = pointer {
                let old = st.zoom;
                st.zoom = (st.zoom * (1.0 + scroll * 0.002)).clamp(0.3, 2.5);
                // (keep the point under the pointer fixed)
                let k = st.zoom / old;
                st.pan = (p - origin) - ((p - origin) - st.pan) * k;
            }
        }
        if edit && !st.sel.is_empty() {
            if ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
                let mut c = g.clone();
                delete_nodes(&mut c, &st.sel);
                st.sel.clear();
                changed = Some(c);
            }
            if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::D)) {
                let mut c = g.clone();
                st.sel = duplicate_nodes(&mut c, &st.sel).into_iter().collect();
                changed = Some(c);
            }
        }
    }
    // the context menu: node actions or the add menu
    let menu_at = st.menu_at;
    let menu_node = st.menu_node;
    let mut sel_after = None;
    resp.context_menu(|ui| {
        if let Some(id) = menu_node {
            if ui.add_enabled(edit && g.node(id).is_some_and(|n| !n.kind.is_output()), egui::Button::new("Duplicate")).clicked() {
                let mut c = g.clone();
                sel_after = Some(duplicate_nodes(&mut c, &[id].into_iter().collect()).into_iter().collect::<BTreeSet<_>>());
                changed = Some(c);
                ui.close();
            }
            if ui.add_enabled(edit && g.node(id).is_some_and(|n| !n.kind.is_output()), egui::Button::new("Delete")).clicked() {
                let mut c = g.clone();
                delete_nodes(&mut c, &[id].into_iter().collect());
                changed = Some(c);
                ui.close();
            }
            if ui.add_enabled(edit, egui::Button::new("Disconnect inputs")).clicked() {
                let mut c = g.clone();
                if let Some(n) = c.nodes.iter_mut().find(|n| n.id == id) {
                    n.inputs.clear();
                }
                changed = Some(c);
                ui.close();
            }
            return;
        }
        ui.set_min_width(190.0);
        let search = &mut st.search;
        let te = ui.add(egui::TextEdit::singleline(search).hint_text("Search nodes").desired_width(170.0));
        te.request_focus();
        let q = st.search.to_lowercase();
        let mut last_group = "";
        for kind in NodeKind::ALL {
            let spec = kind.spec();
            let allowed = match spec.domain {
                mc_worldgen_config::GraphDomain::Both => true,
                d => d == o.domain,
            };
            if !allowed || (!q.is_empty() && !spec.title.to_lowercase().contains(&q) && !spec.group.to_lowercase().contains(&q)) {
                continue;
            }
            if spec.group != last_group {
                ui.weak(spec.group);
                last_group = spec.group;
            }
            let free = g.nodes.len() < MAX_GRAPH_NODES && !(kind.is_output() && g.output().is_some()) && !(kind.is_noise() && g.nodes.iter().filter(|n| n.kind.is_noise()).count() >= MAX_NOISE_NODES);
            if ui.add_enabled(edit && free, egui::Button::new(spec.title)).on_hover_text(spec.tip).clicked() {
                let mut c = g.clone();
                let at = (menu_at - origin - st.pan) / st.zoom;
                if let Some(id) = add_node(&mut c, kind, [at.x as i32, at.y as i32]) {
                    sel_after = Some([id].into_iter().collect());
                    changed = Some(c);
                }
                ui.close();
            }
        }
    });
    if let Some(s) = sel_after {
        st.sel = s;
    }
    if let Some(c) = changed {
        next = Some(c);
    }

    // the selected node's rows
    if st.sel.len() == 1 {
        let id = *st.sel.iter().next().expect("one");
        if let Some(c) = node_rows(ui, cx, o, &g, id, ops) {
            next = Some(c);
        }
    } else if st.sel.len() > 1 {
        ui.weak(format!("{} nodes selected", st.sel.len()));
    } else {
        ui.weak("Click a node to edit its parameters.");
    }

    // remember what the panels' fields were when the graph was made from them
    if let Some(c) = next {
        if let Some(op) = write_graph(cx.cur, o, Some(&c)) {
            ops.push(op);
        }
    }
    ui.data_mut(|d| d.insert_temp(sid, st));
}

fn fit(st: &mut State, g: &Graph, rect: Rect) {
    if g.nodes.is_empty() {
        return;
    }
    let (mut lo, mut hi) = (Pos2::new(f32::MAX, f32::MAX), Pos2::new(f32::MIN, f32::MIN));
    for n in &g.nodes {
        let p = g.position(n.id);
        lo = Pos2::new(lo.x.min(p[0] as f32), lo.y.min(p[1] as f32));
        hi = Pos2::new(hi.x.max(p[0] as f32 + NODE_W), hi.y.max(p[1] as f32 + node_height(n)));
    }
    let size = hi - lo;
    st.zoom = (rect.width() / (size.x + 40.0)).min(rect.height() / (size.y + 40.0)).clamp(0.3, 1.0);
    st.pan = Vec2::new(20.0, 20.0) - lo.to_vec2() * st.zoom;
}

/// The rows of one node: its title, sockets, parameters and curve. Returns the edited graph.
fn node_rows(ui: &mut Ui, cx: &Cx, o: &Owner, g: &Graph, id: u16, _ops: &mut Vec<Op>) -> Option<Graph> {
    let n = g.node(id)?;
    let spec = n.kind.spec();
    let mut out: Option<Graph> = None;
    let edit = !cx.read_only;
    ui.separator();
    ui.label(RichText::new(format!("{} (node {})", spec.title, n.id)).strong()).on_hover_text(spec.tip);
    ui.weak(spec.tip);
    let bad: Vec<String> = g.problems(o.domain).into_iter().filter(|(p, _)| g.nodes.iter().position(|x| x.id == id).is_some_and(|i| p.starts_with(&format!("nodes[{i}]")))).map(|(p, m)| format!("{p}: {m}")).collect();
    for m in &bad {
        ui.colored_label(ui.visuals().error_fg_color, m);
    }
    egui::Grid::new(("graph-rows", o.path.as_str(), id)).num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
        for s in spec.inputs {
            ui.label(s.label).on_hover_text(if s.required { "Needs a connection" } else { "Optional connection" });
            match n.inputs.get(s.name).and_then(|src| g.node(*src)) {
                Some(src) => ui.label(format!("{} (node {})", src.kind.spec().title, src.id)),
                None => ui.weak("not connected"),
            };
            if n.inputs.contains_key(s.name) && ui.add_enabled(edit, egui::Button::new("Disconnect").small()).clicked() {
                let mut c = g.clone();
                disconnect(&mut c, id, s.name);
                out = Some(c);
            }
            ui.end_row();
        }
        for p in spec.params {
            let cur = n.opt(p.key);
            ui.label(p.label).on_hover_text(p.tip);
            let mut set: Option<Option<f64>> = None;
            ui.horizontal(|ui| {
                let on = cur.is_some();
                if p.optional {
                    let mut o2 = on;
                    if ui.add_enabled(edit, egui::Checkbox::without_text(&mut o2)).on_hover_text("On / off").changed() {
                        set = Some(o2.then_some(p.default));
                    }
                }
                let value = cur.unwrap_or(p.default);
                if !p.optional || on {
                    if p.choices.is_empty() {
                        let mut v = value;
                        let speed = ((p.hi - p.lo) / 400.0).clamp(0.01, 4.0);
                        let r = ui.add_enabled(edit, egui::DragValue::new(&mut v).speed(speed).range(p.lo..=p.hi).max_decimals(if p.int { 0 } else { 3 }));
                        if r.on_hover_text(p.tip).changed() {
                            set = Some(Some(if p.int { v.round() } else { v }));
                        }
                    } else {
                        let idx = (value as usize).min(p.choices.len() - 1);
                        egui::ComboBox::from_id_salt(("graph-choice", o.path.as_str(), id, p.key)).selected_text(p.choices[idx]).show_ui(ui, |ui| {
                            for (i, label) in p.choices.iter().enumerate() {
                                if ui.selectable_label(i == idx, *label).clicked() && edit {
                                    set = Some(Some(i as f64));
                                }
                            }
                        });
                    }
                }
            });
            if cur.is_some_and(|v| (v - p.default).abs() > 1e-12) && !p.optional {
                if ui.add_enabled(edit, egui::Button::new("Reset").small()).on_hover_text(format!("Back to {}", p.default)).clicked() {
                    set = Some(Some(p.default));
                }
            } else {
                ui.label("");
            }
            ui.end_row();
            if let Some(v) = set {
                let mut c = g.clone();
                set_param(&mut c, id, p.key, v);
                out = Some(c);
            }
        }
    });
    if spec.curve {
        let mut c = g.clone();
        let mut dirty = false;
        let label = if n.kind == NodeKind::OutGround { "Height warp (y -> blocks the world shifts up)" } else { "Curve points" };
        ui.label(label);
        let mut remove = None;
        if let Some(node) = c.nodes.iter_mut().find(|x| x.id == id) {
            let len = node.curve.len();
            for (i, pt) in node.curve.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", i + 1));
                    let (mut a, mut b) = (pt.at as f64, pt.offset as f64);
                    let ra = ui.add_enabled(edit, egui::DragValue::new(&mut a).speed(0.02).prefix("at "));
                    let rb = ui.add_enabled(edit, egui::DragValue::new(&mut b).speed(0.05).prefix("-> "));
                    if ra.changed() || rb.changed() {
                        pt.at = a as f32;
                        pt.offset = b as f32;
                        dirty = true;
                    }
                    if ui.add_enabled(edit && len > 1, egui::Button::new("x").small()).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                node.curve.remove(i);
                dirty = true;
            }
            if ui.add_enabled(edit && node.curve.len() < mc_worldgen_config::MAX_CURVE_POINTS, egui::Button::new("Add point").small()).clicked() {
                let last = node.curve.last().copied().unwrap_or(CurvePoint { at: 0.0, offset: 0.0 });
                node.curve.push(CurvePoint { at: last.at + 1.0, offset: last.offset });
                dirty = true;
            }
            if dirty {
                node.curve.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
            }
        }
        if dirty {
            out = Some(c);
        }
    }
    if n.kind == NodeKind::Scatter {
        // (WG-T3) the stamps the node scatters
        ui.label("Stamps");
        let terrain = o.domain == GraphDomain::Terrain;
        let owner = if terrain { o.index as u64 } else { 0x2_0000 + o.index as u64 };
        let mut list = n.stamps.clone();
        if crate::stamps_ui::scatter_rows(ui, ("graph-stamps", o.path.as_str(), id), edit, &mut list, terrain, owner, 1000 + id as u32 * 8) {
            let mut c = out.take().unwrap_or_else(|| g.clone());
            if let Some(node) = c.nodes.iter_mut().find(|x| x.id == id) {
                node.stamps = list;
            }
            out = Some(c);
        }
    }
    out
}

/// What "Back to panels" restores: the graph a conversion made (its nodes), the classic shaping and the recipe layers it came from.
type Origin = (Graph, Option<Value>, Option<Value>);

fn origin_id(path: &str) -> egui::Id {
    egui::Id::new(("graph-origin", path))
}

fn remember_origin(ui: &Ui, path: &str, op: &Op, shaping: Option<Value>, layers: Option<Value>) {
    if let Op::Set(_, Value::Object(obj)) = op {
        if let Some(g) = obj.get("graph").and_then(|v| serde_json::from_value::<Graph>(v.clone()).ok()) {
            ui.data_mut(|d| d.insert_temp::<Origin>(origin_id(path), (g, shaping, layers)));
        }
    }
}

/// The "Terrain graph" section under a surface biome's rows: the editor while the biome has a graph, else the way to start one.
pub fn biome_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, sel: usize) {
    let Some(o) = Owner::biome(cx.cur, sel) else { return };
    let has = get(cx.cur, &o.graph_path()).is_some();
    egui::CollapsingHeader::new(RichText::new("Terrain graph (nodes)").strong()).id_salt(("graph-sec", sel)).default_open(has).show(ui, |ui| {
        if !has {
            ui.weak("A node graph (noise, curves, masks, mixes) can shape this biome's ground instead of the fixed fields above, with more freedom. \"Edit as graph\" turns the fields into a graph that makes the very same terrain.");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!cx.read_only, egui::Button::new("Edit as graph")).on_hover_text("Converts the shaping fields (one undo step); the terrain stays the same").clicked() {
                    let shaping = get(cx.cur, &format!("{}.shaping", o.path)).cloned();
                    if let Some(op) = convert_biome(cx.cur, &o) {
                        remember_origin(ui, &o.path, &op, shaping, None);
                        ops.push(op);
                    }
                }
                ui.menu_button("Start from ...", |ui| {
                    for (key, label) in TERRAIN_STARTERS {
                        if ui.add_enabled(!cx.read_only, egui::Button::new(*label)).clicked() {
                            ops.extend(start_biome_from(cx.cur, &o, key));
                            ui.close();
                        }
                    }
                });
            });
            return;
        }
        show(ui, cx, ops, &o);
    });
}

/// A starter graph on a biome that has none; classic terms are cleared (a biome shapes with the fields or with a graph), the blend radius stays.
pub fn start_biome_from(cur: &Value, o: &Owner, name: &str) -> Option<Op> {
    let g = starter_graph(o.domain, name)?;
    let mut obj = get(cur, &o.path)?.as_object()?.clone();
    obj.insert("graph".into(), to_json!(g));
    if let Some(Value::Object(s)) = obj.get_mut("shaping") {
        let r = s.get("blend_radius").cloned();
        s.clear();
        if let Some(r) = r {
            s.insert("blend_radius".into(), r);
        }
    }
    Some(Op::Set(o.path.clone(), Value::Object(obj)))
}

/// The graph part of a recipe carver's editor. `true` = the carver has a graph (the caller skips its layer editor).
pub fn carver_section(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) -> bool {
    let o = Owner::carver(root, i);
    let has = get(cx.cur, &o.graph_path()).is_some();
    if !has {
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!cx.read_only, egui::Button::new("Edit as graph")).on_hover_text("Turns the layers into a node graph that carves the very same cells (one undo step)").clicked() {
                let layers = get(cx.cur, &format!("{}.recipe", o.path)).cloned();
                if let Some(op) = convert_recipe(cx.cur, &o) {
                    remember_origin(ui, &o.path, &op, None, layers);
                    ops.push(op);
                }
            }
        });
        return false;
    }
    egui::CollapsingHeader::new(RichText::new("Recipe graph").strong()).id_salt((root, "graph-sec", i)).default_open(true).show(ui, |ui| show(ui, cx, ops, &o));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::{BiomeShaping, NoiseTerm, Terraces, WorldgenConfig};

    fn editor_with_biome(shaping: Option<BiomeShaping>) -> Editor {
        let mut cfg = WorldgenConfig::vanilla();
        let mut b = mc_worldgen_config::BandBiome::frozen_peaks();
        b.name = "t2".into();
        b.id = 41;
        b.decorator.biome = 41;
        b.base_height = Some(0.4);
        b.height_variation = Some(0.5);
        b.shaping = shaping;
        cfg.gen.band_biomes.push(b);
        Editor::new(cfg)
    }

    fn apply(e: &mut Editor, op: Option<Op>, now: f64) {
        match op.expect("an op") {
            Op::Set(p, v) => {
                e.set(&p, v, now).expect("fits");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn converting_a_biome_gives_a_valid_graph_and_undo_brings_the_fields_back() {
        let sh = BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 30.0, 3)), terraces: Some(Terraces { step: 8.0, smoothness: 0.25 }), blend_radius: Some(32), ..Default::default() };
        let mut e = editor_with_biome(Some(sh.clone()));
        let o = Owner::biome(e.doc(), 0).unwrap();
        let op = convert_biome(e.doc(), &o);
        apply(&mut e, op, 1.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        let g = read_graph(e.doc(), &o).expect("a graph");
        assert!(g.output().is_some());
        // the blend radius stays on the biome, the terms are gone
        let now = &e.cfg().gen.band_biomes[0];
        assert_eq!(now.shaping.as_ref().map(|s| (s.blend_radius, s.has_terms())), Some((Some(32), false)));
        assert!(e.undo());
        assert_eq!(e.cfg().gen.band_biomes[0].shaping, Some(sh));
        assert!(e.cfg().gen.band_biomes[0].graph.is_none());
    }

    #[test]
    fn nodes_are_added_connected_duplicated_and_deleted_within_the_limits() {
        let mut g = Graph::from_shaping(&BiomeShaping::default());
        let n = add_node(&mut g, NodeKind::Noise, [10, 10]).unwrap();
        let out = g.output().unwrap().id;
        // the constant that fed the output is replaced by the noise
        assert!(connect(&mut g, n, out, "height").is_ok());
        assert_eq!(g.node(out).unwrap().inputs["height"], n);
        assert!(g.problems(GraphDomain::Terrain).is_empty());
        // no loops, no wires from the output, no unknown sockets
        let add = add_node(&mut g, NodeKind::Add, [0, 0]).unwrap();
        assert!(connect(&mut g, n, add, "a").is_ok());
        assert!(connect(&mut g, add, n, "in").is_err());
        assert!(connect(&mut g, out, add, "b").is_err());
        assert!(connect(&mut g, n, add, "nope").is_err());
        // one output only
        assert!(add_node(&mut g, NodeKind::OutGround, [0, 0]).is_none());
        // duplicates keep wires between copies
        let made = duplicate_nodes(&mut g, &[n, add].into_iter().collect());
        assert_eq!(made.len(), 2);
        let copy_add = g.node(made[1]).unwrap();
        assert_eq!(copy_add.inputs["a"], made[0]);
        // deleting a node cuts the wires that came from it; the output stays
        delete_nodes(&mut g, &[n, out].into_iter().collect());
        assert!(g.node(n).is_none() && g.node(out).is_some());
        assert!(!g.node(add).unwrap().inputs.contains_key("a"));
        // the noise limit
        let mut h = Graph::new(vec![]);
        for _ in 0..MAX_NOISE_NODES {
            assert!(add_node(&mut h, NodeKind::Noise, [0, 0]).is_some());
        }
        assert!(add_node(&mut h, NodeKind::Noise, [0, 0]).is_none());
    }

    #[test]
    fn the_eye_graph_routes_a_node_to_the_output() {
        let g = mc_worldgen_config::graph::starter_terrain("mesa").unwrap();
        let first = g.nodes[0].id;
        let e = eye_graph(&g, first, 40.0).unwrap();
        assert!(e.problems(GraphDomain::Terrain).is_empty(), "{:?}", e.problems(GraphDomain::Terrain));
        assert!(eye_graph(&g, g.output().unwrap().id, 1.0).is_none());
        let c = Graph::from_layers(&[mc_worldgen_config::NoiseLayer::blobs(20.0, 0.6)]);
        let ce = eye_graph(&c, c.nodes[0].id, 1.0).unwrap();
        assert!(ce.problems(GraphDomain::Cave).is_empty());
    }

    #[test]
    fn a_recipe_converts_to_a_graph_with_one_undo_step() {
        let mut cfg = WorldgenConfig::vanilla();
        cfg.gen.carvers.extra.push(mc_worldgen_config::ExtraCarver::new(mc_worldgen_config::ExtraKind::Recipe, false));
        let mut e = Editor::new(cfg);
        let o = Owner::carver("carvers.extra", 0);
        let op = convert_recipe(e.doc(), &o);
        apply(&mut e, op, 1.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.cfg().gen.carvers.extra[0].graph.is_some() && e.cfg().gen.carvers.extra[0].recipe.is_empty());
        assert!(e.undo());
        assert!(e.cfg().gen.carvers.extra[0].graph.is_none() && !e.cfg().gen.carvers.extra[0].recipe.is_empty());
    }

    #[test]
    fn thumbnails_of_every_node_come_from_the_generator() {
        let sh = BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 30.0, 3)), ..Default::default() };
        let mut e = editor_with_biome(Some(sh));
        let o = Owner::biome(e.doc(), 0).unwrap();
        let op = convert_biome(e.doc(), &o);
        apply(&mut e, op, 1.0);
        let g = read_graph(e.doc(), &o).unwrap();
        let t = thumbnails(&e.cfg().gen, &o, &g);
        assert_eq!(t.len(), g.nodes.len() - 1);
        assert!(t.values().all(|v| v.len() == THUMB * THUMB));
        // the ridged noise varies
        let noise = g.nodes.iter().find(|n| n.kind == NodeKind::Noise).unwrap().id;
        let v = &t[&noise];
        assert!(v.iter().cloned().fold(f64::MIN, f64::max) > v.iter().cloned().fold(f64::MAX, f64::min));
    }
}
