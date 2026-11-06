//! The particle subclasses of `client/entity/particle/` (`BlockParticle`, `CloudParticle`, ... `WaterSplashParticle`):
//! their constructors (the field values, the random draws in vanilla's order), their `tick`, `getLightLevel` and
//! `render` overrides. A kind's fields that vanilla keeps on the subclass are in [`Kind`]'s variants.
//!
//! `FireworksParticles.Spark` and `.Overlay` are here ([`Kind::FireworkSpark`], [`Kind::FireworkOverlay`]); the `Starter` that makes them is
//! [`super::fireworks`]. Not ported: `EntityPickupParticle` (it draws an entity).

#![allow(clippy::too_many_arguments)] // the constructors take vanilla's argument lists

use super::fx::{LightFn, Particle, Rnd, Surface, ViewVectors};
use mc_core::block::Material;
use mc_core::world::World;
use mc_jvm::JavaRandom;
use super::sink::{rgba_bytes, ParticleInstance, Shape};

/// What a subclass adds to `Particle`. Its variant names follow the classes.
#[derive(Clone, Debug)]
pub enum Kind {
    /// `BlockParticle` (atlas 1): a fragment of a block's sprite.
    Block,
    /// `ItemParticle` (atlas 2): an item's texture.
    Item,
    Cloud { base_scale: f32 },
    Crit { base_scale: f32 },
    DepthSuspend,
    Emotion { base_scale: f32 },
    /// `EnchantingParticle`: the point it flies from (its `startX / Y / Z`).
    Enchanting { start: (f64, f64, f64) },
    Explosion,
    Flame { initial_size: f32 },
    /// `FootstepParticle` (atlas 3): its own age and `maxAge` (200).
    Footstep { max_age: i32 },
    /// `HugeExplosionParticle` (atlas 1, draws nothing): its own age and `maxAge` (8).
    HugeExplosion { max_age: i32 },
    /// `LargeExplosionParticle` (atlas 3): its own age and `maxAge`, the scale from the x velocity.
    LargeExplosion { max_age: i32, scale_factor: f32 },
    Lava { initial_size: f32 },
    LiquidDrip { water: bool, leak_time: i32 },
    Note { initial_size: f32 },
    Portal { initial_size: f32, initial: (f64, f64, f64) },
    RainSplash,
    WaterSplash,
    /// `bp_fishing` (modern `WakeParticle`, the `fishing` particle): the drops of the fish swimming to the bobber. No gravity, no ground check; the
    /// size grows and the splash frames cycle with its age.
    Wake,
    Redstone { initial_size: f32 },
    Smoke { initial_size: f32 },
    SnowShovel { initial_size: f32 },
    Spell { misc_tex_offset: i32 },
    Suspended,
    WaterBubble,
    /// `EmitterParticle` (a critical hit's sparks around its target): the target's network id, the particle name it emits
    /// (`magicCrit`) and the target's box as the manager last saw it (x, min y, z, width, height).
    Emitter { target: i32, magic: bool, bx: (f64, f64, f64, f32, f32) },
    /// `FireworksParticles.Spark` (atlas 0, the sheet's row of sparks at 160): `trail` (leaves a faded spark behind it while it is young),
    /// `flicker` (blinks in its last two thirds) and the colour it fades to (`setFade`).
    FireworkSpark { trail: bool, flicker: bool, fade: Option<(f32, f32, f32)> },
    /// `FireworksParticles.Overlay` (atlas 0): the flash of a star going off, 4 ticks, a quad that swells and fades.
    FireworkOverlay,
}

/// A particle the tick created (`World.addParticle` from inside a particle's tick): the factory name and arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub name: &'static str,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    /// A firework spark that leaves a faded copy of itself behind (`Spark.tick`): the copy's state; the factory is not asked.
    pub spark: Option<SparkChild>,
}

/// What `Spark.tick`'s trail gives the spark it leaves: its colour (the parent's current one), the colour it fades to, its flicker, and the seed
/// of its own `Random` (`new Random()`; the parent's stream stands in for the clock).
#[derive(Clone, Debug, PartialEq)]
pub struct SparkChild {
    pub color: (f32, f32, f32),
    pub fade: Option<(f32, f32, f32)>,
    pub flicker: bool,
    pub seed: i64,
}

impl Spawn {
    /// A particle the factory makes (`World.addParticle(name, x, y, z, vx, vy, vz)`).
    pub fn named(name: &'static str, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Self {
        Spawn { name, x, y, z, vx, vy, vz, spark: None }
    }
}

/// The nearest player to a cloud (`World.getNearestPlayer(entity, 2.0)`): its position, its box's bottom and its
/// y velocity.
#[derive(Clone, Copy, Debug)]
pub struct PlayerView {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub min_y: f64,
    pub velocity_y: f64,
}

/// The atlas a kind draws from (`getAtlasType`): 0 the particle sheet, 1 the block atlas, 2 the items, 3 the lit pass.
pub fn atlas_type(kind: &Kind) -> usize {
    match kind {
        Kind::Block | Kind::HugeExplosion { .. } => 1,
        Kind::Item => 2,
        Kind::Footstep { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. } => 3,
        _ => 0,
    }
}

fn f(v: f32) -> f64 {
    v as f64
}

/// `(float)(Math.random() * 0.3F)` style scatter: a double scaled by a float constant, cast to float.
fn scaled_f32(r: f64, k: f32) -> f32 {
    (r * f(k)) as f32
}

/// `MathHelper` clamp of a fade `(age + tickDelta) / lifetime * 32`: the size factor `Smoke.render` and kin use.
fn fade32(age: i32, tick: f32, lifetime: i32) -> f32 {
    ((age as f32 + tick) / lifetime as f32 * 32.0).clamp(0.0, 1.0)
}

/// `(age + tickDelta) / lifetime`, the plain progress.
fn progress(age: i32, tick: f32, lifetime: i32) -> f32 {
    (age as f32 + tick) / lifetime as f32
}

/// `Particle.tick`'s ground friction (`onGround`): `vx, vz *= 0.7F`.
fn ground_friction(p: &mut Particle) {
    if p.on_ground {
        p.velocity_x *= f(0.7);
        p.velocity_z *= f(0.7);
    }
}

/// `setTextureCoordinates(7 - age * 8 / lifetime)` (int arithmetic as Java does it).
fn anim_sprite(p: &mut Particle, base: i32) {
    p.set_texture_coordinates(base + (7 - p.age * 8 / p.lifetime));
}

// ---------------------------------------------------------------------------------------------------------- constructors

/// `BlockParticle(world, x, y, z, vx, vy, vz, block, metadata)`: the block's sprite of side 0, the grey-brown 0.6 tint
/// (the caller multiplies in the block's colour), half size. `sprite` None: the atlas's missing sprite.
pub fn block(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, sprite: Option<&'static str>) -> Particle {
    let mut p = Particle::new_moving(Kind::Block, x, y, z, vx, vy, vz, rnd);
    p.surface = Surface::Block(sprite);
    p.gravity = 1.0;
    p.red = 0.6;
    p.green = 0.6;
    p.blue = 0.6;
    p.size /= 2.0;
    p
}

/// `ItemParticle(world, x, y, z, vx, vy, vz, item, metadata)`: the item's sprite, white, gravity of snow (1.0), half size.
pub fn item(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, sprite: &str) -> Particle {
    // (`this(world, x, y, z, item, metadata)` scatters with zero velocity, then the given velocity is added to the scaled one)
    let mut p = Particle::new_moving(Kind::Item, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.surface = Surface::Item(sprite.to_string());
    p.red = 1.0;
    p.green = 1.0;
    p.blue = 1.0;
    p.gravity = 1.0;
    p.size /= 2.0;
    p.velocity_x = p.velocity_x * f(0.1) + vx;
    p.velocity_y = p.velocity_y * f(0.1) + vy;
    p.velocity_z = p.velocity_z * f(0.1) + vz;
    p
}

pub fn cloud(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Cloud { base_scale: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.1);
    p.velocity_y *= f(0.1);
    p.velocity_z *= f(0.1);
    p.velocity_x += vx;
    p.velocity_y += vy;
    p.velocity_z += vz;
    let c = 1.0 - scaled_f32(rnd.math_random(), 0.3);
    p.red = c;
    p.green = c;
    p.blue = c;
    p.size *= 0.75;
    p.size *= 2.5;
    let base = p.size;
    p.kind = Kind::Cloud { base_scale: base };
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.3)) as i32;
    p.lifetime = (p.lifetime as f32 * 2.5) as i32;
    p.no_clip = false;
    p
}

/// `CriticalHitParticle(world, x, y, z, vx, vy, vz, scale)`: it ticks once in its constructor.
pub fn crit(world: &mut World, rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, scale: f32) -> Particle {
    let mut p = Particle::new_moving(Kind::Crit { base_scale: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.1);
    p.velocity_y *= f(0.1);
    p.velocity_z *= f(0.1);
    p.velocity_x += vx * 0.4;
    p.velocity_y += vy * 0.4;
    p.velocity_z += vz * 0.4;
    let c = (rnd.math_random() * f(0.3_f32) + f(0.6_f32)) as f32;
    p.red = c;
    p.green = c;
    p.blue = c;
    p.size *= 0.75;
    p.size *= scale;
    let base = p.size;
    p.kind = Kind::Crit { base_scale: base };
    p.lifetime = (6.0 / (rnd.math_random() * 0.8 + 0.6)) as i32;
    p.lifetime = (p.lifetime as f32 * scale) as i32;
    p.no_clip = false;
    p.set_texture_coordinates(65);
    crit_tick(&mut p, world);
    p
}

pub fn depth_suspend(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::DepthSuspend, x, y, z, vx, vy, vz, rnd);
    let c = rnd.next_float() * 0.1 + 0.2;
    p.red = c;
    p.green = c;
    p.blue = c;
    p.set_texture_coordinates(0);
    p.set_size(0.02, 0.02);
    p.size *= rnd.next_float() * 0.6 + 0.5;
    p.velocity_x *= f(0.02);
    p.velocity_y *= f(0.02);
    p.velocity_z *= f(0.02);
    p.lifetime = (20.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.no_clip = true;
    p
}

/// `EmotionParticle(world, x, y, z, vx, vy, vz, scale)`: hearts (scale 2), angry and happy villagers.
pub fn emotion(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, scale: f32) -> Particle {
    let mut p = Particle::new_moving(Kind::Emotion { base_scale: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.01);
    p.velocity_y *= f(0.01);
    p.velocity_z *= f(0.01);
    p.velocity_y += 0.1;
    let _ = (vx, vy, vz);
    p.size *= 0.75;
    p.size *= scale;
    let base = p.size;
    p.kind = Kind::Emotion { base_scale: base };
    p.lifetime = 16;
    p.no_clip = false;
    p.set_texture_coordinates(80);
    p
}

pub fn enchanting(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Enchanting { start: (x, y, z) }, x, y, z, vx, vy, vz, rnd);
    p.velocity_x = vx;
    p.velocity_y = vy;
    p.velocity_z = vz;
    // `startX = x = d`: the position is set without the box
    p.x = x;
    p.y = y;
    p.z = z;
    let var14 = rnd.next_float() * 0.6 + 0.4;
    // (`baseScale = size = ...`: the glyph keeps its size; the base is never read)
    p.size = rnd.next_float() * 0.5 + 0.2;
    p.red = 1.0 * var14;
    p.green = 1.0 * var14;
    p.blue = 1.0 * var14;
    p.green *= 0.9;
    p.red *= 0.9;
    p.lifetime = (rnd.math_random() * 10.0) as i32 + 30;
    p.no_clip = true;
    p.set_texture_coordinates((rnd.math_random() * 26.0 + 1.0 + 224.0) as i32);
    p
}

pub fn explosion(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Explosion, x, y, z, vx, vy, vz, rnd);
    p.velocity_x = vx + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.05);
    p.velocity_y = vy + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.05);
    p.velocity_z = vz + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.05);
    let c = rnd.next_float() * 0.3 + 0.7;
    p.red = c;
    p.green = c;
    p.blue = c;
    p.size = rnd.next_float() * rnd.next_float() * 6.0 + 1.0;
    p.lifetime = (16.0 / (rnd.next_float() as f64 * 0.8 + 0.2)) as i32 + 2;
    p
}

pub fn flame(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Flame { initial_size: 0.0 }, x, y, z, vx, vy, vz, rnd);
    p.velocity_x = p.velocity_x * f(0.01_f32) + vx;
    p.velocity_y = p.velocity_y * f(0.01_f32) + vy;
    p.velocity_z = p.velocity_z * f(0.01_f32) + vz;
    // (the position's jitter is a local of the constructor: its draws only)
    let _ = (rnd.next_float() - rnd.next_float(), rnd.next_float() - rnd.next_float(), rnd.next_float() - rnd.next_float());
    let s = p.size;
    p.kind = Kind::Flame { initial_size: s };
    p.red = 1.0;
    p.green = 1.0;
    p.blue = 1.0;
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32 + 4;
    p.no_clip = true;
    p.set_texture_coordinates(48);
    p
}

pub fn footstep(rnd: Rnd, x: f64, y: f64, z: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Footstep { max_age: 200 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x = 0.0;
    p.velocity_y = 0.0;
    p.velocity_z = 0.0;
    p.surface = Surface::Own("textures/particle/footprint.png");
    p
}

pub fn huge_explosion(rnd: Rnd, x: f64, y: f64, z: f64) -> Particle {
    Particle::new_moving(Kind::HugeExplosion { max_age: 8 }, x, y, z, 0.0, 0.0, 0.0, rnd)
}

/// `FireworksParticles.Spark(world, x, y, z, vx, vy, vz, manager)`: the velocity as given (no scatter), 3/4 of the size, a lifetime of 48 to 59 ticks,
/// white; the starter sets its colour, fade, trail and flicker.
pub fn firework_spark(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new(Kind::FireworkSpark { trail: false, flicker: false, fade: None }, x, y, z, rnd);
    p.velocity_x = vx;
    p.velocity_y = vy;
    p.velocity_z = vz;
    p.size *= 0.75;
    p.lifetime = 48 + rnd.next_int_bounded(12);
    p.no_clip = false;
    p
}

/// `Spark.setColor(int)`: the 0xRRGGBB colour as three floats.
pub fn rgb_of(color: i32) -> (f32, f32, f32) {
    (((color & 0xFF0000) >> 16) as f32 / 255.0, ((color & 0xFF00) >> 8) as f32 / 255.0, (color & 0xFF) as f32 / 255.0)
}

/// `FireworksParticles.Overlay(world, x, y, z)`: four ticks.
pub fn firework_overlay(rnd: Rnd, x: f64, y: f64, z: f64) -> Particle {
    let mut p = Particle::new(Kind::FireworkOverlay, x, y, z, rnd);
    p.lifetime = 4;
    p
}

/// `EmitterParticle(world, target, type)`: a particle at the target's middle with the target's velocity (the base constructor's draws),
/// lifetime 3. The constructor's own `tick()` is the caller's.
pub fn emitter(rnd: Rnd, target: i32, magic: bool, bx: (f64, f64, f64, f32, f32), velocity: (f64, f64, f64)) -> Particle {
    let (x, min_y, z, _width, height) = bx;
    let mut p = Particle::new_moving(Kind::Emitter { target, magic, bx }, x, min_y + (height / 2.0f32) as f64, z, velocity.0, velocity.1, velocity.2, rnd);
    p.lifetime = 3;
    p.age = 0;
    p
}

/// `EmitterParticle.tick`: sixteen tries of a point in the unit sphere (three own `nextFloat`s each), a spark of the type at the
/// scaled point inside the target's box; the particle goes after its third tick.
fn emitter_tick(p: &mut Particle, rnd: Rnd, spawns: &mut Vec<Spawn>) {
    let Kind::Emitter { magic, bx: (tx, tmin_y, tz, width, height), .. } = p.kind.clone() else { return };
    for _ in 0..16 {
        let var2 = (rnd.next_float() * 2.0f32 - 1.0f32) as f64;
        let var4 = (rnd.next_float() * 2.0f32 - 1.0f32) as f64;
        let var6 = (rnd.next_float() * 2.0f32 - 1.0f32) as f64;
        // (`!(sum > 1.0)`: the floats are finite, so it is `sum <= 1.0`)
        if var2 * var2 + var4 * var4 + var6 * var6 <= 1.0 {
            let x = tx + var2 * f(width) / 4.0;
            let y = tmin_y + (height / 2.0f32) as f64 + var4 * f(height) / 4.0;
            let z = tz + var6 * f(width) / 4.0;
            spawns.push(Spawn::named(if magic { "magicCrit" } else { "crit" }, x, y, z, var2, var4 + 0.2, var6));
        }
    }
    p.age += 1;
    if p.age >= p.lifetime {
        p.removed = true;
    }
}

/// `LargeExplosionParticle(textureManager, world, x, y, z, vx, vy, vz)`.
pub fn large_explosion(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::LargeExplosion { max_age: 0, scale_factor: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    let max_age = 6 + rnd.next_int_bounded(4);
    let c = rnd.next_float() * 0.6 + 0.4;
    p.red = c;
    p.green = c;
    p.blue = c;
    let scale_factor = 1.0 - (vx as f32) * 0.5;
    p.kind = Kind::LargeExplosion { max_age, scale_factor };
    p.surface = Surface::Own("textures/entity/explosion.png");
    p
}

pub fn lava(rnd: Rnd, x: f64, y: f64, z: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Lava { initial_size: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.8);
    p.velocity_y *= f(0.8);
    p.velocity_z *= f(0.8);
    p.velocity_y = (rnd.next_float() * 0.4 + 0.05) as f64;
    p.red = 1.0;
    p.green = 1.0;
    p.blue = 1.0;
    p.size *= rnd.next_float() * 2.0 + 0.2;
    let s = p.size;
    p.kind = Kind::Lava { initial_size: s };
    p.lifetime = (16.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.no_clip = false;
    p.set_texture_coordinates(49);
    p
}

/// `LiquidDripParticle(world, x, y, z, material)`: a water (blue) or lava (red) drop.
pub fn liquid_drip(rnd: Rnd, x: f64, y: f64, z: f64, material: Material) -> Particle {
    let water = material == Material::Water;
    let mut p = Particle::new_moving(Kind::LiquidDrip { water, leak_time: 40 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x = 0.0;
    p.velocity_y = 0.0;
    p.velocity_z = 0.0;
    if water {
        p.red = 0.0;
        p.green = 0.0;
        p.blue = 1.0;
    } else {
        p.red = 1.0;
        p.green = 0.0;
        p.blue = 0.0;
    }
    p.set_texture_coordinates(113);
    p.set_size(0.01, 0.01);
    p.gravity = 0.06;
    p.lifetime = (64.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.velocity_x = 0.0;
    p.velocity_y = 0.0;
    p.velocity_z = 0.0;
    p
}

/// `NoteParticle`: the colour is the note's (the x velocity is the pitch); the y and z velocities are not used.
pub fn note(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, _vy: f64, _vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Note { initial_size: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.01);
    p.velocity_y *= f(0.01);
    p.velocity_z *= f(0.01);
    p.velocity_y += 0.2;
    let v = vx as f32;
    let tau = std::f32::consts::PI;
    p.red = mc_core::math_helper::sin((v + 0.0) * tau * 2.0) * 0.65 + 0.35;
    p.green = mc_core::math_helper::sin((v + 0.333_333_34) * tau * 2.0) * 0.65 + 0.35;
    p.blue = mc_core::math_helper::sin((v + 0.666_666_7) * tau * 2.0) * 0.65 + 0.35;
    p.size *= 0.75;
    p.size *= 2.0;
    let s = p.size;
    p.kind = Kind::Note { initial_size: s };
    p.lifetime = 6;
    p.no_clip = false;
    p.set_texture_coordinates(64);
    p
}

/// `PortalParticle(world, x, y, z, vx, vy, vz)`.
pub fn portal(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Portal { initial_size: 0.0, initial: (x, y, z) }, x, y, z, vx, vy, vz, rnd);
    p.velocity_x = vx;
    p.velocity_y = vy;
    p.velocity_z = vz;
    p.x = x;
    p.y = y;
    p.z = z;
    let var14 = rnd.next_float() * 0.6 + 0.4;
    let s = rnd.next_float() * 0.2 + 0.5;
    p.size = s;
    p.kind = Kind::Portal { initial_size: s, initial: (x, y, z) };
    p.red = 1.0 * var14;
    p.green = 1.0 * var14;
    p.blue = 1.0 * var14;
    p.green *= 0.3;
    p.red *= 0.9;
    p.lifetime = (rnd.math_random() * 10.0) as i32 + 40;
    p.no_clip = true;
    p.set_texture_coordinates((rnd.math_random() * 8.0) as i32);
    p
}

pub fn rain_splash(rnd: Rnd, x: f64, y: f64, z: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::RainSplash, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.3);
    p.velocity_y = (rnd.math_random() as f32 * 0.2 + 0.1) as f64;
    p.velocity_z *= f(0.3);
    p.red = 1.0;
    p.green = 1.0;
    p.blue = 1.0;
    p.set_texture_coordinates(19 + rnd.next_int_bounded(4));
    p.set_size(0.01, 0.01);
    p.gravity = 0.06;
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p
}

/// `WaterSplashParticle(world, x, y, z, vx, vy, vz)`: a rain splash that falls faster and shows the next cell.
pub fn water_splash(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = rain_splash(rnd, x, y, z);
    p.kind = Kind::WaterSplash;
    p.gravity = 0.04;
    p.increment_sprite_row();
    if vy == 0.0 && (vx != 0.0 || vz != 0.0) {
        p.velocity_x = vx;
        p.velocity_y = vy + 0.1;
        p.velocity_z = vz;
    }
    p
}

/// The size of a wake drop against the rain splash it is built from.
pub const WAKE_SIZE: f32 = 1.8;
/// The numerator of a wake drop's lifetime (`WAKE_LIFE / (random * 0.8 + 0.2)` ticks; modern 8).
pub const WAKE_LIFE: f64 = 16.0;

/// `WakeParticle(world, x, y, z, vx, vy, vz)` (`bp_fishing`): the rain splash's construction with no gravity and the velocity the server sent.
pub fn wake(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = rain_splash(rnd, x, y, z);
    p.kind = Kind::Wake;
    p.gravity = 0.0;
    // (modern's drops are tiny and short-lived; the trail of the fish has to be seen from a few blocks: bigger, and they stay twice as long)
    p.size *= WAKE_SIZE;
    p.lifetime = (WAKE_LIFE / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.velocity_x = vx;
    p.velocity_y = vy;
    p.velocity_z = vz;
    p
}

/// `RedstoneParticle(world, x, y, z, scale, r, g, b)`.
pub fn redstone(rnd: Rnd, x: f64, y: f64, z: f64, scale: f32, r: f32, g: f32, b: f32) -> Particle {
    let mut p = Particle::new_moving(Kind::Redstone { initial_size: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.1);
    p.velocity_y *= f(0.1);
    p.velocity_z *= f(0.1);
    let r = if r == 0.0 { 1.0 } else { r };
    let var12 = (rnd.math_random() as f32) * 0.4 + 0.6;
    p.red = ((rnd.math_random() * f(0.2_f32)) as f32 + 0.8) * r * var12;
    p.green = ((rnd.math_random() * f(0.2_f32)) as f32 + 0.8) * g * var12;
    p.blue = ((rnd.math_random() * f(0.2_f32)) as f32 + 0.8) * b * var12;
    p.size *= 0.75;
    p.size *= scale;
    let s = p.size;
    p.kind = Kind::Redstone { initial_size: s };
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.lifetime = (p.lifetime as f32 * scale) as i32;
    p.no_clip = false;
    p
}

/// `SmokeParticle(world, x, y, z, vx, vy, vz, scale)`: `smoke` (1), `largesmoke` (2.5).
pub fn smoke(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, scale: f32) -> Particle {
    let mut p = Particle::new_moving(Kind::Smoke { initial_size: 0.0 }, x, y, z, 0.0, 0.0, 0.0, rnd);
    p.velocity_x *= f(0.1);
    p.velocity_y *= f(0.1);
    p.velocity_z *= f(0.1);
    p.velocity_x += vx;
    p.velocity_y += vy;
    p.velocity_z += vz;
    let c = scaled_f32(rnd.math_random(), 0.3);
    p.red = c;
    p.green = c;
    p.blue = c;
    p.size *= 0.75;
    p.size *= scale;
    let s = p.size;
    p.kind = Kind::Smoke { initial_size: s };
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.lifetime = (p.lifetime as f32 * scale) as i32;
    p.no_clip = false;
    p
}

pub fn snow_shovel(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, scale: f32) -> Particle {
    let mut p = Particle::new_moving(Kind::SnowShovel { initial_size: 0.0 }, x, y, z, vx, vy, vz, rnd);
    p.velocity_x *= f(0.1);
    p.velocity_y *= f(0.1);
    p.velocity_z *= f(0.1);
    p.velocity_x += vx;
    p.velocity_y += vy;
    p.velocity_z += vz;
    let c = 1.0 - scaled_f32(rnd.math_random(), 0.3);
    p.red = c;
    p.green = c;
    p.blue = c;
    p.size *= 0.75;
    p.size *= scale;
    let s = p.size;
    p.kind = Kind::SnowShovel { initial_size: s };
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.lifetime = (p.lifetime as f32 * scale) as i32;
    p.no_clip = false;
    p
}

/// `SpellParticle(world, x, y, z, vx, vy, vz)`: the potion swirl (`mobSpell`, `spell`, `instantSpell`, `witchMagic`).
pub fn spell(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Spell { misc_tex_offset: 128 }, x, y, z, vx, vy, vz, rnd);
    p.velocity_y *= f(0.2);
    if vx == 0.0 && vz == 0.0 {
        p.velocity_x *= f(0.1);
        p.velocity_z *= f(0.1);
    }
    p.size *= 0.75;
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p.no_clip = false;
    p
}

/// `SuspendedParticle(world, x, y - 0.125, z, ...)`: the dust of still water.
pub fn suspended(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::Suspended, x, y - 0.125, z, vx, vy, vz, rnd);
    p.red = 0.4;
    p.green = 0.4;
    p.blue = 0.7;
    p.set_texture_coordinates(0);
    p.set_size(0.01, 0.01);
    p.size *= rnd.next_float() * 0.6 + 0.2;
    p.velocity_x = vx * 0.0;
    p.velocity_y = vy * 0.0;
    p.velocity_z = vz * 0.0;
    p.lifetime = (16.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p
}

/// `WaterBubbleParticle(world, x, y, z, vx, vy, vz)`: the bubbles of water.
pub fn water_bubble(rnd: Rnd, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) -> Particle {
    let mut p = Particle::new_moving(Kind::WaterBubble, x, y, z, vx, vy, vz, rnd);
    p.red = 1.0;
    p.green = 1.0;
    p.blue = 1.0;
    p.set_texture_coordinates(32);
    p.set_size(0.02, 0.02);
    p.size *= rnd.next_float() * 0.6 + 0.2;
    p.velocity_x = vx * f(0.2) + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.02);
    p.velocity_y = vy * f(0.2) + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.02);
    p.velocity_z = vz * f(0.2) + f((rnd.math_random() * 2.0 - 1.0) as f32 * 0.02);
    p.lifetime = (8.0 / (rnd.math_random() * 0.8 + 0.2)) as i32;
    p
}

// ------------------------------------------------------------------------------------------------------------- tick

/// `Particle.tick()` of the kinds that run the base tick (`BlockParticle`, `ItemParticle`, `Plain`-like kinds).
fn base(p: &mut Particle, world: &mut World) {
    p.base_tick(world);
}

fn crit_tick(p: &mut Particle, world: &mut World) {
    p.last_x = p.x;
    p.last_y = p.y;
    p.last_z = p.z;
    if p.age >= p.lifetime {
        p.removed = true;
    }
    p.age += 1;
    p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
    p.green = (p.green as f64 * 0.96) as f32;
    p.blue = (p.blue as f64 * 0.9) as f32;
    p.velocity_x *= f(0.7);
    p.velocity_y *= f(0.7);
    p.velocity_z *= f(0.7);
    p.velocity_y -= f(0.02);
    ground_friction(p);
}

/// `ParticleManager.tick` for one particle: its kind's tick. Spawns (what the tick adds to the world) go to `spawns`.
pub fn tick(p: &mut Particle, world: &mut World, math: &JavaRandom, spawns: &mut Vec<Spawn>, player: Option<PlayerView>) {
    // the particle's own Random is out of it while its tick runs (the tick borrows the particle mutably)
    let own = std::mem::replace(&mut p.rand, JavaRandom::new(0));
    tick_with(p, world, Rnd { own: &own, math }, spawns, player);
    p.rand = own;
}

fn tick_with(p: &mut Particle, world: &mut World, rnd: Rnd, spawns: &mut Vec<Spawn>, player: Option<PlayerView>) {
    match p.kind.clone() {
        Kind::Block | Kind::Item | Kind::FireworkOverlay => base(p, world),
        Kind::Emitter { .. } => emitter_tick(p, rnd, spawns),
        Kind::FireworkSpark { trail, flicker, fade } => {
            // `FireworksParticles.Spark.tick`
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            if p.age > p.lifetime / 2 {
                p.set_alpha(1.0 - (p.age as f32 - (p.lifetime / 2) as f32) / p.lifetime as f32);
                if let Some((fr, fg, fb)) = fade {
                    p.red += (fr - p.red) * 0.2;
                    p.green += (fg - p.green) * 0.2;
                    p.blue += (fb - p.blue) * 0.2;
                }
            }
            p.set_texture_coordinates(160 + (7 - p.age * 8 / p.lifetime));
            p.velocity_y -= 0.004;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.91);
            p.velocity_y *= f(0.91);
            p.velocity_z *= f(0.91);
            ground_friction(p);
            if trail && p.age < p.lifetime / 2 && (p.age + p.lifetime) % 2 == 0 {
                let mut s = Spawn::named("fireworksSpark", p.x, p.y, p.z, 0.0, 0.0, 0.0);
                s.spark = Some(SparkChild { color: (p.red, p.green, p.blue), fade, flicker, seed: rnd.own.next_long() });
                spawns.push(s);
            }
        }
        Kind::Cloud { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, 0);
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.96);
            p.velocity_y *= f(0.96);
            p.velocity_z *= f(0.96);
            if let Some(pl) = player.filter(|pl| {
                let (dx, dy, dz) = (p.x - pl.x, p.y - pl.y, p.z - pl.z);
                dx * dx + dy * dy + dz * dz < 4.0
            }) {
                if p.y > pl.min_y {
                    p.y += (pl.min_y - p.y) * 0.2;
                    p.velocity_y += (pl.velocity_y - p.velocity_y) * 0.2;
                    let (x, y, z) = (p.x, p.y, p.z);
                    p.set_position(x, y, z);
                }
            }
            ground_friction(p);
        }
        Kind::Crit { .. } => crit_tick(p, world),
        Kind::DepthSuspend => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= 0.99;
            p.velocity_y *= 0.99;
            p.velocity_z *= 0.99;
            let was = p.lifetime;
            p.lifetime -= 1;
            if was <= 0 {
                p.removed = true;
            }
        }
        Kind::Emotion { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if p.y == p.last_y {
                p.velocity_x *= 1.1;
                p.velocity_z *= 1.1;
            }
            p.velocity_x *= f(0.86);
            p.velocity_y *= f(0.86);
            p.velocity_z *= f(0.86);
            ground_friction(p);
        }
        Kind::Enchanting { start, .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            let mut var1 = p.age as f32 / p.lifetime as f32;
            var1 = 1.0 - var1;
            let mut var2 = 1.0 - var1;
            var2 *= var2;
            var2 *= var2;
            p.x = start.0 + p.velocity_x * var1 as f64;
            p.y = start.1 + p.velocity_y * var1 as f64 - (var2 * 1.2_f32) as f64;
            p.z = start.2 + p.velocity_z * var1 as f64;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
        }
        Kind::Explosion => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, 0);
            p.velocity_y += 0.004;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.9);
            p.velocity_y *= f(0.9);
            p.velocity_z *= f(0.9);
            ground_friction(p);
        }
        Kind::Flame { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.96);
            p.velocity_y *= f(0.96);
            p.velocity_z *= f(0.96);
            ground_friction(p);
        }
        Kind::Footstep { max_age } => {
            p.age += 1;
            if p.age == max_age {
                p.removed = true;
            }
        }
        Kind::HugeExplosion { max_age } => {
            for _ in 0..6 {
                let x = p.x + (rnd.own_double() - rnd.own_double()) * 4.0;
                let y = p.y + (rnd.own_double() - rnd.own_double()) * 4.0;
                let z = p.z + (rnd.own_double() - rnd.own_double()) * 4.0;
                spawns.push(Spawn::named("largeexplode", x, y, z, (p.age as f32 / max_age as f32) as f64, 0.0, 0.0));
            }
            p.age += 1;
            if p.age == max_age {
                p.removed = true;
            }
        }
        Kind::LargeExplosion { max_age, .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            p.age += 1;
            if p.age == max_age {
                p.removed = true;
            }
        }
        Kind::Lava { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            let var1 = p.age as f32 / p.lifetime as f32;
            if rnd.next_float() > var1 {
                spawns.push(Spawn::named("smoke", p.x, p.y, p.z, p.velocity_x, p.velocity_y, p.velocity_z));
            }
            p.velocity_y -= 0.03;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.999);
            p.velocity_y *= f(0.999);
            p.velocity_z *= f(0.999);
            ground_friction(p);
        }
        Kind::LiquidDrip { water, leak_time } => liquid_drip_tick(p, world, water, leak_time, spawns),
        Kind::Note { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if p.y == p.last_y {
                p.velocity_x *= 1.1;
                p.velocity_z *= 1.1;
            }
            p.velocity_x *= f(0.66);
            p.velocity_y *= f(0.66);
            p.velocity_z *= f(0.66);
            ground_friction(p);
        }
        Kind::Portal { initial, .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            let var1a = p.age as f32 / p.lifetime as f32;
            let var2 = var1a;
            let mut var1 = -var1a + var1a * var1a * 2.0;
            var1 = 1.0 - var1;
            p.x = initial.0 + p.velocity_x * var1 as f64;
            p.y = initial.1 + p.velocity_y * var1 as f64 + (1.0 - var2) as f64;
            p.z = initial.2 + p.velocity_z * var1 as f64;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
        }
        Kind::RainSplash | Kind::WaterSplash => rain_tick(p, world, rnd),
        // `WakeParticle.tick`: `i = 60 - lifetime`; removed when `lifetime-- <= 0`, else it moves, slows by 0.98, grows (`setSize(i * 0.001)`) and shows frame `i % 4`
        Kind::Wake => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            let i = 60 - p.lifetime;
            let was = p.lifetime;
            p.lifetime -= 1;
            if was <= 0 {
                p.removed = true;
            } else {
                let (vx, vy, vz) = (p.velocity_x, p.velocity_y, p.velocity_z);
                p.set_position(p.x + vx, p.y + vy, p.z + vz);
                p.velocity_x *= f(0.98);
                p.velocity_y *= f(0.98);
                p.velocity_z *= f(0.98);
                // (a longer-lived drop than modern's starts with `i < 0`: no negative box)
                let s = i.max(0) as f32 * 0.001;
                p.set_size(s, s);
                p.set_texture_coordinates(19 + i.rem_euclid(4));
            }
        }
        Kind::Redstone { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, 0);
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if p.y == p.last_y {
                p.velocity_x *= 1.1;
                p.velocity_z *= 1.1;
            }
            p.velocity_x *= f(0.96);
            p.velocity_y *= f(0.96);
            p.velocity_z *= f(0.96);
            ground_friction(p);
        }
        Kind::Smoke { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, 0);
            p.velocity_y += 0.004;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if p.y == p.last_y {
                p.velocity_x *= 1.1;
                p.velocity_z *= 1.1;
            }
            p.velocity_x *= f(0.96);
            p.velocity_y *= f(0.96);
            p.velocity_z *= f(0.96);
            ground_friction(p);
        }
        Kind::SnowShovel { .. } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, 0);
            p.velocity_y -= 0.03;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.99);
            p.velocity_y *= f(0.99);
            p.velocity_z *= f(0.99);
            ground_friction(p);
        }
        Kind::Spell { misc_tex_offset } => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            if p.age >= p.lifetime {
                p.removed = true;
            }
            p.age += 1;
            anim_sprite(p, misc_tex_offset);
            p.velocity_y += 0.004;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if p.y == p.last_y {
                p.velocity_x *= 1.1;
                p.velocity_z *= 1.1;
            }
            p.velocity_x *= f(0.96);
            p.velocity_y *= f(0.96);
            p.velocity_z *= f(0.96);
            ground_friction(p);
        }
        Kind::Suspended => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            if world.get_material(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32) != Material::Water {
                p.removed = true;
            }
            let was = p.lifetime;
            p.lifetime -= 1;
            if was <= 0 {
                p.removed = true;
            }
        }
        Kind::WaterBubble => {
            p.last_x = p.x;
            p.last_y = p.y;
            p.last_z = p.z;
            p.velocity_y += 0.002;
            p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
            p.velocity_x *= f(0.85);
            p.velocity_y *= f(0.85);
            p.velocity_z *= f(0.85);
            if world.get_material(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32) != Material::Water {
                p.removed = true;
            }
            let was = p.lifetime;
            p.lifetime -= 1;
            if was <= 0 {
                p.removed = true;
            }
        }
    }
}

/// `RainSplashParticle.tick`: falls with gravity, is removed on the ground at random, and where the liquid or solid
/// below it reaches above its feet.
fn rain_tick(p: &mut Particle, world: &mut World, rnd: Rnd) {
    p.last_x = p.x;
    p.last_y = p.y;
    p.last_z = p.z;
    p.velocity_y -= p.gravity as f64;
    p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
    p.velocity_x *= f(0.98);
    p.velocity_y *= f(0.98);
    p.velocity_z *= f(0.98);
    let was = p.lifetime;
    p.lifetime -= 1;
    if was <= 0 {
        p.removed = true;
    }
    if p.on_ground {
        if rnd.math_random() < 0.5 {
            p.removed = true;
        }
        p.velocity_x *= f(0.7);
        p.velocity_z *= f(0.7);
    }
    surface_check(p, world);
}

/// `if (liquid or solid below) and y < floor(y) + 1 - heightLoss: remove`, the splash and drip check.
fn surface_check(p: &mut Particle, world: &mut World) {
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let mat = world.get_material(x, y, z);
    if mat.props().liquid || mat.props().solid {
        let meta = world.get_block_metadata(x, y, z);
        let var2 = y as f64 + 1.0 - height_loss(meta) as f64;
        if p.y < var2 {
            p.removed = true;
        }
    }
}

/// `LiquidBlock.getHeightLoss(state)`: `(state + 1) / 9`, a full block (state 8+) as 0.
pub fn height_loss(state: i32) -> f32 {
    let s = if state >= 8 { 0 } else { state };
    (s + 1) as f32 / 9.0
}

fn liquid_drip_tick(p: &mut Particle, world: &mut World, water: bool, leak_time: i32, spawns: &mut Vec<Spawn>) {
    p.last_x = p.x;
    p.last_y = p.y;
    p.last_z = p.z;
    if water {
        p.red = 0.2;
        p.green = 0.3;
        p.blue = 1.0;
    } else {
        p.red = 1.0;
        p.green = 16.0 / (40 - leak_time + 16) as f32;
        p.blue = 4.0 / (40 - leak_time + 8) as f32;
    }
    p.velocity_y -= p.gravity as f64;
    let leak = leak_time;
    if let Kind::LiquidDrip { leak_time: lt, .. } = &mut p.kind {
        *lt -= 1;
    }
    if leak > 0 {
        p.velocity_x *= 0.02;
        p.velocity_y *= 0.02;
        p.velocity_z *= 0.02;
        p.set_texture_coordinates(113);
    } else {
        p.set_texture_coordinates(112);
    }
    p.move_by(world, p.velocity_x, p.velocity_y, p.velocity_z);
    p.velocity_x *= f(0.98);
    p.velocity_y *= f(0.98);
    p.velocity_z *= f(0.98);
    let was = p.lifetime;
    p.lifetime -= 1;
    if was <= 0 {
        p.removed = true;
    }
    if p.on_ground {
        if water {
            p.removed = true;
            spawns.push(Spawn::named("splash", p.x, p.y, p.z, 0.0, 0.0, 0.0));
        } else {
            p.set_texture_coordinates(114);
        }
        p.velocity_x *= f(0.7);
        p.velocity_z *= f(0.7);
    }
    surface_check(p, world);
}

// ------------------------------------------------------------------------------------------------------------- light

/// `getLightLevel(tickDelta)` for the kinds that override it; the others take the entity's default.
pub fn light_level(p: &Particle, tick: f32, light: &LightFn) -> i32 {
    light_level_with(p, tick, || p.default_light_level(light))
}

/// [`light_level`] with the cell light looked up once per tick (VK12, the Vulkan path): the lookup depends on the particle's position, which
/// changes in a tick only, so the figure of the tick's first frame serves its other frames. `epoch` counts the ticks.
pub fn light_level_cached(p: &mut Particle, tick: f32, light: &LightFn, epoch: u32) -> i32 {
    let mut base = 0;
    // (the kinds that never read the default do not look it up, as `light_level`)
    if !matches!(p.kind, Kind::LiquidDrip { water: false, .. } | Kind::LargeExplosion { .. } | Kind::FireworkSpark { .. }) {
        base = match p.light_cache {
            Some((e, v)) if e == epoch => v,
            _ => {
                let v = p.default_light_level(light);
                p.light_cache = Some((epoch, v));
                v
            }
        };
    }
    light_level_with(p, tick, || base)
}

/// The kinds' overrides of `getLightLevel`; `default` is `Entity.getLightLevel` (called at most once, only where vanilla calls it).
fn light_level_with(p: &Particle, tick: f32, default: impl FnOnce() -> i32) -> i32 {
    match &p.kind {
        Kind::Enchanting { .. } | Kind::Portal { .. } => {
            let var2 = default();
            let mut var3 = p.age as f32 / p.lifetime as f32;
            var3 *= var3;
            var3 *= var3;
            let var4 = var2 & 0xFF;
            let var5 = (var2 >> 16) & 0xFF;
            let mut var8 = var5 + (var3 * 15.0 * 16.0) as i32;
            if var8 > 240 {
                var8 = 240;
            }
            var4 | (var8 << 16)
        }
        Kind::Flame { .. } => {
            let var2 = progress(p.age, tick, p.lifetime).clamp(0.0, 1.0);
            let var3 = default();
            let var4 = var3 & 0xFF;
            let var5 = (var3 >> 16) & 0xFF;
            let mut var6 = var4 + (var2 * 15.0 * 16.0) as i32;
            if var6 > 240 {
                var6 = 240;
            }
            var6 | (var5 << 16)
        }
        Kind::Lava { .. } => {
            let var3 = default();
            let var5 = (var3 >> 16) & 0xFF;
            240 | (var5 << 16)
        }
        Kind::LiquidDrip { water, .. } => {
            if *water {
                default()
            } else {
                257
            }
        }
        Kind::LargeExplosion { .. } => 61680,
        Kind::FireworkSpark { .. } => 15_728_880,
        // SHINE (shine_emissive, not vanilla): the sparks of powered redstone dust glow in the dark
        Kind::Redstone { .. } if crate::shine::glow() > 0 => {
            let var3 = default();
            crate::shine::glow_block_light(var3 & 0xFF, crate::shine::glow()) | (var3 & 0xFF0000)
        }
        _ => default(),
    }
}

// ------------------------------------------------------------------------------------------------------------- render

/// The size a kind's `render` sets before it draws (`size = baseScale or initialSize * factor`, per kind). The size is state of the
/// particle, so a culled particle gets it too.
pub fn prepare(p: &mut Particle, tick: f32) {
    match p.kind.clone() {
        Kind::Cloud { base_scale } | Kind::Crit { base_scale } | Kind::Emotion { base_scale } => {
            let v = fade32(p.age, tick, p.lifetime);
            p.size = base_scale * v;
        }
        Kind::Flame { initial_size } => {
            let var8 = (p.age as f32 + tick) / p.lifetime as f32;
            p.size = initial_size * (1.0 - var8 * var8 * 0.5);
        }
        Kind::Lava { initial_size } => {
            let var8 = (p.age as f32 + tick) / p.lifetime as f32;
            p.size = initial_size * (1.0 - var8 * var8);
        }
        Kind::Note { initial_size } | Kind::Redstone { initial_size } | Kind::Smoke { initial_size } | Kind::SnowShovel { initial_size } => {
            let v = fade32(p.age, tick, p.lifetime);
            p.size = initial_size * v;
        }
        Kind::Portal { initial_size, .. } => {
            let mut var8 = progress(p.age, tick, p.lifetime);
            var8 = 1.0 - var8;
            var8 *= var8;
            var8 = 1.0 - var8;
            p.size = initial_size * var8;
        }
        _ => {}
    }
}

/// The instance of one particle whose size [`prepare`] has set (`render(tesselator, tickDelta, dx, dy, dz, forwards, sideways)` up to its
/// vertices): the sink draws it. None: the particle makes no vertices (the emitters, a large explosion past its last frame). `packed` is
/// the particle's `getLightLevel` for the kinds that light their vertices with it (not the footprint and the large explosion).
pub fn instance(p: &Particle, atlas: &crate::atlas::Atlas, tick: f32, cam: (f64, f64, f64), light: &LightFn, packed: i32) -> Option<ParticleInstance> {
    match &p.kind {
        Kind::Block | Kind::Item => Some(p.fragment_instance(atlas, tick, cam, packed)),
        Kind::Cloud { .. }
        | Kind::Crit { .. }
        | Kind::Emotion { .. }
        | Kind::Enchanting { .. }
        | Kind::Explosion
        | Kind::RainSplash
        | Kind::WaterSplash
        | Kind::Wake
        | Kind::DepthSuspend
        | Kind::Suspended
        | Kind::WaterBubble
        | Kind::Spell { .. }
        | Kind::Flame { .. }
        | Kind::Lava { .. }
        | Kind::Note { .. }
        | Kind::Redstone { .. }
        | Kind::Smoke { .. }
        | Kind::SnowShovel { .. }
        | Kind::Portal { .. }
        | Kind::LiquidDrip { .. } => Some(p.base_instance(atlas, tick, cam, packed)),
        // `Spark.render`: blinks in its last two thirds when it flickers
        Kind::FireworkSpark { flicker, .. } => {
            if !*flicker || p.age < p.lifetime / 3 || (p.age + p.lifetime) / 3 % 2 == 0 {
                Some(p.base_instance(atlas, tick, cam, packed))
            } else {
                None
            }
        }
        Kind::FireworkOverlay => Some(overlay_instance(p, tick, cam, packed)),
        Kind::Footstep { max_age } => Some(footstep_instance(p, tick, cam, light, *max_age)),
        Kind::HugeExplosion { .. } | Kind::Emitter { .. } => None,
        Kind::LargeExplosion { max_age, scale_factor } => large_explosion_instance(p, tick, cam, *max_age, *scale_factor),
    }
}

/// Whether a kind's `render` is one camera-facing quad (`Particle.render`, `BlockParticle.render`, `ItemParticle.render`) and nothing else,
/// so that a particle wholly outside the view can be skipped. The footprint, the large explosion and the emitters (the lit pass, own
/// textures, several or no vertices) are not.
pub fn is_billboard(kind: &Kind) -> bool {
    !matches!(kind, Kind::Footstep { .. } | Kind::HugeExplosion { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. } | Kind::FireworkOverlay)
}

/// The margin round a billboard's bounds, in blocks.
pub const CULL_MARGIN: f64 = 1.0 / 16.0;

/// The box (relative to the camera, min and max) that holds the four corners `render_base` / `render_fragment` build for a particle whose
/// size is set (`Particle::corners`: the interpolated position `+- (dx, dy, dz) * 0.1 * size`), with [`CULL_MARGIN`] on every side. None for
/// a kind that is not a [`is_billboard`].
pub fn billboard_bounds(p: &Particle, tick: f32, view: ViewVectors, cam: (f64, f64, f64)) -> Option<([f64; 3], [f64; 3])> {
    if !is_billboard(&p.kind) {
        return None;
    }
    let corners = p.corners(tick, view, cam);
    let mut min = corners[0];
    let mut max = corners[0];
    for c in &corners[1..] {
        for i in 0..3 {
            min[i] = min[i].min(c[i]);
            max[i] = max[i].max(c[i]);
        }
    }
    Some(([min[0] - CULL_MARGIN, min[1] - CULL_MARGIN, min[2] - CULL_MARGIN], [max[0] + CULL_MARGIN, max[1] + CULL_MARGIN, max[2] + CULL_MARGIN]))
}

/// One particle of layer 0 to 2 before its draw: its size is set ([`prepare`], which a skipped particle keeps) and, with a frustum
/// (particle culling on), whether the particle is skipped ([`outside_view`]).
pub fn prepare_and_cull(p: &mut Particle, tick: f32, view: ViewVectors, cam: (f64, f64, f64), frustum: Option<&crate::frustum::Frustum>) -> bool {
    prepare(p, tick);
    match frustum {
        Some(f) => outside_view(p, tick, view, cam, f),
        None => false,
    }
}

/// Whether the particle's quad lies wholly outside the frustum (`FrustumData.contains` of its [`billboard_bounds`] is false), so that
/// drawing it changes no pixel. The particle's size must have been set by [`prepare`].
pub fn outside_view(p: &Particle, tick: f32, view: ViewVectors, cam: (f64, f64, f64), frustum: &crate::frustum::Frustum) -> bool {
    match billboard_bounds(p, tick, view, cam) {
        Some((min, max)) => !frustum.contains(min, max),
        None => false,
    }
}

/// `FireworksParticles.Overlay.render`: a camera-facing quad of the sheet's cell (0.25 to 0.5, 0.125 to 0.375) whose half-size swells and shrinks
/// as `7.1 * sin((age + tickDelta - 1) * 0.25 * PI)` (negative before its first tick: the quad is turned over) and whose alpha is
/// `0.6 - (age + tickDelta - 1) * 0.125`.
fn overlay_instance(p: &Particle, tick: f32, cam: (f64, f64, f64), packed: i32) -> ParticleInstance {
    let half = 7.1f32 * mc_core::math_helper::sin((p.age as f32 + tick - 1.0) * 0.25 * std::f32::consts::PI);
    let alpha = 0.6 - (p.age as f32 + tick - 1.0) * 0.25 * 0.5;
    let (x, y, z) = p.view_pos(tick, cam);
    ParticleInstance {
        pos: [x, y, z],
        half,
        // (0.5, 0.375) (0.5, 0.125) (0.25, 0.125) (0.25, 0.375)
        uv: [0.5, 0.25, 0.125, 0.375],
        color: rgba_bytes(p.red, p.green, p.blue, alpha),
        light: Some(packed),
        shape: Shape::Billboard,
        normal_up: false,
    }
}

/// `FootstepParticle.render`: a flat footprint on the ground, fading with age, lit by the brightness of its cell (in its colour; the batch
/// sets no lightmap coordinate).
fn footstep_instance(p: &Particle, tick: f32, cam: (f64, f64, f64), light: &LightFn, max_age: i32) -> ParticleInstance {
    let mut var8 = (p.age as f32 + tick) / max_age as f32;
    var8 *= var8;
    let mut var9 = 2.0 - var8 * 2.0;
    if var9 > 1.0 {
        var9 = 1.0;
    }
    var9 *= 0.2;
    let var10 = 0.125_f32;
    let var11 = (p.x - cam.0) as f32;
    let var12 = (p.y - cam.1) as f32;
    let var13 = (p.z - cam.2) as f32;
    let var14 = light(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32).map_or(0.0, |l| l.1);
    ParticleInstance {
        pos: [var11, var12, var13],
        half: var10,
        uv: [0.0, 1.0, 0.0, 1.0],
        color: rgba_bytes(var14, var14, var14, var9),
        light: None,
        shape: Shape::Ground,
        normal_up: false,
    }
}

/// `LargeExplosionParticle.render`: one frame of the 4 x 4 `explosion.png` sheet (16 frames), lit at 240.
fn large_explosion_instance(p: &Particle, tick: f32, cam: (f64, f64, f64), max_age: i32, scale_factor: f32) -> Option<ParticleInstance> {
    let var8 = ((p.age as f32 + tick) * 15.0 / max_age as f32) as i32;
    if var8 > 15 {
        return None;
    }
    let var9 = (var8 % 4) as f32 / 4.0;
    let var10 = var9 + 0.24975;
    let var11 = (var8 / 4) as f32 / 4.0;
    let var12 = var11 + 0.24975;
    let var13 = 2.0 * scale_factor;
    let (var14, var15, var16) = (
        (p.last_x + (p.x - p.last_x) * tick as f64 - cam.0) as f32,
        (p.last_y + (p.y - p.last_y) * tick as f64 - cam.1) as f32,
        (p.last_z + (p.z - p.last_z) * tick as f64 - cam.2) as f32,
    );
    Some(ParticleInstance {
        pos: [var14, var15, var16],
        half: var13,
        // (var10, var12) (var10, var11) (var9, var11) (var9, var12)
        uv: [var10, var9, var11, var12],
        color: rgba_bytes(p.red, p.green, p.blue, 1.0),
        light: Some(240),
        shape: Shape::Billboard,
        normal_up: true,
    })
}
