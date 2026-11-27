//! The 3D tab of the preview pane (WG-B3): an n x n chunk area of the real terrain of the map's seed around the point picked on
//! the 2D map, made by the real generator under the edited config, with the cut-away, slice, caves x-ray, ore and biome tools
//! and an orbit / fly / isometric camera.
//!
//! The pieces: `gen3d` makes the blocks (raw first, then decorated, stage-aware), `mesh` turns them into triangles on a worker
//! pool, `vk3d` queues them to the Vulkan host, which draws them where the egui paint callback sits (ST-VK), `camera` moves the eye. This file feeds them from the UI and keeps the
//! data between frames. Chunks arrive one by one and the mesh is made again at most every 120 ms while they do.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{self, Color32, RichText};
use mc_worldgen_config::{GenConfig, WorldgenConfig};

use crate::atlas3d::{self, Assets, Colormaps};
use crate::blend_preview::{self, BMsg, BlendGen, BlendRequest, RealWorld};
use crate::camera::{self, CamMode, Camera};
use crate::gizmo;
use crate::gen3d::{Change3d, Gen3d, Msg3, Request, MAX_FULL, MAX_N, MIN_N};
use crate::farfeed::{self, FarFeed};
use crate::vk3d::{Aa, FrameParams, Outline, Renderer, Upload, ViewLook};
use crate::look::Table;
use crate::region_pick::{self, RegionPick};
use crate::dock::Detail;
use crate::mesh::{MeshMsg, MeshOptions, Mesher, Mode};
use crate::voxel::{Kind, Region};

const DEBOUNCE: f64 = 0.07;
const REMESH_EVERY: Duration = Duration::from_millis(120);
/// While a handle is dragged the preview is made again at most this often (seconds).
const DRAG_EVERY: f64 = 0.15;

/// What the app hands the 3D view every frame.
pub struct Input<'a> {
    pub gen: &'a GenConfig,
    /// The document's content hash.
    pub hash: &'a str,
    pub valid: bool,
    /// The map's seed.
    pub seed: i64,
    /// The block picked on the 2D map (a click), if any; changes re-centre the view.
    pub pick: Option<(i32, i32)>,
    /// The 2D map's view centre (the start point before anything is picked).
    pub map_centre: (i32, i32),
    /// The ore view emphasises this block (the ore being edited on the Ores page).
    pub ore_focus: Option<u8>,
    /// The whole document (the blend preview publishes it as the draft).
    pub cfg: &'a WorldgenConfig,
    /// The world the document was opened from or the server it is connected to: what the blend preview blends against.
    pub real: Option<RealWorld>,
    /// WG-T1: the document the handles edit and what they are for; `None` = no handles on this view.
    pub gizmo: Option<GizmoIn<'a>>,
}

/// What the handles of the 3D view need each frame (WG-T1).
pub struct GizmoIn<'a> {
    pub doc: &'a serde_json::Value,
    pub focus: gizmo::Focus,
    pub read_only: bool,
}

/// ST-4: the custom structures the structures tab shows placed: the set, the structure forced in (key), and whether it is a village house
/// (a village is forced at the middle of the area with the house forced in) or a standalone structure (forced at the middle chunk).
#[derive(Clone)]
pub struct CustomSpec {
    pub set: Arc<mc_core::structure::custom::CustomStructures>,
    pub key: Option<String>,
    pub village: bool,
}

/// The builder's forced biome (WG-F3): the biome at the middle of the area, in a disc of `radius` blocks (a huge radius = the whole area is the biome),
/// the seed's own biomes around it. Made by the generator's own test-bed hook (`LayerConfig::test_bed`), never part of a document.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Force {
    pub biome: i32,
    pub radius: i32,
}

#[derive(Clone, Copy, PartialEq)]
struct Slice {
    on: bool,
    /// Position inside the area, in blocks from its corner.
    pos: i32,
    keep_low: bool,
}

pub struct View3d {
    assets: Option<Arc<Assets>>,
    table: Option<Arc<Table>>,
    colormaps: Option<Arc<Colormaps>>,
    renderer: Renderer,
    /// ST-VK: the far field's data (made when the far view is on).
    far: Option<FarFeed>,
    /// The far field's generator panic, if one happened (the status line says so).
    far_error: Option<String>,
    gen: Gen3d,
    mesher: Option<Mesher>,
    threads: usize,
    /// ST-REGEN: the worker count of the preview generator, and the passes it runs (View > Preview detail).
    gen_threads: usize,
    detail: Detail,
    // data
    region: Region,
    /// False until the first `sync_region` (the placeholder region has no meaning, nothing to carry the camera from).
    region_set: bool,
    entries: HashMap<(i32, i32), (Kind, u64)>,
    data_rev: u64,
    meshed_rev: u64,
    /// Chunks the running mesh request was made from.
    meshed_loaded: usize,
    last_mesh: Instant,
    sent_opts: Option<MeshOptions>,
    gen_arc: Option<(String, Arc<GenConfig>)>,
    /// The band biomes' overlay colours of the document (hash it was made for, table, change number) (WG-E3).
    band_pal: (String, Arc<crate::voxel::BandColors>, u64),
    /// The custom biomes' tints (WG-F4), made with the palette.
    band_tint: Arc<crate::voxel::BandTints>,
    applied: String,
    pending: Option<(String, f64)>,
    note_invalid: bool,
    last_pick: Option<(i32, i32)>,
    started: bool,
    // the blend preview (WG-C5)
    blend: BlendGen,
    blend_on: bool,
    /// MC_STUDIO_3D `blend=1`: switch the blend preview on as soon as a real world is there.
    blend_want: bool,
    seam: bool,
    real: Option<RealWorld>,
    blend_cfg: Option<(String, Arc<WorldgenConfig>)>,
    /// Counts blend jobs; the chunks they send carry it as their generation.
    blend_gen_no: u64,
    blend_note: Option<String>,
    // settings
    n: i32,
    centre: (i32, i32),
    mode: Mode,
    y_cut: i32,
    x_slice: Slice,
    z_slice: Slice,
    overlay: bool,
    ao: bool,
    ore_focus: Option<u8>,
    cam: Camera,
    cam_framed_for: i32,
    /// E6: the camera was framed by the heuristics and not moved since: once the meshes exist it is fitted to their real row range.
    cam_fit: bool,
    /// MC_STUDIO_BENCH: the camera turns on its own and every frame repaints.
    bench: bool,
    /// What the 3D view looks like (ST-2): anti-aliasing, fog, sky, grade, outline ...
    pub look: ViewLook,
    /// Show the deep band (WG-D8): the chunks get 128 rows below the bedrock layer, so every row index is the world y plus `bias()`.
    deep: bool,
    /// MC_STUDIO_3D `ycut` in world y, applied once `deep` is known.
    ycut_world: Option<i32>,
    /// WG-F3: the builder's forced biome; `None` for the plain 3D view.
    force: Option<Force>,
    /// ST-4: the custom structures shown placed at the middle of the area (the structures tab); `None` for the plain 3D view.
    custom: Option<CustomSpec>,
    /// Smallest and largest area side the slider offers (the builder keeps its areas small).
    n_min: i32,
    n_max: i32,
    /// The isometric camera's zoom of a framed area (1.0 = the 3D tab's; the builder looks closer at its small areas).
    iso_scale: f32,
    /// The world top (WG-D7) the camera is framed for: 256 for a vanilla-height config.
    cam_top: i32,
    /// WG-T1: the handles are shown, the drag in progress, the edits they made this frame, what they are for.
    handles_on: bool,
    gz: gizmo::State,
    gz_ops: Vec<crate::ui_pages::Op>,
    gz_focus: gizmo::Focus,
    gz_count: usize,
    /// ST-ONBOARD: a tool (probe, ruler, region) is active: a click on a surface is the tool's, and the world block it hit waits in `tool_hit`.
    tool_pick: bool,
    tool_hit: Option<(i32, i32, i32)>,
    tool_marks: Vec<crate::tools::Mark>,
    /// A handle is being dragged: the preview regenerates at most every [`DRAG_EVERY`] while it moves, and on release.
    drag_active: bool,
    last_fire: f64,
    // numbers
    seed: i64,
    first_view: Option<Duration>,
    request_started: Option<Instant>,
    status_faces: usize,
    mesh_ms: Option<u128>,
    /// ATM-5: the biome atmosphere previewed over this view (the Atmosphere page's bed sets it; inactive everywhere else).
    pub atmos: crate::atmos_preview::Run,
    /// (id, temperature) of the config's custom biomes, for the preview's snow / rain test.
    pub atmos_bands: Vec<(u32, f32, u32)>,
    /// ATM-5: the view options start folded (the Atmosphere tab has its own toolbar and wants the room).
    compact_options: bool,
}

impl View3d {
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        let threads = cores.saturating_sub(1).clamp(1, 8);
        // (ST-REGEN: the preview's generation uses every core; the mesher and the window thread share them)
        let gen_threads = cores.clamp(2, 16);
        Self {
            assets: None,
            table: None,
            colormaps: None,
            renderer: Renderer::new(),
            far: None,
            far_error: None,
            gen: Gen3d::new(gen_threads),
            mesher: None,
            threads,
            gen_threads,
            detail: Detail::FULL,
            region: Region::new(0, 0, 16),
            region_set: false,
            entries: HashMap::new(),
            data_rev: 0,
            meshed_rev: 0,
            meshed_loaded: 0,
            last_mesh: Instant::now(),
            sent_opts: None,
            gen_arc: None,
            band_pal: (String::new(), Arc::new([None; 256]), 0),
            band_tint: Arc::new([None; 256]),
            applied: String::new(),
            pending: None,
            note_invalid: false,
            last_pick: None,
            started: false,
            blend: BlendGen::new(),
            blend_on: false,
            blend_want: false,
            seam: true,
            real: None,
            blend_cfg: None,
            blend_gen_no: 0,
            blend_note: None,
            n: 16,
            centre: (0, 0),
            mode: Mode::Surface,
            y_cut: i32::MAX,
            x_slice: Slice { on: false, pos: 128, keep_low: true },
            z_slice: Slice { on: false, pos: 128, keep_low: true },
            overlay: false,
            ao: true,
            ore_focus: None,
            cam: Camera::framing(CamMode::Orbit, 256.0),
            cam_framed_for: 16,
            cam_fit: false,
            bench: std::env::var_os("MC_STUDIO_BENCH").is_some(),
            look: ViewLook::default(),
            deep: false,
            ycut_world: None,
            force: None,
            custom: None,
            n_min: MIN_N,
            n_max: MAX_N,
            iso_scale: 1.0,
            cam_top: 256,
            handles_on: true,
            gz: gizmo::State::default(),
            gz_ops: Vec::new(),
            gz_focus: gizmo::Focus::None,
            gz_count: 0,
            tool_pick: false,
            tool_hit: None,
            tool_marks: Vec::new(),
            drag_active: false,
            last_fire: f64::MIN,
            seed: 0,
            first_view: None,
            request_started: None,
            status_faces: 0,
            mesh_ms: None,
            atmos: crate::atmos_preview::Run::default(),
            atmos_bands: Vec::new(),
            compact_options: false,
        }
    }

    /// ATM-5: fold the view options by default (and keep their open / closed state apart from the other tabs').
    pub fn set_compact_options(&mut self, on: bool) {
        self.compact_options = on;
    }

    /// For the screenshot hook: `MC_STUDIO_3D="n=16;mode=caves;cam=iso;yaw=40;pitch=-35;dist=300;ycut=90;xcut=128;zcut=128;overlay=1;at=0,0"`.
    pub fn start_from_env(&mut self) {
        let Some(v) = std::env::var("MC_STUDIO_3D").ok().filter(|v| !v.is_empty()) else { return };
        self.apply_spec(&v);
    }

    /// The builder's forced biome (WG-F3); changing it remakes the area through the debounce like any other edit.
    pub fn set_force(&mut self, f: Option<Force>) {
        self.force = f;
    }

    /// ST-4: show the custom structures placed at the middle of the area (changing them remakes the decoration stage through the debounce).
    pub fn set_custom(&mut self, c: Option<CustomSpec>) {
        self.custom = c;
    }

    /// The custom structures of the request: the set with the test bed at the middle chunk of the area.
    fn custom_for_request(&self) -> Option<Arc<mc_core::structure::custom::CustomStructures>> {
        use mc_core::structure::custom::TestBed;
        let spec = self.custom.as_ref()?;
        let (bx, bz) = self.bed_centre();
        let at = (bx >> 4, bz >> 4);
        let bed = if spec.village {
            TestBed { village_chunk: Some(at), force_piece: spec.key.clone(), standalone_at: None }
        } else {
            TestBed { village_chunk: None, force_piece: None, standalone_at: spec.key.clone().map(|k| (k, at)) }
        };
        Some(Arc::new(spec.set.with_test_bed(bed)))
    }

    /// The area side (chunks), the slider's largest value, and the point the area is centred on (blocks).
    pub fn set_area(&mut self, n: i32, n_min: i32, n_max: i32) {
        self.n_min = n_min.clamp(MIN_N, MAX_N);
        self.n_max = n_max.clamp(self.n_min, MAX_N);
        self.n = n.clamp(self.n_min, self.n_max);
    }

    /// The shared 3D look (the "3D look" menu of the main view): every view of the Studio draws with it, so one switch (the far terrain
    /// included) applies in every tab. The cave x-ray stays each view's own (its toolbar checkbox).
    pub fn set_shared_look(&mut self, shared: &ViewLook) {
        let xray = self.look.xray;
        self.look = ViewLook { xray, ..*shared };
    }

    /// How close the isometric camera frames an area (the builder's small areas fill the picture at 0.7).
    pub fn set_iso_scale(&mut self, k: f32) {
        self.iso_scale = k;
    }

    pub fn n(&self) -> i32 {
        self.n
    }

    /// Frames the area again for another camera (the builder starts isometric).
    pub fn set_camera(&mut self, mode: CamMode) {
        self.reframe(mode);
    }

    /// The middle of the area in blocks: where the forced disc is centred (the middle chunk's centre).
    pub fn bed_centre(&self) -> (i32, i32) {
        let (cx0, cz0) = self.area_origin();
        ((cx0 + self.n / 2) * 16 + 8, (cz0 + self.n / 2) * 16 + 8)
    }

    /// The config the generator gets: the document's, with the forced disc when the view is a test bed.
    fn forced_gen(&self, gen: &GenConfig) -> GenConfig {
        let mut g = gen.clone();
        if let Some(f) = self.force {
            let (x, z) = self.bed_centre();
            g.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: f.biome, cx: x, cz: z, radius: f.radius });
        }
        g
    }

    /// ST-REGEN: the passes the preview runs; a change regenerates it (the next `feed` sees the new token).
    pub fn set_detail(&mut self, d: Detail) {
        self.detail = d;
    }

    pub fn apply_spec(&mut self, spec: &str) {
        let mut cam_mode = None;
        let (mut yaw, mut pitch, mut dist) = (None, None, None);
        let mut target_y: Option<f32> = None;
        for kv in spec.split(';') {
            let Some((k, val)) = kv.split_once('=') else { continue };
            let (k, val) = (k.trim(), val.trim());
            let f = || val.parse::<f32>().ok();
            match k {
                "n" => self.n = val.parse().unwrap_or(16).clamp(MIN_N, MAX_N),
                "mode" => {
                    self.mode = match val {
                        "caves" => Mode::Caves,
                        "ores" => Mode::Ores,
                        _ => Mode::Surface,
                    }
                }
                "cam" => {
                    cam_mode = Some(match val {
                        "iso" => CamMode::Iso,
                        "fly" => CamMode::Fly,
                        _ => CamMode::Orbit,
                    })
                }
                "yaw" => yaw = f(),
                "pitch" => pitch = f(),
                "dist" => dist = f(),
                "ty" => target_y = f(),
                "ycut" => self.ycut_world = val.parse().ok(),
                "deep" => self.deep = val == "1",
                "xcut" => self.x_slice = Slice { on: true, pos: val.parse().unwrap_or(128), keep_low: true },
                "zcut" => self.z_slice = Slice { on: true, pos: val.parse().unwrap_or(128), keep_low: true },
                "overlay" => self.overlay = val == "1",
                "ore" => self.ore_focus = val.parse().ok(),
                "blend" => self.blend_want = val == "1",
                "seam" => self.seam = val != "0",
                "at" => {
                    let p: Vec<i32> = val.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if p.len() == 2 {
                        self.centre = (p[0], p[1]);
                        self.last_pick = Some((p[0], p[1]));
                    }
                }
                other => self.look.apply_kv(other, val),
            }
        }
        if let Some(y) = self.ycut_world.take() {
            self.y_cut = (y + self.bias()).clamp(0, 511 + self.bias());
        }
        self.started = true;
        self.reframe(cam_mode.unwrap_or(self.cam.mode));
        // (a spec that sets the camera itself keeps it)
        if yaw.is_some() || pitch.is_some() || dist.is_some() || target_y.is_some() {
            self.cam_fit = false;
        }
        if let Some(y) = yaw {
            self.cam.yaw = y.to_radians();
        }
        if let Some(p) = pitch {
            self.cam.pitch = p.to_radians();
        }
        if let Some(d) = dist {
            self.cam.dist = d;
        }
        if let Some(t) = target_y {
            // (the world y the orbit camera looks at)
            self.cam.target[1] = t + self.bias() as f32;
        }
    }

    /// Shows or hides the deep layer. The rows shift by 128, so a cut keeps its world height.
    pub fn deep(&self) -> bool {
        self.deep
    }

    pub fn set_deep(&mut self, on: bool) {
        if self.deep == on {
            return;
        }
        let old = self.bias();
        self.deep = on;
        if self.y_cut != i32::MAX {
            self.y_cut = (self.y_cut - old + self.bias()).max(0);
        }
        self.applied.clear();
        self.reframe(self.cam.mode);
    }

    /// Rows under world y 0 in the chunks of the view: 128 with the deep layer shown, else 0.
    /// ST-ONBOARD: a tool takes the clicks (the cursor is a crosshair, the camera still turns on drags).
    pub fn set_tool_pick(&mut self, on: bool) {
        self.tool_pick = on;
        if !on {
            self.tool_hit = None;
        }
    }

    /// The world block `(x, y, z)` a tool was clicked at since the last call.
    pub fn take_tool_hit(&mut self) -> Option<(i32, i32, i32)> {
        self.tool_hit.take()
    }

    /// The markers of the tools (drawn over the picture where their block is on screen).
    pub fn set_tool_marks(&mut self, marks: Vec<crate::tools::Mark>) {
        self.tool_marks = marks;
    }

    fn bias(&self) -> i32 {
        if self.deep {
            crate::voxel::DEEP_ROWS as i32
        } else {
            0
        }
    }

    fn region_width(&self) -> f32 {
        (self.n * 16) as f32
    }

    fn reframe(&mut self, mode: CamMode) {
        self.cam = Camera::framing(mode, self.region_width());
        self.cam.iso_half *= self.iso_scale;
        self.cam.lift(self.cam_top);
        self.cam.drop_for_deep(self.bias());
        self.cam_framed_for = self.n;
        self.cam_fit = true;
    }

    /// The screenshot hook waits for this: everything made, meshed and uploaded.
    pub fn settled(&self) -> bool {
        self.started
            && !self.gen.running
            && !self.blend.running
            && self.mesher.as_ref().is_some_and(|m| !m.busy)
            && self.data_rev == self.meshed_rev
            && self.renderer.pending() == 0
            && self.region.loaded() as i32 == self.n * self.n
    }

    /// A page asks for a view mode (the caves x-ray on the cave page, the ore view on the ore page).
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// ST-1 shortcut `C`: the next camera mode (orbit, fly, isometric).
    pub fn next_camera(&mut self) {
        let next = match self.cam.mode {
            CamMode::Orbit => CamMode::Fly,
            CamMode::Fly => CamMode::Iso,
            CamMode::Iso => CamMode::Orbit,
        };
        self.cam.set_mode(next);
    }

    /// ST-1 shortcut `R`: frame the whole area again.
    pub fn reset_camera(&mut self) {
        self.reframe(self.cam.mode);
    }

    /// The preview statistics for the app's status bar (ST-1: they no longer sit under the viewport).
    pub fn stats_text(&self) -> String {
        let (drawn, tris) = {
            let g = self.renderer.stats();
            (g.drawn, g.triangles)
        };
        let mut s = format!("{n}x{n} chunks, {} faces, {drawn} draw calls, {}k triangles", self.status_faces, tris / 1000, n = self.n);
        if let Some(e) = &self.far_error {
            s += &format!(" | far field failed: {e}");
        }
        if let Some(r) = self.gen.raw_ms {
            s += &format!(" | terrain+caves {r} ms");
        }
        if let Some(f) = self.gen.full_ms {
            s += &format!(", decorated {f} ms");
        }
        if let Some(m) = self.mesh_ms {
            s += &format!(", mesh {m} ms");
        }
        if let Some(t) = self.first_view {
            s += &format!(", first view {} ms", t.as_millis());
        }
        s
    }

    /// What is being remade, for the "regenerating" line: (text, done, total). `None` when the view is up to date.
    pub fn progress(&self) -> Option<(String, usize, usize)> {
        if self.blend_on && self.blend.running {
            return Some((format!("Blend preview: {}", self.blend.stage.to_lowercase()), self.blend.seen, self.blend.total));
        }
        if let Some(p) = self.gen.progress() {
            return Some((format!("Remaking {}: {}", p.what, p.stage), p.done, p.total));
        }
        if self.mesher.as_ref().is_some_and(|m| m.busy) || self.data_rev != self.meshed_rev || self.renderer.pending() > 0 {
            return Some(("Drawing".to_string(), 0, 0));
        }
        None
    }

    pub fn region_chunks(&self) -> i32 {
        self.n
    }

    fn ensure_assets(&mut self) {
        if self.assets.is_some() {
            return;
        }
        let jar = atlas3d::find_jar();
        self.load_assets(jar);
    }

    fn load_assets(&mut self, jar: Option<PathBuf>) {
        let a = Arc::new(atlas3d::load(jar.as_deref()));
        let table = Arc::new(Table::new(&a.names));
        let cm = Arc::new(Colormaps { grass: a.colormaps.grass.clone(), foliage: a.colormaps.foliage.clone() });
        self.renderer.set_atlas(Arc::new(a.rgba.clone()));
        self.mesher = Some(Mesher::new(self.threads, table.clone(), cm.clone()));
        self.table = Some(table);
        self.colormaps = Some(cm);
        self.assets = Some(a);
        self.sent_opts = None;
        self.data_rev += 1;
    }

    fn chunk_centre(&self) -> (i32, i32) {
        (self.centre.0.div_euclid(16), self.centre.1.div_euclid(16))
    }

    fn area_origin(&self) -> (i32, i32) {
        let (ccx, ccz) = self.chunk_centre();
        (ccx - self.n / 2, ccz - self.n / 2)
    }

    /// Makes `region` match the wanted area, keeping the chunks that are still inside it.
    fn sync_region(&mut self) {
        let (cx0, cz0) = self.area_origin();
        if self.region_set && self.region.cx0 == cx0 && self.region.cz0 == cz0 && self.region.n == self.n {
            return;
        }
        let old = std::mem::replace(&mut self.region, Region::new(cx0, cz0, self.n));
        if self.region_set {
            self.cam.translate([((old.cx0 - cx0) * 16) as f32, 0.0, ((old.cz0 - cz0) * 16) as f32]);
        }
        self.region_set = true;
        let mut keep = HashMap::new();
        for c in old.chunks.into_iter().flatten() {
            if self.region.slot(c.cx, c.cz).is_some() {
                if let Some(e) = self.entries.get(&(c.cx, c.cz)) {
                    keep.insert((c.cx, c.cz), *e);
                }
                self.region.set(c);
            }
        }
        self.entries = keep;
        self.renderer.queue(Upload::Keep(cx0, cz0, cx0 + self.n - 1, cz0 + self.n - 1));
        self.data_rev += 1;
        if self.cam_framed_for != self.n {
            self.reframe(self.cam.mode);
        }
    }

    fn gen_arc(&mut self, hash: &str, gen: &GenConfig) -> Arc<GenConfig> {
        let key = match self.force {
            Some(f) => format!("{hash}|{f:?}|{:?}", self.bed_centre()),
            None => hash.to_string(),
        };
        match &self.gen_arc {
            Some((h, a)) if *h == key => a.clone(),
            _ => {
                let a = Arc::new(self.forced_gen(gen));
                self.gen_arc = Some((key, a.clone()));
                a
            }
        }
    }

    fn feed(&mut self, input: &Input, now: f64, ctx: &egui::Context) {
        self.note_invalid = !input.valid;
        if self.band_pal.0 != input.hash {
            let (t, key) = crate::voxel::band_colors(input.gen);
            self.band_pal = (input.hash.to_string(), t, key);
            self.band_tint = crate::voxel::band_tints(input.gen);
        }
        if !input.valid && self.started {
            return;
        }
        let (cx0, cz0) = self.area_origin();
        let mut token = format!("{}|{}|{}|{}|{}|{}|{:?}|{}", input.hash, input.seed, cx0, cz0, self.n, self.deep, self.force, self.detail.0);
        if let Some(c) = &self.custom {
            token.push_str(&format!("|{}|{:?}|{}", c.set.fingerprint(), c.key, c.village));
        }
        if self.blend_on {
            token = format!("blend|{token}|{:?}", self.real);
        }
        if token == self.applied {
            self.pending = None;
            return;
        }
        let first = self.applied.is_empty();
        match &self.pending {
            Some((t, _)) if *t == token => {}
            _ => self.pending = Some((token.clone(), now)),
        }
        let since = self.pending.as_ref().map(|p| p.1).unwrap_or(now);
        // (a dragged handle changes the document every frame: the debounce would never fire, so it regenerates on a clock instead)
        let throttled = self.drag_active && now - self.last_fire >= DRAG_EVERY;
        if first || now - since >= DEBOUNCE || throttled {
            self.last_fire = now;
            if let (true, Some(world)) = (self.blend_on, self.real.clone()) {
                let cfg = match &self.blend_cfg {
                    Some((h, c)) if h == input.hash => c.clone(),
                    _ => {
                        let c = Arc::new(input.cfg.clone());
                        self.blend_cfg = Some((input.hash.to_string(), c.clone()));
                        c
                    }
                };
                self.blend_gen_no += 1;
                self.blend.update(&BlendRequest { world, cfg, cx0, cz0, n: self.n.min(MAX_FULL) });
            } else {
                let gen = self.gen_arc(input.hash, input.gen);
                let top = crate::gen3d::preview_top(&gen);
                if top != self.cam_top {
                    // a config of another height: frame the area again for it
                    self.cam_top = top;
                    self.reframe(self.cam.mode);
                }
                let (ox, oz) = (cx0 as f64 * 16.0, cz0 as f64 * 16.0);
                let focus = Some(((self.cam.target[0] as f64 + ox) / 16.0 - 0.5, (self.cam.target[2] as f64 + oz) / 16.0 - 0.5));
                let req = Request { seed: input.seed, gen, cx0, cz0, n: self.n, deep: self.deep, custom: self.custom_for_request(), detail: self.detail, focus };
                let _change: Change3d = self.gen.update(&req);
            }
            self.request_started = Some(Instant::now());
            self.first_view = None;
            self.applied = token;
            self.pending = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    /// Switches the blend preview on or off. Both generators start from nothing: what is on screen belongs to the other one.
    fn set_blend(&mut self, on: bool) {
        if self.blend_on == on {
            return;
        }
        self.blend_on = on;
        self.gen = Gen3d::new(self.gen_threads);
        self.blend.cancel();
        self.blend_note = None;
        if on && self.n > MAX_FULL {
            self.n = MAX_FULL;
            self.reframe(self.cam.mode);
        }
        self.region = Region::new(self.region.cx0, self.region.cz0, self.region.n);
        self.entries.clear();
        self.renderer.queue(Upload::Keep(1, 1, 0, 0));
        self.data_rev += 1;
        self.applied.clear();
        self.pending = None;
    }

    fn drain_blend(&mut self) {
        for m in self.blend.poll() {
            if let BMsg::Chunk { data, .. } = m {
                if self.region.slot(data.cx, data.cz).is_none() {
                    continue;
                }
                self.entries.insert((data.cx, data.cz), (Kind::Full, self.blend_gen_no));
                self.region.set(data);
                self.data_rev += 1;
            }
        }
    }

    fn drain_gen(&mut self) {
        if self.blend_on {
            // (a plain job of before the switch may still be sending)
            let _ = self.gen.poll();
            return;
        }
        for m in self.gen.poll() {
            if let Msg3::Chunk { raw_gen, data, .. } = m {
                if self.region.slot(data.cx, data.cz).is_none() {
                    continue;
                }
                let key = (data.cx, data.cz);
                if !accept(self.entries.get(&key).copied(), data.kind, raw_gen) {
                    continue;
                }
                self.entries.insert(key, (data.kind, raw_gen));
                self.region.set(data);
                self.data_rev += 1;
            }
        }
    }

    fn mesh_options(&self) -> MeshOptions {
        let (ox, oz) = (self.region.cx0 * 16, self.region.cz0 * 16);
        let cut = |s: Slice, o: i32| if s.on { Some((o + s.pos, s.keep_low)) } else { None };
        MeshOptions { mode: self.mode, y_max: self.y_cut, x_cut: cut(self.x_slice, ox), z_cut: cut(self.z_slice, oz), biome_overlay: self.overlay, ao: self.ao, ore_focus: if self.mode == Mode::Ores { self.ore_focus } else { None }, seam: self.blend_on && self.seam, bands: self.band_pal.2, volume: self.look.xray }
    }

    fn schedule_mesh(&mut self, ctx: &egui::Context) {
        let opts = self.mesh_options();
        let pal = self.band_pal.1.clone();
        let tint = self.band_tint.clone();
        let Some(mesher) = self.mesher.as_mut() else { return };
        mesher.set_band_colors(pal);
        mesher.set_band_tints(tint);
        let opts_changed = self.sent_opts != Some(opts);
        let data_changed = self.data_rev != self.meshed_rev;
        if !(opts_changed || data_changed) {
            return;
        }
        if self.region.loaded() == 0 {
            // nothing to show yet
            self.meshed_rev = self.data_rev;
            self.sent_opts = Some(opts);
            return;
        }
        // streaming chunks are meshed at most every REMESH_EVERY; the moment the whole area is there, at once
        let complete = self.region.loaded() as i32 == self.n * self.n;
        if opts_changed || (!mesher.busy && (complete || self.last_mesh.elapsed() >= REMESH_EVERY)) {
            if opts.volume {
                // (the x-ray's volume covers the whole area; the host ignores the order when it is the frame it already has)
                self.renderer.setup_volume(self.region.cx0, self.region.cz0, self.region.n, (self.region.height() / 16).max(1) as u32);
            }
            mesher.request(self.region.clone(), opts);
            self.sent_opts = Some(opts);
            self.meshed_rev = self.data_rev;
            self.meshed_loaded = self.region.loaded();
            self.last_mesh = Instant::now();
        } else {
            ctx.request_repaint_after(REMESH_EVERY);
        }
    }

    fn drain_mesh(&mut self) {
        let Some(mesher) = self.mesher.as_mut() else { return };
        for m in mesher.poll() {
            match m {
                MeshMsg::Chunk { mut mesh, .. } => {
                    if let Some(bricks) = mesh.volume.take() {
                        self.renderer.volume_chunk(mesh.cx, mesh.cz, bricks);
                    }
                    self.renderer.queue(Upload::Chunk { cx: mesh.cx, cz: mesh.cz, opaque: mesh.opaque, trans: mesh.trans, y_range: mesh.y_range });
                }
                MeshMsg::Done { ms, faces, .. } => {
                    self.mesh_ms = Some(ms);
                    self.status_faces = faces;
                    // E6: the whole area is meshed: frame its real bounding box (once, if the user has not touched the camera)
                    if self.cam_fit && self.meshed_loaded as i32 == self.n * self.n {
                        if let Some((y0, y1)) = self.renderer.y_range() {
                            self.cam.fit_box(y0, y1, self.iso_scale);
                            self.cam_fit = false;
                        }
                    }
                    if self.first_view.is_none() && self.meshed_loaded as i32 == self.n * self.n {
                        self.first_view = self.request_started.map(|t| t.elapsed());
                    }
                }
            }
        }
    }

    /// `pick`: the region export box of the Structures page, while its form is open: the 3D view draws it and lets the person set its corners.
    pub fn show(&mut self, ui: &mut egui::Ui, input: &Input, pick: Option<&mut RegionPick>) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.ensure_assets();
        self.seed = input.seed;
        self.ore_focus = input.ore_focus;
        // the start point: the picked block, else the map's centre
        if !self.started {
            self.started = true;
            if self.last_pick.is_none() {
                self.centre = input.pick.unwrap_or(input.map_centre);
                self.last_pick = input.pick;
            }
        }
        if input.pick != self.last_pick {
            self.last_pick = input.pick;
            if let Some(p) = input.pick {
                self.centre = p;
                self.sync_region();
                self.reframe(self.cam.mode);
            }
        }
        if self.real != input.real {
            self.real = input.real.clone();
            if self.real.is_none() {
                self.set_blend(false);
            }
        }
        if self.blend_want && self.real.is_some() {
            self.blend_want = false;
            self.set_blend(true);
        }
        self.sync_region();
        self.feed(input, now, &ctx);
        self.drain_gen();
        self.drain_blend();
        self.schedule_mesh(&ctx);
        self.drain_mesh();

        let mut options = egui::CollapsingHeader::new("View options").default_open(!self.compact_options);
        if self.compact_options {
            options = options.id_salt("view-options-compact");
        }
        options.show(ui, |ui| self.controls(ui));
        self.gz_focus = input.gizmo.as_ref().map_or(gizmo::Focus::None, |g| g.focus);
        self.feed_far(input, &ctx, (self.region.cx0 * 16, self.region.cz0 * 16));
        self.viewport(ui, &ctx, pick, input.gizmo.as_ref());
        self.status(ui);
        let busy = self.gen.running || self.blend.running || self.mesher.as_ref().is_some_and(|m| m.busy) || self.data_rev != self.meshed_rev || self.renderer.pending() > 0;
        if busy {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        if self.force.is_none() {
            self.blend_controls(ui);
        }
        ui.horizontal_wrapped(|ui| {
            if self.force.is_none() {
                ui.label(RichText::new(format!("Seed {}", self.seed)).weak());
            }
            ui.label("Area");
            let mut n = self.n;
            if ui.add(egui::Slider::new(&mut n, self.n_min..=if self.blend_on { MAX_FULL } else { self.n_max }).suffix(" chunks")).on_hover_text("Chunks per side. Beyond 32 the outer ring is terrain only (no decoration).").changed() {
                self.n = n;
            }
            ui.label("X");
            let mut x = self.centre.0;
            if ui.add(egui::DragValue::new(&mut x).speed(8.0)).changed() {
                self.centre.0 = x;
                self.reframe(self.cam.mode);
            }
            ui.label("Z");
            let mut z = self.centre.1;
            if ui.add(egui::DragValue::new(&mut z).speed(8.0)).changed() {
                self.centre.1 = z;
                self.reframe(self.cam.mode);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("View");
            ui.selectable_value(&mut self.mode, Mode::Surface, "Surface").on_hover_text("The world as seen from outside");
            ui.selectable_value(&mut self.mode, Mode::Caves, "Caves x-ray").on_hover_text("Only the air pockets under the surface and the walls around them");
            ui.selectable_value(&mut self.mode, Mode::Ores, "Ores").on_hover_text("Ores glow and show through; the rest of the world is dimmed");
            if self.mode == Mode::Ores {
                for (id, name) in crate::look::ORES {
                    let c = crate::look::ore_color(id);
                    ui.label(RichText::new(name).small().color(Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)));
                }
                if let Some(b) = self.ore_focus {
                    let c = crate::look::ore_color(b);
                    ui.label(RichText::new(format!("| glowing: {}", crate::schema::block_name(b as i64))).strong().color(Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)));
                }
            }
            ui.checkbox(&mut self.overlay, "Biome colours").on_hover_text("Paint every face with its biome's colour from the 2D map; a vertical band (Vertical biomes page) paints its cells with the band biome's colour at their own height");
            ui.checkbox(&mut self.ao, "Shadows").on_hover_text("Ambient occlusion in the corners");
            ui.checkbox(&mut self.look.xray, "Volume x-ray").on_hover_text("See through the terrain: cave air, water, lava and ores are drawn as volumes inside a ghost of the ground");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Camera");
            let mut mode = self.cam.mode;
            ui.selectable_value(&mut mode, CamMode::Orbit, "Orbit").on_hover_text("Drag to turn, right-drag to move, wheel to zoom");
            ui.selectable_value(&mut mode, CamMode::Fly, "Fly").on_hover_text("Drag to look, W A S D to move, Q / E down / up, Shift fast, wheel to dolly");
            ui.selectable_value(&mut mode, CamMode::Iso, "Isometric").on_hover_text("Fixed 45 / 30 degree orthographic view, drag to move, wheel to zoom");
            if mode != self.cam.mode {
                self.cam.set_mode(mode);
            }
            if self.cam.mode == CamMode::Iso {
                if ui.small_button("Turn left").clicked() {
                    self.cam.rotate_iso(-1);
                }
                if ui.small_button("Turn right").clicked() {
                    self.cam.rotate_iso(1);
                }
            }
            if ui.small_button("Reset").on_hover_text("Frame the whole area again").clicked() {
                self.reframe(self.cam.mode);
            }
            if self.gz_focus != gizmo::Focus::None {
                ui.checkbox(&mut self.handles_on, "Handles").on_hover_text(gizmo::legend(self.gz_focus, self.gz_count));
            }
        });
        let w = self.n * 16;
        ui.horizontal_wrapped(|ui| {
            let mut deep = self.deep;
            if ui.checkbox(&mut deep, "Deep layer").on_hover_text("Show the layer below the bedrock (y -128 to -1) under the world; lower \"Cut above y\" below 0 to look into it").changed() {
                self.set_deep(deep);
            }
            ui.label("Cut above y");
            // (the slider reaches the top of the tallest chunk: 127 for a vanilla-height config, up to 511 for a tall one; "off" = no cut.
            // With the deep layer the rows start at y -128: the slider shows the world y)
            let top = (self.region.height() as i32 - 1).max(0);
            let bias = self.bias();
            let mut cut = self.y_cut.min(top);
            if ui.add(egui::Slider::new(&mut cut, 0..=top).custom_formatter(move |v, _| format!("{}", v as i32 - bias)).custom_parser(move |s| s.trim().parse::<i32>().ok().map(|v| (v + bias) as f64))).on_hover_text("Remove everything above this height to look inside").changed() {
                self.y_cut = cut;
            }
            if ui.small_button("off").clicked() {
                self.y_cut = i32::MAX;
            }
            for (label, s) in [("Slice X", &mut self.x_slice), ("Slice Z", &mut self.z_slice)] {
                ui.checkbox(&mut s.on, label).on_hover_text("Cut the area with a vertical plane");
                if s.on {
                    s.pos = s.pos.clamp(0, w - 1);
                    ui.add(egui::Slider::new(&mut s.pos, 0..=w - 1).show_value(false)).on_hover_text("Where the plane cuts, in blocks from the area's corner");
                    ui.checkbox(&mut s.keep_low, "low side").on_hover_text("Keep the side with the smaller coordinate");
                }
            }
        });
    }

    /// The look switches of `ViewLook` (ST-2), as the View menu shows them (ST-1: they left the 3D toolbar).
    pub fn look_menu(&mut self, ui: &mut egui::Ui) {
        let l = &mut self.look;
        egui::ComboBox::from_id_salt("look_aa")
            .selected_text(match l.aa {
                Aa::Off => "No anti-aliasing",
                Aa::Fxaa => "FXAA",
                Aa::Taa => "TAA",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut l.aa, Aa::Off, "No anti-aliasing");
                ui.selectable_value(&mut l.aa, Aa::Fxaa, "FXAA").on_hover_text("One cheap pass over the picture");
                ui.selectable_value(&mut l.aa, Aa::Taa, "TAA").on_hover_text("Smoother when the camera is still, a few frames to settle");
            });
        ui.checkbox(&mut l.mips, "Smooth textures").on_hover_text("Mip maps and anisotropic filtering: no shimmer on far terrain");
        ui.checkbox(&mut l.fog, "Haze").on_hover_text("Distance haze toward the sky colour");
        ui.checkbox(&mut l.sky, "Sky").on_hover_text("A gradient sky instead of a flat colour");
        ui.checkbox(&mut l.sun, "Sun tint").on_hover_text("Warm light on sunny faces, cool on shaded ones");
        ui.checkbox(&mut l.grade, "Colour grade").on_hover_text("Mild contrast, saturation and vignette");
        let mut outline = l.outline != Outline::Off;
        if ui.checkbox(&mut outline, "Outline").on_hover_text("Dark lines along the edges of shapes (isometric view)").changed() {
            l.outline = if outline { Outline::Iso } else { Outline::Off };
        }
        ui.checkbox(&mut l.ore_ghost, "Ghost ore view").on_hover_text("The ore view draws the dimmed world as one clear layer with the ores on top");
        ui.checkbox(&mut l.xray, "Cave volume x-ray").on_hover_text("See through the terrain: cave air, water, lava and ores are drawn as volumes inside a ghost of the ground");
        ui.checkbox(&mut l.far_lod, "Far terrain (LOD)");
        let far_on = l.far_lod;
        ui.add_enabled_ui(far_on, |ui| {
            // (the distance is for the switch on: off, the far field is not built at all)
            egui::ComboBox::from_id_salt("look_far")
                .selected_text(match l.far {
                    0 => "No far view",
                    1 => "Far view 0.5 km",
                    2 => "Far view 1 km",
                    _ => "Far view 2 km",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut l.far, 0, "No far view");
                    ui.selectable_value(&mut l.far, 1, "0.5 km").on_hover_text("The land beyond the area as a heightfield, made by the game's own generator");
                    ui.selectable_value(&mut l.far, 2, "1 km");
                    ui.selectable_value(&mut l.far, 3, "2 km").on_hover_text("Takes a few seconds of generation on all cores");
                });
        });
    }

    /// The blend preview's row: the switch, the seam highlight, the jump to the edge of the explored land.
    fn blend_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut on = self.blend_on;
            let can = self.real.is_some();
            let tip = if can {
                "Show the draft's chunks next to the real, saved chunks of this world: the saved chunks as they are, the missing ones generated with the draft blended against them, exactly as the server does after Publish and activate"
            } else {
                "Open a world folder or connect to a server first: the preview blends against its saved chunks"
            };
            if ui.add_enabled(can, egui::Checkbox::new(&mut on, "Blend preview")).on_hover_text(tip).on_disabled_hover_text(tip).changed() {
                self.set_blend(on);
            }
            if self.blend_on {
                ui.checkbox(&mut self.seam, "Seam highlight").on_hover_text("Chunks the draft made inside the blend zone are tinted orange; a magenta line marks where the saved chunks end");
                if ui.small_button("Go to the edge of the explored land").on_hover_text("Move the area to the nearest place where the saved chunks end").clicked() {
                    self.blend_note = match self.edge_of_saved() {
                        Some((x, z)) => {
                            self.centre = (x, z);
                            self.sync_region();
                            self.reframe(self.cam.mode);
                            None
                        }
                        None => Some("No saved chunks were found (the server's world folder is not on this PC, or the world is empty).".to_string()),
                    };
                }
            }
        });
    }

    /// The block position on the nearest border between saved and unsaved chunks (from the region file headers).
    fn edge_of_saved(&self) -> Option<(i32, i32)> {
        let dir = match self.real.as_ref()? {
            RealWorld::Folder { dir, .. } => dir.clone(),
            RealWorld::Live { picked, level, .. } => blend_preview::live_world_dir(picked, level)?,
        };
        let (ccx, ccz) = self.chunk_centre();
        blend_preview::nearest_edge(&dir, ccx, ccz)
    }

    /// The edits the handles made since the last call (the app applies them to the document like the panels' own).
    pub fn take_ops(&mut self) -> Vec<crate::ui_pages::Op> {
        std::mem::take(&mut self.gz_ops)
    }

    /// The top surface block of the render-space column (x, z): the ground a handle stands on (leaves, logs, water and plants do not count).
    fn column_top(&self, x: i32, z: i32) -> Option<i32> {
        const SOFT: [u8; 13] = [0, 8, 9, 17, 18, 31, 32, 37, 38, 39, 40, 78, 106];
        (0..self.region.height() as i32).rev().find(|&y| !SOFT.contains(&self.region.id_rel(x, y, z)))
    }

    /// Where the handles stand: the middle of the area (the forced disc of the test bed is centred there).
    fn gizmo_env(&self, doc: &serde_json::Value) -> gizmo::Env {
        let geti = |p: &str, d: i64| crate::model::get(doc, p).and_then(serde_json::Value::as_i64).unwrap_or(d) as i32;
        let (sea, top) = (geti("terrain.sea_level", 63), geti("terrain.max_height", 128));
        let (bx, bz) = self.bed_centre();
        let (rx, rz) = (bx - self.region.cx0 * 16, bz - self.region.cz0 * 16);
        let ground = self.column_top(rx, rz).map_or((sea + 2 + self.bias()) as f32, |y| y as f32 + 1.0);
        let disc = self.force.filter(|f| f.radius < crate::builder::EVERYWHERE).map(|f| f.radius as f32);
        gizmo::Env { centre: [rx as f32, ground, rz as f32], half: self.n as f32 * 8.0, bias: self.bias(), disc, sea, top }
    }

    /// ATM-5: the fly camera on the ground at the middle of the area (where the test bed's forced disc is), looking east. False while the ground is
    /// not generated yet.
    pub fn atmos_stand(&mut self) -> bool {
        let (bx, bz) = self.bed_centre();
        let (rx, rz) = (bx - self.region.cx0 * 16, bz - self.region.cz0 * 16);
        let Some(top) = self.column_top(rx, rz) else { return false };
        self.cam.set_mode(CamMode::Fly);
        self.cam.eye = [rx as f32 + 0.5, top as f32 + 2.62, rz as f32 + 0.5];
        self.cam.yaw = 90f32.to_radians();
        self.cam.pitch = (-4f32).to_radians();
        self.cam_fit = false;
        true
    }

    /// ATM-5: the fly camera `before` blocks before the first column east of the middle whose biome is not `inside`, looking east across it. False when
    /// there is no such border in the area (or the ground is not generated yet).
    pub fn atmos_border(&mut self, inside: i32, before: i32) -> bool {
        let (bx, bz) = self.bed_centre();
        let (rx, rz) = (bx - self.region.cx0 * 16, bz - self.region.cz0 * 16);
        let width = self.region.width();
        let biome_at = |x: i32| self.region.chunk(self.region.cx0 + (x >> 4), self.region.cz0 + (rz >> 4)).map(|c| i32::from(c.biomes[(((rz & 15) << 4) | (x & 15)) as usize]));
        let Some(border) = (rx..width).find(|&x| biome_at(x).is_some_and(|b| b != inside)) else { return false };
        let x = (border - before).max(2);
        let Some(top) = self.column_top(x, rz) else { return false };
        self.cam.set_mode(CamMode::Fly);
        self.cam.eye = [x as f32 + 0.5, top as f32 + 2.62, rz as f32 + 0.5];
        self.cam.yaw = 90f32.to_radians();
        self.cam.pitch = (-4f32).to_radians();
        self.cam_fit = false;
        true
    }

    /// ATM-5: the fly camera walks `dt` seconds ahead at 6 blocks a second (level, so the eye keeps its height).
    pub fn atmos_walk(&mut self, dt: f32) {
        let y = self.cam.yaw;
        self.cam.eye[0] += y.sin() * 6.0 * dt;
        self.cam.eye[2] -= y.cos() * 6.0 * dt;
    }

    /// ATM-5: whether the camera is the fly camera (the walk only moves that one).
    pub fn is_fly(&self) -> bool {
        self.cam.mode == CamMode::Fly
    }

    fn viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, mut pick: Option<&mut RegionPick>, gz: Option<&GizmoIn>) {
        let width = ui.available_width().floor().max(160.0);
        // as tall as the window leaves room for, with two status lines under it
        let room = ctx.content_rect().bottom() - ui.cursor().min.y - 56.0;
        let height = room.clamp(240.0, width * 0.85);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
        // input
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        // the region export box: handles, clicks on surfaces and keys come before the camera reads the drag
        let (mut grabbed, mut hover) = (false, None);
        if let Some(p) = pick.as_deref_mut().filter(|p| p.open) {
            let region = &self.region;
            let solid = |x: i32, y: i32, z: i32| region.id_rel(x, y, z) != 0;
            let (w, h) = (region.width() as f32, region.height() as f32);
            let frame = region_pick::Frame { rect, mvp: self.cam.mvp(rect.width() / rect.height().max(1.0)), anchor: (region.cx0 * 16, region.cz0 * 16), bias: self.bias(), lo: [0.0; 3], hi: [w, h, w], solid: &solid };
            let out = region_pick::interact(ctx, &resp, p, &frame);
            grabbed = out.grabbed;
            hover = out.hover;
        }
        // ST-ONBOARD: a click of the probe / ruler / region tool on a surface
        if self.tool_pick && !grabbed {
            let region = &self.region;
            let solid = |x: i32, y: i32, z: i32| region.id_rel(x, y, z) != 0;
            let (w, h) = (region.width() as f32, region.height() as f32);
            let mvp = self.cam.mvp(rect.width() / rect.height().max(1.0));
            let pointer = resp.hover_pos().filter(|p| rect.contains(*p));
            if let (Some(p), Some(inv)) = (pointer, region_pick::invert(&mvp)) {
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                if resp.clicked_by(egui::PointerButton::Primary) {
                    let ndc = ((p.x - rect.min.x) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.min.y) / rect.height() * 2.0);
                    let (o, d) = region_pick::screen_ray(&inv, ndc);
                    if let Some(hit) = region_pick::raycast(o, d, [0.0; 3], [w, h, w], &solid) {
                        let (ax, az) = (region.cx0 * 16, region.cz0 * 16);
                        self.tool_hit = Some((hit.block.0 + ax, hit.block.1 - self.bias(), hit.block.2 + az));
                    }
                }
            }
        }
        // WG-T1: the handles of the document (the biome in the test bed, the picked carver); a handle that is taken keeps the camera still
        let mut handles = Vec::new();
        if let (Some(g), true) = (gz, self.handles_on) {
            let env = self.gizmo_env(g.doc);
            handles = gizmo::handles_for(g.doc, g.focus, &env);
            let cam_mvp = self.cam.mvp(rect.width() / rect.height().max(1.0));
            if grabbed {
                self.gz.drag = None;
            } else {
                let out = gizmo::interact(&resp, rect, &cam_mvp, &handles, g.doc, &mut self.gz, g.read_only);
                grabbed = out.grabbed;
                self.gz_ops.extend(out.ops);
            }
            if resp.hovered() && (self.gz.hover.is_some() || self.gz.drag.is_some()) {
                ctx.set_cursor_icon(if self.gz.drag.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
        } else {
            self.gz.drag = None;
            self.gz.hover = None;
        }
        self.gz_count = handles.len();
        self.drag_active = self.gz.drag.is_some();
        if self.drag_active {
            ctx.request_repaint();
        }
        if resp.dragged_by(egui::PointerButton::Primary) && !grabbed {
            let d = resp.drag_delta();
            self.cam.drag(d.x, d.y);
            self.cam_fit = false;
        }
        if resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.cam.pan(d.x, d.y);
            self.cam_fit = false;
        }
        if resp.hovered() {
            let scroll = crate::wheel::take(ctx);
            if scroll != 0.0 {
                self.cam.zoom(scroll);
                self.cam_fit = false;
            }
        }
        // MC_STUDIO_BENCH=1: the camera turns by itself and the view repaints every frame (frame timings, with MC_STUDIO_GPU_TIME=1)
        if self.bench {
            if std::env::var("MC_STUDIO_BENCH").is_ok_and(|v| v != "still") {
                self.cam.yaw += dt * 0.4;
            }
            ctx.request_repaint();
        }
        if self.cam.mode == CamMode::Fly && (resp.hovered() || resp.dragged()) {
            let (f, r, u, fast) = ctx.input(|i| {
                let k = |key| i.key_down(key) as i32 as f32;
                (k(egui::Key::W) - k(egui::Key::S), k(egui::Key::D) - k(egui::Key::A), k(egui::Key::E) - k(egui::Key::Q), i.modifiers.shift)
            });
            if f != 0.0 || r != 0.0 || u != 0.0 {
                self.cam.fly(dt, f, r, u, fast);
                self.cam_fit = false;
                ctx.request_repaint();
            }
        }
        // the picture
        let sky = match self.mode {
            Mode::Surface => Color32::from_rgb(138, 178, 226),
            _ => Color32::from_rgb(22, 26, 34),
        };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, sky);
        let aspect = rect.width() / rect.height().max(1.0);
        let mvp = self.cam.mvp(aspect);
        let anchor = (self.region.cx0 * 16, self.region.cz0 * 16);
        let reach = if self.mode == Mode::Surface { farfeed::reach(self.look.far_levels()) } else { 0.0 };
        let mut params = FrameParams::with_far(&self.cam, aspect, anchor, self.look, self.mode == Mode::Ores, self.mode != Mode::Surface, reach * 1.5);
        if reach > 0.0 && self.cam.mode != CamMode::Iso {
            let n = self.region.width();
            params.far = Some(render_vk::studio::FarParams { fog: (reach * 0.55, reach * 0.98), near: [anchor.0, anchor.1, anchor.0 + n, anchor.1 + n] });
        }
        // ATM-5: the previewed biome atmosphere steps with the frame; its haze replaces the Studio's
        let atmos_on = self.atmos.active();
        let mut particles = None;
        if atmos_on {
            let bias = self.bias();
            let world = crate::atmos_preview::StudioAtmosWorld { region: &self.region, bands: &self.atmos_bands };
            let at = crate::atmos_preview::sim_point(&self.cam, anchor, bias);
            self.atmos.advance(dt, &world, at);
            params.atmos_fog = self.atmos.fog_for(&self.cam, bias);
            if let (Some(f), Some(far)) = (params.atmos_fog, params.far.as_mut()) {
                far.fog = (f.start, f.end);
            }
            params.darkness = self.atmos.darkness();
            particles = self.atmos.particles(&self.cam, aspect, reach * 1.5, anchor, bias);
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        painter.add(self.renderer.callback_with(rect, params, particles));
        gizmo::draw(&painter, &mvp, rect, &handles, &self.gz);
        for m in &self.tool_marks {
            let Some(y) = m.y else { continue };
            let at = [(m.x - anchor.0) as f32 + 0.5, (y + self.bias()) as f32 + 1.5, (m.z - anchor.1) as f32 + 0.5];
            if let Some(s) = region_pick::screen_of(&mvp, rect, at) {
                let c = m.kind.colour();
                painter.circle_stroke(s, 7.0, egui::Stroke::new(4.0, Color32::from_black_alpha(170)));
                painter.circle_stroke(s, 7.0, egui::Stroke::new(2.0, c));
                painter.line_segment([s - egui::vec2(11.0, 0.0), s + egui::vec2(11.0, 0.0)], egui::Stroke::new(2.0, c));
                painter.line_segment([s - egui::vec2(0.0, 11.0), s + egui::vec2(0.0, 11.0)], egui::Stroke::new(2.0, c));
                if !m.label.is_empty() {
                    painter.text(s + egui::vec2(10.0, -14.0), egui::Align2::LEFT_BOTTOM, &m.label, egui::FontId::proportional(12.0), c);
                }
            }
        }
        if let Some(p) = pick.as_deref().filter(|p| p.open) {
            let region = &self.region;
            let solid = |x: i32, y: i32, z: i32| region.id_rel(x, y, z) != 0;
            let (w, h) = (region.width() as f32, region.height() as f32);
            let frame = region_pick::Frame { rect, mvp, anchor: (region.cx0 * 16, region.cz0 * 16), bias: self.bias(), lo: [0.0; 3], hi: [w, h, w], solid: &solid };
            region_pick::draw(&painter, p, &frame, hover);
        }
        if self.renderer.wants_repaint() {
            ctx.request_repaint();
        }
        painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, Color32::from_gray(80)), egui::StrokeKind::Inside);
        // a compass: where north and east point on screen
        let gizmo = rect.right_bottom() - egui::vec2(46.0, 46.0);
        let target = self.cam.target;
        let o = camera::project(&mvp, target);
        for (label, dir, col) in [("N", [0.0, 0.0, -1.0], Color32::from_rgb(235, 90, 80)), ("E", [1.0, 0.0, 0.0], Color32::from_rgb(230, 230, 230))] {
            let p = camera::project(&mvp, [target[0] + dir[0] * 12.0, target[1] + dir[1] * 12.0, target[2] + dir[2] * 12.0]);
            let (dx, dy) = (p[0] / p[3].abs().max(1e-4) - o[0] / o[3].abs().max(1e-4), p[1] / p[3].abs().max(1e-4) - o[1] / o[3].abs().max(1e-4));
            let v = egui::vec2(dx * rect.width() * 0.5, -dy * rect.height() * 0.5);
            let l = v.length().max(1e-3);
            let tip = gizmo + v / l * 26.0 * (l / (l + 6.0)).max(0.55);
            painter.line_segment([gizmo, tip], egui::Stroke::new(2.0, col));
            painter.text(tip + (tip - gizmo) * 0.25, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.0), col);
        }
        if let Some(e) = &self.renderer.stats().error {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, format!("3D view unavailable: {e}"), egui::FontId::proportional(13.0), Color32::from_rgb(240, 120, 100));
        }
        if self.note_invalid {
            painter.text(rect.min + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, "Config has problems: showing the last valid area", egui::FontId::proportional(12.0), Color32::from_rgb(240, 190, 80));
        }
        if let Some(f) = self.blend.failure.as_ref().filter(|_| self.blend_on) {
            painter.text(rect.min + egui::vec2(8.0, 22.0), egui::Align2::LEFT_TOP, format!("The blend preview failed: {f}"), egui::FontId::proportional(12.0), Color32::from_rgb(240, 100, 90));
        }
        if let Some(f) = &self.gen.failure {
            painter.text(rect.min + egui::vec2(8.0, 22.0), egui::Align2::LEFT_TOP, format!("The generator refused this config: {f}"), egui::FontId::proportional(12.0), Color32::from_rgb(240, 100, 90));
        }
        let loaded = self.region.loaded();
        let total = (self.n * self.n) as usize;
        if loaded < total {
            painter.text(rect.left_bottom() + egui::vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, format!("generating {loaded}/{total} chunks"), egui::FontId::proportional(12.0), Color32::WHITE);
        } else if self.gen.running || self.blend.running {
            painter.text(rect.left_bottom() + egui::vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, "decorating...", egui::FontId::proportional(12.0), Color32::WHITE);
        }
    }

    /// Keeps the far field's levels around the camera filled (or forgets them when the far view is off).
    fn feed_far(&mut self, input: &Input, ctx: &egui::Context, anchor: (i32, i32)) {
        // (a preview without the terrain shape is a flat plate: the far field of the real terrain would not belong to it)
        let want = far_want(&self.look, self.mode == Mode::Surface, self.cam.mode == CamMode::Iso, self.detail.has(Detail::TERRAIN));
        if want == 0 {
            if self.far.take().is_some() {
                self.renderer.clear_far();
            }
            return;
        }
        let bias = self.bias() as f32;
        let (eye, _, _) = self.cam.view();
        let feed = self.far.get_or_insert_with(FarFeed::new);
        let cam = [eye[0] + anchor.0 as f32, eye[2] + anchor.1 as f32];
        let renderer = &self.renderer;
        let more = feed.update(&mut |u| renderer.push_far(u), &farfeed::Want { seed: input.seed, hash: input.hash, gen: input.gen, levels: want, cam, bias });
        self.far_error = feed.error().map(str::to_string);
        if more {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// What the blend preview found: the chunk counts, the width of the band, the legend of the seam highlight.
    fn blend_status(&mut self, ui: &mut egui::Ui) {
        if let Some(st) = &self.blend.stats {
            let band = if st.blended == 0 {
                "no chunk is blended".to_string()
            } else {
                format!("blend band up to {} blocks ({} chunks)", st.band_blocks, (st.band_blocks + 15) / 16)
            };
            ui.label(format!(
                "{} saved chunks as they are, {} blended with the draft, {} new: {band}. {} saved chunks read around the area{}.",
                st.saved,
                st.blended,
                st.new,
                st.read,
                self.blend.ms.map(|m| format!(", {} ms", m.as_millis())).unwrap_or_default()
            ));
            if !st.note.is_empty() {
                ui.colored_label(Color32::from_rgb(240, 190, 80), &st.note);
            }
        }
        if let Some(n) = &self.blend_note {
            ui.colored_label(Color32::from_rgb(240, 190, 80), n);
        }
        if self.seam {
            ui.horizontal(|ui| {
                ui.label(RichText::new("orange").color(Color32::from_rgb(255, 150, 60)));
                ui.weak("blended by the draft");
                ui.label(RichText::new("magenta line").color(Color32::from_rgb(255, 40, 210)));
                ui.weak("where the saved chunks end");
            });
        }
    }

    fn status(&mut self, ui: &mut egui::Ui) {
        // (ST-1: the counts and timings moved to the status bar, see `stats_text`)
        ui.weak(format!("Around x {}, z {}", self.centre.0, self.centre.1));
        if self.blend_on {
            self.blend_status(ui);
        }
        if self.n > MAX_FULL {
            ui.weak(format!("Chunks outside the central {MAX_FULL} x {MAX_FULL} are terrain only."));
        }
        let note = self.assets.as_ref().map(|a| a.note.clone()).unwrap_or_default();
        if !note.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Textures: {note}")).small().color(Color32::from_rgb(240, 190, 80)));
                if ui.small_button("Locate client.jar...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("jar", &["jar"]).set_title("1.6.4 client.jar").pick_file() {
                        self.load_assets(Some(p));
                    }
                }
            });
        }
    }
}

/// The far field's levels this frame: 0 (no far field at all) while the far terrain switch is off, outside the surface view, in the isometric
/// camera, or without the terrain shape (a flat plate's far field would not belong to it).
fn far_want(look: &ViewLook, surface: bool, iso: bool, terrain: bool) -> u8 {
    if surface && !iso && terrain {
        look.far_levels()
    } else {
        0
    }
}

/// Whether a chunk message replaces what is held for that chunk: never from an older raw generation, never a raw chunk over a
/// decorated one of the same generation (a population-only change re-sends the cached raw chunks first).
fn accept(existing: Option<(Kind, u64)>, kind: Kind, raw_gen: u64) -> bool {
    match existing {
        None => true,
        Some((k, g)) => {
            if raw_gen < g {
                false
            } else if raw_gen > g {
                true
            } else {
                !(k == Kind::Full && kind == Kind::Raw)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::ChunkBlocks;

    #[test]
    fn a_raw_chunk_never_replaces_a_finished_one_of_the_same_generation() {
        assert!(accept(None, Kind::Raw, 1));
        assert!(!accept(Some((Kind::Full, 3)), Kind::Raw, 3));
        assert!(accept(Some((Kind::Full, 3)), Kind::Raw, 4), "a new raw generation (the terrain changed) shows its raw chunk at once");
        assert!(!accept(Some((Kind::Raw, 4)), Kind::Full, 3), "stale results are dropped");
        assert!(accept(Some((Kind::Raw, 3)), Kind::Full, 3));
        assert!(accept(Some((Kind::Far, 3)), Kind::Full, 3));
        assert!(accept(Some((Kind::Full, 3)), Kind::Full, 3), "a population change replaces the finished chunk");
    }

    #[test]
    fn the_far_terrain_switch_off_builds_and_draws_no_far_field() {
        let mut look = ViewLook::default();
        assert_eq!(far_want(&look, true, false, true), 0, "off by default");
        look.far_lod = true;
        assert_eq!(far_want(&look, true, false, true), 2, "switched on: the 1 km far field");
        assert_eq!(farfeed::reach(far_want(&look, true, false, true)), 1024.0);
        look.far_lod = false;
        assert_eq!(far_want(&look, true, false, true), 0);
        assert_eq!(farfeed::reach(look.far_levels()), 0.0, "no far plane and no fog reach");
        // zero levels queue and upload nothing
        let gen = mc_worldgen_config::WorldgenConfig::vanilla().gen;
        let mut feed = FarFeed::new();
        assert!(!feed.update(&mut |_| panic!("no upload with the switch off"), &farfeed::Want { seed: 4242, hash: "t", gen: &gen, levels: look.far_levels(), cam: [0.0, 0.0], bias: 0.0 }));
        assert_eq!(feed.pending(), 0, "no chunk queued");
        // the switch back on asks for the field again (the view makes a new feed then)
        look.far_lod = true;
        assert_eq!(far_want(&look, true, false, true), 2);
        // the other gates were already there: the iso camera and a flat plate have no far field either way
        let on = ViewLook { far_lod: true, ..ViewLook::default() };
        assert_eq!(far_want(&on, true, true, true), 0);
        assert_eq!(far_want(&on, true, false, false), 0);
    }

    #[test]
    fn the_spec_string_sets_the_view() {
        let mut v = View3d::new();
        v.apply_spec("n=8;mode=ores;cam=iso;ycut=70;xcut=40;overlay=1;at=64,-32;ore=56");
        assert_eq!((v.n, v.mode, v.cam.mode, v.y_cut), (8, Mode::Ores, CamMode::Iso, 70));
        assert!(v.x_slice.on && v.x_slice.pos == 40 && !v.z_slice.on && v.overlay);
        assert_eq!(v.centre, (64, -32));
        assert_eq!(v.area_origin(), (4 - 4, -2 - 4));
        let o = v.mesh_options();
        assert_eq!(o.y_max, 70);
        assert_eq!(o.ore_focus, Some(56), "the ore view carries the focused ore");
        v.set_mode(Mode::Surface);
        assert_eq!(v.mesh_options().ore_focus, None, "no emphasis outside the ore view");
        v.set_mode(Mode::Ores);
        assert_eq!(o.x_cut, Some((v.region.cx0 * 16 + 40, true)));
    }

    #[test]
    fn moving_the_area_keeps_the_chunks_that_are_still_inside_and_the_camera_on_the_same_spot() {
        let mut v = View3d::new();
        v.n = 4;
        v.centre = (0, 0);
        v.region = Region::new(-2, -2, 4);
        v.region_set = true;
        let c = Arc::new(ChunkBlocks { cx: 0, cz: 0, kind: Kind::Raw, ids: vec![0; crate::voxel::CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin: 0, cells: None, y0: 0 });
        v.region.set(c);
        v.entries.insert((0, 0), (Kind::Raw, 1));
        v.cam = Camera::framing(CamMode::Orbit, 64.0);
        v.cam_framed_for = 4;
        let t0 = v.cam.target;
        v.centre = (32, 0); // two chunks east
        v.sync_region();
        assert_eq!(v.region.cx0, 0);
        assert!(v.region.chunk(0, 0).is_some(), "chunk 0,0 is still inside the moved area");
        assert!(v.entries.contains_key(&(0, 0)));
        assert!((v.cam.target[0] - (t0[0] - 32.0)).abs() < 1e-4, "the camera keeps looking at the same world point");
        v.centre = (3200, 0);
        v.sync_region();
        assert_eq!(v.region.loaded(), 0);
        assert!(v.entries.is_empty());
    }

    #[test]
    fn switching_the_blend_preview_starts_from_nothing_and_needs_a_real_world() {
        let mut v = View3d::new();
        v.n = 40;
        v.region = Region::new(0, 0, 40);
        v.region_set = true;
        let c = Arc::new(ChunkBlocks { cx: 1, cz: 1, kind: Kind::Full, ids: vec![0; crate::voxel::CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin: 0, cells: None, y0: 0 });
        v.region.set(c);
        v.entries.insert((1, 1), (Kind::Full, 1));
        v.set_blend(true);
        assert!(v.blend_on);
        assert_eq!(v.n, MAX_FULL, "every chunk of a blend preview is decorated");
        assert_eq!(v.region.loaded(), 0, "what was on screen belongs to the plain preview");
        assert!(v.entries.is_empty() && v.applied.is_empty());
        assert!(v.mesh_options().seam, "the seam highlight is on by default");
        v.set_blend(false);
        assert!(!v.blend_on && !v.mesh_options().seam);
        // the screenshot hook asks for it; without a real world it stays off
        v.apply_spec("blend=1;seam=0");
        assert!(v.blend_want && !v.seam && !v.blend_on);
    }

    #[test]
    fn nothing_is_settled_before_the_first_frame() {
        let v = View3d::new();
        assert!(!v.settled());
    }
}
