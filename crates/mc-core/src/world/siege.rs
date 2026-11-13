//! `VillageSiege` (D157), bug-for-bug: at night a village of ten doors and twenty villagers near a player is besieged by
//! zombies - in the original the siege can never place one: `findSpawnPos` discards the position it finds and returns
//! null, so `initSiege` fails every tick of the night (drawing `World.random` for the siege place and the spawn
//! positions each time) and `spawnZombies` is never reached.

use super::*;
use crate::math_helper::{cos, sin};

/// `VillageSiege`'s fields. `state` is -1 until the first daylight tick (then 0 by day; 1 a siege may start, 2 not
/// tonight).
#[derive(Clone, Debug)]
pub struct Siege {
    pub state: i32,
    pub ready: bool,
    pub zombie_count: i32,
    pub cooldown: i32,
    /// The village of the last player `initSiege` looked at (an arena index).
    pub village: Option<usize>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Default for Siege {
    fn default() -> Self {
        Self { state: -1, ready: false, zombie_count: 0, cooldown: 0, village: None, x: 0, y: 0, z: 0 }
    }
}

impl World {
    /// `VillageSiege.tick()` (the `if (var1)` debug branch is dead code).
    pub(super) fn village_siege_tick(&mut self) {
        if self.ambient_darkness < 4 {
            self.siege.state = 0;
            return;
        }
        if self.siege.state == 2 {
            return;
        }
        if self.siege.state == 0 {
            let t = self.time_of_day(0.0);
            if (t as f64) < 0.5 || (t as f64) > 0.501 {
                return;
            }
            self.siege.state = if self.random.next_int_bounded(10) == 0 { 1 } else { 2 };
            self.siege.ready = false;
            if self.siege.state == 2 {
                return;
            }
        }
        if !self.siege.ready {
            if !self.siege_init() {
                return;
            }
            self.siege.ready = true;
            if self.vox.is_some() {
                // VOX (alpha 2, E4): a siege starting is the alarm bell's cue
                if let Some(v) = self.siege.village {
                    self.vox_events_alarm(v);
                }
            }
        }
        if self.siege.cooldown > 0 {
            self.siege.cooldown -= 1;
        } else {
            self.siege.cooldown = 2;
            if self.siege.zombie_count > 0 {
                // spawnZombies: vanilla's findSpawnPos builds the Vec3d it found and then returns null (always), and initSiege
                // only sets zombieCount (20) when findSpawnPos returned a position: no zombie is ever spawned and this is never reached
                unreachable!("VillageSiege.zombieCount > 0: initSiege needs findSpawnPos to return a position, which vanilla's never does");
            } else {
                self.siege.state = 2;
            }
        }
    }

    /// `VillageSiege.initSiege()`.
    fn siege_init(&mut self) -> bool {
        for i in 0..self.players.len() {
            let (px, py, pz) = self.players[i];
            let village = self.villages.nearest_village(px as i32, py as i32, pz as i32, 1);
            self.siege.village = village;
            let Some(v) = village else { continue };
            let (doors, since_update, pop) = {
                let vl = &self.villages.arena[v];
                (vl.doors.len(), vl.ticks - vl.last_update_tick, vl.population_size)
            };
            if doors >= 10 && since_update >= 20 && pop >= 20 {
                let center = self.villages.arena[v].center;
                let radius = self.villages.arena[v].radius as f32;
                let mut inside_other = false;
                for _ in 0..10 {
                    let a = self.random.next_float() * std::f32::consts::PI * 2.0f32;
                    self.siege.x = center.0 + ((cos(a) * radius) as f64 * 0.9) as i32;
                    self.siege.y = center.1;
                    let b = self.random.next_float() * std::f32::consts::PI * 2.0f32;
                    self.siege.z = center.2 + ((sin(b) * radius) as f64 * 0.9) as i32;
                    inside_other = false;
                    let list = self.villages.list.clone();
                    for other in list {
                        if other != v && self.villages.arena[other].contains(self.siege.x, self.siege.y, self.siege.z) {
                            inside_other = true;
                            break;
                        }
                    }
                    if !inside_other {
                        break;
                    }
                }
                if inside_other {
                    return false;
                }
                if self.siege_find_spawn_pos(v, self.siege.x, self.siege.y, self.siege.z).is_some() {
                    self.siege.cooldown = 0;
                    self.siege.zombie_count = 20;
                    return true;
                }
            }
        }
        false
    }

    /// `VillageSiege.findSpawnPos`: ten tries of `World.random` draws; the position found is created and thrown away,
    /// the method returns null.
    fn siege_find_spawn_pos(&mut self, village: usize, sx: i32, sy: i32, sz: i32) -> Option<(i32, i32, i32)> {
        for _ in 0..10 {
            let x = sx + self.random.next_int_bounded(16) - 8;
            let y = sy + self.random.next_int_bounded(6) - 3;
            let z = sz + self.random.next_int_bounded(16) - 8;
            if self.villages.arena[village].contains(x, y, z) && self.is_valid_monster_spawn_pos(x, y, z) {
                // (`getVec3dPool().create(x, y, z)`, thrown away)
                self.vec3_pool.create_n(1);
            }
        }
        None
    }
}
