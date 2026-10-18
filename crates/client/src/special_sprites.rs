//! The items atlas's two sprites that move by themselves (D202): `CompassSprite` (points at the world's spawn point) and
//! `ClockSprite` (shows the time of day). `TextureAtlas.bindAndTick` ticks them once per `Minecraft.tick` with the rest of
//! the atlas; a tick that picks another frame uploads it (`TextureUtil.upload`, `glTexSubImage2D`) into the stitched items atlas
//! (`Ctx::tick_special_sprites`).

#![allow(clippy::manual_clamp, clippy::identity_op)] // (the vanilla `if` chains, kept as written)

/// What the sprites read of the game (`Minecraft.world` / `Minecraft.player`): none while no world is open.
#[derive(Clone, Copy, Debug)]
pub struct SpriteWorld {
    /// `world.getTimeOfDay(1.0F)` (a float).
    pub time_of_day: f32,
    /// `world.dimension.isNatural()`.
    pub natural: bool,
    /// `world.getSpawnPoint()` x and z.
    pub spawn: (i32, i32),
    /// The player's x, z and yaw (a float).
    pub player: (f64, f64, f32),
}

/// One sprite: its frames (RGBA, `size` x `size`), `activeFrame`, `angle` and `angleDelta`.
struct Needle {
    size: i32,
    frames: Vec<Vec<u8>>,
    active: usize,
    angle: f64,
    angle_delta: f64,
}

impl Needle {
    fn load(res: &mut crate::resources::Resources, name: &str) -> Needle {
        let mut n = Needle { size: 16, frames: Vec::new(), active: 0, angle: 0.0, angle_delta: 0.0 };
        n.load_frames(res, name);
        n
    }

    /// `TextureAtlasSprite.load` (`clear()` first: the first frame shows again); a sprite that cannot be loaded has no frames.
    /// The angle the sprite points at (`currentAngle`, `angleDelta`) is the object's own and stays.
    fn load_frames(&mut self, res: &mut crate::resources::Resources, name: &str) {
        self.active = 0;
        self.frames.clear();
        let Some(l) = crate::atlas::load_sprite(res, "items", name) else { return };
        self.size = l.width;
        self.frames = l
            .frames
            .iter()
            .map(|f| f.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]).collect())
            .collect();
    }

    /// `(int) x % n`, then `while (v < 0) v = (v + n) % n`.
    fn pick(&self, x: f64) -> usize {
        let n = self.frames.len() as i32;
        let mut v = (x as i32) % n;
        while v < 0 {
            v = (v + n) % n;
        }
        v as usize
    }
}

/// The compass and the clock of the items atlas, and the `Math.random()` they use outside the overworld.
pub struct SpecialSprites {
    compass: Needle,
    clock: Needle,
    random: mc_jvm::JavaRandom,
}

impl SpecialSprites {
    pub fn load(res: &mut crate::resources::Resources) -> Self {
        Self { compass: Needle::load(res, "compass"), clock: Needle::load(res, "clock"), random: mc_jvm::JavaRandom::new(crate::clock_seed()) }
    }

    /// A resource reload (`TextureAtlas.load` of the items atlas): the sprites read their files again.
    pub fn reload(&mut self, res: &mut crate::resources::Resources) {
        self.compass.load_frames(res, "compass");
        self.clock.load_frames(res, "clock");
    }

    /// The frame a sprite shows now (its texture is made from it).
    pub fn current(&self, name: &str) -> Option<(i32, &[u8])> {
        let n = match name {
            "compass" => &self.compass,
            "clock" => &self.clock,
            _ => return None,
        };
        n.frames.get(n.active).map(|f| (n.size, f.as_slice()))
    }

    /// `TextureAtlas.tick` for the items atlas: the compass, then the clock (they do not share state). Returns the sprites whose
    /// frame changed: the caller uploads them (`upload`).
    pub fn tick(&mut self, world: Option<SpriteWorld>) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.tick_compass(world) {
            changed.push("compass");
        }
        if self.tick_clock(world) {
            changed.push("clock");
        }
        changed
    }

    /// `CompassSprite.tick()` -> `tick(world, x, z, yaw, findSpawnPoint, false)` (no world: `tick(null, 0, 0, 0, true, false)`).
    fn tick_compass(&mut self, world: Option<SpriteWorld>) -> bool {
        let c = &mut self.compass;
        if c.frames.is_empty() {
            return false;
        }
        let mut var10 = 0.0f64;
        if let Some(w) = world {
            let var13 = (w.spawn.0 as f64) - w.player.0;
            let var15 = (w.spawn.1 as f64) - w.player.1;
            let z = (w.player.2 as f64) % 360.0;
            var10 = -((z - 90.0) * std::f64::consts::PI / 180.0 - mc_jvm::strict_trig::atan2(var15, var13));
            if !w.natural {
                var10 = self.random.next_double() * std::f64::consts::PI as f32 as f64 * 2.0;
            }
        }
        let mut var18 = var10 - c.angle;
        while var18 < -std::f64::consts::PI {
            var18 += std::f64::consts::PI * 2.0;
        }
        while var18 >= std::f64::consts::PI {
            var18 -= std::f64::consts::PI * 2.0;
        }
        if var18 < -1.0 {
            var18 = -1.0;
        }
        if var18 > 1.0 {
            var18 = 1.0;
        }
        c.angle_delta += var18 * 0.1;
        c.angle_delta *= 0.8;
        c.angle += c.angle_delta;
        let var19 = c.pick((c.angle / (std::f64::consts::PI * 2.0) + 1.0) * c.frames.len() as f64);
        if var19 != c.active {
            c.active = var19;
            return true;
        }
        false
    }

    /// `ClockSprite.tick()`.
    fn tick_clock(&mut self, world: Option<SpriteWorld>) -> bool {
        let c = &mut self.clock;
        if c.frames.is_empty() {
            return false;
        }
        let mut var2 = 0.0f64;
        if let Some(w) = world {
            var2 = w.time_of_day as f64;
            if !w.natural {
                var2 = self.random.next_double();
            }
        }
        let mut var7 = var2 - c.angle;
        while var7 < -0.5 {
            var7 += 1.0;
        }
        while var7 >= 0.5 {
            var7 -= 1.0;
        }
        if var7 < -1.0 {
            var7 = -1.0;
        }
        if var7 > 1.0 {
            var7 = 1.0;
        }
        c.angle_delta += var7 * 0.1;
        c.angle_delta *= 0.8;
        c.angle += c.angle_delta;
        let var6 = c.pick((c.angle + 1.0) * c.frames.len() as f64);
        if var6 != c.active {
            c.active = var6;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needle(n: usize) -> Needle {
        Needle { size: 16, frames: vec![vec![0u8; 4]; n], active: 0, angle: 0.0, angle_delta: 0.0 }
    }

    /// The clock at noon (time of day 0.0 ... 0.5): it eases towards the time (angle += delta, delta damped) and wraps through frames.
    #[test]
    fn clock_eases_to_the_time() {
        let mut s = SpecialSprites { compass: needle(32), clock: needle(64), random: mc_jvm::JavaRandom::new(1) };
        let w = SpriteWorld { time_of_day: 0.25, natural: true, spawn: (0, 0), player: (0.0, 0.0, 0.0) };
        let mut frames = Vec::new();
        for _ in 0..60 {
            s.tick(Some(w));
            frames.push(s.clock.active);
        }
        assert_eq!(frames[0], 0 + ((1.0 + 0.0 + 0.02) * 64.0) as usize % 64, "first tick moves by 0.25 * 0.1 * 0.8 = 0.02");
        // settles at (0.25 + 1.0) * 64 = 80 -> frame 16
        assert_eq!(*frames.last().unwrap(), 16);
    }

    /// The compass with the spawn point to the north-west of a player facing south: converges to a stable frame.
    #[test]
    fn compass_settles() {
        let mut s = SpecialSprites { compass: needle(32), clock: needle(64), random: mc_jvm::JavaRandom::new(1) };
        let w = SpriteWorld { time_of_day: 0.0, natural: true, spawn: (-100, -100), player: (0.0, 0.0, 0.0) };
        for _ in 0..400 {
            s.tick(Some(w));
        }
        let a = s.compass.active;
        assert!(s.tick(Some(w)).is_empty());
        assert_eq!(s.compass.active, a);
    }
}
