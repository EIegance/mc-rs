//! Scripted sound scenes (D213): `MC_SANDBOX_PLAY=sound:<name>` with `MC_SOUND=null MC_SOUND_LOG=1` prints every sound the engine
//! is asked to play (`[sound] name -> file volume pitch at (x, y, z)`), so each path can be compared with its vanilla source.
//!
//! - `place`: a stone, a plank, a grass block, a glass, a sand, a gravel, a wool, a torch and a slab placed one after another on the
//!   ground through the real use path (`ItemBlock.onItemUse`'s place sound, `getPlaceSound`, `(volume + 1) / 2`, `pitch * 0.8`).
//! - `step`: the body walks forward on grass for 60 ticks (`Entity.playStepSound` through the random-less step counter).
//! - `ambient`: liquid, fire and a portal block in front of the camera for the random display ticks (the water flow, the lava pops
//!   and crackle, the fire crackle, the portal hum) and rain (`GameRenderer.tickRain`).

use super::*;

impl Game {
    pub(super) fn play_sound(&mut self, arg: &str) {
        match arg {
            "place" => self.sound_place(),
            "step" => self.sound_step(),
            "ambient" => self.sound_ambient(),
            "fireworks" => self.sound_fireworks(),
            "break" => self.sound_break(),
            _ => {
                if self.age == 20 {
                    eprintln!("[play] unknown sound scene {arg}");
                }
            }
        }
    }

    fn sound_place(&mut self) {
        // stone, planks, grass, glass, sand, gravel, wool, torch, a slab
        const ITEMS: [(i32, i32); 9] = [(1, 0), (5, 0), (2, 0), (20, 0), (12, 0), (13, 0), (35, 0), (50, 0), (44, 0)];
        match self.age {
            20 => {
                if self.play_setup(60.0).is_none() {
                    return;
                }
                for (i, (id, meta)) in ITEMS.iter().enumerate() {
                    self.give(i, *id, 8, *meta);
                }
                // `MC_SOUND_CREATIVE=1`: the same in creative mode
                if std::env::var("MC_SOUND_CREATIVE").is_ok() {
                    self.player.borrow_mut().creative = true;
                    if let Some(b) = self.body.as_mut() {
                        crate::survival::set_mode(b, true);
                    }
                }
            }
            t if t >= 30 && (t - 30) % 6 == 0 && ((t - 30) / 6) < ITEMS.len() as i32 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let i = (t - 30) / 6;
                self.player.borrow_mut().select(i as usize);
                // the ground block two cells ahead, one column per item (3 cells apart so the placed blocks do not meet)
                self.aim_block(x0 - 12 + i * 3, g, z0 + 2, 1);
                self.use_item();
                eprintln!("[play] placed item {} at column {i}", ITEMS[i as usize].0);
            }
            _ => {}
        }
    }

    /// The body walks 60 ticks forward on the patch (grass), then sprints for 40 and sneaks for 40.
    fn sound_step(&mut self) {
        let walking = |forward: bool, sprint: bool, sneak: bool| WalkKeys { forward, sprint, sneak, ..WalkKeys::default() };
        match self.age {
            20 => {
                self.play_setup(0.0);
            }
            30 => self.scripted_keys = Some(walking(true, false, false)),
            90 => self.scripted_keys = Some(walking(true, true, false)),
            130 => self.scripted_keys = Some(walking(true, false, true)),
            170 => self.scripted_keys = None,
            _ => {}
        }
    }

    /// Creative: a stone, a glass pane and a torch broken one after another (each break must make exactly one break sound).
    fn sound_break(&mut self) {
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.play_setup(60.0) else { return };
                self.player.borrow_mut().creative = true;
                if let Some(b) = self.body.as_mut() {
                    crate::survival::set_mode(b, true);
                }
                let Some(w) = self.world.as_mut() else { return };
                for (i, id) in [1, 102, 50].into_iter().enumerate() {
                    w.set_block_with_metadata(x0 - 4 + i as i32 * 3, g + 1, z0 + 2, id, 0, 3);
                }
                self.remesh_now();
            }
            t if t >= 30 && (t - 30) % 12 == 0 && (t - 30) / 12 < 3 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let i = (t - 30) / 12;
                self.aim_block(x0 - 4 + i * 3, g + 1, z0 + 2, 1);
                eprintln!("[play] break {i}");
                self.break_block();
            }
            _ => {}
        }
    }

    /// A rocket with a large flickering star shot from the hand at the ground: the launch, the blast and, 16 ticks later, the twinkle.
    fn sound_fireworks(&mut self) {
        use mc_core::nbt::{Nbt, NbtCompound, NbtList};
        match self.age {
            20 => {
                if self.play_setup(60.0).is_none() {
                    return;
                }
                let mut star = NbtCompound::new();
                star.put("Type", Nbt::Byte(1));
                star.put("Flicker", Nbt::Byte(1));
                star.put("Colors", Nbt::IntArray(vec![0xFF0000]));
                let mut list = NbtList::default();
                list.elements.push(Nbt::Compound(star));
                let mut tag = NbtCompound::new();
                tag.put("Flight", Nbt::Byte(1));
                tag.put("Explosions", Nbt::List(list));
                let mut root = NbtCompound::new();
                root.put("Fireworks", Nbt::Compound(tag));
                let mut stack = mc_core::item::ItemStack::new(401, 1, 0);
                stack.nbt = Some(root);
                self.player.borrow_mut().inv.items[0] = Some(stack);
            }
            30 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                self.aim_block(x0, g, z0 + 2, 1);
                self.use_item();
            }
            _ => {}
        }
    }

    /// Water flowing, lava, burning netherrack and a portal block within sight; with `MC_SOUND_RAIN=1` it rains.
    fn sound_ambient(&mut self) {
        if self.age == 200 {
            // what the world looks like now: the flowing water, the lava, the biome under the camera
            let (cx, cz) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
            let Some(w) = self.world.as_mut() else { return };
            let mut flowing = 0;
            let mut lava = 0;
            for x in cx - 12..=cx + 12 {
                for z in cz - 12..=cz + 12 {
                    for y in 60..80 {
                        let id = w.get_block(x, y, z);
                        let meta = w.get_block_metadata(x, y, z);
                        if matches!(id, 8 | 9) && meta > 0 && meta < 8 {
                            flowing += 1;
                        }
                        if matches!(id, 10 | 11) {
                            lava += 1;
                        }
                    }
                }
            }
            let b = w.get_biome(cx, cz);
            eprintln!("[play] flowing water cells {flowing}, lava cells {lava}, biome {} rainy {} temperature {} raining {} rain {}", b.id, b.is_rainy(), b.temperature, w.weather.raining, w.weather.rain);
        }
        if self.age != 20 {
            return;
        }
        let Some((x0, g, z0)) = self.play_setup(10.0) else { return };
        let Some(w) = self.world.as_mut() else { return };
        // a spring on a pillar: the water flows down and out (still water 9, metadata 0 is a source)
        for dy in 1..=4 {
            w.set_block_with_metadata(x0 - 6, g + dy, z0 + 6, 1, 0, 3);
        }
        w.set_block_with_metadata(x0 - 6, g + 5, z0 + 6, 8, 0, 3);
        // a lava pool: a source on the floor with a stone rim
        for dx in -1..=1 {
            for dz in -1..=1 {
                w.set_block_with_metadata(x0 + 6 + dx, g, z0 + 6 + dz, 1, 0, 3);
            }
        }
        w.set_block_with_metadata(x0 + 6, g + 1, z0 + 6, 10, 0, 3);
        // netherrack with fire on top
        for dx in 0..4 {
            w.set_block_with_metadata(x0 + dx, g + 1, z0 + 8, 87, 0, 3);
            w.set_block_with_metadata(x0 + dx, g + 2, z0 + 8, 51, 0, 3);
        }
        // the portal block (no neighbour update: it has no frame)
        w.set_block_with_metadata(x0, g + 1, z0 + 5, 90, 0, 2);
        // plains under the camera (a taiga is too cold for rain: `getTemperature() >= 0.2F`)
        for cx in (x0 >> 4) - 2..=(x0 >> 4) + 2 {
            for cz in (z0 >> 4) - 2..=(z0 >> 4) + 2 {
                if let Some(c) = w.chunk_mut(cx, cz) {
                    c.biomes.fill(1);
                }
            }
        }
        if std::env::var("MC_SOUND_RAIN").is_ok() {
            w.weather.raining = true;
            w.weather.rain_time = 100000;
            w.weather.rain = 1.0;
            w.weather.prev_rain = 1.0;
        }
        self.remesh_now();
    }
}
