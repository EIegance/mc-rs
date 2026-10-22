//! `FireworksParticles.Starter` (D213, the sparks since the particle source audit): the particle a rocket's explosion makes on the client
//! (`FireworksEntity.doEvent(17)` -> `ClientWorld.addFireworksParticle`). Its first tick plays the blast - the large one for three stars or a
//! large ball, the far variant beyond 16 blocks of the camera, heard from any distance up to 320 blocks (`ignoreDistance`) - and from then on, every
//! second tick, one star of the rocket's `Explosions` goes off: a ball, a star, a creeper's face, a burst or a small ball of
//! [`kinds::firework_spark`]s in the colours of the star, with the flash of an [`kinds::firework_overlay`] in its first colour. A rocket with a
//! flickering star twinkles once its `lifetime` is over (`size * 2 - 1` ticks, 15 more with a flicker).
//!
//! The starter keeps its own `Random` (`Entity.random`) as the original does: the sound's pitch, the colour of every spark and the spread of the balls
//! and the burst come from it, in the original's order.

use super::fx::Rnd;
use super::kinds;
use super::ParticleManager;
use mc_core::nbt::{Nbt, NbtCompound};
use mc_jvm::JavaRandom;

/// One star of a rocket's `Explosions` list.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FireworkExplosion {
    /// `Type`: 0 small ball, 1 large ball, 2 star, 3 creeper, 4 burst.
    pub ty: i8,
    pub flicker: bool,
    pub trail: bool,
    pub colors: Vec<i32>,
    pub fade: Vec<i32>,
}

/// One starter: where it is, its tick, and what its explosions make of it.
#[derive(Clone, Debug)]
pub struct Starter {
    x: f64,
    y: f64,
    z: f64,
    /// The rocket's velocity (`Starter.velocityX / Y / Z`; the burst takes half of it).
    velocity: (f64, f64, f64),
    life: i32,
    lifetime: i32,
    twinkle_delay: bool,
    explosions: Vec<FireworkExplosion>,
    random: JavaRandom,
}

fn byte_of(c: &NbtCompound, key: &str) -> i8 {
    match c.get(key) {
        Some(Nbt::Byte(v)) => *v,
        _ => 0,
    }
}

fn ints_of(c: &NbtCompound, key: &str) -> Vec<i32> {
    match c.get(key) {
        Some(Nbt::IntArray(v)) => v.clone(),
        _ => Vec::new(),
    }
}

/// The stars of the `Explosions` list of a rocket's `Fireworks` tag (`getByte("Type")`, `getBoolean("Trail")` / `("Flicker")`,
/// `getIntArray("Colors")` / `("FadeColors")`).
pub fn explosions_of(fireworks: Option<&NbtCompound>) -> Vec<FireworkExplosion> {
    let Some(list) = fireworks.and_then(|f| f.get_list("Explosions")) else { return Vec::new() };
    list.elements
        .iter()
        .map(|e| match e {
            Nbt::Compound(c) => FireworkExplosion {
                ty: byte_of(c, "Type"),
                flicker: byte_of(c, "Flicker") != 0,
                trail: byte_of(c, "Trail") != 0,
                colors: ints_of(c, "Colors"),
                fade: ints_of(c, "FadeColors"),
            },
            _ => FireworkExplosion::default(),
        })
        .collect()
}

/// The star's outline (`Starter.tick`'s pattern for type 2).
const STAR: [[f64; 2]; 6] = [[0.0, 1.0], [0.3455, 0.309], [0.9511, 0.309], [0.3795918367346939, -0.12653061224489795], [0.6122448979591837, -0.8040816326530612], [0.0, -0.35918367346938773]];

/// The creeper's face (type 3).
const CREEPER: [[f64; 2]; 12] = [[0.0, 0.2], [0.2, 0.2], [0.2, 0.6], [0.6, 0.6], [0.6, 0.2], [0.2, 0.2], [0.2, 0.0], [0.4, 0.0], [0.4, -0.6], [0.2, -0.6], [0.2, -0.4], [0.0, -0.4]];

impl Starter {
    /// `new Starter(world, x, y, z, vx, vy, vz, manager, explosions)`: an empty list is none (a lifetime of 8 and no sound).
    pub fn new(pos: (f64, f64, f64), velocity: (f64, f64, f64), explosions: Vec<FireworkExplosion>, random: JavaRandom) -> Self {
        let mut s = Starter { x: pos.0, y: pos.1, z: pos.2, velocity, life: 0, lifetime: 8, twinkle_delay: false, explosions, random };
        if !s.explosions.is_empty() {
            s.lifetime = s.explosions.len() as i32 * 2 - 1;
            if s.explosions.iter().any(|e| e.flicker) {
                s.twinkle_delay = true;
                s.lifetime += 15;
            }
        }
        s
    }

    /// `Starter.tick`'s test for the large blast: three stars or more, or one large ball.
    fn large(&self) -> bool {
        self.explosions.len() >= 3 || self.explosions.iter().any(|e| e.ty == 1)
    }
}

impl ParticleManager {
    /// `ClientWorld.addFireworksParticle`: a starter at the rocket's place, with the rocket's velocity.
    pub fn add_firework_starter(&mut self, pos: (f64, f64, f64), velocity: (f64, f64, f64), explosions: &[FireworkExplosion]) {
        let random = self.next_own();
        self.starters.push(Starter::new(pos, velocity, explosions.to_vec(), random));
    }

    /// The starters' `tick()`.
    pub(super) fn tick_starters(&mut self) {
        if self.starters.is_empty() {
            return;
        }
        let cam = self.settings.camera;
        let starters = std::mem::take(&mut self.starters);
        let mut alive = Vec::with_capacity(starters.len());
        for mut s in starters {
            // `isFarAway`: not within 16 blocks of the camera (`!(squaredDistanceTo < 256.0)`)
            let (dx, dy, dz) = (cam.0 - s.x, cam.1 - s.y, cam.2 - s.z);
            let far = dx * dx + dy * dy + dz * dz >= 256.0;
            if s.life == 0 && !s.explosions.is_empty() {
                let name = match (s.large(), far) {
                    (true, true) => "fireworks.largeBlast_far",
                    (true, false) => "fireworks.largeBlast",
                    (false, true) => "fireworks.blast_far",
                    (false, false) => "fireworks.blast",
                };
                let pitch = 0.95f32 + s.random.next_float() * 0.1f32;
                self.hear_far(name, s.x, s.y, s.z, 20.0, pitch);
            }
            if s.life % 2 == 0 && !s.explosions.is_empty() && (s.life / 2) < s.explosions.len() as i32 {
                let ex = s.explosions[(s.life / 2) as usize].clone();
                self.star_goes_off(&mut s, &ex);
            }
            s.life += 1;
            if s.life > s.lifetime {
                if s.twinkle_delay {
                    let name = if far { "fireworks.twinkle_far" } else { "fireworks.twinkle" };
                    let pitch = 0.9f32 + s.random.next_float() * 0.15f32;
                    self.hear_far(name, s.x, s.y, s.z, 20.0, pitch);
                }
                continue;
            }
            alive.push(s);
        }
        alive.append(&mut self.starters);
        self.starters = alive;
    }

    /// The body of `Starter.tick` for the star `ex`: its shape, then the flash in its first colour.
    fn star_goes_off(&mut self, s: &mut Starter, ex: &FireworkExplosion) {
        // (a star without colours is an `ArrayIndexOutOfBoundsException` of the original, which no rocket the game makes can give)
        if ex.colors.is_empty() {
            return;
        }
        match ex.ty {
            1 => self.create_ball(s, ex, 0.5, 4),
            2 => self.create_shape(s, ex, 0.5, &STAR, false),
            3 => self.create_shape(s, ex, 0.5, &CREEPER, true),
            4 => self.create_burst(s, ex),
            _ => self.create_ball(s, ex, 0.25, 2),
        }
        let (r, g, b) = kinds::rgb_of(ex.colors[0]);
        let own = self.next_own();
        let mut flash = kinds::firework_overlay(Rnd { own: &own, math: &self.math }, s.x, s.y, s.z);
        flash.rand = own;
        flash.set_color(r, g, b);
        self.add(flash);
    }

    /// `Starter.create`: a spark at (x, y, z) with the velocity, its colour one of the star's (`random.nextInt(colors.length)`) and, a star
    /// with fade colours, the colour it fades to (`random.nextInt(fadeColors.length)`).
    #[allow(clippy::too_many_arguments)]
    fn create_spark(&mut self, s: &mut Starter, ex: &FireworkExplosion, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64) {
        let own = self.next_own();
        let mut p = kinds::firework_spark(Rnd { own: &own, math: &self.math }, x, y, z, vx, vy, vz);
        p.rand = own;
        let color = ex.colors[s.random.next_int_bounded(ex.colors.len() as i32) as usize];
        let (r, g, b) = kinds::rgb_of(color);
        p.set_color(r * 1.0f32, g * 1.0f32, b * 1.0f32);
        let mut fade = None;
        if !ex.fade.is_empty() {
            fade = Some(kinds::rgb_of(ex.fade[s.random.next_int_bounded(ex.fade.len() as i32) as usize]));
        }
        p.kind = kinds::Kind::FireworkSpark { trail: ex.trail, flicker: ex.flicker, fade };
        self.add(p);
    }

    /// `Starter.createBall(size, amount, ...)`: the cells of a cube of side `2 * amount + 1`, its inside hollow (the last axis jumps from one face to
    /// the other), each jittered by the starter's Random and pushed out to the speed `1 / size` (a gaussian off).
    fn create_ball(&mut self, s: &mut Starter, ex: &FireworkExplosion, size: f64, amount: i32) {
        let (x, y, z) = (s.x, s.y, s.z);
        let mut a = -amount;
        while a <= amount {
            let mut b = -amount;
            while b <= amount {
                let mut c = -amount;
                while c <= amount {
                    let r = &s.random;
                    let var17 = b as f64 + (r.next_double() - r.next_double()) * 0.5;
                    let var19 = a as f64 + (r.next_double() - r.next_double()) * 0.5;
                    let var21 = c as f64 + (r.next_double() - r.next_double()) * 0.5;
                    let var23 = mc_core::math_helper::sqrt_d(var17 * var17 + var19 * var19 + var21 * var21) as f64 / size + r.next_gaussian() * 0.05;
                    self.create_spark(s, ex, x, y, z, var17 / var23, var19 / var23, var21 / var23);
                    if a != -amount && a != amount && b != -amount && b != amount {
                        c += amount * 2 - 1;
                    }
                    c += 1;
                }
                b += 1;
            }
            a += 1;
        }
    }

    /// `Starter.createShape(size, pattern, ..., keepShape)`: the outline drawn in a vertical plane, turned three times about the vertical axis by
    /// a random angle, a step of `PI * 0.34` (`PI * 0.034` when `keepShape`: the creeper's face stays one picture); each of the pattern's
    /// segments in four steps, mirrored on the plane's horizontal axis.
    fn create_shape(&mut self, s: &mut Starter, ex: &FireworkExplosion, size: f64, pattern: &[[f64; 2]], keep_shape: bool) {
        let (x, y, z) = (s.x, s.y, s.z);
        let var9 = pattern[0][0];
        let var11 = pattern[0][1];
        self.create_spark(s, ex, x, y, z, var9 * size, var11 * size, 0.0);
        let pi = std::f32::consts::PI;
        let var13 = s.random.next_float() * pi;
        let var14 = if keep_shape { 0.034 } else { 0.34 };
        for var16 in 0..3 {
            let var17 = var13 as f64 + (var16 as f32 * pi) as f64 * var14;
            let mut var19 = var9;
            let mut var21 = var11;
            for point in &pattern[1..] {
                let (var24, var26) = (point[0], point[1]);
                let mut var28 = 0.25;
                while var28 <= 1.0 {
                    let var30 = (var19 + (var24 - var19) * var28) * size;
                    let var32 = (var21 + (var26 - var21) * var28) * size;
                    let var34 = var30 * mc_jvm::java_math::sin(var17);
                    let var38 = var30 * mc_jvm::java_math::cos(var17);
                    let mut var36 = -1.0;
                    while var36 <= 1.0 {
                        self.create_spark(s, ex, x, y, z, var38 * var36, var32, var34 * var36);
                        var36 += 2.0;
                    }
                    var28 += 0.25;
                }
                var19 = var24;
                var21 = var26;
            }
        }
    }

    /// `Starter.createBurst`: 70 sparks flung up from the rocket with half its velocity and a spread of the starter's gaussians.
    fn create_burst(&mut self, s: &mut Starter, ex: &FireworkExplosion) {
        let (x, y, z) = (s.x, s.y, s.z);
        let var5 = s.random.next_gaussian() * 0.05;
        let var7 = s.random.next_gaussian() * 0.05;
        for _ in 0..70 {
            let r = &s.random;
            let var10 = s.velocity.0 * 0.5 + r.next_gaussian() * 0.15 + var5;
            let var12 = s.velocity.2 * 0.5 + r.next_gaussian() * 0.15 + var7;
            let var14 = s.velocity.1 * 0.5 + r.next_double() * 0.5;
            self.create_spark(s, ex, x, y, z, var10, var14, var12);
        }
    }

    /// The faded spark `Spark.tick`'s trail leaves: half way through its life, the parent's colour, fade and flicker.
    pub(super) fn add_spark_child(&mut self, at: &kinds::Spawn, child: &kinds::SparkChild) {
        let own = JavaRandom::new(child.seed);
        let mut p = kinds::firework_spark(Rnd { own: &own, math: &self.math }, at.x, at.y, at.z, 0.0, 0.0, 0.0);
        p.rand = own;
        p.set_color(child.color.0, child.color.1, child.color.2);
        p.age = p.lifetime / 2;
        p.kind = kinds::Kind::FireworkSpark { trail: false, flicker: child.flicker, fade: child.fade };
        self.add(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::kinds::Kind;

    fn explosion(ty: i8, flicker: bool) -> Nbt {
        let mut c = NbtCompound::new();
        c.put("Type", Nbt::Byte(ty));
        c.put("Flicker", Nbt::Byte(flicker as i8));
        c.put("Trail", Nbt::Byte(1));
        c.put("Colors", Nbt::IntArray(vec![0xFF0000, 0x00FF00]));
        c.put("FadeColors", Nbt::IntArray(vec![0x0000FF]));
        Nbt::Compound(c)
    }

    fn tag(list: Vec<Nbt>) -> NbtCompound {
        let mut l = mc_core::nbt::NbtList::default();
        l.elements = list;
        let mut c = NbtCompound::new();
        c.put("Explosions", Nbt::List(l));
        c
    }

    fn star(ty: i8, flicker: bool) -> FireworkExplosion {
        explosions_of(Some(&tag(vec![explosion(ty, flicker)]))).remove(0)
    }

    #[test]
    fn the_explosions_of_a_rocket_are_read_from_its_tag() {
        assert_eq!(explosions_of(None), vec![]);
        assert_eq!(explosions_of(Some(&NbtCompound::new())), vec![]);
        let got = explosions_of(Some(&tag(vec![explosion(1, false), explosion(4, true)])));
        assert_eq!(got.iter().map(|e| (e.ty, e.flicker)).collect::<Vec<_>>(), vec![(1, false), (4, true)]);
        assert_eq!(got[0].colors, vec![0xFF0000, 0x00FF00]);
        assert_eq!(got[0].fade, vec![0x0000FF]);
        assert!(got[0].trail);
        // a star with none of the optional tags
        let mut bare = NbtCompound::new();
        bare.put("Type", Nbt::Byte(2));
        let got = explosions_of(Some(&tag(vec![Nbt::Compound(bare)])));
        assert_eq!(got, vec![FireworkExplosion { ty: 2, ..Default::default() }]);
    }

    fn sounds_of(pm: &mut ParticleManager, ticks: i32) -> Vec<(i32, &'static str, f32, bool)> {
        let mut out = Vec::new();
        for t in 0..ticks {
            pm.tick_starters();
            for s in std::mem::take(&mut pm.sounds) {
                assert!((0.95..1.05).contains(&s.pitch) || (0.9..1.05).contains(&s.pitch));
                out.push((t, s.name, s.volume, s.far));
            }
        }
        out
    }

    #[test]
    fn a_small_star_blasts_once_and_a_flickering_one_twinkles_when_it_is_over() {
        let mut pm = ParticleManager::new(3);
        pm.settings.camera = (0.0, 0.0, 0.0);
        let v = (0.0, 0.0, 0.0);
        pm.add_firework_starter((3.0, 4.0, 0.0), v, &[star(0, false)]);
        // one star, no flicker: lifetime 1; the blast on tick 0, nothing else
        assert_eq!(sounds_of(&mut pm, 10), vec![(0, "fireworks.blast", 20.0, true)]);
        // a flickering large ball, 100 blocks away: the far large blast, then the far twinkle after 1 + 15 + 1 ticks
        pm.add_firework_starter((100.0, 0.0, 0.0), v, &[star(1, true)]);
        assert_eq!(sounds_of(&mut pm, 30), vec![(0, "fireworks.largeBlast_far", 20.0, true), (16, "fireworks.twinkle_far", 20.0, true)]);
        assert!(pm.starters.is_empty());
        // within 16 blocks the near variants
        pm.add_firework_starter((5.0, 0.0, 0.0), v, &[star(0, false), star(0, true), star(2, false)]);
        let s = sounds_of(&mut pm, 40);
        assert_eq!(s[0].1, "fireworks.largeBlast", "three stars make the large blast");
        assert_eq!(s[1].1, "fireworks.twinkle");
        // no stars: no sound at all
        pm.add_firework_starter((5.0, 0.0, 0.0), v, &[]);
        assert!(sounds_of(&mut pm, 20).is_empty());
    }

    fn sparks(pm: &ParticleManager) -> Vec<&crate::particles::fx::Particle> {
        pm.layers[0].iter().map(|b| &**b).filter(|p| matches!(p.kind, Kind::FireworkSpark { .. })).collect()
    }

    fn overlays(pm: &ParticleManager) -> usize {
        pm.layers[0].iter().filter(|p| matches!(p.kind, Kind::FireworkOverlay)).count()
    }

    /// The number of sparks each shape makes on its first tick: the small ball (`amount` 2: 5 x 5 x 5 cells with the inside hollow) 98, the large
    /// ball (`amount` 4) 386, the star 1 + 3 turns x 5 segments x 4 steps x 2 mirrors = 121, the creeper's face 1 + 3 x 11 x 4 x 2 = 265, the burst 70;
    /// and one flash.
    #[test]
    fn each_shape_makes_its_sparks_and_one_flash() {
        for (ty, want) in [(0i8, 98usize), (1, 386), (2, 121), (3, 265), (4, 70)] {
            let mut pm = ParticleManager::new(11);
            pm.settings.camera = (0.0, 0.0, 0.0);
            pm.add_firework_starter((1.0, 70.0, 2.0), (0.0, 0.5, 0.0), &[star(ty, false)]);
            pm.tick_starters();
            assert_eq!(sparks(&pm).len(), want, "type {ty}");
            assert_eq!(overlays(&pm), 1, "type {ty}");
            // the colours are the star's (the red or the green), the fade the blue one, trail as the tag says; at the rocket's place
            for p in sparks(&pm) {
                assert!((p.red == 1.0 && p.green == 0.0) || (p.red == 0.0 && p.green == 1.0), "{:?}", (p.red, p.green, p.blue));
                assert_eq!(p.blue, 0.0);
                assert!(matches!(p.kind, Kind::FireworkSpark { trail: true, flicker: false, fade: Some((0.0, 0.0, b)) } if b == 1.0), "{:?}", p.kind);
                assert!((48..60).contains(&p.lifetime));
                assert_eq!((p.x, p.y, p.z), (1.0, 70.0, 2.0));
            }
            // the flash is in the first colour
            let flash = pm.layers[0].iter().find(|p| matches!(p.kind, Kind::FireworkOverlay)).expect("a flash");
            assert_eq!((flash.red, flash.green, flash.blue), (1.0, 0.0, 0.0));
            assert_eq!(flash.lifetime, 4);
        }
    }

    /// A rocket of three stars sets them off on its ticks 0, 2 and 4, one each, and goes after tick 5 (`size * 2 - 1` = 5, removed at `life > lifetime`).
    #[test]
    fn the_stars_of_a_rocket_go_off_two_ticks_apart() {
        let mut pm = ParticleManager::new(5);
        pm.settings.camera = (0.0, 0.0, 0.0);
        pm.add_firework_starter((0.0, 70.0, 0.0), (0.0, 0.0, 0.0), &[star(4, false), star(4, false), star(4, false)]);
        let mut seen = Vec::new();
        for _ in 0..8 {
            let before = overlays(&pm);
            pm.tick_starters();
            seen.push(overlays(&pm) - before);
        }
        assert_eq!(seen, vec![1, 0, 1, 0, 1, 0, 0, 0]);
        assert_eq!(sparks(&pm).len(), 210);
        assert!(pm.starters.is_empty());
    }

    /// The burst throws the sparks up with half the rocket's velocity (here 0.5 * 2.0 = 1.0 up, plus up to 0.5).
    #[test]
    fn a_burst_carries_half_the_rockets_velocity() {
        let mut pm = ParticleManager::new(9);
        pm.settings.camera = (0.0, 0.0, 0.0);
        pm.add_firework_starter((0.0, 70.0, 0.0), (4.0, 2.0, -4.0), &[star(4, false)]);
        pm.tick_starters();
        let s = sparks(&pm);
        let mean = |f: &dyn Fn(&crate::particles::fx::Particle) -> f64| s.iter().map(|p| f(p)).sum::<f64>() / s.len() as f64;
        assert!((mean(&|p| p.velocity_x) - 2.0).abs() < 0.3, "{}", mean(&|p| p.velocity_x));
        assert!((mean(&|p| p.velocity_z) + 2.0).abs() < 0.3, "{}", mean(&|p| p.velocity_z));
        assert!(s.iter().all(|p| (1.0..=1.5).contains(&p.velocity_y)));
    }

    /// `Spark.tick`: the sprite runs through the sheet's row of 8 (160 + 7 - age * 8 / lifetime), a spark fades after half its life (alpha down,
    /// the colour towards the fade colour), falls (-0.004 a tick, drag 0.91) and goes at `lifetime`.
    #[test]
    fn a_spark_ages_fades_and_goes() {
        let mut w = mc_core::world::World::new(true);
        let (own, math) = (JavaRandom::new(1), JavaRandom::new(2));
        let mut p = kinds::firework_spark(Rnd { own: &own, math: &math }, 0.0, 200.0, 0.0, 0.1, 0.0, 0.0);
        p.set_color(1.0, 0.0, 0.0);
        p.kind = Kind::FireworkSpark { trail: false, flicker: false, fade: Some((0.0, 0.0, 1.0)) };
        let life = p.lifetime;
        assert!((48..60).contains(&life));
        let mut spawns = Vec::new();
        let (mut vx, mut vy) = (0.1f64, 0.0f64);
        let mut last_blue = 0.0f32;
        for t in 1..=life {
            kinds::tick(&mut p, &mut w, &math, &mut spawns, None);
            assert_eq!(p.age, t);
            assert!(!p.removed, "tick {t}");
            let sprite = 160 + (7 - t * 8 / life);
            assert_eq!((p.sprite_row, p.sprite_column), (sprite % 16, sprite / 16), "tick {t}");
            vy = (vy - 0.004) * 0.91f32 as f64;
            vx *= 0.91f32 as f64;
            assert_eq!((p.velocity_x, p.velocity_y), (vx, vy), "tick {t}");
            if t > life / 2 {
                assert_eq!(p.alpha, 1.0 - (t as f32 - (life / 2) as f32) / life as f32, "tick {t}");
                assert!(p.blue > last_blue || p.blue == 1.0, "tick {t}: fading to the blue");
                assert!(p.red < 1.0 || t == life / 2 + 1 && p.red == 1.0 - 0.2, "tick {t}: {}", p.red);
                last_blue = p.blue;
            } else {
                assert_eq!((p.alpha, p.red, p.blue), (1.0, 1.0, 0.0), "tick {t}");
            }
        }
        assert!(spawns.is_empty(), "no trail");
        kinds::tick(&mut p, &mut w, &math, &mut spawns, None);
        assert!(p.removed, "gone after its lifetime");
    }

    /// `Spark.tick`'s trail: a trailing spark younger than half its life leaves a faded copy (half way through its life, the same colour, fade and
    /// flicker, no trail of its own) on every second tick.
    #[test]
    fn a_trailing_spark_leaves_faded_copies_that_do_not_trail() {
        let mut pm = ParticleManager::new(6);
        pm.settings.camera = (0.0, 0.0, 0.0);
        let mut w = mc_core::world::World::new(true);
        pm.add_firework_starter((0.0, 200.0, 0.0), (0.0, 0.0, 0.0), &[star(4, true)]);
        pm.tick_starters();
        for _ in 0..30 {
            pm.tick(&mut w, None);
        }
        let all = sparks(&pm);
        let parents = all.iter().filter(|p| matches!(p.kind, Kind::FireworkSpark { trail: true, .. })).count();
        let copies: Vec<_> = all.iter().filter(|p| matches!(p.kind, Kind::FireworkSpark { trail: false, .. })).collect();
        assert_eq!(parents, 70);
        assert!(copies.len() > 70, "{} copies", copies.len());
        assert!(copies.iter().all(|p| matches!(p.kind, Kind::FireworkSpark { flicker: true, fade: Some(_), .. })));
        // (a copy starts at half its life: its age is `lifetime / 2` plus the ticks since)
        assert!(copies.iter().all(|p| p.age >= p.lifetime / 2));
    }

    fn atlas() -> Option<crate::atlas::Atlas> {
        let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return None;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        Some(crate::atlas::Atlas::stitch_items(&mut res, 16384))
    }

    /// `Spark.render`: a flickering spark is drawn for the first third of its life and then on alternate thirds of the (age + lifetime).
    #[test]
    fn a_flickering_spark_blinks_in_its_last_two_thirds() {
        let Some(atlas) = atlas() else { return };
        let mut pm = ParticleManager::new(4);
        pm.settings.camera = (0.0, 0.0, 0.0);
        pm.add_firework_starter((0.0, 70.0, 0.0), (0.0, 0.0, 0.0), &[star(4, true)]);
        pm.tick_starters();
        let mut p = sparks(&pm)[0].clone();
        let light: &crate::particles::fx::LightFn = &|_, _, _| None;
        let mut shown = Vec::new();
        for age in 0..p.lifetime {
            p.age = age;
            shown.push(kinds::instance(&p, &atlas, 0.0, (0.0, 0.0, 0.0), light, 0).is_some());
        }
        let l = p.lifetime;
        for (age, s) in shown.iter().enumerate() {
            let age = age as i32;
            assert_eq!(*s, age < l / 3 || (age + l) / 3 % 2 == 0, "age {age} of {l}");
        }
        assert!(shown.iter().any(|s| !*s) && shown[0]);
        // a spark that does not flicker is always drawn, full bright
        p.kind = Kind::FireworkSpark { trail: false, flicker: false, fade: None };
        for age in 0..p.lifetime {
            p.age = age;
            assert!(kinds::instance(&p, &atlas, 0.0, (0.0, 0.0, 0.0), light, 0).is_some());
        }
        assert_eq!(kinds::light_level(&p, 0.0, light), 15_728_880);
    }

    /// `Overlay.render`: the half-size swells as `7.1 * sin((age + tickDelta - 1) * 0.25 * PI)` and the alpha falls from 0.6 by 0.125 a tick, the
    /// quad is the sheet's cell (0.25 to 0.5, 0.125 to 0.375) in the flash's colour; it is never culled by the size of a spark.
    #[test]
    fn the_flash_swells_and_fades() {
        let Some(atlas) = atlas() else { return };
        let (own, math) = (JavaRandom::new(1), JavaRandom::new(2));
        let mut p = kinds::firework_overlay(Rnd { own: &own, math: &math }, 3.0, 70.0, 4.0);
        p.set_color(1.0, 0.0, 0.5);
        p.last_x = 3.0;
        p.last_y = 70.0;
        p.last_z = 4.0;
        let light: &crate::particles::fx::LightFn = &|_, _, _| None;
        for age in 0..4 {
            p.age = age;
            let i = kinds::instance(&p, &atlas, 0.5, (0.0, 0.0, 0.0), light, 77).expect("a quad");
            let want = 7.1f32 * mc_core::math_helper::sin((age as f32 + 0.5 - 1.0) * 0.25 * std::f32::consts::PI);
            assert_eq!(i.half, want, "age {age}");
            assert_eq!(i.uv, [0.5, 0.25, 0.125, 0.375]);
            assert_eq!(i.color, crate::particles::sink::rgba_bytes(1.0, 0.0, 0.5, 0.6 - (age as f32 + 0.5 - 1.0) * 0.25 * 0.5), "age {age}");
            assert_eq!(i.pos, [3.0, 70.0, 4.0]);
            assert_eq!(i.light, Some(77));
        }
        assert!(!kinds::is_billboard(&p.kind));
    }

    /// The rocket's own trail (`FireworksEntity.tick`: `fireworksSpark` at the rocket's place with a gaussian sideways, half its fall up) is made by
    /// the factory whatever the distance: white, 48 to 59 ticks.
    #[test]
    fn the_rockets_trail_is_a_white_spark_the_factory_always_makes() {
        let mut pm = ParticleManager::new(8);
        let mut w = mc_core::world::World::new(true);
        pm.settings.camera = (0.0, 0.0, 0.0);
        let place = pm.try_add(&mut w, "fireworksSpark", 500.0, 80.0, 500.0, 0.01, -0.5, -0.02);
        assert!(place.is_some(), "made 700 blocks away");
        let p = pm.at_mut(place.unwrap()).unwrap().clone();
        assert!(matches!(p.kind, Kind::FireworkSpark { trail: false, flicker: false, fade: None }));
        assert_eq!((p.velocity_x, p.velocity_y, p.velocity_z), (0.01, -0.5, -0.02));
        assert_eq!((p.red, p.green, p.blue), (1.0, 1.0, 1.0));
        assert!((48..60).contains(&p.lifetime));
    }
}
