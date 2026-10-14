//! The sound of `FireworksParticles.Starter` (D213): the particle a rocket's explosion makes on the client (`FireworksEntity.doEvent(17)` ->
//! `ClientWorld.addFireworksParticle`). It plays the blast on its first tick - the large one for three stars or a large ball, the far
//! variant beyond 16 blocks of the camera - and, a rocket with a flickering star, the twinkle once its `lifetime` is over
//! (`size * 2 - 1` ticks, 15 more with a flicker). The sparks it makes are not ported (`fireworksSpark`), so this is its sound only.
//! The sounds are heard from any distance up to 320 blocks (`ignoreDistance`: the sound arrives late by the distance).

use super::ParticleManager;
use mc_core::nbt::{Nbt, NbtCompound};

/// One starter: where it is, its tick, and what its explosions make of it.
#[derive(Clone, Debug)]
pub struct Starter {
    x: f64,
    y: f64,
    z: f64,
    life: i32,
    lifetime: i32,
    twinkle_delay: bool,
    large: bool,
    explosions: bool,
}

/// `(Type, Flicker)` of each entry of the `Explosions` list of a rocket's `Fireworks` tag (`Type` 1 is the large ball).
pub fn explosions_of(fireworks: Option<&NbtCompound>) -> Vec<(i8, bool)> {
    let Some(list) = fireworks.and_then(|f| f.get_list("Explosions")) else { return Vec::new() };
    list.elements
        .iter()
        .map(|e| match e {
            Nbt::Compound(c) => {
                let ty = match c.get("Type") {
                    Some(Nbt::Byte(v)) => *v,
                    _ => 0,
                };
                let flicker = matches!(c.get("Flicker"), Some(Nbt::Byte(v)) if *v != 0);
                (ty, flicker)
            }
            _ => (0, false),
        })
        .collect()
}

impl Starter {
    /// `new Starter(world, x, y, z, ..., explosions)`: an empty list is none (a lifetime of 8 and no sound).
    pub fn new(pos: (f64, f64, f64), explosions: &[(i8, bool)]) -> Self {
        let mut s = Starter { x: pos.0, y: pos.1, z: pos.2, life: 0, lifetime: 8, twinkle_delay: false, large: false, explosions: !explosions.is_empty() };
        if !explosions.is_empty() {
            s.lifetime = explosions.len() as i32 * 2 - 1;
            if explosions.iter().any(|e| e.1) {
                s.twinkle_delay = true;
                s.lifetime += 15;
            }
            s.large = explosions.len() >= 3 || explosions.iter().any(|e| e.0 == 1);
        }
        s
    }
}

impl ParticleManager {
    /// `ClientWorld.addFireworksParticle`: a starter at the rocket's place.
    pub fn add_firework_starter(&mut self, pos: (f64, f64, f64), explosions: &[(i8, bool)]) {
        self.starters.push(Starter::new(pos, explosions));
    }

    /// The starters' `tick()`.
    pub(super) fn tick_starters(&mut self) {
        if self.starters.is_empty() {
            return;
        }
        let cam = self.settings.camera;
        let mut starters = std::mem::take(&mut self.starters);
        starters.retain_mut(|s| {
            // `isFarAway`: not within 16 blocks of the camera (`!(squaredDistanceTo < 256.0)`)
            let (dx, dy, dz) = (cam.0 - s.x, cam.1 - s.y, cam.2 - s.z);
            let far = !(dx * dx + dy * dy + dz * dz < 256.0);
            if s.life == 0 && s.explosions {
                let name = match (s.large, far) {
                    (true, true) => "fireworks.largeBlast_far",
                    (true, false) => "fireworks.largeBlast",
                    (false, true) => "fireworks.blast_far",
                    (false, false) => "fireworks.blast",
                };
                let pitch = 0.95f32 + self.rnd.next_float() * 0.1f32;
                self.hear_far(name, s.x, s.y, s.z, 20.0, pitch);
            }
            s.life += 1;
            if s.life > s.lifetime {
                if s.twinkle_delay {
                    let name = if far { "fireworks.twinkle_far" } else { "fireworks.twinkle" };
                    let pitch = 0.9f32 + self.rnd.next_float() * 0.15f32;
                    self.hear_far(name, s.x, s.y, s.z, 20.0, pitch);
                }
                return false;
            }
            true
        });
        starters.append(&mut self.starters);
        self.starters = starters;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explosion(ty: i8, flicker: bool) -> Nbt {
        let mut c = NbtCompound::new();
        c.put("Type", Nbt::Byte(ty));
        c.put("Flicker", Nbt::Byte(flicker as i8));
        Nbt::Compound(c)
    }

    fn tag(list: Vec<Nbt>) -> NbtCompound {
        let mut l = mc_core::nbt::NbtList::default();
        l.elements = list;
        let mut c = NbtCompound::new();
        c.put("Explosions", Nbt::List(l));
        c
    }

    #[test]
    fn the_explosions_of_a_rocket_are_read_from_its_tag() {
        assert_eq!(explosions_of(None), vec![]);
        assert_eq!(explosions_of(Some(&NbtCompound::new())), vec![]);
        assert_eq!(explosions_of(Some(&tag(vec![explosion(1, false), explosion(4, true)]))), vec![(1, false), (4, true)]);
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
        pm.add_firework_starter((3.0, 4.0, 0.0), &[(0, false)]);
        // one star, no flicker: lifetime 1; the blast on tick 0, nothing else
        assert_eq!(sounds_of(&mut pm, 10), vec![(0, "fireworks.blast", 20.0, true)]);
        // a flickering large ball, 100 blocks away: the far large blast, then the far twinkle after 1 + 15 + 1 ticks
        pm.add_firework_starter((100.0, 0.0, 0.0), &[(1, true)]);
        assert_eq!(sounds_of(&mut pm, 30), vec![(0, "fireworks.largeBlast_far", 20.0, true), (16, "fireworks.twinkle_far", 20.0, true)]);
        assert!(pm.starters.is_empty());
        // within 16 blocks the near variants
        pm.add_firework_starter((5.0, 0.0, 0.0), &[(0, false), (0, true), (2, false)]);
        let s = sounds_of(&mut pm, 40);
        assert_eq!(s[0].1, "fireworks.largeBlast", "three stars make the large blast");
        assert_eq!(s[1].1, "fireworks.twinkle");
        // no stars: no sound at all
        pm.add_firework_starter((5.0, 0.0, 0.0), &[]);
        assert!(sounds_of(&mut pm, 20).is_empty());
    }
}
