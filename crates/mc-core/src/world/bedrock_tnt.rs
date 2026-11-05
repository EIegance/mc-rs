//! BEDROCK-TNT (`breakable-bedrock`): the world side of [`crate::bedrock_ext`]. Primed TNT and TNT minecarts add their blast to a group
//! ([`World::bedrock_count_blast`], from `explode_full`); [`World::bedrock_tick`] (end of `tick_server`, only with the extension on) resolves
//! each group once its window has passed: every bedrock block within reach takes damage, a block at 1 breaks. Damaged blocks heal after
//! `decay.after.ticks` without new damage. The cracks go out as `BlockMiningProgress` events whose breaker id is [`crack_id`] of the block,
//! again every `refresh.ticks` (the client drops a crack nobody updated for 400 ticks), and with stage -1 when the block is whole or gone.

use super::*;
use crate::bedrock_ext::{bedrock_between, crack_id, stage_of, Blast, Entry, BEDROCK, BREAK_AT};

impl World {
    /// A TNT or TNT minecart blast of `power` at the given centre (every dimension, bedrock anywhere).
    pub(super) fn bedrock_count_blast(&mut self, x: f64, y: f64, z: f64, power: f32) {
        if let Some(b) = self.bedrock_tnt.as_mut() {
            b.add_blast(Blast { x, y, z, power });
        }
    }

    /// The damage (0..1) of the bedrock block at a cell, 0 when it has none.
    pub fn bedrock_damage_at(&self, x: i32, y: i32, z: i32) -> f32 {
        self.bedrock_tnt.as_ref().and_then(|b| b.damage.get(&(x, y, z))).map_or(0.0, |e| e.damage)
    }

    /// The block at a cell if its chunk is loaded, else None (never loads or generates).
    fn bedrock_block_if_loaded(&mut self, x: i32, y: i32, z: i32) -> Option<i32> {
        if !self.is_chunk_loaded_at(x >> 4, z >> 4) {
            return None;
        }
        Some(self.get_block(x, y, z))
    }

    fn bedrock_crack(&mut self, pos: (i32, i32, i32), stage: i32) {
        self.entity_notify(EntityEvent::MiningProgress { id: crack_id(pos.0, pos.1, pos.2), x: pos.0, y: pos.1, z: pos.2, progress: stage });
    }

    /// One tick of the extension: the clock, the groups that are ready, then (every 20 ticks) healing, the refresh and the save.
    pub(super) fn bedrock_tick(&mut self) {
        let Some(b) = self.bedrock_tnt.as_mut() else { return };
        b.tick += 1;
        let ready = b.take_ready();
        let cfg = b.cfg.clone();
        for g in ready {
            let power = g.total_power();
            let (cx, cy, cz) = g.centre();
            let reach = cfg.reach(power);
            let r = reach.ceil() as i32;
            let (bx, by, bz) = (cx.floor() as i32, cy.floor() as i32, cz.floor() as i32);
            let mut hits: Vec<((i32, i32, i32), f32)> = Vec::new();
            for x in bx - r..=bx + r {
                for z in bz - r..=bz + r {
                    if !self.is_chunk_loaded_at(x >> 4, z >> 4) {
                        continue;
                    }
                    for y in by - r..=by + r {
                        let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2) + (z as f64 + 0.5 - cz).powi(2)).sqrt();
                        if d >= reach || self.get_block(x, y, z) != BEDROCK {
                            continue;
                        }
                        let mut dmg = cfg.damage_at(power, d);
                        if dmg > 0.0 {
                            // bedrock between the centre and this block shields it (0.3, then 0.1, then nothing)
                            let between = bedrock_between((cx, cy, cz), (x, y, z), 3, |bx, by, bz| self.bedrock_block_if_loaded(bx, by, bz) == Some(BEDROCK));
                            dmg *= cfg.shield_factor(between);
                        }
                        if dmg > 0.0 {
                            hits.push(((x, y, z), dmg));
                        }
                    }
                }
            }
            for (pos, dmg) in hits {
                self.bedrock_add_damage(pos, dmg);
            }
        }
        let tick = self.bedrock_tnt.as_ref().map_or(0, |b| b.tick);
        if tick % 20 == 0 {
            self.bedrock_maintain();
        }
    }

    /// Adds damage to a block: breaks it at 1 (it becomes air and drops nothing), else shows the crack.
    pub fn bedrock_add_damage(&mut self, pos: (i32, i32, i32), dmg: f32) {
        let Some(b) = self.bedrock_tnt.as_mut() else { return };
        let tick = b.tick;
        let e = b.damage.entry(pos).or_insert(Entry { damage: 0.0, last_tick: tick });
        e.damage = (e.damage + dmg).min(1.0);
        e.last_tick = tick;
        let damage = e.damage;
        b.dirty = true;
        if damage >= BREAK_AT {
            b.damage.remove(&pos);
            self.set_block_with_metadata(pos.0, pos.1, pos.2, 0, 0, 3);
            self.bedrock_crack(pos, -1);
        } else {
            self.bedrock_crack(pos, stage_of(damage));
        }
    }

    /// Every 20 ticks: damaged blocks that are no longer bedrock are forgotten, the ones nobody hit for `decay.after.ticks` heal, the cracks are
    /// sent again every `refresh.ticks`, and the file is written when it changed (and once a minute otherwise).
    fn bedrock_maintain(&mut self) {
        let Some(b) = self.bedrock_tnt.as_ref() else { return };
        let (tick, cfg) = (b.tick, b.cfg.clone());
        let refresh = tick - b.last_refresh >= cfg.refresh_ticks;
        let cells: Vec<((i32, i32, i32), Entry)> = b.damage.iter().map(|(p, e)| (*p, *e)).collect();
        let step = 20.0 / cfg.decay_ticks as f32;
        let mut changed = false;
        for (pos, e) in cells {
            let Some(id) = self.bedrock_block_if_loaded(pos.0, pos.1, pos.2) else { continue };
            let b = self.bedrock_tnt.as_mut().expect("on");
            if id != BEDROCK {
                b.damage.remove(&pos);
                changed = true;
                self.bedrock_crack(pos, -1);
                continue;
            }
            let old_stage = stage_of(e.damage);
            if tick - e.last_tick > cfg.decay_after_ticks {
                let left = e.damage - step;
                changed = true;
                if left <= 0.0 {
                    b.damage.remove(&pos);
                    self.bedrock_crack(pos, -1);
                    continue;
                }
                b.damage.get_mut(&pos).expect("there").damage = left;
                if refresh || stage_of(left) != old_stage {
                    self.bedrock_crack(pos, stage_of(left));
                }
            } else if refresh {
                self.bedrock_crack(pos, old_stage);
            }
        }
        let b = self.bedrock_tnt.as_mut().expect("on");
        if refresh {
            b.last_refresh = tick;
        }
        if changed {
            b.dirty = true;
        }
        if b.dirty || (!b.damage.is_empty() && tick - b.last_save >= 1200) {
            b.save();
        }
    }
}
