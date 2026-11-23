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

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use mc_content::atmos::blend::{target_weights, BlendState};
use mc_content::atmos::def::{SpriteRef, Tint, Weather};
use mc_content::atmos::fog::{lerp_params, simple_tier, FogBlender, FogParams};
use mc_content::atmos::sim::{shared_wind, AtmosSim, AtmosWorld, Cell, Env, Instance, Quality};
use mc_content::atmos::AtmosSet;
use mc_core::atmos_world::{cell_of_block, cold_temperature};
use render_vk::particles::{Batch, Instance as PInstance, RunBlend, Shape, TextureSlot, View as PView};
use render_vk::studio::{AtmosFog, ParticleTextures, StudioParticles};

use crate::camera::{CamMode, Camera};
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
    /// (biome id, temperature, fog colour `0xRRGGBB`: 0 = none) of the config's custom biomes (the vanilla table covers the rest).
    pub bands: &'a [(u32, f32, u32)],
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

    /// As the client reads it: the band cell's own fog colour (a colour of 0 is "none").
    fn biome_fog(&self, x: i32, y: i32, z: i32) -> Option<[f32; 3]> {
        let id = self.region.chunk(x >> 4, z >> 4)?.cells.as_ref()?.get(x & 15, y, z & 15)?;
        let fog = self.bands.iter().find(|b| b.0 == u32::from(id)).map(|b| b.2).filter(|f| *f != 0)?;
        Some([((fog >> 16) & 255) as f32 / 255.0, ((fog >> 8) & 255) as f32 / 255.0, (fog & 255) as f32 / 255.0])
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
    atlas: Option<Atlas>,
    /// What the strips of the loaded set are (the atlas is rebuilt, and uploaded, only when this changes).
    atlas_key: u64,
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
            atlas: None,
            atlas_key: 0,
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
            let key = atlas_key(&f.set);
            // (a tweak of numbers keeps the same emitters and profiles: the run goes on, so dragging a value does not empty the picture)
            if self.set.as_ref().is_some_and(|old| same_shape(old, &f.set)) {
                self.set = Some(f.set);
                self.rev = f.rev;
                self.atlas_key = key;
                return;
            }
            let quality = self.effective_quality();
            let atlas = self.atlas.take();
            *self = Run { set: Some(f.set), rev: f.rev, settings: f.settings, sim: AtmosSim::new(SEED, quality), atlas, atlas_key: key, ..Run::default() };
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
        self.env = Env { time, weather, dimension: 0, wind, cold: world.cold(cx, cy, cz), biome_fog: world.biome_fog(cx, cy, cz).unwrap_or(Env::default().biome_fog) };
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

/// How dark the picture is at `time` (0 = day, 1 = night): one minus the game's sky brightness for the clock (the celestial angle of 1.6.4, the same
/// `cos * 2 + 0.5` clamp as the sky light), so dusk and dawn go through the middle as they do in the game.
pub fn darkness(time: u32) -> f32 {
    let mut f = (time % 24000) as f32 / 24000.0 - 0.25;
    if f < 0.0 {
        f += 1.0;
    }
    let angle = f + (1.0 - (((f * std::f32::consts::PI).cos() + 1.0) / 2.0) - f) / 3.0;
    let daylight = ((angle * std::f32::consts::TAU).cos() * 2.0 + 0.5).clamp(0.0, 1.0);
    1.0 - daylight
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

/// Where a pack emitter's strip is in the content atlas: `[u0, v0, u1, v1]` of the whole strip and the number of frames in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripUv {
    pub rect: [f32; 4],
    pub frames: u32,
}

/// The atlas the pass uploads, and where each emitter's strip is in it.
struct Atlas {
    textures: Arc<ParticleTextures>,
    strips: Vec<Option<StripUv>>,
    /// [`atlas_key`] of the set it was built from.
    key: u64,
}

/// A picture: width, height, RGBA pixels.
pub type Rgba = (u32, u32, Vec<u8>);

/// The tallest content atlas (the strips are 8 to 32 px high, a pack holds at most 1 MiB of them).
const ATLAS_MAX_H: usize = 8192;

/// The strips of the set's emitters stacked into one picture (each at the left edge of its own rows): the picture and each emitter's place in it. An
/// emitter whose strip does not decode, or does not fit, has none (its particles are left out).
pub fn build_atlas(set: &AtmosSet) -> (Option<Rgba>, Vec<Option<StripUv>>) {
    let mut decoded: Vec<Option<(usize, usize, Vec<u8>)>> = Vec::new();
    for e in &set.emitters {
        decoded.push(e.texture.as_ref().and_then(|png| crate::atlas3d::decode(png)));
    }
    let width = decoded.iter().flatten().map(|d| d.0).max().unwrap_or(0);
    let mut rows = 0usize;
    let mut at: Vec<Option<usize>> = Vec::new();
    for d in &decoded {
        match d {
            Some((_, h, _)) if rows + h <= ATLAS_MAX_H => {
                at.push(Some(rows));
                rows += h;
            }
            _ => at.push(None),
        }
    }
    if width == 0 || rows == 0 {
        return (None, vec![None; set.emitters.len()]);
    }
    let mut rgba = vec![0u8; width * rows * 4];
    let mut strips = Vec::new();
    for (d, y) in decoded.iter().zip(&at) {
        let (Some((w, h, px)), Some(y)) = (d, y) else {
            strips.push(None);
            continue;
        };
        for row in 0..*h {
            let dst = ((y + row) * width) * 4;
            rgba[dst..dst + w * 4].copy_from_slice(&px[row * w * 4..(row + 1) * w * 4]);
        }
        let frames = ((w / (*h).max(1)).max(1)) as u32;
        strips.push(Some(StripUv { rect: [0.0, *y as f32 / rows as f32, *w as f32 / width as f32, (y + h) as f32 / rows as f32], frames }));
    }
    (Some((width as u32, rows as u32, rgba)), strips)
}

/// A 256 x 256 stand-in for `particles.png` when the user's jar is not there: a soft white disc in every 16 px cell.
fn fallback_sheet() -> Rgba {
    let mut rgba = vec![255u8; 256 * 256 * 4];
    for y in 0..256usize {
        for x in 0..256usize {
            let (dx, dy) = ((x % 16) as f32 + 0.5 - 8.0, (y % 16) as f32 + 0.5 - 8.0);
            let r = (dx * dx + dy * dy).sqrt() / 7.5;
            rgba[(y * 256 + x) * 4 + 3] = ((1.0 - r * r).clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    (256, 256, rgba)
}

/// The game's `particles.png` from the user's jar (or the stand-in), read once.
fn sheet() -> Rgba {
    static SHEET: std::sync::OnceLock<Rgba> = std::sync::OnceLock::new();
    SHEET
        .get_or_init(|| {
            match crate::atlas3d::particle_sheet() {
                Some((w, h, rgba)) => (w as u32, h as u32, rgba),
                None => fallback_sheet(),
            }
        })
        .clone()
}

static TEX_REV: AtomicU64 = AtomicU64::new(1);

fn make_atlas(set: &AtmosSet, key: u64) -> Atlas {
    let (content, strips) = build_atlas(set);
    Atlas { textures: Arc::new(ParticleTextures { rev: TEX_REV.fetch_add(1, Ordering::Relaxed), sheet: Some(sheet()), content }), strips, key }
}

/// A number for the strips of a set (which emitter has which picture): the same number, the same atlas.
fn atlas_key(set: &AtmosSet) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for e in &set.emitters {
        e.texture.hash(&mut h);
    }
    h.finish()
}

/// Whether two sets have the same emitters and profiles by name and order (only their numbers differ): a running simulation fits both.
fn same_shape(a: &AtmosSet, b: &AtmosSet) -> bool {
    a.emitters.len() == b.emitters.len()
        && a.profiles.len() == b.profiles.len()
        && a.emitters.iter().zip(&b.emitters).all(|(x, y)| x.key == y.key)
        && a.profiles.iter().zip(&b.profiles).all(|(x, y)| x.key == y.key && x.emitters == y.emitters)
}

/// The camera's billboard vectors as the particle shader takes them (`ActiveRenderInfo`'s: the screen's left in `dx`, `dz`, its up in `forwards`, `dy`, `sideways`).
pub fn billboard(cam: &Camera) -> PView {
    let (_, yaw, pitch) = cam.view();
    let f = Camera::fwd(yaw, pitch);
    // right = f x (0, 1, 0), up = right x f
    let r = [-f[2], 0.0, f[0]];
    let l = (r[0] * r[0] + r[2] * r[2]).sqrt().max(1e-6);
    let r = [r[0] / l, 0.0, r[2] / l];
    let u = [r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0]];
    PView { dx: -r[0], dy: u[1], dz: -r[2], forwards: u[0], sideways: u[2] }
}

/// The particles of a frame as the game's particle pass takes them: far to near, the alpha sprites first, then the additive ones. A particle's texture is
/// the sheet (`vanilla:<n>` frames) or the content atlas (strips); light is the pass's (full sky) except an emissive particle, which has full block light.
pub fn build_batch(instances: &[Instance], set: &AtmosSet, strips: &[Option<StripUv>], eye: [f32; 3], anchor: (i32, i32), bias: i32, biome_fog: [f32; 3]) -> Batch {
    struct Item {
        dist: f32,
        slot: TextureSlot,
        additive: bool,
        inst: PInstance,
    }
    let mut items: Vec<Item> = Vec::with_capacity(instances.len());
    for inst in instances {
        let Some(entry) = set.emitters.get(inst.emitter) else { continue };
        let (slot, uv) = match entry.def.sprite_ref() {
            Ok(SpriteRef::Pack(_)) => match strips.get(inst.emitter).copied().flatten() {
                Some(s) => {
                    let f = (inst.frame % s.frames.max(1)) as f32;
                    let w = s.rect[2] - s.rect[0];
                    (TextureSlot::Content, [s.rect[0] + w * f / s.frames as f32, s.rect[0] + w * (f + 1.0) / s.frames as f32, s.rect[1], s.rect[3]])
                }
                None => continue,
            },
            Ok(SpriteRef::Vanilla(n)) => {
                let cell = (n + inst.frame).min(255);
                let (col, row) = ((cell % 16) as f32, (cell / 16) as f32);
                (TextureSlot::Sheet, [col / 16.0, (col + 1.0) / 16.0, row / 16.0, (row + 1.0) / 16.0])
            }
            Err(_) => continue,
        };
        let pos = [(inst.pos[0] - f64::from(anchor.0)) as f32, (inst.pos[1] + f64::from(bias)) as f32, (inst.pos[2] - f64::from(anchor.1)) as f32];
        let tint = tint_rgb(inst.tint, biome_fog);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let color = [byte(inst.color[0] * tint[0]), byte(inst.color[1] * tint[1]), byte(inst.color[2] * tint[2]), byte(inst.color[3])];
        let light = inst.emissive.then_some(15 << 4);
        let d = [pos[0] - eye[0], pos[1] - eye[1], pos[2] - eye[2]];
        items.push(Item { dist: d[0] * d[0] + d[1] * d[1] + d[2] * d[2], slot, additive: inst.additive, inst: PInstance::new(pos, inst.half_size, uv, color, light, Shape::Billboard).with_rotation(inst.rot) });
    }
    // (alpha before additive, each far to near: a stable order, so the picture does not flicker)
    items.sort_by(|a, b| a.additive.cmp(&b.additive).then(b.dist.total_cmp(&a.dist)));
    let mut batch = Batch::default();
    for it in items {
        batch.push_blend(it.slot, if it.additive { RunBlend::Additive } else { RunBlend::Alpha }, it.inst);
    }
    batch
}

impl Run {
    /// The frame's particles for the GPU pass (None without particles), from the camera that draws the view: `aspect` and `far_min` are the ones its matrices
    /// were made with, `anchor` / `bias` the render space's origin and the rows under world y 0.
    pub fn particles(&mut self, cam: &Camera, aspect: f32, far_min: f32, anchor: (i32, i32), bias: i32) -> Option<Arc<StudioParticles>> {
        let set = self.set.clone()?;
        if self.sim.quality() == Quality::Off {
            return None;
        }
        let instances = self.instances();
        let biome_fog = self.env.biome_fog;
        if self.atlas.as_ref().is_none_or(|a| a.key != self.atlas_key) {
            self.atlas = Some(make_atlas(&set, self.atlas_key));
        }
        let atlas = self.atlas.as_ref()?;
        let (eye, _, _) = cam.view();
        let batch = build_batch(&instances, &set, &atlas.strips, eye, anchor, bias, biome_fog);
        let (view, proj) = cam.view_proj_far(aspect, far_min);
        Some(Arc::new(StudioParticles { batch, view, proj, billboard: billboard(cam), textures: Some(atlas.textures.clone()) }))
    }

    /// How dark the preview is at the clock of the controls (the Studio's picture follows the Time slider).
    pub fn darkness(&self) -> f32 {
        darkness(self.settings.time)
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
    pub bands: &'a [(u32, f32, u32)],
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
            ui.label("Time").on_hover_text("Which emitters and fogs run (their time conditions). The light of the picture follows the clock");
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
        // the same rev keeps the particles, and so does a new one of the same emitters and profiles (only numbers changed); other emitters start again
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings: Settings { wind: 2.0, ..Settings::default() } }));
        assert_eq!(run.sim.particles.len(), n);
        run.configure(Some(Feed { set: set.clone(), rev: 2, settings: Settings::default() }));
        assert_eq!(run.sim.particles.len(), n);
        run.configure(Some(Feed { set: Arc::new(strip_set()), rev: 3, settings: Settings::default() }));
        assert_eq!(run.sim.particles.len(), 0);
        run.configure(Some(Feed { set: set.clone(), rev: 4, settings: Settings::default() }));
        run.configure(None);
        assert!(!run.active());
        assert!(run.instances().is_empty());
        // quality Off or particles off: no particles, and nothing else breaks
        run.configure(Some(Feed { set, rev: 5, settings: Settings { particles: false, ..Settings::default() } }));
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

    fn test_strip(frames: u32, h: u32, shade: u8) -> Vec<u8> {
        let w = frames * h;
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            let px: Vec<u8> = (0..w * h).flat_map(|i| [shade, (i % w / h * 30) as u8, 9, 255]).collect();
            wr.write_image_data(&px).unwrap();
        }
        out
    }

    /// A set of one profile with a strip emitter (4 frames of 8 px), a second strip emitter (2 frames of 16 px) and a vanilla-frame emitter.
    fn strip_set() -> AtmosSet {
        use mc_content::atmos::def::{Blend, EmitterDef, ProfileDef};
        let a = EmitterDef { sprite: "a".into(), frames: 4, ..EmitterDef::default() };
        let b = EmitterDef { sprite: "b".into(), frames: 2, blend: Blend::Additive, ..EmitterDef::default() };
        let c = EmitterDef { sprite: "vanilla:17".into(), frames: 3, ..EmitterDef::default() };
        let profile = ProfileDef { name: "S".into(), biomes: vec!["forest".into()], emitters: vec!["a".into(), "b".into(), "c".into()], ..ProfileDef::default() };
        let (sa, sb) = (test_strip(4, 8, 10), test_strip(2, 16, 200));
        let entries = mc_content::atmos::pack_entries("s", &profile, &[("a", &a), ("b", &b), ("c", &c)], &[("a", &sa), ("b", &sb)]).unwrap();
        let set = AtmosSet::from_entries("t", &entries);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        set
    }

    fn inst(emitter: usize, pos: [f64; 3], frame: u32, additive: bool, emissive: bool) -> Instance {
        Instance { pos, half_size: 0.1, color: [1.0, 0.5, 0.25, 0.8], frame, rot: 0.0, emitter, tint: Tint::None, additive, emissive }
    }

    #[test]
    fn the_strips_are_stacked_into_one_atlas_with_their_places() {
        let set = strip_set();
        let (atlas, strips) = build_atlas(&set);
        let (w, h, rgba) = atlas.expect("an atlas");
        // a is 32 x 8, b is 32 x 16: 32 wide, 24 high; the vanilla emitter has no strip
        assert_eq!((w, h, rgba.len()), (32, 24, 32 * 24 * 4));
        assert_eq!(strips.len(), 3);
        assert_eq!(strips[0], Some(StripUv { rect: [0.0, 0.0, 1.0, 8.0 / 24.0], frames: 4 }));
        assert_eq!(strips[1], Some(StripUv { rect: [0.0, 8.0 / 24.0, 1.0, 1.0], frames: 2 }));
        assert_eq!(strips[2], None);
        // the pixels went where the rects say: a's red is 10, b's is 200
        assert_eq!(rgba[0], 10);
        assert_eq!(rgba[(8 * 32) * 4], 200);
        // frame 3 of a (x 24..32) has green 90, frame 1 of b (x 16..32) has green 30
        assert_eq!(rgba[(5 * 32 + 25) * 4 + 1], 90);
        assert_eq!(rgba[((8 + 3) * 32 + 20) * 4 + 1], 30);
        // no strips at all: no atlas
        let none = AtmosSet::default();
        assert_eq!(build_atlas(&none), (None, vec![]));
    }

    #[test]
    fn the_batch_is_alpha_then_additive_far_to_near_with_the_right_textures_and_light() {
        let set = strip_set();
        let (_, strips) = build_atlas(&set);
        let eye = [0.0, 0.0, 0.0];
        // render space = world - anchor; anchor (10, 20), no bias
        let instances = vec![
            inst(0, [10.0 + 1.0, 0.0, 20.0], 1, false, false),  // alpha, near
            inst(1, [10.0 + 2.0, 0.0, 20.0], 0, true, false),   // additive
            inst(0, [10.0 + 5.0, 0.0, 20.0], 3, false, false),  // alpha, far
            inst(2, [10.0 + 3.0, 0.0, 20.0], 1, false, true),   // vanilla frame 18, emissive, alpha, middle
        ];
        let batch = build_batch(&instances, &set, &strips, eye, (10, 20), 0, [0.7, 0.8, 1.0]);
        assert_eq!(batch.len(), 4);
        let xs: Vec<f32> = batch.instances.iter().map(|i| i.pos[0]).collect();
        assert_eq!(xs, vec![5.0, 3.0, 1.0, 2.0], "alpha far to near, then the additive");
        let runs: Vec<(TextureSlot, u32, RunBlend)> = batch.runs.iter().map(|r| (r.texture, r.count, r.blend)).collect();
        assert_eq!(runs, vec![(TextureSlot::Content, 1, RunBlend::Alpha), (TextureSlot::Sheet, 1, RunBlend::Alpha), (TextureSlot::Content, 1, RunBlend::Alpha), (TextureSlot::Content, 1, RunBlend::Additive)]);
        // vanilla:17 + frame 1 = cell 18: column 2, row 1 of the 16 x 16 sheet
        assert_eq!(batch.instances[1].uv, [2.0 / 16.0, 3.0 / 16.0, 1.0 / 16.0, 2.0 / 16.0]);
        assert_eq!(batch.instances[1].own_light(), Some(15 << 4), "emissive: full block light");
        assert_eq!(batch.instances[0].own_light(), None);
        // frame 3 of a 4-frame strip: the last quarter of its width; and the colour is the sprite's colour times its alpha as the fade left it
        let u = batch.instances[0].uv;
        assert!((u[0] - 0.75).abs() < 1e-6 && (u[1] - 1.0).abs() < 1e-6 && u[2] == 0.0);
        assert_eq!(batch.instances[0].color, [255, 128, 64, 204]);
        // the bias moves the rows (render y = world y + bias)
        let b2 = build_batch(&instances[..1], &set, &strips, eye, (10, 20), 128, [0.0; 3]);
        assert_eq!(b2.instances[0].pos[1], 128.0);
        // an emitter whose strip is missing is left out, and an empty frame makes an empty batch
        let b3 = build_batch(&instances[..1], &set, &[None, None, None], eye, (10, 20), 0, [0.0; 3]);
        assert!(b3.is_empty());
        assert!(build_batch(&[], &set, &strips, eye, (0, 0), 0, [0.0; 3]).is_empty());
    }

    #[test]
    fn the_billboard_vectors_follow_the_camera() {
        // looking north (yaw 0, pitch 0): the screen's left is -x... the shader's left vector is (-1, 0, 0) negated right = (-1, 0, 0), up is +y
        let mut cam = Camera::framing(CamMode::Fly, 64.0);
        cam.yaw = 0.0;
        cam.pitch = 0.0;
        let v = billboard(&cam);
        assert!((v.dx + 1.0).abs() < 1e-6 && v.dz.abs() < 1e-6 && (v.dy - 1.0).abs() < 1e-6 && v.forwards.abs() < 1e-6 && v.sideways.abs() < 1e-6, "{v:?}");
        // looking east: right is +z, so the left vector is -z
        cam.yaw = std::f32::consts::FRAC_PI_2;
        let v = billboard(&cam);
        assert!(v.dx.abs() < 1e-6 && (v.dz + 1.0).abs() < 1e-6 && (v.dy - 1.0).abs() < 1e-6, "{v:?}");
        // looking down the up vector leans forward (it has a horizontal part), the left vector stays horizontal
        cam.yaw = 0.0;
        cam.pitch = -std::f32::consts::FRAC_PI_4;
        let v = billboard(&cam);
        assert!(v.dy > 0.0 && v.dy < 1.0 && v.sideways.abs() > 0.1);
    }

    #[test]
    fn the_picture_darkens_with_the_clock_like_the_game_sky() {
        assert!(darkness(6000) < 1e-6, "noon is bright");
        assert!(darkness(18000) > 0.99, "midnight is dark");
        let dusk = darkness(12500);
        assert!(dusk > 0.2 && dusk < 0.95, "dusk is in between ({dusk})");
        // morning and evening mirror each other, and the clock wraps
        assert!((darkness(1000) - darkness(11000)).abs() < 0.01);
        assert_eq!(darkness(30000), darkness(6000));
        assert!(darkness(0) < 0.2, "sunrise is nearly day");
    }

    #[test]
    fn the_run_hands_the_gpu_a_batch_with_the_atlas_and_nothing_when_off() {
        let (region, _) = bed();
        let set = set_with(["forest", "ice_plains"]);
        let mut run = Run::default();
        let cam = Camera::framing(CamMode::Fly, 64.0);
        assert!(run.particles(&cam, 1.5, 0.0, (-16, -16), 0).is_none(), "no set, no particles");
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings: Settings::default() }));
        let world = StudioAtmosWorld { region: &region, bands: &[] };
        for _ in 0..120 {
            run.tick(&world, [4.0, 66.0, 8.0]);
        }
        let sp = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).expect("particles");
        assert!(sp.batch.len() > 20, "{}", sp.batch.len());
        let tex = sp.textures.as_ref().unwrap();
        assert!(tex.sheet.is_some());
        // the same set keeps the same textures revision (a new rev with the same pictures too: nothing to upload again)
        let again = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).unwrap();
        assert_eq!(again.textures.as_ref().unwrap().rev, tex.rev);
        run.configure(Some(Feed { set, rev: 2, settings: Settings::default() }));
        run.tick(&world, [4.0, 66.0, 8.0]);
        let fresh = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).unwrap();
        assert_eq!(fresh.textures.as_ref().unwrap().rev, tex.rev);
        // quality Off: nothing
        run.configure(Some(Feed { set: run.set.clone().unwrap(), rev: 2, settings: Settings { particles: false, ..Settings::default() } }));
        run.tick(&world, [4.0, 66.0, 8.0]);
        assert!(run.particles(&cam, 1.5, 0.0, (-16, -16), 0).is_none());
        // the stand-in sheet has a soft disc in every cell
        let (w, h, px) = fallback_sheet();
        assert_eq!((w, h), (256, 256));
        assert!(px[(8 * 256 + 8) * 4 + 3] > 240 && px[3] < 40, "opaque in the middle of a cell, clear at its corner");
    }

    #[test]
    fn a_tweak_keeps_the_run_and_the_atlas_but_new_strips_rebuild_them() {
        let (region, _) = bed();
        let world = StudioAtmosWorld { region: &region, bands: &[] };
        let cam = Camera::framing(CamMode::Fly, 64.0);
        let set = set_with(["forest", "ice_plains"]);
        let mut run = Run::default();
        run.configure(Some(Feed { set: set.clone(), rev: 1, settings: Settings::default() }));
        for _ in 0..120 {
            run.tick(&world, [4.0, 66.0, 8.0]);
        }
        let alive = run.sim.particles.len();
        assert!(alive > 0);
        // a changed number (dragging a value): a new rev, the same emitters: the particles go on
        let mut tweaked = (*set).clone();
        tweaked.emitters[0].def.rate += 1.0;
        run.configure(Some(Feed { set: Arc::new(tweaked), rev: 2, settings: Settings::default() }));
        assert_eq!((run.rev, run.sim.particles.len()), (2, alive));
        // another set of emitters: a fresh run
        run.configure(Some(Feed { set: Arc::new(strip_set()), rev: 3, settings: Settings::default() }));
        assert!(run.sim.particles.is_empty());
        // the atlas is built once for the same strips, whatever the rev, and again for another picture
        let s1 = strip_set();
        let mut run = Run::default();
        run.configure(Some(Feed { set: Arc::new(s1.clone()), rev: 1, settings: Settings::default() }));
        let a = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).unwrap().textures.as_ref().unwrap().rev;
        let mut s2 = s1.clone();
        s2.emitters[0].def.rate += 1.0;
        run.configure(Some(Feed { set: Arc::new(s2), rev: 2, settings: Settings::default() }));
        let b = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).unwrap().textures.as_ref().unwrap().rev;
        assert_eq!(a, b, "the same strips are not uploaded again");
        let mut s3 = s1.clone();
        s3.emitters[0].texture = Some(test_strip(4, 8, 99));
        run.configure(Some(Feed { set: Arc::new(s3), rev: 3, settings: Settings::default() }));
        let c = run.particles(&cam, 1.5, 0.0, (-16, -16), 0).unwrap().textures.as_ref().unwrap().rev;
        assert!(c > b, "another picture is");
    }

    #[test]
    fn a_band_biomes_own_fog_colour_is_the_biome_fog_of_the_preview() {
        use mc_core::band_cells::BiomeCells;
        let mut cells = BiomeCells::new();
        cells.set(3, 64, 3, 40);
        let c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [1; 256], origin: 0, cells: Some(Arc::new(cells)), y0: 0 };
        let mut region = Region::new(0, 0, 1);
        region.set(Arc::new(c));
        let bands = [(40u32, 0.5f32, 0x336699u32), (41, 0.5, 0)];
        let w = StudioAtmosWorld { region: &region, bands: &bands };
        let got = w.biome_fog(3, 64, 3).expect("the band's fog colour");
        assert!((got[0] - 0.2).abs() < 1e-6 && (got[1] - 0.4).abs() < 1e-6 && (got[2] - 0.6).abs() < 1e-6, "{got:?}");
        assert_eq!(w.biome_fog(4, 64, 3), None, "outside the band");
        assert_eq!(w.biome_fog(100, 64, 3), None, "no chunk");
        let none = StudioAtmosWorld { region: &region, bands: &[(40, 0.5, 0)] };
        assert_eq!(none.biome_fog(3, 64, 3), None, "a colour of 0 is none, as in the game");
        // and the run reads it
        let set = set_with(["forest", "ice_plains"]);
        let mut run = Run::default();
        run.configure(Some(Feed { set, rev: 1, settings: Settings::default() }));
        run.tick(&w, [3.5, 64.5, 3.5]);
        assert!((run.env.biome_fog[2] - 0.6).abs() < 1e-6);
        run.tick(&w, [4.5, 64.5, 3.5]);
        assert_eq!(run.env.biome_fog, Env::default().biome_fog);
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
