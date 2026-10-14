//! Scripted sandbox checks of the item interactions (D207; `MC_SANDBOX_PLAY=<mode>`, run by `tools/scripts/check_interactions.py`):
//!
//! - `drop[:all][:creative]`: five cobblestones in slot 0, the drop key (Control with `all`), then the body stands on the thrown item
//!   25 ticks later (inside the pickup delay of 40) and stays there. Prints the item as it was made (`[hands] dropped`) from the body's
//!   Random, pinned to a seed, the slot after the key, and the tick the stack came back (`[hands] picked up`).
//! - `xp[:survival]`: two experience orbs (5 and 17) at the body's feet and 4 blocks away, creative by default: the experience
//!   the body has at ticks 26 and 140 (the far orb looks for a player only `networkId % 100` ticks after it was made) (`[hands] xp`).
//! - `pick[:creative]`: the middle click on a row of blocks (stone, wool, lapis ore, a log, a double slab, wheat, a bed's foot is not
//!   made); the selected slot and its stack after each click (`[hands] pick`).

use super::*;
use mc_core::entity::XpOrbEntity;

/// The seed of the body's Random in the drop check (the check script re-derives the throw from it).
pub const DROP_SEED: i64 = 1234;

#[derive(Default)]
pub(super) struct HandsScript {
    /// The tick of the drop key.
    drop_age: i32,
    /// The size of slot 0 before the pickup was seen.
    last_size: i32,
    picked: bool,
    /// The pickups seen by [`Game::pickup_effect`] before the script began (none).
    fx_before: usize,
}

impl Game {
    pub(super) fn play_hands(&mut self, kind: &str, arg: &str) {
        match kind {
            "drop" => self.hands_drop(arg),
            "xp" => self.hands_xp(arg),
            _ => self.hands_pick(arg),
        }
    }

    /// The flat patch with the body in the mode (`creative`), its inventory empty, facing south and level.
    fn hands_setup(&mut self, creative: bool) -> Option<(i32, i32, i32)> {
        let anchor = self.play_setup(0.0)?;
        self.player.borrow_mut().creative = creative;
        if let Some(b) = self.body.as_mut() {
            survival::set_mode(b, creative);
            b.abilities.flying = false;
        }
        Some(anchor)
    }

    fn hands_drop(&mut self, arg: &str) {
        let whole = arg.contains("all");
        let creative = arg.contains("creative");
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.hands_setup(creative) else { return };
                self.give(0, 4, 5, 0);
                if let Some(b) = self.body.as_mut() {
                    b.living.random = mc_jvm::JavaRandom::new(DROP_SEED);
                }
                eprintln!("[hands] drop: patch at {x0} {g} {z0}, creative {creative}, whole {whole}");
            }
            24 => {
                self.hands_script.drop_age = self.age;
                self.hands_script.last_size = 5;
                self.hands_script.fx_before = self.pickups.len();
                let eye = self.pos;
                self.drop_item(whole);
                let slot0 = self.player.borrow().inv.items[0].as_ref().map(|s| (s.id, s.size));
                let (yaw, pitch) = (self.yaw, self.pitch);
                eprintln!("[hands] body eye {:.6} {:.6} {:.6} yaw {yaw} pitch {pitch}", eye.0, eye.1, eye.2);
                eprintln!("[hands] slot0 after the key: {slot0:?}");
                if let Some(it) = self.thrown_stack(eye) {
                    let b = &it.base;
                    eprintln!(
                        "[hands] dropped id {} size {} at {:.9} {:.9} {:.9} velocity {:.9} {:.9} {:.9} delay {}",
                        it.stack.id, it.stack.size, b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z, it.pickup_delay
                    );
                }
            }
            // 25 ticks after the key (inside the delay): the body is put on the item and stays there
            49 => {
                let eye = self.pos;
                let target = self.thrown_stack(eye).map(|it| (it.base.x, it.base.z, it.pickup_delay));
                if let Some((x, z, delay)) = target {
                    let feet = self.pos.1 - 1.62;
                    self.pos = (x, feet + 1.62, z);
                    self.prev = self.pos;
                    self.sync_body();
                    eprintln!("[hands] standing on the item at {x:.3} {z:.3} (delay {delay})");
                }
            }
            a if a > 49 => {
                let size = self.player.borrow().inv.items[0].as_ref().map_or(0, |s| s.size);
                let k = a - self.hands_script.drop_age;
                if !self.hands_script.picked && size > self.hands_script.last_size.min(if whole { 0 } else { 4 }) {
                    self.hands_script.picked = true;
                    let fx = self.pickups.len() - self.hands_script.fx_before;
                    eprintln!("[hands] picked up at k={k}: slot0 now {size}, {fx} pickup particles");
                }
                if a == 100 {
                    let left = self.world.as_ref().map_or(0, |w| w.entities().filter(|e| matches!(e, Entity::Item(_))).count());
                    eprintln!("[hands] drop end: slot0 {size}, {left} item entities left, picked {}", self.hands_script.picked);
                    std::process::exit(0);
                }
            }
            _ => {}
        }
    }

    /// The cobblestone item entity (the stack the script dropped) within 4 blocks of `near`: the generated world has items lying about.
    fn thrown_stack(&self, near: (f64, f64, f64)) -> Option<mc_core::entity::ItemEntity> {
        self.world.as_ref()?.entities().find_map(|e| match e {
            Entity::Item(it) if it.stack.id == 4 && (it.base.x - near.0).abs() < 4.0 && (it.base.z - near.2).abs() < 4.0 => Some(it.clone()),
            _ => None,
        })
    }

    fn hands_xp(&mut self, arg: &str) {
        let creative = !arg.contains("survival");
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.hands_setup(creative) else { return };
                eprintln!("[hands] xp: patch at {x0} {g} {z0}, creative {creative}");
            }
            24 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let (x, y, z) = (x0 as f64 + 0.5, g as f64 + 1.0, z0 as f64 + 0.5);
                if let Some(w) = self.world.as_mut() {
                    let seed = w.entity_randoms;
                    w.add_entity(Entity::XpOrb(XpOrbEntity::new(x, y, z, 5, seed)));
                    let seed = w.entity_randoms;
                    w.add_entity(Entity::XpOrb(XpOrbEntity::new(x + 4.0, y + 0.5, z, 17, seed)));
                }
                eprintln!("[hands] two orbs added (5 at the feet, 17 four blocks away)");
            }
            a if a == 26 || a == 80 || a == 140 => {
                let (total, level) = self.body.as_ref().map_or((0, 0), |b| (b.xp, b.xp_level));
                let orbs = self.world.as_ref().map_or(0, |w| w.entities().filter(|e| matches!(e, Entity::XpOrb(_))).count());
                eprintln!("[hands] xp at tick {a}: total {total} level {level}, {orbs} orbs left, {} pickup particles", self.pickups.len());
                if a == 140 {
                    std::process::exit(0);
                }
            }
            _ => {}
        }
    }

    fn hands_pick(&mut self, arg: &str) {
        let creative = arg.contains("creative");
        // (name, block id, metadata) in a row along +z from the body
        const ROW: [(&str, i32, i32); 7] = [("stone", 1, 0), ("wool 5", 35, 5), ("lapis ore", 21, 0), ("log 6", 17, 6), ("double slab 2", 43, 2), ("wheat 7", 59, 7), ("farmland", 60, 3)];
        match self.age {
            20 => {
                let Some((x0, g, z0)) = self.hands_setup(creative) else { return };
                self.give(0, 4, 64, 0);
                self.give(1, 35, 3, 5);
                self.player.borrow_mut().select(0);
                if let Some(w) = self.world.as_mut() {
                    for (i, (_, id, meta)) in ROW.iter().enumerate() {
                        let (x, y, z) = (x0 - 3 + i as i32, g + 1, z0 + 3);
                        if *id == 59 || *id == 60 {
                            w.set_block_with_metadata(x, y - 1, z, 60, 7, 3);
                        }
                        if *id != 60 {
                            w.set_block_with_metadata(x, y, z, *id, *meta, 3);
                        }
                    }
                }
                eprintln!("[hands] pick: row built at {} {} {}, creative {creative}", x0 - 3, g + 1, z0 + 3);
            }
            a if a >= 24 && (a - 24) % 3 == 0 && ((a - 24) / 3) < ROW.len() as i32 => {
                let Some((x0, g, z0)) = self.scene_anchor else { return };
                let i = ((a - 24) / 3) as usize;
                let (name, id, _) = ROW[i];
                // the farmland is the soil under the wheat
                let (x, y, z) = (x0 - 3 + i as i32, if id == 60 { g } else { g + 1 }, z0 + 3);
                self.aim_block(x, y, z, 1);
                self.pick_block();
                let p = self.player.borrow();
                let held = p.selected_stack().map(|s| (s.id, s.size, s.metadata));
                eprintln!("[hands] pick {name}: selected {} holds {held:?}", p.selected);
                if i == ROW.len() - 1 {
                    std::process::exit(0);
                }
            }
            _ => {}
        }
    }
}
