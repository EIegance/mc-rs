//! The particle system of the client: `ParticleManager` (`EffectRenderer`) with its four layers, and `WorldRenderer`'s
//! `addParticle` factory (`tryAddParticle`: the particle names, the 16-block cull around the camera, the particles
//! option). Layer 0 is the `particles.png` sheet, 1 the block atlas, 2 the items, 3 the lit ones drawn after the
//! entities (`renderLit`). Each layer keeps at most 4000 particles (the oldest goes first).
//!
//! The tick and the render follow `ParticleManager.tick` / `render` / `renderLit`; the ways particles come about are in
//! [`events`] (the world events and entity statuses the client gets) and [`display`] (`randomDisplayTick` of the
//! blocks around the player, `handleBlockBreaking`, `handleBlockMining`).
//!
//! Unseeded in vanilla: the particle draws come from the manager's own `JavaRandom`, the world's Random is not drawn.
//!
//! VK12: the drawing goes through a [`sink::ParticleSink`] (the manager decides what is drawn, the sink how): the GL sink is the vanilla
//! tesselator path, the Vulkan one (`vk_sink`) makes instanced billboards.
//!
//! VK-P (not vanilla): `particle_amount_<group>`, `potion_particles` and `far_block_particles` drop a share of the particles after they
//! are made (see [`ParticleManager::admitted`]); the defaults keep them all.

pub mod display;
pub mod events;
pub mod fireworks;
pub mod fx;
pub mod kinds;
pub mod rain;
pub mod scene;
pub mod sink;
#[cfg(feature = "vulkan")]
pub mod dump;
#[cfg(feature = "vulkan")]
pub mod vk_sink;
#[cfg(test)]
mod amount_tests;
#[cfg(test)]
mod block_sprite_tests;
#[cfg(test)]
mod atlas_uv_tests;
#[cfg(test)]
mod cull_tests;
#[cfg(test)]
mod emitter_tests;
#[cfg(test)]
mod event_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod hit_box_tests;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod void_tests;

use crate::atlas::Atlas;
use crate::render_world::Colormaps;
use crate::Ctx;
use fx::{LightFn, Particle, Rnd, Surface, ViewVectors};
use kinds::{Kind, PlayerView, Spawn};
use mc_core::world::EntityEvent;
use mc_core::world::World;
use mc_jvm::JavaRandom;
use sink::{LayerBatch, ParticleInstance, ParticleSink};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// The particles the culling tested and skipped since start-up (the diff harness checks that it really skipped some).
pub static CULL_TESTED: AtomicU64 = AtomicU64::new(0);
pub static CULL_CULLED: AtomicU64 = AtomicU64::new(0);

/// `ParticleManager.add`: the most particles one layer keeps.
pub const MAX_PER_LAYER: usize = 4000;

/// VK-P (not vanilla): the particles the amount options judged, and the ones they dropped, since start-up (`MC_GFX_BENCH`'s figures).
pub static AMOUNT_TESTED: AtomicU64 = AtomicU64::new(0);
pub static AMOUNT_DROPPED: AtomicU64 = AtomicU64::new(0);
/// VK-P: the bench's percentage (`MC_GFX_BENCH=particle_amount=<p>`): `BENCH_NONE` takes the options' amounts.
const BENCH_NONE: u8 = u8::MAX;
static BENCH_PERCENT: AtomicU8 = AtomicU8::new(BENCH_NONE);
static BENCH_OFF: AtomicU8 = AtomicU8::new(0);
/// VK-P: `far_block_particles` (off): the block chips farther than this many blocks from the camera are dropped.
pub const FAR_BLOCK_DISTANCE: f64 = 8.0;

/// The bench's "off" percentage (the "on" state is the options' amounts, 100 by default).
pub fn set_bench_off_percent(p: u8) {
    BENCH_OFF.store(p, Ordering::Relaxed);
}

/// The bench's switch: on = the options' amounts, off = the percentage set by [`set_bench_off_percent`].
pub fn bench_switch(on: bool) {
    BENCH_PERCENT.store(if on { BENCH_NONE } else { BENCH_OFF.load(Ordering::Relaxed) }, Ordering::Relaxed);
}

/// The (judged, dropped) counts of the amount options since start-up.
pub fn amount_counts() -> (u64, u64) {
    (AMOUNT_TESTED.load(Ordering::Relaxed), AMOUNT_DROPPED.load(Ordering::Relaxed))
}

/// The particle groups of the amount options (`particle_amount_<group>`), in the order of `gfx_options::PARTICLE_GROUPS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    BlockBreak,
    Explosion,
    Smoke,
    Water,
    Potion,
    Crit,
    Portal,
    Redstone,
    Flame,
    Other,
}

/// The group of a particle by its factory name (the names of `WorldRenderer.spawnParticle`; the block chips are `tilecrack`).
pub fn group_of(name: &str) -> Group {
    match name {
        n if n.starts_with("tilecrack") => Group::BlockBreak,
        "explode" | "largeexplode" | "hugeexplosion" => Group::Explosion,
        "smoke" | "largesmoke" => Group::Smoke,
        "bubble" | "splash" | "wake" | "suspended" | "dripWater" | "dripLava" => Group::Water,
        "spell" | "instantSpell" | "mobSpell" | "mobSpellAmbient" | "witchMagic" => Group::Potion,
        "crit" | "magicCrit" => Group::Crit,
        "portal" => Group::Portal,
        "reddust" => Group::Redstone,
        "flame" | "lava" => Group::Flame,
        _ => Group::Other,
    }
}

/// What the factory did with a particle: `Gone` (not made: the cull or the option, as vanilla's null), `Dropped` (made with every draw,
/// then not added: the amount options) or `Kept` at its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    Gone,
    Dropped,
    Kept((usize, usize)),
}

/// The state the factory reads: the camera (the player's eye, `minecraft.camera`) and `options.particles` (0 all,
/// 1 decreased, 2 minimal).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub camera: (f64, f64, f64),
    pub particles: i32,
}

pub struct ParticleManager {
    layers: [std::collections::VecDeque<Box<Particle>>; 4],
    /// `ParticleManager.random` (the block-mining chips).
    rnd: JavaRandom,
    /// The client world's Random (`world.random`: the option's `nextInt(3)`, witch magic's colour, the displays and the
    /// world events). The port keeps its own, so the simulation's Random is not drawn by the client's particles.
    wrnd: JavaRandom,
    /// `Math.random()` of the particles' constructors and ticks.
    pub math: JavaRandom,
    /// The seeds of the particles' own Randoms (`new Random()` at their construction).
    seeder: JavaRandom,
    /// The next particles' seeds when a scene pins them (D178); the seeder is used when it is empty.
    pub own_seeds: std::collections::VecDeque<i64>,
    /// The ages the next particles are frozen at (a scene's `age`), in creation order.
    pub pin_ages: std::collections::VecDeque<i32>,
    /// A scene's particles start as if ticked once: `lastX / Y / Z` are their position.
    pub pin_last_pos: bool,
    pub settings: Settings,
    /// The factory names that are not ported, each reported once.
    reported: BTreeSet<String>,
    /// `ClientWorld.playSound(..., false)` calls the random displays and the rain made this tick (D213): the game plays them on
    /// the sound engine, with the camera's distance check.
    pub sounds: Vec<ClientSound>,
    /// `GameRenderer.random` (reseeded each tick by `tickRain`) and `GameRenderer.weatherSoundAttempts`.
    rain_random: JavaRandom,
    weather_sound_attempts: i32,
    /// The `FireworksParticles.Starter`s alive (see [`fireworks`]).
    starters: Vec<fireworks::Starter>,
    /// The boxes of the entities an `EmitterParticle` may follow, by network id: (x, min y, z, width, height). The game fills it
    /// before the particles tick (the server's entities are not in the world).
    pub emit_boxes: std::collections::HashMap<i32, (f64, f64, f64, f32, f32)>,
    /// VK-P: `particle_amount_<group>`, `potion_particles`, `far_block_particles` as the client started (a snapshot).
    pub opts: crate::gfx_options::ParticleOptions,
    /// VK-UI: the `gfx_options::epoch` `opts` was read at (the in-game screens change the amounts; the manager looks again when it moved).
    opts_epoch: u64,
    /// VK-P: the keep / drop draws of the amounts. Its own Random: the world's and the particles' streams are vanilla's whatever it does.
    keep_rnd: JavaRandom,
    /// VK12: where the particles are drawn (the GL tesselator path unless the renderer installs another).
    pub sink: Box<dyn ParticleSink>,
    /// LIVE-GFX: `sink` was chosen while the native particle pass / the native terrain were (not) in use (`particle_path`, `terrain_path` change
    /// between frames).
    sink_native: (bool, bool),
    /// VK12: the ticks so far (the key of the sink's per-tick light cache).
    light_epoch: u32,
    /// VK12: the instances of the layer being drawn (kept between frames: no allocation per frame).
    scratch: Vec<ParticleInstance>,
    /// ATM-2 (not vanilla): the biome atmosphere's particles of the frame, set by the game before `render` and handed to the sink just before its
    /// flush. Empty (always, with the atmosphere off) it changes nothing.
    pub content: Vec<crate::atmos_client::ContentParticle>,
    /// ATM-2: the content atlas (generation, image) the `content` particles sample.
    pub content_atlas: Option<(u64, std::sync::Arc<crate::atmos_client::ContentAtlas>)>,
    /// CPU audit 1123 #8: what the particles of layer 1 draw from, distilled (the distinct block sprite names, and whether one has no block sprite),
    /// rebuilt on the next frame's read after the layer changed (`l1_dirty`: an add, a tick, a clear), so the frame walks a handful of names, not
    /// every particle.
    l1_surfaces: Vec<Option<&'static str>>,
    l1_foreign: bool,
    l1_dirty: bool,
}

/// One `ClientWorld.playSound(x, y, z, name, volume, pitch, false)` a particle-side routine asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClientSound {
    pub name: &'static str,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub volume: f32,
    pub pitch: f32,
    /// `ignoreDistance` (the fireworks: heard up to 20 x 16 blocks away, late by the distance).
    pub far: bool,
}

impl ParticleManager {
    /// Whether render layer `l` (0 the sheet, 1 the blocks atlas, 2 the items atlas, 3 the lit ones) holds a particle.
    pub fn layer_has(&self, l: usize) -> bool {
        !self.layers[l].is_empty()
    }

    /// SOD-8: the animated sprites of the blocks atlas the particles of layer 1 draw from (`anim_lazy`'s bits); every sprite when a particle there
    /// does not say which sprite it has.
    pub fn animated_block_sprites(&mut self) -> u64 {
        if self.l1_dirty {
            self.l1_dirty = false;
            self.l1_foreign = false;
            self.l1_surfaces.clear();
            for p in self.layers[1].iter() {
                match p.surface {
                    fx::Surface::Block(name) => {
                        // (the particles of one break share one name; a few names at most)
                        if !self.l1_surfaces.iter().any(|n| n.map(str::as_ptr) == name.map(str::as_ptr) && n.map(str::len) == name.map(str::len)) {
                            self.l1_surfaces.push(name);
                        }
                    }
                    _ => {
                        self.l1_foreign = true;
                        break;
                    }
                }
            }
        }
        if self.l1_foreign {
            return crate::anim_lazy::ALL;
        }
        crate::anim_lazy::mask_of_names(self.l1_surfaces.iter().copied())
    }

    /// The reference of [`ParticleManager::animated_block_sprites`]: the walk over every particle.
    #[cfg(test)]
    fn animated_block_sprites_walk(&self) -> u64 {
        if self.layers[1].iter().any(|p| !matches!(p.surface, fx::Surface::Block(_))) {
            return crate::anim_lazy::ALL;
        }
        crate::anim_lazy::mask_of_names(self.layers[1].iter().map(|p| match p.surface {
            fx::Surface::Block(name) => name,
            _ => None,
        }))
    }

    pub fn new(seed: i64) -> Self {
        Self {
            layers: Default::default(),
            rnd: JavaRandom::new(seed),
            wrnd: JavaRandom::new(seed ^ 0x7777_7777),
            math: JavaRandom::new(seed ^ 0x5DEE_CE66),
            seeder: JavaRandom::new(seed ^ 0x1234_5678),
            own_seeds: std::collections::VecDeque::new(),
            pin_ages: std::collections::VecDeque::new(),
            pin_last_pos: false,
            settings: Settings { camera: (0.0, 0.0, 0.0), particles: 0 },
            reported: BTreeSet::new(),
            sounds: Vec::new(),
            rain_random: JavaRandom::new(0),
            weather_sound_attempts: 0,
            starters: Vec::new(),
            emit_boxes: std::collections::HashMap::new(),
            opts: crate::gfx_options::particle_options(),
            opts_epoch: crate::gfx_options::epoch(),
            keep_rnd: JavaRandom::new(seed ^ 0x6B65_6570),
            sink: sink::default_sink(),
            sink_native: (crate::vk_backend::particles_native(), crate::vk_backend::terrain_active()),
            light_epoch: 0,
            scratch: Vec::new(),
            content: Vec::new(),
            content_atlas: None,
            l1_surfaces: Vec::new(),
            l1_foreign: false,
            l1_dirty: true,
        }
    }

    /// `ParticleManager.setWorld`: every layer is emptied (a new world starts without the old one's particles).
    pub fn clear(&mut self) {
        for l in self.layers.iter_mut() {
            l.clear();
        }
        self.l1_dirty = true;
    }

    /// A `world.playSound(x, y, z, name, volume, pitch, false)` of a display tick or the rain.
    pub(crate) fn hear(&mut self, name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32) {
        self.sounds.push(ClientSound { name, x, y, z, volume, pitch, far: false });
    }

    /// A `world.playSound(x, y, z, name, volume, pitch, true)` (`ignoreDistance`).
    pub(crate) fn hear_far(&mut self, name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32) {
        self.sounds.push(ClientSound { name, x, y, z, volume, pitch, far: true });
    }

    /// The number of particles in each layer (`getDebugInfo`).
    pub fn counts(&self) -> [usize; 4] {
        [self.layers[0].len(), self.layers[1].len(), self.layers[2].len(), self.layers[3].len()]
    }

    /// The live particles by kind name (a debug figure for the scripted checks).
    pub fn kind_histogram(&self) -> String {
        let mut h: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for p in self.layers.iter().flatten() {
            let n = format!("{:?}", p.kind);
            let mut n = n.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string();
            // (a depth-suspended particle with the happy villager's cell, row 2 column 5, is named for it: the bone meal's sparkles)
            if n == "DepthSuspend" && p.sprite_row == 2 && p.sprite_column == 5 {
                n = "HappyVillager".to_string();
            }
            *h.entry(n).or_default() += 1;
        }
        h.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(",")
    }

    /// The number of live "crit" particles (an arrow that is critical leaves them; a debug figure for the scripted checks).
    pub fn crit_count(&self) -> usize {
        self.layers.iter().flatten().filter(|p| matches!(p.kind, Kind::Crit { .. })).count()
    }

    /// `ParticleManager.add(particle)`: into the layer of its kind, dropping the layer's oldest at the cap. Returns the
    /// particle's place (layer, index) for the caller that sets its colour after the add.
    pub fn add(&mut self, mut p: Particle) -> (usize, usize) {
        if let Some(age) = self.pin_ages.pop_front() {
            p.age = age;
        }
        if self.pin_last_pos {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
        }
        let l = kinds::atlas_type(&p.kind);
        self.l1_dirty |= l == 1;
        if self.layers[l].len() >= MAX_PER_LAYER {
            self.layers[l].pop_front();
        }
        self.layers[l].push_back(Box::new(p));
        (l, self.layers[l].len() - 1)
    }

    /// A new particle's own `Random` (`Entity.random = new Random()`): a pinned seed of the scene, else a fresh one.
    pub fn next_own(&mut self) -> JavaRandom {
        match self.own_seeds.pop_front() {
            Some(s) => JavaRandom::new(s),
            None => JavaRandom::new(self.seeder.next_long()),
        }
    }

    /// The particle at a place returned by [`ParticleManager::add`].
    pub fn at_mut(&mut self, place: (usize, usize)) -> Option<&mut Particle> {
        self.l1_dirty |= place.0 == 1;
        self.layers[place.0].get_mut(place.1).map(|b| &mut **b)
    }

    /// `ParticleManager.tick()`: every particle of each layer ticks in order; the particles a tick adds (`addParticle`
    /// from a tick) are ticked in the same pass when they land in the layer that is running, as the list grows.
    pub fn tick(&mut self, world: &mut World, player: Option<PlayerView>) {
        self.light_epoch = self.light_epoch.wrapping_add(1);
        let native = (crate::vk_backend::particles_native(), crate::vk_backend::terrain_active());
        if native != self.sink_native {
            self.sink_native = native;
            self.sink = sink::default_sink();
        }
        let epoch = crate::gfx_options::epoch();
        if epoch != self.opts_epoch {
            self.opts_epoch = epoch;
            self.opts = crate::gfx_options::particle_options();
        }
        self.tick_starters();
        self.l1_dirty |= !self.layers[1].is_empty();
        for l in 0..4 {
            let mut i = 0;
            while i < self.layers[l].len() {
                let mut spawns: Vec<Spawn> = Vec::new();
                if let Kind::Emitter { target, bx, .. } = &mut self.layers[l][i].kind {
                    if let Some(b) = self.emit_boxes.get(target) {
                        *bx = *b;
                    }
                }
                kinds::tick(&mut self.layers[l][i], world, &self.math, &mut spawns, player);
                for s in spawns {
                    match &s.spark {
                        Some(child) => self.add_spark_child(&s, child),
                        None => {
                            self.try_add(world, s.name, s.x, s.y, s.z, s.vx, s.vy, s.vz);
                        }
                    }
                }
                if self.layers[l][i].removed {
                    self.layers[l].remove(i);
                } else {
                    i += 1;
                }
            }
        }
    }

    /// `new EmitterParticle(world, target[, "magicCrit"])` added to the manager (`handleEntityAnimation` 6 / 7): the constructor's own
    /// `tick()` makes the first sparks. `velocity` is the target's. Does nothing for a target the box map does not have.
    pub fn add_emitter(&mut self, world: &mut World, target: i32, magic: bool, velocity: (f64, f64, f64)) {
        let Some(&bx) = self.emit_boxes.get(&target) else { return };
        let own = self.next_own();
        let mut p = kinds::emitter(Rnd { own: &own, math: &self.math }, target, magic, bx, velocity);
        p.rand = own;
        let mut spawns: Vec<Spawn> = Vec::new();
        kinds::tick(&mut p, world, &self.math, &mut spawns, None);
        for s in spawns {
            self.try_add(world, s.name, s.x, s.y, s.z, s.vx, s.vy, s.vz);
        }
        self.add(p);
    }

    /// `WorldRenderer.addParticle(type, x, y, z, vx, vy, vz)` (`tryAddParticle`): the particle of that name, if the
    /// particles option and the camera's distance let it be made. Returns its place.
    #[allow(clippy::too_many_arguments)]
    pub fn try_add(&mut self, world: &mut World, name: &str, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Option<(usize, usize)> {
        match self.try_make(world, name, x, y, z, vx, vy, vz) {
            Made::Kept(place) => Some(place),
            Made::Gone | Made::Dropped => None,
        }
    }

    /// [`ParticleManager::try_add`] with the outcome of the amount options (VK-P): a dropped particle is made with every draw of its
    /// construction and then not added, so the callers' draws after a made particle still happen (`Made::Gone` is vanilla's null).
    #[allow(clippy::too_many_arguments)]
    pub fn try_make(&mut self, world: &mut World, name: &str, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Made {
        let mut particles = self.settings.particles;
        if particles == 1 && self.wrnd.next_int_bounded(3) == 0 {
            particles = 2;
        }
        let cam = self.settings.camera;
        let (dx, dy, dz) = (cam.0 - x, cam.1 - y, cam.2 - z);
        // the explosions are made whatever the option and the distance
        match name {
            "hugeexplosion" => {
                let own = self.next_own();
                let mut p = kinds::huge_explosion(Rnd { own: &own, math: &self.math }, x, y, z);
                p.rand = own;
                return self.keep_add(name, (x, y, z), p);
            }
            "largeexplode" => {
                let own = self.next_own();
                let mut p = kinds::large_explosion(Rnd { own: &own, math: &self.math }, x, y, z, vx);
                p.rand = own;
                return self.keep_add(name, (x, y, z), p);
            }
            // `FireworksParticles.Spark` (a rocket's trail): made whatever the option and the distance
            "fireworksSpark" => {
                let own = self.next_own();
                let mut p = kinds::firework_spark(Rnd { own: &own, math: &self.math }, x, y, z, vx, vy, vz);
                p.rand = own;
                return self.keep_add(name, (x, y, z), p);
            }
            _ => {}
        }
        if dx * dx + dy * dy + dz * dz > 16.0 * 16.0 {
            return Made::Gone;
        }
        if particles > 1 {
            return Made::Gone;
        }
        let own = self.next_own();
        let r = Rnd { own: &own, math: &self.math };
        let p: Option<Particle> = if name == "bubble" {
            Some(kinds::water_bubble(r, x, y, z, vx, vy, vz))
        } else if name == "suspended" {
            Some(kinds::suspended(r, x, y, z, vx, vy, vz))
        } else if name == "depthsuspend" || name == "townaura" {
            Some(kinds::depth_suspend(r, x, y, z, vx, vy, vz))
        } else if name == "crit" {
            Some(kinds::crit(world, r, x, y, z, vx, vy, vz, 1.0))
        } else if name == "magicCrit" {
            let mut p = kinds::crit(world, r, x, y, z, vx, vy, vz, 1.0);
            p.set_color(p.red * 0.3, p.green * 0.8, p.blue);
            p.increment_sprite_row();
            Some(p)
        } else if name == "smoke" {
            Some(kinds::smoke(r, x, y, z, vx, vy, vz, 1.0))
        } else if name == "mobSpell" || name == "mobSpellAmbient" {
            let mut p = kinds::spell(r, x, y, z, 0.0, 0.0, 0.0);
            if name == "mobSpellAmbient" {
                p.set_alpha(0.15);
            }
            p.set_color(vx as f32, vy as f32, vz as f32);
            Some(p)
        } else if name == "spell" {
            Some(kinds::spell(r, x, y, z, vx, vy, vz))
        } else if name == "instantSpell" {
            let mut p = kinds::spell(r, x, y, z, vx, vy, vz);
            p.kind = Kind::Spell { misc_tex_offset: 144 };
            Some(p)
        } else if name == "witchMagic" {
            let mut p = kinds::spell(r, x, y, z, vx, vy, vz);
            p.kind = Kind::Spell { misc_tex_offset: 144 };
            let c = self.wrnd.next_float() * 0.5 + 0.35;
            p.set_color(1.0 * c, 0.0 * c, 1.0 * c);
            Some(p)
        } else if name == "note" {
            Some(kinds::note(r, x, y, z, vx, vy, vz))
        } else if name == "portal" {
            Some(kinds::portal(r, x, y, z, vx, vy, vz))
        } else if name == "enchantmenttable" {
            Some(kinds::enchanting(r, x, y, z, vx, vy, vz))
        } else if name == "explode" {
            Some(kinds::explosion(r, x, y, z, vx, vy, vz))
        } else if name == "flame" {
            Some(kinds::flame(r, x, y, z, vx, vy, vz))
        } else if name == "lava" {
            Some(kinds::lava(r, x, y, z))
        } else if name == "footstep" {
            Some(kinds::footstep(r, x, y, z))
        } else if name == "splash" {
            Some(kinds::water_splash(r, x, y, z, vx, vy, vz))
        } else if name == "wake" {
            Some(kinds::wake(r, x, y, z, vx, vy, vz))
        } else if name == "largesmoke" {
            Some(kinds::smoke(r, x, y, z, vx, vy, vz, 2.5))
        } else if name == "cloud" {
            Some(kinds::cloud(r, x, y, z, vx, vy, vz))
        } else if name == "reddust" {
            Some(kinds::redstone(r, x, y, z, 1.0, vx as f32, vy as f32, vz as f32))
        } else if name == "snowballpoof" {
            Some(kinds::item(r, x, y, z, 0.0, 0.0, 0.0, "snowball"))
        } else if name == "dripWater" {
            Some(kinds::liquid_drip(r, x, y, z, mc_core::block::Material::Water))
        } else if name == "dripLava" {
            Some(kinds::liquid_drip(r, x, y, z, mc_core::block::Material::Lava))
        } else if name == "snowshovel" {
            Some(kinds::snow_shovel(r, x, y, z, vx, vy, vz, 1.0))
        } else if name == "slime" {
            Some(kinds::item(r, x, y, z, 0.0, 0.0, 0.0, "slimeball"))
        } else if name == "heart" {
            Some(kinds::emotion(r, x, y, z, vx, vy, vz, 2.0))
        } else if name == "angryVillager" {
            let mut p = kinds::emotion(r, x, y + 0.5, z, vx, vy, vz, 2.0);
            p.set_texture_coordinates(81);
            p.set_color(1.0, 1.0, 1.0);
            Some(p)
        } else if name == "happyVillager" {
            let mut p = kinds::depth_suspend(r, x, y, z, vx, vy, vz);
            p.set_texture_coordinates(82);
            p.set_color(1.0, 1.0, 1.0);
            Some(p)
        } else if let Some(rest) = name.strip_prefix("iconcrack_") {
            // `iconcrack_<item id>[_<metadata>]`
            let mut parts = rest.splitn(2, '_');
            let id: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let meta: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let sprite = item_sprite(id, meta);
            match sprite {
                Some(s) => Some(kinds::item(r, x, y, z, vx, vy, vz, s)),
                None => {
                    report_once(&mut self.reported, name);
                    None
                }
            }
        } else if let Some(rest) = name.strip_prefix("tilecrack_") {
            // `tilecrack_<block id>_<metadata>`: a block fragment, `BlockParticle.updateColor(metadata)` (the block's own colour)
            let mut parts = rest.splitn(2, '_');
            let id: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let meta: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let sprite = crate::backport_blocks::render(id).and_then(|b| b.sprite(0, meta));
            let mut p = kinds::block(r, x, y, z, vx, vy, vz, sprite);
            display::update_color(&mut p, id, meta);
            Some(p)
        } else {
            None
        };
        match p {
            Some(mut p) => {
                p.rand = own;
                self.keep_add(name, (x, y, z), p)
            }
            None => Made::Gone,
        }
    }

    /// Adds a made particle if [`ParticleManager::admitted`] keeps it, else drops it (made, not added).
    fn keep_add(&mut self, name: &str, at: (f64, f64, f64), p: Particle) -> Made {
        if self.admitted(name, at) {
            Made::Kept(self.add(p))
        } else {
            Made::Dropped
        }
    }

    /// Whether a particle the factory has just made is kept (VK-P, not vanilla; the defaults keep all, as vanilla):
    /// `potion_particles` off drops the mob and witch swirls; `far_block_particles` off drops the block chips beyond
    /// [`FAR_BLOCK_DISTANCE`] of the camera; then `particle_amount_<group>` keeps that percentage, drawn from `keep_rnd` (no draw at
    /// 0 or 100 per cent).
    pub(crate) fn admitted(&mut self, name: &str, at: (f64, f64, f64)) -> bool {
        AMOUNT_TESTED.fetch_add(1, Ordering::Relaxed);
        let keep = self.keep_decision(name, at);
        if !keep {
            AMOUNT_DROPPED.fetch_add(1, Ordering::Relaxed);
        }
        keep
    }

    fn keep_decision(&mut self, name: &str, at: (f64, f64, f64)) -> bool {
        if !self.opts.potion_particles && matches!(name, "mobSpell" | "mobSpellAmbient" | "witchMagic") {
            return false;
        }
        let group = group_of(name);
        if group == Group::BlockBreak && !self.opts.far_block_particles {
            let cam = self.settings.camera;
            let (dx, dy, dz) = (cam.0 - at.0, cam.1 - at.1, cam.2 - at.2);
            if dx * dx + dy * dy + dz * dz > FAR_BLOCK_DISTANCE * FAR_BLOCK_DISTANCE {
                return false;
            }
        }
        let pct = match BENCH_PERCENT.load(Ordering::Relaxed) {
            BENCH_NONE => self.opts.amounts[group as usize],
            p => p,
        };
        if pct >= 100 {
            true
        } else if pct == 0 {
            false
        } else {
            (self.keep_rnd.next_int_bounded(100) as u8) < pct
        }
    }

    /// `ParticleManager.render(camera, tickDelta)`: the layers 0 to 2, each as one batch with its texture (the items one
    /// particle at a time, each binding its own image). `light` gives the packed light and brightness of a cell.
    ///
    /// With the particle culling on (`gfx_options`, not vanilla, no pixel changes) a particle whose quad lies wholly outside the view frustum
    /// gets its size set (as `render` does) but no light lookup and no instance; the GL calls of the layer stay. The particles that remain
    /// go to the [`ParticleSink`] as one batch per layer (VK12).
    pub fn render(&mut self, ctx: &mut Ctx, atlas: &Atlas, atlas_tex: u32, tick: f32, view: ViewVectors, light: &LightFn) {
        let cam = self.settings.camera;
        // (the frustum of the world camera, once for the three layers)
        let frustum = (crate::gfx_options::particle_culling() && self.layers[..3].iter().any(|l| !l.is_empty())).then(crate::frustum::Frustum::current);
        let frustum = frustum.as_ref();
        let cache_light = self.sink.caches_light();
        let epoch = self.light_epoch;
        let mut batch = std::mem::take(&mut self.scratch);
        for l in 0..3 {
            if self.layers[l].is_empty() {
                continue;
            }
            self.sink.begin_layer(ctx, l, atlas_tex, atlas);
            if l == 2 {
                // the items atlas, one batch like the other layers: each particle's sprite rectangle is looked up first
                for p in self.layers[2].iter_mut() {
                    if let Surface::Item(name) = &p.surface {
                        p.item_uv = ctx.bind_atlas_sprite(1, Some(name));
                    }
                }
                ctx.bind_atlas_sprite(1, None);
            }
            let culled = collect_layer(&mut self.layers[l], atlas, tick, view, cam, frustum, light, cache_light.then_some(epoch), &mut batch);
            self.sink.draw_layer(ctx, &LayerBatch { layer: l, view, instances: &batch });
            if frustum.is_some() {
                CULL_TESTED.fetch_add(self.layers[l].len() as u64, Ordering::Relaxed);
                CULL_CULLED.fetch_add(culled, Ordering::Relaxed);
            }
            self.sink.end_layer(ctx, l);
        }
        self.scratch = batch;
        if !self.content.is_empty() {
            let content = std::mem::take(&mut self.content);
            let atlas = self.content_atlas.as_ref().map(|(g, a)| (*g, &**a));
            self.sink.draw_content(ctx, &crate::atmos_client::ContentBatch { view, particles: &content, atlas });
            self.content = content;
            self.content.clear();
        }
        self.sink.flush(ctx);
    }

    /// `ParticleManager.renderLit`: layer 3 (the explosions, the footsteps), each particle with its own batch; the
    /// caller has the light map enabled.
    pub fn render_lit(&mut self, ctx: &mut Ctx, atlas: &Atlas, tick: f32, view: ViewVectors, light: &LightFn) {
        let cam = self.settings.camera;
        for i in 0..self.layers[3].len() {
            let texture = match self.layers[3][i].surface {
                Surface::Own(path) => Some(path),
                _ => None,
            };
            let p = &mut self.layers[3][i];
            kinds::prepare(p, tick);
            // (the lit kinds light themselves: the footprint by the brightness of its cell, the large explosion at 240)
            let inst = kinds::instance(p, atlas, tick, cam, light, 0);
            self.sink.draw_lit(ctx, texture, view, inst.as_ref());
        }
    }
}

/// One layer's particles as sink instances, in the layer's order: each particle gets its size set (`prepare`), is skipped when it lies wholly
/// outside `frustum` (the culling of VK1; returned in the count) and otherwise gives its instance, lit at `getLightLevel`. `light_epoch`
/// `Some(tick count)`: the cell light is looked up once per tick ([`kinds::light_level_cached`]). `batch` is cleared first.
#[allow(clippy::too_many_arguments)]
pub fn collect_layer(
    layer: &mut std::collections::VecDeque<Box<Particle>>,
    atlas: &Atlas,
    tick: f32,
    view: ViewVectors,
    cam: (f64, f64, f64),
    frustum: Option<&crate::frustum::Frustum>,
    light: &LightFn,
    light_epoch: Option<u32>,
    batch: &mut Vec<ParticleInstance>,
) -> u64 {
    batch.clear();
    let mut culled = 0u64;
    // VK-P bench only (MC_GFX_BENCH=particle_amount=<p>): the off side draws the first p of every 100 particles of a layer
    let bench = BENCH_PERCENT.load(Ordering::Relaxed);
    for (i, p) in layer.iter_mut().enumerate() {
        if bench != BENCH_NONE {
            AMOUNT_TESTED.fetch_add(1, Ordering::Relaxed);
            if (i % 100) as u8 >= bench {
                AMOUNT_DROPPED.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        if kinds::prepare_and_cull(p, tick, view, cam, frustum) {
            culled += 1;
            continue;
        }
        let b = match light_epoch {
            Some(epoch) => kinds::light_level_cached(p, tick, light, epoch),
            None => kinds::light_level(p, tick, light),
        };
        if let Some(inst) = kinds::instance(p, atlas, tick, cam, light, b) {
            batch.push(inst);
        }
    }
    culled
}

/// The items' sprite names for the particles of `iconcrack_<id>[_<meta>]` (`ItemParticle`: `Item.getSprite(meta)`, and the particle is
/// drawn from the items atlas): the potion's by its splash bit (`PotionItem.getSprite`), every other item's by the GUI table (what a
/// bitten apple, a worn-out tool or a thrown egg shows). None: not an item of the items atlas (the particle is not made).
pub fn item_sprite(id: i32, meta: i32) -> Option<&'static str> {
    if id == 373 {
        return Some(if meta & 16384 != 0 { "potion_bottle_splash" } else { "potion_bottle_drinkable" });
    }
    let stack = mc_core::item::ItemStack::new(id, 1, meta);
    crate::item_render::gui(&stack).filter(|g| g.atlas == 1).and_then(|g| g.sprite[0])
}

impl ParticleManager {
    /// A block event of a server that the client does not act on (reported once per block).
    pub fn report_block_event(&mut self, block: i32) {
        report_once(&mut self.reported, &format!("block event of block {block}"));
    }
}

/// Reports a factory name that is not ported (once per name): the particle is not drawn.
fn report_once(reported: &mut BTreeSet<String>, name: &str) {
    if reported.insert(name.to_string()) {
        eprintln!("particle {name}: not ported, not drawn");
    }
}

impl Default for ParticleManager {
    fn default() -> Self {
        Self::new(0)
    }
}

/// `Minecraft.tick`'s particle part for the sandbox's world `w` (after its tick): the events the world made this tick
/// (`log_changes` is on while the client ticks it), the random displays of the player's cell, then the particles' ticks.
pub fn client_tick(pm: &mut ParticleManager, w: &mut World, colors: &Colormaps, camera: (f64, f64, f64), body: Option<PlayerView>) {
    pm.settings.camera = camera;
    pm.drain_events(w, colors);
    let (px, py, pz) = (camera.0.floor() as i32, camera.1.floor() as i32, camera.2.floor() as i32);
    pm.random_display_ticks(w, px, py, pz);
    pm.tick(w, body);
}

impl ParticleManager {
    /// The world's events of the tick that the particles show (`EntityEvent`s the client takes from `World`): the world
    /// events, the explosions, the entity statuses and the note block's pitch. The others make none here.
    pub fn drain_events(&mut self, w: &mut World, colors: &Colormaps) {
        let events = std::mem::take(&mut w.entity_events);
        // (the audible events reach the sound engine through `game::audio::hear_logged`, D213; D207 had a second copy here)
        w.entity_add_log.clear();
        w.changed_blocks.clear();
        // what the world's own tick asked of a client (an arrow's trail), made as the client's entity would have
        for p in std::mem::take(&mut w.client_particles) {
            self.try_add(w, &p.name, p.pos.0, p.pos.1, p.pos.2, p.vel.0, p.vel.1, p.vel.2);
        }
        for ev in events {
            match ev {
                EntityEvent::WorldEvent { event, x, y, z, data, .. } => self.world_event(w, colors, event, x, y, z, data),
                EntityEvent::Explosion => {
                    if let Some(rec) = w.explosions.pop_front() {
                        self.explosion(w, &rec);
                    }
                }
                EntityEvent::Status { entity, status } => {
                    let target = w.entity_map.values().find(|e| e.base().network_id == entity).map(|e| {
                        let b = e.base();
                        (b.x, b.y, b.z, b.width, b.height)
                    });
                    if let Some((x, y, z, width, height)) = target {
                        if !self.entity_status(w, status, x, y, z, width, height) && status != 2 && status != 3 {
                            report_once(&mut self.reported, &format!("entity status {status}"));
                        }
                    }
                }
                // NoteBlock.doEvent: the note's pitch as the particle's x velocity, whatever the instrument (`type`)
                EntityEvent::BlockEvent { x, y, z, block: 25, data, .. } => {
                    self.try_add(w, "note", x as f64 + 0.5, y as f64 + 1.2, z as f64 + 0.5, data as f64 / 24.0, 0.0, 0.0);
                }
                _ => {}
            }
        }
    }
}
