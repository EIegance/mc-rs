//! `GameRenderer.tickRain` (D213): the splashes and smoke where the rain falls near the camera, and the rain's sound. Runs once per
//! tick after `GameRenderer.ticks++`, from a Random of its own that is reseeded each tick (`ticks * 312987231L`), so its draws are a
//! pure function of the tick count.
//!
//! Deviation: the original reads `Block.getMinY()`, a field that the last `setBlockBounds` call left behind (a stale value after
//! a slab or a stair was drawn); here it is the block's own `minY`.

use super::fx::Rnd;
use super::kinds;
use super::ParticleManager;
use mc_core::block::{self, Material};
use mc_core::world::World;
use mc_jvm::JavaRandom;

impl ParticleManager {
    /// One `tickRain`: `rain` is `world.getRain(1.0F)`, `fancy` the graphics option, `ticks` `GameRenderer.ticks` (already
    /// incremented), `camera` the camera entity's position (`x`, eye `y`, `z`).
    pub fn tick_rain(&mut self, world: &mut World, camera: (f64, f64, f64), rain: f32, fancy: bool, ticks: i32) {
        let mut rain = rain;
        if !fancy {
            rain /= 2.0f32;
        }
        if rain == 0.0f32 {
            return;
        }
        let random: JavaRandom = std::mem::replace(&mut self.rain_random, JavaRandom::new(0));
        random.set_seed((ticks as i64).wrapping_mul(312987231));
        let (cx, cy, cz) = (camera.0.floor() as i32, camera.1.floor() as i32, camera.2.floor() as i32);
        let range = 10;
        let (mut sx, mut sy, mut sz) = (0.0f64, 0.0f64, 0.0f64);
        let mut seen = 0;
        let mut count = (100.0f32 * rain * rain) as i32;
        match self.settings.particles {
            1 => count >>= 1,
            2 => count = 0,
            _ => {}
        }
        for _ in 0..count {
            let x = cx + random.next_int_bounded(range) - random.next_int_bounded(range);
            let z = cz + random.next_int_bounded(range) - random.next_int_bounded(range);
            // (a chunk that has not arrived is the client's empty chunk: height -1, no block, so the test below fails)
            if !world.is_chunk_loaded_at(x >> 4, z >> 4) {
                continue;
            }
            let h = world.get_precipitation_height(x, z);
            let id = world.get_block(x, h - 1, z);
            let biome = world.biome_at(x, h, z);
            if h <= cy + range && h >= cy - range && biome.is_rainy() && biome.temperature >= 0.2f32 {
                let fx = random.next_float();
                let fz = random.next_float();
                if id > 0 {
                    // (an id this build does not know, a newer server's block: no splash)
                    let Some(props) = block::by_id(id) else { continue };
                    let min_y = props.shape[1];
                    let (px, py, pz) = ((x as f32 + fx) as f64, (h as f32 + 0.1f32) as f64 - min_y, (z as f32 + fz) as f64);
                    if props.material == Material::Lava {
                        let own = self.next_own();
                        let mut p = kinds::smoke(Rnd { own: &own, math: &self.math }, px, py, pz, 0.0, 0.0, 0.0, 1.0);
                        p.rand = own;
                        if self.admitted("smoke", (px, py, pz)) {
                            self.add(p);
                        }
                    } else {
                        seen += 1;
                        if random.next_int_bounded(seen) == 0 {
                            sx = px;
                            sy = py;
                            sz = pz;
                        }
                        let own = self.next_own();
                        let mut p = kinds::rain_splash(Rnd { own: &own, math: &self.math }, px, py, pz);
                        p.rand = own;
                        if self.admitted("splash", (px, py, pz)) {
                            self.add(p);
                        }
                    }
                }
            }
        }
        if seen > 0 {
            // `this.random.nextInt(3) < this.weatherSoundAttempts++`
            let draw = random.next_int_bounded(3);
            let attempts = self.weather_sound_attempts;
            self.weather_sound_attempts += 1;
            if draw < attempts {
                self.weather_sound_attempts = 0;
                self.rain_sound(world, camera, (sx, sy, sz));
            }
        }
        self.rain_random = random;
    }

    fn rain_sound(&mut self, world: &mut World, camera: (f64, f64, f64), at: (f64, f64, f64)) {
        let covered = at.1 > camera.1 + 1.0 && world.get_precipitation_height(camera.0.floor() as i32, camera.2.floor() as i32) > camera.1.floor() as i32;
        if covered {
            self.hear("ambient.weather.rain", at.0, at.1, at.2, 0.1, 0.5);
        } else {
            self.hear("ambient.weather.rain", at.0, at.1, at.2, 0.2, 1.0);
        }
    }
}
