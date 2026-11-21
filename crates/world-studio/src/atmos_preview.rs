//! ATM-5b: the live preview of the biome atmosphere in the Studio's 3D test bed (`docs/extensions/studio/ATM-IMPL.md` section 8).
//!
//! The preview runs the game's own simulation (`mc_content::atmos`: the particle sim, the 2-profile blend, the fog blender) over the test bed's blocks and
//! biomes, with the same 20 Hz step the client takes. [`StudioAtmosWorld`] answers the simulation's questions from the bed's [`Region`] the way
//! `mc_core::atmos_world::WorldAtmos` answers them from a client world (the tests below run both over the same blocks and compare).
//!
//! Drawing: the particles are painted over the 3D view as textured quads (egui meshes, premultiplied alpha: an additive sprite is a quad of alpha 0),
//! far to near, each tested for being hidden by a solid block on the way to the eye. The haze is the game's Simple tier ([`simple_tier`]): the renderer's
//! `AtmosFog` replaces the Studio's smoothstep haze while a profile applies. The volumetric tier (ATM-4's `atmos.wgsl`) is not built yet:
//! [`FogTier`] is the hook for it.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, Pos2, Rect};
use mc_content::atmos::blend::{target_weights, BlendState};
use mc_content::atmos::def::{SpriteRef, Tint, Weather};
use mc_content::atmos::fog::{lerp_params, simple_tier, FogBlender, FogParams};
use mc_content::atmos::sim::{shared_wind, AtmosSim, AtmosWorld, Cell, Env, Instance, Quality};
use mc_content::atmos::AtmosSet;
use mc_core::atmos_world::{cell_of_block, cold_temperature};
use render_vk::studio::AtmosFog;

use crate::camera::{self, CamMode, Camera, Mat4};
use crate::voxel::{ChunkBlocks, Region};

/// The preview's own seed: the same picture every time (the game seeds per client).
pub const SEED: u64 = 0x41_54_4D_35;
/// A tick of the simulation.
pub const TICK: f32 = 0.05;

/// Which fog the preview shows. ATM-4's analytic / volumetric tier will add a variant here; the preview draws the Simple tier only until then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FogTier {
    #[default]
    Simple,
}

/// What the page's controls say about the preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The clock, 0 to 24000 ticks (6000 = noon).
    pub time: u32,
    pub weather: Weather,
    /// A multiplier of the shared wind (0 = calm).
    pub wind: f32,
    pub quality: Quality,
    pub particles: bool,
    pub fog: bool,
    pub tier: FogTier,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { time: 6000, weather: Weather::Clear, wind: 1.0, quality: Quality::Medium, particles: true, fog: true, tier: FogTier::Simple }
    }
}

/// What the page hands the view each frame: the set (made from the page's own export) and what the controls say.
#[derive(Clone)]
pub struct Feed {
    pub set: Arc<AtmosSet>,
    /// Changes whenever the page's content does (the simulation starts again).
    pub rev: u64,
    pub settings: Settings,
}

// --------------------------------------------------------------------------------------------------------------------------- the world

/// Blocks that give light on their own (id, level): the preview has no light propagation, so a block light of 14 stands for them.
const EMITTERS: [u8; 7] = [10, 11, 50, 51, 89, 91, 124];

/// The test bed as the simulation sees it. Light is approximate: sky 15 at and above the column's height and 0 below, block light only in the
/// emitting blocks themselves (the page says so).
pub struct StudioAtmosWorld<'a> {
    pub region: &'a Region,
    /// (biome id, temperature) of the config's custom biomes (the vanilla table covers the rest).
    pub bands: &'a [(u32, f32)],
}

impl StudioAtmosWorld<'_> {
    /// The chunk of a block, its local x and z and the row of world `y` in it; `None` where the chunk is not there or the row is outside it.
    fn at(&self, x: i32, y: i32, z: i32) -> Option<(&ChunkBlocks, usize, usize, usize)> {
        let c = self.region.chunk(x >> 4, z >> 4)?;
        let row = y - c.y0;
        // (above a short column it is air up to the vanilla limit, as in the game's chunks)
        (row >= 0 && y < (c.y0 + c.height() as i32).max(256)).then_some((&**c, (x & 15) as usize, row as usize, (z & 15) as usize))
    }

    fn temperature(&self, id: u32) -> Option<f32> {
        if let Some(b) = mc_core::biome::Biome::by_id(id as i32) {
            return Some(b.temperature);
        }
        self.bands.iter().find(|b| b.0 == id).map(|b| b.1)
    }
}

impl AtmosWorld for StudioAtmosWorld<'_> {
    fn cell(&self, x: i32, y: i32, z: i32) -> Option<Cell> {
        let (c, lx, row, lz) = self.at(x, y, z)?;
        Some(cell_of_block(i32::from(c.id(lx, row, lz))))
    }

    fn biome(&self, x: i32, y: i32, z: i32) -> u32 {
        let Some(c) = self.region.chunk(x >> 4, z >> 4) else { return u32::MAX };
        // the band cell first (in world y), then the column's byte
        if let Some(id) = c.cells.as_ref().and_then(|cells| cells.get(x & 15, y, z & 15)) {
            return u32::from(id);
        }
        u32::from(c.biomes[(((z & 15) << 4) | (x & 15)) as usize])
    }

    fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        let sky = if self.height(x, z).is_none_or(|h| y >= h) { 15 } else { 0 };
        let block = self.at(x, y, z).filter(|(c, lx, row, lz)| EMITTERS.contains(&c.id(*lx, *row, *lz))).map_or(0, |_| 14);
        (sky, block)
    }

    fn height(&self, x: i32, z: i32) -> Option<i32> {
        let c = self.region.chunk(x >> 4, z >> 4)?;
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        // `populateHeightMap`: one above the highest block that stops light
        Some((0..c.height()).rev().find(|&row| mc_core::block::opacity(i32::from(c.id(lx, row, lz))) != 0).map_or(0, |row| row as i32 + c.y0 + 1))
    }

    fn cold(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.biome(x, y, z);
        id != u32::MAX && self.temperature(id).is_some_and(cold_temperature)
    }
}

/// Where the simulation's camera is: the point the orbit and isometric views look at, the eye of the fly view. World coordinates.
pub fn sim_point(cam: &Camera, anchor: (i32, i32), bias: i32) -> [f64; 3] {
    let p = if cam.mode == CamMode::Fly { cam.eye } else { cam.target };
    [f64::from(p[0]) + f64::from(anchor.0), f64::from(p[1]) - f64::from(bias), f64::from(p[2]) + f64::from(anchor.1)]
}

// ------------------------------------------------------------------------------------------------------------------------------ the run

/// The preview's simulation: what the client keeps in its `AtmosClient` (sim, blend, fog blender), stepped by the view's clock.
pub struct Run {
    set: Option<Arc<AtmosSet>>,
    rev: u64,
    pub settings: Settings,
    sim: AtmosSim,
    blend: BlendState,
    fog: FogBlender,
    prev_fog: Option<FogParams>,
    cur_fog: Option<FogParams>,
    acc: f32,
    /// Ticks run since the set was loaded (the wind drifts with it).
    clock: i64,
    last_cam: Option<[f64; 3]>,
    pub env: Env,
    textures: Textures,
}

impl Default for Run {
    fn default() -> Self {
        Run {
            set: None,
            rev: 0,
            settings: Settings::default(),
            sim: AtmosSim::new(SEED, Quality::Off),
            blend: BlendState::default(),
            fog: FogBlender::default(),
            prev_fog: None,
            cur_fog: None,
            acc: 0.0,
            clock: 0,
            last_cam: None,
            env: Env::default(),
            textures: Textures::default(),
        }
    }
}

impl Run {
    /// Whether a set is loaded: the view paints the preview.
    pub fn active(&self) -> bool {
        self.set.is_some()
    }

    /// Takes what the page says this frame. A new `rev` starts the simulation again; `None` switches the preview off.
    pub fn configure(&mut self, feed: Option<Feed>) {
        let Some(f) = feed else {
            if self.set.take().is_some() {
                *self = Run::default();
            }
            return;
        };
        self.settings = f.settings;
        if self.set.is_none() || self.rev != f.rev {
            let quality = self.effective_quality();
            *self = Run { set: Some(f.set), rev: f.rev, settings: f.settings, sim: AtmosSim::new(SEED, quality), ..Run::default() };
        }
    }

    fn effective_quality(&self) -> Quality {
        if self.settings.particles {
            self.settings.quality
        } else {
            Quality::Off
        }
    }

    /// One 20 Hz step, as the client's tick takes it: the blend follows the biomes around the camera, the simulation spawns and moves, the fog blends.
    pub fn tick(&mut self, world: &dyn AtmosWorld, cam: [f64; 3]) {
        let Some(set) = self.set.clone() else { return };
        let quality = self.effective_quality();
        if self.sim.quality() != quality {
            self.sim.set_quality(quality);
        }
        self.clock += 1;
        let (cx, cy, cz) = (cam[0].floor() as i32, cam[1].floor() as i32, cam[2].floor() as i32);
        let time = self.settings.time % 24000;
        let weather = self.settings.weather;
        let mut wind = shared_wind(self.clock + i64::from(time), weather);
        wind[0] *= self.settings.wind;
        wind[1] *= self.settings.wind;
        self.env = Env { time, weather, dimension: 0, wind, cold: world.cold(cx, cy, cz), biome_fog: Env::default().biome_fog };
        let teleported = self.last_cam.is_some_and(|l| (cam[0] - l[0]).abs().max((cam[1] - l[1]).abs()).max((cam[2] - l[2]).abs()) > 32.0);
        let snap = self.last_cam.is_none() || teleported;
        let targets = target_weights(&set, world, cam);
        if snap {
            self.sim.clear();
            self.blend.snap(&targets);
        } else {
            self.blend.step(&targets);
        }
        self.last_cam = Some(cam);
        if quality != Quality::Off {
            self.sim.tick(&set, self.blend.weights(), &self.env, world, cam);
        }
        self.prev_fog = self.cur_fog;
        self.cur_fog = if self.settings.fog { self.fog.update(&set, self.blend.weights(), &self.env, TICK) } else { None };
        if snap {
            self.prev_fog = self.cur_fog;
        }
    }

    /// Runs the ticks `dt` seconds are worth (at most four a frame: a stalled window does not fast-forward).
    pub fn advance(&mut self, dt: f32, world: &dyn AtmosWorld, cam: [f64; 3]) {
        if self.set.is_none() {
            return;
        }
        self.acc = (self.acc + dt.clamp(0.0, 0.2)).min(TICK * 4.0 + 0.001);
        // the first frame always runs a tick (so a screenshot of a paused view has particles)
        if self.last_cam.is_none() {
            self.tick(world, cam);
        }
        while self.acc >= TICK {
            self.acc -= TICK;
            self.tick(world, cam);
        }
    }

    fn partial(&self) -> f32 {
        (self.acc / TICK).clamp(0.0, 1.0)
    }

    /// The particles to draw this frame (empty without a set).
    pub fn instances(&self) -> Vec<Instance> {
        match &self.set {
            Some(set) => self.sim.instances(set, self.partial()),
            None => Vec::new(),
        }
    }

    /// (profile index, weight) around the camera.
    #[cfg(test)]
    pub fn weights(&self) -> &[(usize, f32)] {
        self.blend.weights()
    }

    /// The Simple tier's haze for this frame (None: nothing applies at the camera, or the camera is isometric and has no haze).
    pub fn fog_for(&self, cam: &Camera, bias: i32) -> Option<AtmosFog> {
        let p = lerp_params(self.prev_fog.as_ref(), self.cur_fog.as_ref(), self.partial())?;
        fog_of(&p, cam, bias)
    }

    /// The readout under the preview.
    pub fn readout(&self) -> String {
        let Some(set) = &self.set else { return String::new() };
        let s = self.sim.stats;
        let cap = self.sim.quality().budget().alive;
        let mut w: Vec<String> = self.blend.weights().iter().filter_map(|(p, w)| set.profiles.get(*p).map(|pr| format!("{} {:.0}%", if pr.def.name.is_empty() { pr.key.as_str() } else { pr.def.name.as_str() }, w * 100.0))).collect();
        if w.is_empty() {
            w.push("no profile here".into());
        }
        format!("particles {} / {} (refused {}), blend: {}", s.alive_cost, cap, s.refused_last, w.join(", "))
    }
}

/// The Simple haze of the blended fog `p` as the Studio's renderer takes it. The game measures distances from the eye; the Studio's orbit camera
/// stands far from what it looks at, so the haze runs from the eye's distance to the point looked at (as the Studio's own haze does).
pub fn fog_of(p: &FogParams, cam: &Camera, bias: i32) -> Option<AtmosFog> {
    let (near, end) = cam.fog_range()?;
    let row = if cam.mode == CamMode::Fly { cam.eye[1] } else { cam.target[1] };
    let s = simple_tier(p, row - bias as f32, end - near);
    Some(AtmosFog { color: s.color, start: near + p.start.min(s.far * 0.9), end: near + s.far, strength: s.mix, sky_tint: s.sky_tint })
}

// -------------------------------------------------------------------------------------------------------------------------- the picture

/// The sprites as egui textures: the strips of the set's emitters and the game's `particles.png` (when the user's jar is there).
#[derive(Default)]
struct Textures {
    strips: HashMap<usize, Option<(egui::TextureHandle, u32)>>,
    /// `Some(None)`: looked for and not found.
    sheet: Option<Option<egui::TextureHandle>>,
}

fn decode_rgba(png: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    crate::atlas3d::decode(png)
}

impl Textures {
    fn strip(&mut self, ctx: &egui::Context, set: &AtmosSet, emitter: usize) -> Option<(egui::TextureId, u32)> {
        let entry = self.strips.entry(emitter).or_insert_with(|| {
            let png = set.emitters.get(emitter)?.texture.as_ref()?;
            let (w, h, rgba) = decode_rgba(png)?;
            let frames = (w / h.max(1)).max(1) as u32;
            Some((ctx.load_texture(format!("atmos-strip-{emitter}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::NEAREST), frames))
        });
        entry.as_ref().map(|(t, f)| (t.id(), *f))
    }

    fn sheet(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        let entry = self.sheet.get_or_insert_with(|| {
            let jar = crate::atlas3d::find_jar()?;
            let (w, h, rgba) = crate::atlas3d::jar_png(&jar, "textures/particle/particles.png").or_else(|| crate::atlas3d::jar_png(&jar, "particles.png"))?;
            Some(ctx.load_texture("atmos-particles-sheet", egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::NEAREST))
        });
        entry.as_ref().map(|t| t.id())
    }
}

/// One particle ready to paint.
struct Quad {
    depth: f32,
    additive: bool,
    corners: [Pos2; 4],
    uv: [Pos2; 4],
    color: Color32,
    texture: Option<egui::TextureId>,
    radius: f32,
    center: Pos2,
}

/// The colour a tint multiplies a sprite with (approximate: the Studio has no per-biome colour maps in the preview).
pub fn tint_rgb(tint: Tint, biome_fog: [f32; 3]) -> [f32; 3] {
    match tint {
        Tint::None => [1.0; 3],
        Tint::BiomeGrass | Tint::BiomeFoliage => [0.28, 0.71, 0.09],
        Tint::BiomeWater => [0.25, 0.46, 0.89],
        Tint::BiomeFog => biome_fog,
    }
}

/// Whether a solid block lies between `from` and `to` (render space; the two end blocks do not count): a voxel walk.
pub fn blocked(region: &Region, from: [f32; 3], to: [f32; 3]) -> bool {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.5 {
        return false;
    }
    let mut cell = [from[0].floor() as i32, from[1].floor() as i32, from[2].floor() as i32];
    let end = [to[0].floor() as i32, to[1].floor() as i32, to[2].floor() as i32];
    let step = [if d[0] > 0.0 { 1 } else { -1 }, if d[1] > 0.0 { 1 } else { -1 }, if d[2] > 0.0 { 1 } else { -1 }];
    let mut tmax = [f32::INFINITY; 3];
    let mut tdelta = [f32::INFINITY; 3];
    for k in 0..3 {
        if d[k].abs() > 1e-9 {
            let next = if step[k] > 0 { cell[k] as f32 + 1.0 } else { cell[k] as f32 };
            tmax[k] = (next - from[k]) / d[k];
            tdelta[k] = 1.0 / d[k].abs();
        }
    }
    // (at most the box's own size in steps: the walk ends at the particle's block)
    for _ in 0..(len as usize * 3 + 8) {
        let k = if tmax[0] <= tmax[1] && tmax[0] <= tmax[2] {
            0
        } else if tmax[1] <= tmax[2] {
            1
        } else {
            2
        };
        if tmax[k] >= 1.0 {
            return false;
        }
        cell[k] += step[k];
        tmax[k] += tdelta[k];
        if cell == end {
            return false;
        }
        if matches!(cell_of_block(i32::from(region.id_rel(cell[0], cell[1], cell[2]))), Cell::Solid) {
            return true;
        }
    }
    false
}

impl Run {
    /// Paints the particles over the 3D view `rect` (the view's `mvp`, in render space: world x and z minus the `anchor`, rows = world y + `bias`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: Rect, mvp: &Mat4, cam: &Camera, region: &Region, anchor: (i32, i32), bias: i32) {
        let Some(set) = self.set.clone() else { return };
        if self.sim.quality() == Quality::Off {
            return;
        }
        let (eye, _, _) = cam.view();
        let px_per_block_at_1 = if cam.mode == CamMode::Iso { 0.0 } else { rect.height() * 0.5 / (30.0f32).to_radians().tan() };
        let mut quads: Vec<Quad> = Vec::new();
        for inst in self.instances() {
            let p = [(inst.pos[0] - f64::from(anchor.0)) as f32, (inst.pos[1] + f64::from(bias)) as f32, (inst.pos[2] - f64::from(anchor.1)) as f32];
            let c = camera::project(mvp, p);
            if c[3] < 0.3 {
                continue;
            }
            let (nx, ny) = (c[0] / c[3], c[1] / c[3]);
            if nx.abs() > 1.2 || ny.abs() > 1.2 {
                continue;
            }
            let center = Pos2::new(rect.min.x + (nx * 0.5 + 0.5) * rect.width(), rect.min.y + (0.5 - ny * 0.5) * rect.height());
            if blocked(region, eye, p) {
                continue;
            }
            let half_px = if cam.mode == CamMode::Iso { inst.half_size * rect.height() * 0.5 / cam.iso_half.max(4.0) } else { inst.half_size * px_per_block_at_1 / c[3] };
            let half_px = half_px.clamp(1.0, 160.0);
            let (s, co) = inst.rot.sin_cos();
            let corner = |dx: f32, dy: f32| center + egui::vec2(dx * co - dy * s, dx * s + dy * co) * half_px;
            let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
            let entry = set.emitters.get(inst.emitter);
            let (texture, uv) = match entry.map(|e| e.def.sprite_ref()) {
                Some(Ok(SpriteRef::Pack(_))) => match self.textures.strip(ctx, &set, inst.emitter) {
                    Some((id, frames)) => {
                        let f = (inst.frame % frames.max(1)) as f32;
                        let (u0, u1) = (f / frames as f32, (f + 1.0) / frames as f32);
                        (Some(id), [Pos2::new(u0, 0.0), Pos2::new(u1, 0.0), Pos2::new(u1, 1.0), Pos2::new(u0, 1.0)])
                    }
                    None => (None, [Pos2::ZERO; 4]),
                },
                Some(Ok(SpriteRef::Vanilla(n))) => match self.textures.sheet(ctx) {
                    Some(id) => {
                        let cell = n + inst.frame;
                        let (col, row) = ((cell % 16) as f32, (cell / 16) as f32);
                        let (u0, u1, v0, v1) = (col / 16.0, (col + 1.0) / 16.0, row / 16.0, (row + 1.0) / 16.0);
                        (Some(id), [Pos2::new(u0, v0), Pos2::new(u1, v0), Pos2::new(u1, v1), Pos2::new(u0, v1)])
                    }
                    None => (None, [Pos2::ZERO; 4]),
                },
                _ => (None, [Pos2::ZERO; 4]),
            };
            let tint = tint_rgb(inst.tint, self.env.biome_fog);
            let a = inst.color[3].clamp(0.0, 1.0);
            let lit = if inst.emissive { 1.0 } else { 0.9 };
            let (r, g, b) = ((inst.color[0] * tint[0] * lit).clamp(0.0, 1.0), (inst.color[1] * tint[1] * lit).clamp(0.0, 1.0), (inst.color[2] * tint[2] * lit).clamp(0.0, 1.0));
            let u8_of = |v: f32| (v * 255.0 + 0.5) as u8;
            // premultiplied: an alpha sprite keeps its alpha, an additive one has none (it only adds)
            let color = if inst.additive { Color32::from_rgba_premultiplied(u8_of(r * a), u8_of(g * a), u8_of(b * a), 0) } else { Color32::from_rgba_premultiplied(u8_of(r * a), u8_of(g * a), u8_of(b * a), u8_of(a)) };
            quads.push(Quad { depth: c[3], additive: inst.additive, corners, uv, color, texture, radius: half_px, center });
        }
        // alpha first, then additive; each far to near
        for additive in [false, true] {
            let mut list: Vec<&Quad> = quads.iter().filter(|q| q.additive == additive).collect();
            list.sort_by(|a, b| b.depth.total_cmp(&a.depth));
            let mut mesh: Option<(Option<egui::TextureId>, egui::Mesh)> = None;
            for q in list {
                let Some(tex) = q.texture else {
                    // no sprite (the jar is missing): a soft disc
                    if let Some((_, m)) = mesh.take() {
                        painter.add(egui::Shape::mesh(m));
                    }
                    painter.circle_filled(q.center, q.radius, q.color);
                    continue;
                };
                if mesh.as_ref().is_none_or(|(t, _)| *t != Some(tex)) {
                    if let Some((_, m)) = mesh.take() {
                        painter.add(egui::Shape::mesh(m));
                    }
                    mesh = Some((Some(tex), egui::Mesh::with_texture(tex)));
                }
                if let Some((_, m)) = mesh.as_mut() {
                    let base = m.vertices.len() as u32;
                    for i in 0..4 {
                        m.vertices.push(egui::epaint::Vertex { pos: q.corners[i], uv: q.uv[i], color: q.color });
                    }
                    m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                }
            }
            if let Some((_, m)) = mesh.take() {
                painter.add(egui::Shape::mesh(m));
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------- the test bed

/// The clock as the game's day shows it: tick 0 is 06:00.
pub fn time_label(t: u32) -> String {
    let t = t % 24000;
    format!("{:02}:{:02}", (t / 1000 + 6) % 24, (t % 1000) * 60 / 1000)
}

/// What the Atmosphere tab's controls hold (the page keeps them).
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    pub settings: Settings,
    /// The biome the test bed forces at its middle (one of the selected profile's); none = the seed's own world.
    pub biome: Option<i32>,
    /// How far the forced biome reaches round the middle, in chunks.
    pub radius_chunks: i32,
    /// Seconds of walking left (the fly camera walks east at 6 blocks a second).
    pub walking: f32,
    /// MC_STUDIO_ATMOS `bed=`: a 3D view spec, applied once.
    pub bed_spec: Option<String>,
    /// Start on the border instead of the middle: (blocks before it, whether the camera walks on). Used once the ground is made.
    pub start_border: Option<(i32, bool)>,
}

impl Default for Controls {
    fn default() -> Self {
        Controls { settings: Settings::default(), biome: None, radius_chunks: 3, walking: 0.0, bed_spec: None, start_border: None }
    }
}

/// What the window hands the tab each frame.
pub struct BedIn<'a> {
    pub gen: &'a mc_worldgen_config::GenConfig,
    pub hash: &'a str,
    pub valid: bool,
    pub cfg: &'a mc_worldgen_config::WorldgenConfig,
    pub map_seed: i64,
    pub feed: Option<Feed>,
    /// The selected profile's biomes: what the bed can force.
    pub biomes: &'a [(i32, String)],
    pub bands: &'a [(u32, f32)],
    /// Why there is nothing to preview, if so.
    pub note: Option<&'a str>,
    /// What was wrong with the parts that were left out, and the biome names the config does not have.
    pub problems: &'a [String],
}

/// The area side of the bed in chunks, and the smallest and largest the slider allows.
const BED_N: i32 = 11;

/// The Atmosphere tab: a test bed (the generator's own, with the profile's biome forced at the middle and the seed's biomes round it) with the preview on.
pub struct AtmosBed {
    v3: crate::view3d::View3d,
    last_force: Option<crate::view3d::Force>,
    stand_pending: bool,
    /// The person picked "the seed's own world" (the bed then stops following the profile's biome).
    own_world: bool,
}

impl AtmosBed {
    pub fn new() -> Self {
        let mut v3 = crate::view3d::View3d::new();
        v3.set_area(BED_N, 7, 17);
        v3.set_compact_options(true);
        AtmosBed { v3, last_force: None, stand_pending: true, own_world: false }
    }

    pub fn settled(&self) -> bool {
        self.v3.settled()
    }

    pub fn progress(&self) -> Option<(String, usize, usize)> {
        self.v3.progress()
    }

    pub fn sync_look(&mut self, look: &crate::vk3d::ViewLook) {
        self.v3.set_shared_look(look);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, inp: &BedIn, ctl: &mut Controls) {
        let ctx = ui.ctx().clone();
        if let Some(spec) = ctl.bed_spec.take() {
            self.v3.apply_spec(&spec);
            if spec.split(';').any(|kv| kv.trim_start().starts_with("cam=") || kv.trim_start().starts_with("yaw=")) {
                self.stand_pending = false;
            }
        }
        // the bed follows the selected profile's biome until the person asks for the seed's own world
        if let Some(b) = ctl.biome {
            if !inp.biomes.iter().any(|x| x.0 == b) {
                ctl.biome = inp.biomes.first().map(|x| x.0);
            }
        } else if !self.own_world {
            ctl.biome = inp.biomes.first().map(|x| x.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Test bed").on_hover_text("The generator's own terrain around the middle of the area, with the biome you pick forced there and the seed's own biomes outside it: walk across the border to see the blend");
            let shown = inp.biomes.iter().find(|b| Some(b.0) == ctl.biome).map_or("the seed's own world", |b| b.1.as_str());
            egui::ComboBox::from_id_salt("atmos-bed-biome").selected_text(shown).width(160.0).show_ui(ui, |ui| {
                if ui.selectable_value(&mut ctl.biome, None, "the seed's own world").clicked() {
                    self.own_world = true;
                }
                for (id, name) in inp.biomes {
                    if ui.selectable_value(&mut ctl.biome, Some(*id), name.as_str()).clicked() {
                        self.own_world = false;
                    }
                }
            });
            ui.label("reaches");
            ui.add(egui::Slider::new(&mut ctl.radius_chunks, 1..=5).suffix(" chunks")).on_hover_text("How far the forced biome reaches round the middle");
        });
        ui.horizontal_wrapped(|ui| {
            let s = &mut ctl.settings;
            ui.label("Time").on_hover_text("Which emitters and fogs run (their time conditions). The Studio's own lighting stays at day");
            ui.add(egui::Slider::new(&mut s.time, 0..=23999).custom_formatter(|v, _| time_label(v as u32)).trailing_fill(false));
            egui::ComboBox::from_id_salt("atmos-weather").selected_text(match s.weather {
                Weather::Clear => "Clear",
                Weather::Rain => "Rain",
                Weather::Thunder => "Thunderstorm",
            }).show_ui(ui, |ui| {
                ui.selectable_value(&mut s.weather, Weather::Clear, "Clear");
                ui.selectable_value(&mut s.weather, Weather::Rain, "Rain");
                ui.selectable_value(&mut s.weather, Weather::Thunder, "Thunderstorm");
            }).response.on_hover_text("Weather conditions of the emitters and fogs; rain and storms blow harder");
            ui.label("Wind");
            ui.add(egui::Slider::new(&mut s.wind, 0.0..=3.0).fixed_decimals(1)).on_hover_text("A multiplier of the shared wind (0 = calm)");
            egui::ComboBox::from_id_salt("atmos-quality").selected_text(format!("Particles: {}", s.quality.label())).show_ui(ui, |ui| {
                for q in Quality::ALL {
                    ui.selectable_value(&mut s.quality, q, q.label());
                }
            }).response.on_hover_text("The player's particle quality: Low 512, Medium 1024, High 2048 alive");
            ui.checkbox(&mut s.particles, "Particles");
            ui.checkbox(&mut s.fog, "Fog").on_hover_text("The Simple haze: a tint of the fog colour and a nearer fog end (the volumetric tier is not built yet)");
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Stand in the biome").on_hover_text("The fly camera on the ground at the middle of the area").clicked() {
                self.stand_pending = true;
            }
            if ui.button("Cross the border").on_hover_text("The fly camera 20 blocks before the edge of the forced biome, then it walks across (6 blocks a second)").clicked() {
                if let Some(b) = ctl.biome {
                    if self.v3.atmos_border(b, 20) {
                        ctl.walking = 9.0;
                        self.stand_pending = false;
                    }
                }
            }
            let walking = ctl.walking > 0.0;
            if ui.selectable_label(walking, "Walk east").on_hover_text("The fly camera walks on by itself").clicked() {
                ctl.walking = if walking { 0.0 } else { 9.0 };
            }
            ui.weak("Fly camera: W A S D, E and Q, hold shift to hurry. Light conditions are approximate in the preview.");
        });
        if let Some(n) = inp.note {
            ui.weak(n);
        }
        for p in inp.problems.iter().take(3) {
            ui.colored_label(crate::theme::warn(ui), p);
        }
        // the bed
        let force = ctl.biome.map(|biome| crate::view3d::Force { biome, radius: ctl.radius_chunks * 16 });
        if force != self.last_force {
            self.last_force = force;
            self.stand_pending = true;
        }
        self.v3.set_force(force);
        self.v3.atmos.configure(inp.feed.clone());
        if self.v3.atmos_bands != inp.bands {
            self.v3.atmos_bands = inp.bands.to_vec();
        }
        if self.stand_pending {
            let done = match (ctl.start_border, ctl.biome) {
                (Some((before, _)), Some(b)) => self.v3.atmos_border(b, before),
                _ => self.v3.atmos_stand(),
            };
            if done {
                self.stand_pending = false;
                if let Some((_, walk)) = ctl.start_border.take() {
                    ctl.walking = if walk { 9.0 } else { 0.0 };
                }
            }
        }
        if ctl.walking > 0.0 && self.v3.is_fly() {
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            self.v3.atmos_walk(dt);
            ctl.walking = (ctl.walking - dt).max(0.0);
            ctx.request_repaint();
        } else {
            ctl.walking = 0.0;
        }
        let readout = self.v3.atmos.readout();
        if !readout.is_empty() {
            ui.label(readout);
        }
        let vin = crate::view3d::Input { gen: inp.gen, hash: inp.hash, valid: inp.valid, seed: inp.map_seed, pick: None, map_centre: (0, 0), ore_focus: None, cfg: inp.cfg, real: None, gizmo: None };
        self.v3.show(ui, &vin, None);
        if self.v3.progress().is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }
}

impl Default for AtmosBed {
    fn default() -> Self {
        Self::new()
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use mc_content::atmos::def::{FogDef, ProfileDef};
    use mc_core::chunk::Chunk;
    use mc_core::world::World;

    use crate::voxel::{idx, Kind, CHUNK_BLOCKS};

    const FOREST: u8 = 4;
    const SNOWY: u8 = 12;

    /// A 3 x 3 chunk bed: stone to y 62 (the game's height map reads one low where a column's top block is the top row of the chunk's highest section; the
    /// preview's does not, and the bed keeps clear of that case), the west column of chunks forest and the others ice plains; water, leaves, a flower, a roof and a lava pool.
    fn bed() -> (Region, World) {
        let mut region = Region::new(-1, -1, 3);
        let mut world = World::new(true);
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut ids = vec![0u8; CHUNK_BLOCKS];
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            ids[idx(x, y, z)] = 1;
                        }
                    }
                }
                if (cx, cz) == (0, 0) {
                    ids[idx(1, 64, 1)] = 9;
                    ids[idx(2, 64, 2)] = 18;
                    ids[idx(3, 64, 3)] = 38;
                    ids[idx(5, 66, 5)] = 1;
                    ids[idx(6, 64, 6)] = 11;
                }
                let biome = if cx <= 0 { FOREST } else { SNOWY };
                let mut blocks = vec![0u8; 16 * 16 * 128];
                blocks.copy_from_slice(&ids);
                let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
                c.biomes.fill(biome);
                c.populate_height_map(true);
                world.insert_chunk(c);
                region.set(Arc::new(ChunkBlocks { cx, cz, kind: Kind::Full, ids, meta: Vec::new(), biomes: [biome; 256], origin: 0, cells: None, y0: 0 }));
            }
        }
        (region, world)
    }

    fn lit(_: i32, _: i32, _: i32) -> i32 {
        15 << 20
    }

    #[test]
    fn the_studio_world_answers_like_the_game_adapter() {
        let (region, world) = bed();
        let theirs = mc_core::atmos_world::WorldAtmos { w: &world, light: &lit };
        let ours = StudioAtmosWorld { region: &region, bands: &[] };
        for x in (-20..40).step_by(3) {
            for z in (-20..40).step_by(5) {
                assert_eq!(ours.height(x, z), theirs.height(x, z), "height {x},{z}");
                for y in [0, 30, 63, 64, 65, 66, 67, 100, 127, 128, -1] {
                    assert_eq!(ours.cell(x, y, z), theirs.cell(x, y, z), "cell {x},{y},{z}");
                    assert_eq!(ours.biome(x, y, z), theirs.biome(x, y, z), "biome {x},{y},{z}");
                    assert_eq!(ours.cold(x, y, z), theirs.cold(x, y, z), "cold {x},{y},{z}");
                }
            }
        }
        // outside the bed nothing is loaded
        assert_eq!(ours.cell(500, 70, 500), None);
        assert_eq!(ours.biome(500, 70, 500), u32::MAX);
        assert_eq!(ours.height(500, 500), None);
        // light: the sky above the ground, none under it; the lava gives block light
        assert_eq!(ours.light(8, 80, 8), (15, 0));
        assert_eq!(ours.light(8, 20, 8), (0, 0));
        assert_eq!(ours.light(6, 64, 6).1, 14);
    }

    fn set_with(profile_biomes: [&str; 2]) -> Arc<AtmosSet> {
        let flakes = mc_content::atmos::presets::get("snow_flurry").unwrap();
        let spores = mc_content::atmos::presets::get("spore_forest").unwrap();
        let mut entries = flakes.pack_entries(&[profile_biomes[1].to_string()]).unwrap();
        entries.extend(spores.pack_entries(&[profile_biomes[0].to_string()]).unwrap());
        let mut set = AtmosSet::from_entries("t", &entries);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        set.resolve_biomes(|n| match n {
            "forest" => Some(u32::from(FOREST)),
            "ice_plains" | "ice plains" => Some(u32::from(SNOWY)),
            _ => None,
        });
        Arc::new(set)
    }

    #[test]
    fn the_preview_simulates_what_the_client_simulates_for_a_seed_and_a_scene() {
        let (region, world) = bed();
        let set = set_with(["forest", "ice_plains"]);
        assert_eq!(set.profiles.len(), 2);
        let settings = Settings { weather: Weather::Rain, time: 18000, wind: 1.0, ..Settings::default() };
        let mut run = Run::default();
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings }));
        // the reference: the client's tick, over the game's adapter (the shared one), with the preview's seed
        let theirs = mc_core::atmos_world::WorldAtmos { w: &world, light: &lit };
        let mut sim = AtmosSim::new(SEED, Quality::Medium);
        let (mut blend, mut fog) = (BlendState::default(), FogBlender::default());
        let ours = StudioAtmosWorld { region: &region, bands: &[] };
        // a walk across the border between the forest (x < 16) and the ice plains
        let mut ref_fog = None;
        for t in 0..200i64 {
            let cam = [4.0 + t as f64 * 0.1, 66.0, 8.0];
            run.tick(&ours, cam);
            let (cx, cy, cz) = (cam[0].floor() as i32, cam[1].floor() as i32, cam[2].floor() as i32);
            let wind = shared_wind(t + 1 + 18000, Weather::Rain);
            let env = Env { time: 18000, weather: Weather::Rain, dimension: 0, wind, cold: theirs.cold(cx, cy, cz), biome_fog: Env::default().biome_fog };
            let targets = target_weights(&set, &theirs, cam);
            if t == 0 {
                sim.clear();
                blend.snap(&targets);
            } else {
                blend.step(&targets);
            }
            sim.tick(&set, blend.weights(), &env, &theirs, cam);
            ref_fog = fog.update(&set, blend.weights(), &env, TICK);
        }
        assert!(run.sim.particles.len() > 50, "the scene makes particles ({})", run.sim.particles.len());
        assert_eq!(run.sim.particles, sim.particles, "the same particles, bit for bit");
        assert_eq!(run.sim.stats, sim.stats);
        assert_eq!(run.blend.weights(), blend.weights());
        assert_eq!(run.cur_fog, ref_fog);
    }

    #[test]
    fn a_new_rev_starts_over_and_off_clears_the_run() {
        let (region, _) = bed();
        let set = set_with(["forest", "ice_plains"]);
        let ours = StudioAtmosWorld { region: &region, bands: &[] };
        let mut run = Run::default();
        assert!(!run.active());
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings: Settings::default() }));
        assert!(run.active());
        for _ in 0..40 {
            run.tick(&ours, [4.0, 66.0, 8.0]);
        }
        let n = run.sim.particles.len();
        assert!(n > 0);
        // the same rev keeps the particles, a new one starts again
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings: Settings { wind: 2.0, ..Settings::default() } }));
        assert_eq!(run.sim.particles.len(), n);
        run.configure(Some(Feed { set: set.clone(), rev: 2, settings: Settings::default() }));
        assert_eq!(run.sim.particles.len(), 0);
        run.configure(None);
        assert!(!run.active());
        assert!(run.instances().is_empty());
        // quality Off or particles off: no particles, and nothing else breaks
        run.configure(Some(Feed { set, rev: 3, settings: Settings { particles: false, ..Settings::default() } }));
        for _ in 0..20 {
            run.tick(&ours, [4.0, 66.0, 8.0]);
        }
        assert_eq!(run.sim.particles.len(), 0);
    }

    #[test]
    fn an_unloaded_bed_and_a_teleport_do_not_crash() {
        let empty = Region::new(0, 0, 2);
        let set = set_with(["forest", "ice_plains"]);
        let mut run = Run::default();
        run.configure(Some(Feed { set, rev: 1, settings: Settings::default() }));
        let world = StudioAtmosWorld { region: &empty, bands: &[] };
        for t in 0..30 {
            run.advance(0.05, &world, [8.0 + t as f64 * 40.0, 70.0, 8.0]);
        }
        assert_eq!(run.sim.particles.len(), 0);
        assert!(run.weights().is_empty());
    }

    #[test]
    fn the_haze_replaces_the_studio_haze_only_where_a_profile_applies() {
        let (region, _) = bed();
        let mut profile = ProfileDef { biomes: vec!["forest".into()], emitters: vec![], fog: Some(FogDef { density: 0.05, ..FogDef::default() }), ..ProfileDef::default() };
        profile.name = "Haze".into();
        let entries = mc_content::atmos::pack_entries("haze", &profile, &[], &[]).unwrap();
        let mut set = AtmosSet::from_entries("t", &entries);
        set.resolve_biomes(|n| (n == "forest").then_some(u32::from(FOREST)));
        let mut run = Run::default();
        run.configure(Some(Feed { set: Arc::new(set), rev: 1, settings: Settings::default() }));
        let world = StudioAtmosWorld { region: &region, bands: &[] };
        let cam = Camera::framing(CamMode::Orbit, 48.0);
        // in the forest column of chunks: a haze with the profile's colour; over the ice plains: none (the Studio's own)
        run.tick(&world, [8.0, 66.0, 8.0]);
        let fog = run.fog_for(&cam, 0).expect("haze in the forest");
        assert!(fog.color.iter().all(|c| (c - 0.7).abs() < 1e-4), "{:?}", fog.color);
        assert!(fog.end > fog.start && fog.strength > 0.0);
        let mut far = Run::default();
        far.configure(Some(Feed { set: run.set.clone().unwrap(), rev: 1, settings: Settings::default() }));
        far.tick(&world, [24.0, 66.0, 8.0]);
        assert_eq!(far.fog_for(&cam, 0), None);
        // the isometric camera has no haze at all
        let iso = Camera::framing(CamMode::Iso, 48.0);
        assert_eq!(run.fog_for(&iso, 0), None);
        // fog off in the settings: none
        run.configure(Some(Feed { set: run.set.clone().unwrap(), rev: 1, settings: Settings { fog: false, ..Settings::default() } }));
        run.tick(&world, [8.0, 66.0, 8.0]);
        run.tick(&world, [8.0, 66.0, 8.0]);
        assert_eq!(run.fog_for(&cam, 0), None);
    }

    #[test]
    fn a_solid_block_hides_a_particle_and_air_or_the_end_blocks_do_not() {
        let (region, _) = bed();
        // the roof block at (5, 66, 5) in the middle chunk: render space x = world x + 16, z = world z + 16
        let roof = [5.5 + 16.0, 66.5, 5.5 + 16.0];
        let (above, beside) = ([roof[0], 70.0, roof[2]], [roof[0] + 6.0, 66.5, roof[2]]);
        // from the other side of the block
        assert!(blocked(&region, [roof[0] - 3.0, 66.5, roof[2]], [roof[0] + 3.0, 66.5, roof[2]]));
        // over the top: clear
        assert!(!blocked(&region, above, [above[0] + 6.0, 70.0, above[2]]));
        // the particle sits in the block itself: it is not "behind" it
        assert!(!blocked(&region, beside, [roof[0] + 0.2, 66.5, roof[2]]));
        // the ground hides what is below it
        assert!(blocked(&region, [20.0, 70.0, 20.0], [20.0, 40.0, 20.0]));
        // too close to matter
        assert!(!blocked(&region, [20.0, 70.0, 20.0], [20.5, 70.0, 20.0]));
    }

    #[test]
    fn the_clock_reads_like_the_games_day() {
        assert_eq!(time_label(0), "06:00");
        assert_eq!(time_label(6000), "12:00");
        assert_eq!(time_label(18000), "00:00");
        assert_eq!(time_label(23999), "05:59");
        assert_eq!(Controls::default().settings.time, 6000);
    }

    #[test]
    fn the_sim_point_follows_the_camera_mode_and_the_deep_bias() {
        let mut cam = Camera::framing(CamMode::Orbit, 64.0);
        cam.target = [10.0, 70.0, 20.0];
        assert_eq!(sim_point(&cam, (160, -32), 0), [170.0, 70.0, -12.0]);
        assert_eq!(sim_point(&cam, (0, 0), 128), [10.0, -58.0, 20.0]);
        cam.set_mode(CamMode::Fly);
        cam.eye = [1.0, 2.0, 3.0];
        assert_eq!(sim_point(&cam, (0, 0), 0), [1.0, 2.0, 3.0]);
    }
}
