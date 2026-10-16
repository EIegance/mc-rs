//! `ServerPlayerInteractionManager` (survival mining) and the hand packets of `ServerPlayNetworkHandler`
//! (`handlePlayerHandAction`, `handleEntityAnimation`), with the world listener's `updateBlockMiningProgress` and
//! `doEvent` for the other players.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets_gen::{BlockMiningProgress, BlockUpdate, EntityAnimation, Stat, WorldEvent};

/// `ServerPlayerInteractionManager`'s mining state.
#[derive(Clone, Debug)]
pub struct Interaction {
    pub ticks: i32,
    pub mining: bool,
    pub mining_start: i32,
    pub target: (i32, i32, i32),
    pub was_mining: bool,
    pub prev_target: (i32, i32, i32),
    pub prev_mining_start: i32,
    pub prev_progress: i32,
}

impl Default for Interaction {
    fn default() -> Self {
        Self { ticks: 0, mining: false, mining_start: 0, target: (0, 0, 0), was_mining: false, prev_target: (0, 0, 0), prev_mining_start: 0, prev_progress: -1 }
    }
}

/// The blocks that `disableStats()` (in `Block`'s table or their constructors: crops).
const NO_STATS: [i32; 23] = [7, 8, 9, 10, 11, 26, 51, 52, 55, 59, 63, 64, 68, 71, 83, 92, 93, 94, 96, 141, 142, 149, 150];

/// `Stats.mergeBlockStats(stats)`'s pairs, in order.
pub(crate) const MERGES: [(usize, usize); 12] = [(9, 8), (11, 11), (91, 86), (62, 61), (74, 73), (94, 93), (76, 75), (40, 39), (43, 44), (125, 126), (2, 3), (60, 3)];

/// `Stats.BLOCKS_MINED[id].id` (none: the block has no stat).
pub fn mined_stat(id: i32) -> Option<i32> {
    static TABLE: std::sync::OnceLock<[Option<i32>; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [None; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let b = i as i32;
            if mc_core::block::by_id(b).is_some() && !NO_STATS.contains(&b) {
                *e = Some(16777216 + b);
            }
        }
        for (a, b) in MERGES {
            // mergeBlockStats(stats, a, b)
            if t[a].is_some() && t[b].is_none() {
                t[b] = t[a];
            } else {
                t[a] = t[b];
            }
        }
        t
    });
    usize::try_from(id).ok().and_then(|i| t.get(i).copied().flatten())
}

/// `Stats.ITEMS_USED[id].id`: every registered item has one, then `mergeBlockStats` (none: no stat).
pub fn used_stat(id: i32) -> Option<i32> {
    static TABLE: std::sync::OnceLock<Vec<Option<i32>>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t: Vec<Option<i32>> = (0..32000).map(|i| mc_core::item::by_id(i).map(|_| 16908288 + i)).collect();
        for (a, b) in MERGES {
            if t[a].is_some() && t[b].is_none() {
                t[b] = t[a];
            } else {
                t[a] = t[b];
            }
        }
        t
    });
    usize::try_from(id).ok().and_then(|i| t.get(i).copied().flatten())
}

/// `Stats.ITEMS_BROKEN[id].id`: the damageable items (16973824 + id), after `mergeBlockStats`.
pub fn broken_stat(id: i32) -> Option<i32> {
    mc_core::item::by_id(id).filter(|p| p.max_damage > 0 && !p.has_custom_data).map(|_| 16973824 + id)
}

/// `BlockUpdatePacket(x, y, z, world)`.
pub(crate) fn block_update(world: &mut World, x: i32, y: i32, z: i32) -> BlockUpdate {
    BlockUpdate { x, y, z, block: world.get_block(x, y, z), metadata: world.get_block_metadata(x, y, z) }
}

impl Net {
    fn player_pos(world: &World, eid: u64) -> (f64, f64, f64) {
        match &world.entity_map[&eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        }
    }

    /// `ServerWorldEventListener.updateBlockMiningProgress(id, x, y, z, progress)`: to the other players within 32.
    pub(crate) fn mining_progress(&mut self, world: &World, nid: i32, x: i32, y: i32, z: i32, progress: i32) {
        let tick = self.ticks;
        for i in 0..self.players.len() {
            if self.players[i].network_id == nid || !self.in_world(world, i) {
                continue;
            }
            let (px, py, pz) = Self::player_pos(world, self.players[i].eid);
            let (dx, dy, dz) = (x as f64 - px, y as f64 - py, z as f64 - pz);
            if dx * dx + dy * dy + dz * dz < 1024.0 {
                self.send(i, tick, &BlockMiningProgress { id: nid, x, y, z, progress });
            }
        }
    }

    /// `World.doEvent(source, type, x, y, z, data)` on the server: `PlayerManager.sendPacket(source, ..., 64, ...)`, to
    /// every player but the source within 64.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn world_event(&mut self, world: &World, source: Option<i32>, event: i32, x: i32, y: i32, z: i32, data: i32) {
        let tick = self.ticks;
        for i in 0..self.players.len() {
            if Some(self.players[i].network_id) == source || !self.in_world(world, i) {
                continue;
            }
            let (px, py, pz) = Self::player_pos(world, self.players[i].eid);
            let (dx, dy, dz) = (x as f64 - px, y as f64 - py, z as f64 - pz);
            if dx * dx + dy * dy + dz * dz < 64.0 * 64.0 {
                self.send(i, tick, &WorldEvent { event, data, x, y, z, global: false });
            }
        }
    }

    /// `handleInteractEntity`: the target by network id; within 6 if the player sees it (a ray from its eyes to the
    /// target's), else 3; action 0 interacts (an empty hand does nothing on the ported mobs), 1 attacks (items, orbs,
    /// arrows and the player itself get the player kicked).
    pub(crate) fn handle_interact_entity(&mut self, world: &mut World, idx: usize, target: i32, action: i32) {
        let eid = self.players[idx].eid;
        // a part of an ender dragon: its network id follows the dragon's own (`ServerWorld.entitiesById` holds the parts)
        let part = world.entity_order.iter().copied().find_map(|id| match world.entity_map.get(&id) {
            Some(Entity::PathMob(m)) if m.kind == mc_core::entity::MobKind::EnderDragon && (m.base.network_id + 1..=m.base.network_id + 7).contains(&target) => {
                Some((id, (target - m.base.network_id - 1) as usize))
            }
            _ => None,
        });
        if let Some((did, k)) = part {
            let (px, py, pz) = Self::player_pos(world, eid);
            let Some((_, (tx, ty, tz))) = mc_core::world::dragon_part_shape(world, mc_core::world::dragon_part_id(did, k)) else { return };
            let sees = world.ray_trace((px, py + 1.62f32 as f64, pz), (tx, ty, tz)).is_none();
            let range = if sees { 36.0 } else { 9.0 };
            let (dx, dy, dz) = (px - tx, py - ty, pz - tz);
            if dx * dx + dy * dy + dz * dz >= range {
                return;
            }
            // (a right-click on a part does nothing)
            if action == 1 {
                with_player(world, eid, |w, p| w.player_attack_dragon_part(p, did, k));
                self.drain_entity_events(world);
            }
            return;
        }
        let Some(tid) = world.entity_order.iter().copied().find(|id| world.entity_map.get(id).is_some_and(|e| e.base().network_id == target)) else { return };
        let (px, py, pz) = Self::player_pos(world, eid);
        let t = &world.entity_map[&tid];
        let b = t.base();
        let eye = match t {
            Entity::PathMob(m) => m.living.eye_height(b),
            Entity::Bat(m) => m.living.eye_height(b),
            Entity::Player(_) => 1.62f32,
            _ => 0.0,
        };
        let (tx, ty, tz) = (b.x, b.y, b.z);
        let invalid = matches!(t, Entity::Item(_) | Entity::XpOrb(_) | Entity::Arrow(_)) || tid == eid;
        let sees = world.ray_trace((px, py + 1.62f32 as f64, pz), (tx, ty + eye as f64, tz)).is_none();
        let range = if sees { 36.0 } else { 9.0 };
        let (dx, dy, dz) = (px - tx, py - ty, pz - tz);
        if dx * dx + dy * dy + dz * dz >= range {
            return;
        }
        match action {
            0 => {
                with_player(world, eid, |w, p| w.player_interact_entity(p, tid));
                self.drain_entity_events(world);
            }
            1 => {
                if invalid {
                    let tick = self.ticks;
                    let _ = tick;
                    return self.disconnect(world, idx, "Attempting to attack an invalid entity");
                }
                with_player(world, eid, |w, p| w.player_attack(p, tid));
                self.drain_entity_events(world);
            }
            _ => {}
        }
    }

    /// `ServerPlayerInteractionManager.tick()`.
    pub(crate) fn interaction_tick(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        let nid = self.players[idx].network_id;
        let im = &mut self.players[idx].interaction;
        im.ticks += 1;
        if im.was_mining {
            let (x, y, z) = im.prev_target;
            let elapsed = im.ticks - im.prev_mining_start;
            if world.get_block(x, y, z) == 0 {
                self.players[idx].interaction.was_mining = false;
            } else {
                let speed = with_player(world, eid, |w, p| w.player_mining_speed(p, x, y, z)) * (elapsed + 1) as f32;
                let progress = (speed * 10.0f32) as i32;
                if progress != self.players[idx].interaction.prev_progress {
                    self.mining_progress(world, nid, x, y, z, progress);
                    self.players[idx].interaction.prev_progress = progress;
                }
                if speed >= 1.0f32 {
                    self.players[idx].interaction.was_mining = false;
                    self.try_mine_block(world, idx, x, y, z);
                }
            }
        } else if im.mining {
            let (x, y, z) = im.target;
            if world.get_block(x, y, z) == 0 {
                // (Block.BY_ID[0] is null)
                self.mining_progress(world, nid, x, y, z, -1);
                let im = &mut self.players[idx].interaction;
                im.prev_progress = -1;
                im.mining = false;
            } else {
                let elapsed = im.ticks - im.mining_start;
                let speed = with_player(world, eid, |w, p| w.player_mining_speed(p, x, y, z)) * (elapsed + 1) as f32;
                let progress = (speed * 10.0f32) as i32;
                if progress != self.players[idx].interaction.prev_progress {
                    self.mining_progress(world, nid, x, y, z, progress);
                    self.players[idx].interaction.prev_progress = progress;
                }
            }
        }
    }

    /// `ServerPlayerInteractionManager.startMiningBlock(x, y, z, face)` in survival.
    fn start_mining_block(&mut self, world: &mut World, idx: usize, x: i32, y: i32, z: i32, face: i32) {
        let (eid, nid, creative) = (self.players[idx].eid, self.players[idx].network_id, self.is_creative(world, idx));
        // (gameMode.restrictsWorldModification, adventure mode: only what canMineBlock(x, y, z) allows)
        if self.world_modification_refused(world, idx, x, y, z) {
            return;
        }
        if creative {
            // gameMode.isCreative(): the fire next to the face is put out, else the block is mined at once
            if !self.extinguish_fire(world, x, y, z, face) {
                self.try_mine_block(world, idx, x, y, z);
            }
            return;
        }
        self.extinguish_fire(world, x, y, z, face);
        self.players[idx].interaction.mining_start = self.players[idx].interaction.ticks;
        let mut speed = 1.0f32;
        let id = world.get_block(x, y, z);
        if id > 0 {
            // (the speed of the block seen before startMining, as vanilla's var6)
            speed = with_player(world, eid, |w, p| {
                w.player_start_mining(p, x, y, z);
                w.player_mining_speed_of(p, id)
            });
        }
        if id > 0 && speed >= 1.0f32 {
            self.try_mine_block(world, idx, x, y, z);
        } else {
            let im = &mut self.players[idx].interaction;
            im.mining = true;
            im.target = (x, y, z);
            let progress = (speed * 10.0f32) as i32;
            self.mining_progress(world, nid, x, y, z, progress);
            self.players[idx].interaction.prev_progress = progress;
        }
    }

    /// `gameMode.restrictsWorldModification() && !player.canMineBlock(x, y, z)` (adventure mode).
    fn world_modification_refused(&self, world: &mut World, idx: usize, x: i32, y: i32, z: i32) -> bool {
        let eid = self.players[idx].eid;
        with_player(world, eid, |w, p| p.game_mode == 2 && !w.player_can_mine_at(p, x, y, z))
    }

    fn is_creative(&self, world: &World, idx: usize) -> bool {
        match &world.entity_map[&self.players[idx].eid] {
            Entity::Player(p) => p.game_mode == 1,
            _ => unreachable!(),
        }
    }

    /// `World.extinguishFire(null, x, y, z, face)`.
    fn extinguish_fire(&mut self, world: &mut World, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        match face {
            0 => y -= 1,
            1 => y += 1,
            2 => z -= 1,
            3 => z += 1,
            4 => x -= 1,
            5 => x += 1,
            _ => {}
        }
        if world.get_block(x, y, z) == 51 {
            self.world_event(world, None, 1004, x, y, z, 0);
            world.set_block_with_metadata(x, y, z, 0, 0, 3);
            true
        } else {
            false
        }
    }

    /// `ServerPlayerInteractionManager.finishMiningBlock(x, y, z)`.
    fn finish_mining_block(&mut self, world: &mut World, idx: usize, x: i32, y: i32, z: i32) {
        let (eid, nid) = (self.players[idx].eid, self.players[idx].network_id);
        if (x, y, z) != self.players[idx].interaction.target {
            return;
        }
        let elapsed = self.players[idx].interaction.ticks - self.players[idx].interaction.mining_start;
        if world.get_block(x, y, z) != 0 {
            let speed = with_player(world, eid, |w, p| w.player_mining_speed(p, x, y, z)) * (elapsed + 1) as f32;
            if speed >= 0.7f32 {
                self.players[idx].interaction.mining = false;
                self.mining_progress(world, nid, x, y, z, -1);
                self.try_mine_block(world, idx, x, y, z);
            } else if !self.players[idx].interaction.was_mining {
                let im = &mut self.players[idx].interaction;
                im.mining = false;
                im.was_mining = true;
                im.prev_target = (x, y, z);
                im.prev_mining_start = im.mining_start;
            }
        }
    }

    /// `ServerPlayerInteractionManager.stopMiningBlock(x, y, z)`: the progress of the current target is cleared.
    fn stop_mining_block(&mut self, world: &mut World, idx: usize) {
        let nid = self.players[idx].network_id;
        self.players[idx].interaction.mining = false;
        let (x, y, z) = self.players[idx].interaction.target;
        self.mining_progress(world, nid, x, y, z, -1);
    }

    /// `ServerPlayerInteractionManager.tryMineBlock(x, y, z)` in survival with an empty hand.
    fn try_mine_block(&mut self, world: &mut World, idx: usize, x: i32, y: i32, z: i32) -> bool {
        let (eid, nid) = (self.players[idx].eid, self.players[idx].network_id);
        // restrictsWorldModification && !canMineBlock(x, y, z): refused
        if self.world_modification_refused(world, idx, x, y, z) {
            return false;
        }
        // a creative player holding a sword mines nothing (SwordItem: wood 268, stone 272, iron 267, diamond 276, gold 283)
        let creative = self.is_creative(world, idx);
        if creative {
            let held = match &world.entity_map[&eid] {
                Entity::Player(p) => p.inventory.items[p.selected_slot as usize].as_ref().map(|s| s.id),
                _ => unreachable!(),
            };
            if matches!(held, Some(267 | 268 | 272 | 276 | 283)) {
                return false;
            }
        }
        let id = world.get_block(x, y, z);
        let meta = world.get_block_metadata(x, y, z);
        // (a cake eaten or a dragon egg moved by startMining leaves air, and canMineBlock(Block.BY_ID[0]) throws)
        assert!(id != 0 || creative, "NullPointerException: mining a block that startMining removed is not ported");
        self.world_event(world, Some(nid), 2001, x, y, z, id + (meta << 12));
        // mineBlock: beforeMinedByPlayer, removeBlock, onBroken (the removal's events go out first)
        let removed = with_player(world, eid, |w, p| w.player_mine_block_p(p, x, y, z));
        self.drain_entity_events(world);
        if creative {
            // the player is told the block as it is now; no item wears, nothing drops (afterMinedByPlayer is not called)
            let pkt = block_update(world, x, y, z);
            let tick = self.ticks;
            self.send(idx, tick, &pkt);
            return removed;
        }
        // the held item: canMineBlock decided before it wears; ItemStack.mineBlock (the broken-item stat, then the
        // used-item stat), an emptied stack leaves the hand
        let tick = self.ticks;
        let (can, used, broken, held_id) = with_player(world, eid, |w, p| {
            let held = p.inventory.items[p.selected_slot as usize].clone();
            let can = World::player_can_mine_with(held.as_ref(), id);
            let (used, broken) = if held.is_some() { w.held_item_mine_block(p, id) } else { (false, false) };
            (can, used, broken, held.map(|h| h.id))
        });
        self.drain_entity_events(world);
        if let Some(hid) = held_id {
            if broken {
                if let Some(stat) = broken_stat(hid) {
                    self.send(idx, tick, &Stat { statId: stat, value: 1 });
                }
            }
            if used {
                if let Some(stat) = used_stat(hid) {
                    self.send(idx, tick, &Stat { statId: stat, value: 1 });
                }
            }
            with_player(world, eid, |_w, p| {
                let sel = p.selected_slot as usize;
                if p.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
                    p.inventory.items[sel] = None;
                }
            });
        }
        if removed && can {
            // afterMinedByPlayer: the mined-block stat (sent first, or after the drops for the snow layer), fatigue, drops
            let stat_after_drops = with_player(world, eid, |w, p| w.player_after_mined(p, x, y, z, id, meta));
            if !stat_after_drops {
                if let Some(stat) = mined_stat(id) {
                    self.send(idx, tick, &Stat { statId: stat, value: 1 });
                }
            }
            self.drain_entity_events(world);
            if stat_after_drops {
                if let Some(stat) = mined_stat(id) {
                    self.send(idx, tick, &Stat { statId: stat, value: 1 });
                }
            }
        }
        removed
    }

    /// `ServerPlayNetworkHandler.handlePlayerHandAction(packet)` (actions 0 to 5; the distance and height checks are
    /// for actions 0 to 2 only).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_hand_action(&mut self, world: &mut World, idx: usize, action: i32, x: i32, y: i32, z: i32, face: i32) {
        let eid = self.players[idx].eid;
        // (updateLastActionTime: the idle timeout is not ported)
        match action {
            3 | 4 => {
                // dropItem(whole: action 3, the whole selected stack; action 4, one item): the stack leaves the slot,
                // the item entity is spawned (the slot's change reaches the client at the tick's listener update)
                with_player(world, eid, |w, p| w.player_drop_selected_item(p, action == 3));
                self.drain_entity_events(world);
                return;
            }
            5 => {
                // ServerPlayerEntity.stopUsingItem: a bow shoots, then the item in use is cleared
                with_player(world, eid, |w, p| w.player_stop_using_item(p));
                self.drain_entity_events(world);
                return;
            }
            _ => {}
        }
        if action <= 2 {
            let (px, py, pz) = Self::player_pos(world, eid);
            let dx = px - (x as f64 + 0.5);
            let dy = py - (y as f64 + 0.5) + 1.5;
            let dz = pz - (z as f64 + 0.5);
            if dx * dx + dy * dy + dz * dz > 36.0 {
                return;
            }
            if y >= 256 {
                return;
            }
        }
        let tick = self.ticks;
        match action {
            0 => {
                // isSpawnProtected: there are no operators, nothing is protected
                self.start_mining_block(world, idx, x, y, z, face);
            }
            2 => {
                self.finish_mining_block(world, idx, x, y, z);
                if world.get_block(x, y, z) != 0 {
                    let pkt = block_update(world, x, y, z);
                    self.send(idx, tick, &pkt);
                }
            }
            1 => {
                self.stop_mining_block(world, idx);
                if world.get_block(x, y, z) != 0 {
                    let pkt = block_update(world, x, y, z);
                    self.send(idx, tick, &pkt);
                }
            }
            _ => {}
        }
    }

    /// `ServerPlayNetworkHandler.handleEntityAnimation(packet)`: action 1 swings the arm (`LivingEntity.swingArm`), which
    /// the players tracking it see.
    pub(crate) fn handle_animation(&mut self, world: &mut World, idx: usize, action: i32) {
        if action != 1 {
            return;
        }
        let (eid, nid) = (self.players[idx].eid, self.players[idx].network_id);
        let swung = with_player(world, eid, |_w, p| {
            if !p.arm_swinging || p.arm_swinging_ticks >= p.living.arm_swing_duration() / 2 || p.arm_swinging_ticks < 0 {
                p.arm_swinging_ticks = -1;
                p.arm_swinging = true;
                true
            } else {
                false
            }
        });
        if swung {
            self.tracker_send_others(nid, &EntityAnimation { id: nid, action: 1 });
        }
    }

    /// `ServerPlayNetworkHandler.handleSignBlockEntityUpdate(packet)`: the text a player typed into the sign it edits.
    pub(crate) fn handle_sign_update(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets::SignUpdate) {
        let eid = self.players[idx].eid;
        // (updateLastActionTime: the idle timeout is not ported)
        let mut lines = pk.lines.clone().expect("four lines");
        world.sign_update(eid, pk.x, pk.y, pk.z, &mut lines);
    }

    /// `MC|AdvCdm` (`ServerPlayNetworkHandler.handleCustomPayload`): the command the client typed into a command block's
    /// editor. "advMode.notEnabled" when the server does not run command blocks (`enable-command-block`), "advMode.notAllowed"
    /// unless the player is an operator of level 2 in creative mode; else the payload (x, y, z ints and a string of at most
    /// 256 chars) is read and a command block entity there gets the command (`setCommand`: `markDirty`), the block is
    /// flagged for an update (the block entity packet reaches the watchers) and "advMode.setCommand.success" (the command as
    /// its argument) is sent. A payload that cannot be read (too short, a string too long or of negative length: an
    /// exception that vanilla prints) or a position without a command block does nothing.
    pub(crate) fn command_block_payload(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        let tick = self.ticks;
        let msg = |key: &str, args: &[&str]| mc_net::packets_gen::ChatMessage {
            message: mc_net::JString::from(crate::chat::translatable(key, None, args).as_str()),
            system: true,
        };
        if !self.command_blocks {
            return self.send_chat(idx, tick, &msg("advMode.notEnabled", &[]));
        }
        let conn = self.players[idx].conn;
        let eid = self.players[idx].eid;
        let creative = match &world.entity_map[&eid] {
            Entity::Player(p) => p.abilities.creative_mode,
            _ => unreachable!(),
        };
        if !(self.source_can_use(&crate::commands::Source::Player(conn), 2, "") && creative) {
            return self.send_chat(idx, tick, &msg("advMode.notAllowed", &[]));
        }
        // DataInputStream over the payload (a missing one: NullPointerException): readInt x3, Packet.readString(256)
        let Some(d) = data else { return };
        if d.len() < 14 {
            return;
        }
        let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
        let (x, y, z) = (int(0), int(4), int(8));
        let len = i16::from_be_bytes([d[12], d[13]]);
        if !(0..=256).contains(&len) || d.len() < 14 + 2 * len as usize {
            return;
        }
        let units: Vec<u16> = (0..len as usize).map(|k| u16::from_be_bytes([d[14 + 2 * k], d[15 + 2 * k]])).collect();
        let command = String::from_utf16(&units).expect("a command with an unpaired surrogate is not ported");
        if world.command_block_set_command(x, y, z, mc_net::JString::from(command.as_str())) {
            self.send_chat(idx, tick, &msg("advMode.setCommand.success", &[&command]));
        }
    }

    /// `ServerPlayNetworkHandler.handlePlayerUse(packet)`: right-clicking a block (or the air: face 255).
    pub(crate) fn handle_player_use(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets::PlayerUse) {
        let eid = self.players[idx].eid;
        let tick = self.ticks;
        let (mut x, mut y, mut z, face) = (pk.x, pk.y, pk.z, pk.face);
        let (sel, held_id, held_meta, yaw, sneaking) = match &world.entity_map[&eid] {
            Entity::Player(p) => (
                p.selected_slot as usize,
                p.inventory.items[p.selected_slot as usize].as_ref().map(|s| s.id),
                p.inventory.items[p.selected_slot as usize].as_ref().map_or(0, |s| s.metadata),
                p.base.yaw,
                p.base.sneaking,
            ),
            _ => unreachable!(),
        };
        let mut updates = false;
        if face == 255 {
            let Some(id) = held_id else { return };
            // interactionManager.useItem: a block item's use() changes nothing; food starts being eaten, a bow drawn, a
            // sword blocks (setItemInUse 72000) and a milk bucket is drunk (setItemInUse 32); the rest of the ids let
            // through by use_not_ported do nothing
            let food = mc_core::world::mining::food(id).is_some();
            let sword = matches!(id, 267 | 268 | 272 | 276 | 283);
            // a potion: a splash potion is thrown (below), a drinkable one drunk for 32 ticks like milk
            let splash = id == 373 && mc_core::potion::is_splash(held_meta);
            let milk = id == 335 || id == 373 && !splash;
            if food {
                with_player(world, eid, |w, p| w.player_start_eating(p));
                self.drain_entity_events(world);
            } else if id == 261 {
                with_player(world, eid, |w, p| w.player_start_bow(p));
                self.drain_entity_events(world);
            } else if matches!(id, 332 | 344 | 368 | 384) {
                // SnowballItem / EggItem / EnderPearlItem.startUsing (D141), then ServerPlayerInteractionManager.useItem:
                // the slot is set (an emptied stack leaves it) and, with no item in use, the player's menu is sent again
                // (setMenu); a duration-less item then gets the slot sync below
                let used = with_player(world, eid, |w, p| w.player_throw(p, id));
                self.drain_entity_events(world);
                if used {
                    let in_use = with_player(world, eid, |_w, p| p.item_in_use.is_some());
                    if !in_use {
                        assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none()), "throwing with a menu open is not ported");
                        self.send_menu_contents(world, idx);
                    }
                }
            } else if id == 381 {
                // EnderEyeItem.startUsing (D163), then ServerPlayerInteractionManager.useItem: a changed stack is stored and,
                // with no item in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_ender_eye(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "throwing an eye with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if splash {
                // PotionItem.startUsing (a splash potion): the stack, the sound, the PotionEntity; then
                // ServerPlayerInteractionManager.useItem sets the slot and, with no item in use, sends the menu again
                let used = with_player(world, eid, |w, p| w.player_throw_potion(p));
                self.drain_entity_events(world);
                if used {
                    let in_use = with_player(world, eid, |_w, p| p.item_in_use.is_some());
                    if !in_use {
                        assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none()), "throwing with a menu open is not ported");
                        self.send_menu_contents(world, idx);
                    }
                }
            } else if id == 374 {
                // GlassBottleItem.startUsing, then useItem: a changed stack is stored and the menu sent again
                let used = with_player(world, eid, |w, p| w.player_use_glass_bottle(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using a glass bottle with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if matches!(id, 325..=327) {
                // BucketItem.startUsing (D145), then ServerPlayerInteractionManager.useItem: a changed stack is stored and,
                // with no item in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_bucket(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using a bucket with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if id == 398 {
                // CarrotOnAStickItem.startUsing, then ServerPlayerInteractionManager.useItem
                let used = with_player(world, eid, |w, p| w.player_use_carrot_stick(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using a carrot on a stick with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if id == 383 {
                // SpawnEggItem.startUsing (an egg used on water), then ServerPlayerInteractionManager.useItem: a changed stack is
                // stored and, with no item in use, setMenu(playerMenu) - the player's own menu (id 0) whatever menu is open, which
                // stays open. The mob's spawn and its ambient sound go out first (drained before the menu is set).
                let used = with_player(world, eid, |w, p| w.player_use_spawn_egg(p));
                self.drain_entity_events(world);
                if used {
                    let in_use = with_player(world, eid, |_w, p| p.item_in_use.is_some());
                    if !in_use {
                        with_player(world, eid, |w, p| w.player_menu_snapshot(p));
                        self.drain_entity_events(world);
                    }
                }
            } else if id == 395 {
                // EmptyMapItem.startUsing, then ServerPlayerInteractionManager.useItem: the slot is set and, with no item in use,
                // the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_empty_map(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using an empty map with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if id == 333 {
                // BoatItem.startUsing, then ServerPlayerInteractionManager.useItem: a changed stack is stored and, with no item
                // in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_boat(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using a boat with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if id == 346 {
                // FishingRodItem.startUsing (the cast, or the line reeled in with the rod's wear), then
                // ServerPlayerInteractionManager.useItem: a changed stack is stored and, with no item in use, the player's menu
                // is sent again
                let used = with_player(world, eid, |w, p| w.player_use_fishing_rod(p));
                self.drain_entity_events(world);
                if used {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "using a fishing rod with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if sword {
                with_player(world, eid, |_w, p| mc_core::world::World::player_start_using(p, 72000));
            } else if milk {
                with_player(world, eid, |_w, p| mc_core::world::World::player_start_using(p, 32));
            } else if mc_core::world::mining::armor_item(id).is_some() {
                // ArmorItem.startUsing: into the empty armour slot (the stack consumed); the player's menu is sent again
                // (setMenu(playerMenu): nothing in use); an occupied slot changes nothing
                let equipped = with_player(world, eid, |w, p| w.player_equip_armor(p));
                if equipped {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none() && p.item_in_use.is_none()), "equipping armour with a menu open or an item in use is not ported");
                    self.send_menu_contents(world, idx);
                }
            } else if mc_core::world::mining::use_not_ported(id) {
                panic!("using item {id} is not ported");
            }
            if food || id == 261 || sword || milk {
                // getUseDuration() > 0 (32, 72000): the stack counts as used; without an item in use the player's menu is
                // sent again (setMenu(playerMenu)); the slot sync below is for items with no duration only
                let using = with_player(world, eid, |_w, p| p.item_in_use.is_some());
                if !using {
                    assert!(matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_none()), "using an item with a menu open is not ported");
                    self.send_menu_contents(world, idx);
                }
                return;
            }
        } else if y < 255 || face != 1 && y < 256 {
            let (px, py, pz) = Self::player_pos(world, eid);
            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));
            if self.players[idx].teleported && dx * dx + dy * dy + dz * dz < 64.0 {
                // interactionManager.useBlock (not sneaking): the block's use(), then the item's useOn
                use mc_core::world::mining::BlockUse;
                // (not sneaking, or nothing in hand: the block's use() comes first)
                let nid = self.players[idx].network_id;
                let used = if sneaking && held_id.is_some() {
                    BlockUse::Nothing
                } else if world.block_use_needs_player(x, y, z) {
                    with_player(world, eid, |w, p| w.block_use(x, y, z, nid, yaw, Some(p)))
                } else {
                    world.block_use(x, y, z, nid, yaw, None)
                };
                // (the sounds and events of the use go out as they happen, before the block updates below)
                self.drain_entity_events(world);
                if used == BlockUse::OpenCraftingTable {
                    self.open_crafting_table(world, idx, (x, y, z));
                } else if let BlockUse::OpenChest(inv) = used {
                    self.open_chest(world, idx, inv);
                } else if let BlockUse::OpenFurnace(fx, fy, fz) = used {
                    self.open_furnace(world, idx, (fx, fy, fz));
                } else if let BlockUse::OpenDispenser(dx, dy, dz, dropper) = used {
                    self.open_dispenser(world, idx, (dx, dy, dz), dropper);
                } else if let BlockUse::OpenEnchantTable(ex, ey, ez, name) = used {
                    self.open_enchant_table(world, idx, (ex, ey, ez), name);
                } else if let BlockUse::OpenHopper(hx, hy, hz) = used {
                    self.open_hopper(world, idx, (hx, hy, hz));
                } else if let BlockUse::OpenBrewingStand(bx, by, bz) = used {
                    self.open_brewing_stand(world, idx, (bx, by, bz));
                } else if let BlockUse::OpenBeacon(bx, by, bz) = used {
                    self.open_beacon(world, idx, (bx, by, bz));
                } else if let BlockUse::OpenAnvil(ax, ay, az) = used {
                    self.open_anvil(world, idx, (ax, ay, az));
                } else if let BlockUse::OpenEnderChest(ex, ey, ez) = used {
                    self.open_ender_chest(world, idx, (ex, ey, ez));
                } else if used == BlockUse::Used {
                    // (the block's use took the click; TntBlock.use with flint and steel wears the item: a broken one counts)
                    if let Some(id) = held_id.filter(|&i| i == 259) {
                        let gone = with_player(world, eid, |_w, p| p.inventory.items[sel].as_ref().is_none_or(|s| s.size == 0));
                        if gone {
                            if let Some(stat) = broken_stat(id) {
                                self.send(idx, tick, &Stat { statId: stat, value: 1 });
                            }
                        }
                    }
                } else if held_id.is_some() {
                    // ServerPlayerInteractionManager.useBlock: in creative mode the stack's damage and size are put back after useOn
                    let creative = self.is_creative(world, idx);
                    let (used, editing) = with_player(world, eid, |w, p| {
                        let mut st = p.inventory.items[sel].take().expect("the held stack");
                        let (kept_damage, kept_size) = (st.metadata, st.size);
                        // SignItem.useOn (the sign editor is opened for the player), else BlockItem.useOn
                        let (used, editing) = if st.id == 323 {
                            w.sign_item_use_on(p, &mut st, x, y, z, face)
                        } else if st.id == 355 {
                            (w.bed_item_use_on(p, &mut st, x, y, z, face), None)
                        } else if (2256..=2267).contains(&st.id) {
                            (w.music_disc_use_on(&mut st, x, y, z), None)
                        } else {
                            (w.block_item_use_on(p, &mut st, x, y, z, face, pk.faceX, pk.faceY, pk.faceZ), None)
                        };
                        if creative {
                            st.metadata = kept_damage;
                            st.size = kept_size;
                        }
                        p.inventory.items[sel] = Some(st);
                        (used.then_some(sel), editing)
                    });
                    self.drain_entity_events(world);
                    // ServerPlayerEntity.openSignEditor: OpenSignEditorPacket(0, x, y, z) (before the item-used statistic)
                    if let Some((ex, ey, ez)) = editing {
                        self.send(idx, tick, &mc_net::packets_gen::OpenSignEditor { action: 0, x: ex, y: ey, z: ez });
                    }
                    // ItemStack.takeDamageAndBreak: a broken tool counts as broken (before the used-item stat)
                    if let Some(id) = held_id {
                        let gone = with_player(world, eid, |_w, p| p.inventory.items[sel].as_ref().is_none_or(|s| s.size == 0));
                        if gone && used.is_some() {
                            if let Some(stat) = broken_stat(id) {
                                self.send(idx, tick, &Stat { statId: stat, value: 1 });
                            }
                        }
                    }
                    // ItemStack.useOn: the used-item stat (the stack's id)
                    if let Some(id) = held_id {
                        if self.players[idx].teleported && used.is_some() {
                            if let Some(stat) = used_stat(id) {
                                self.send(idx, tick, &Stat { statId: stat, value: 1 });
                            }
                        }
                    }
                }
            }
            updates = true;
        } else {
            // the top face of a block at the height limit (y = 255; `getWorldHeight()` is 256): "build.tooHigh", in red
            let json = crate::chat::translatable("build.tooHigh", Some("red"), &["256"]);
            self.send(idx, tick, &mc_net::packets_gen::ChatMessage { message: mc_net::JString::from(json.as_str()), system: true });
            updates = true;
        }
        if updates {
            let pkt = block_update(world, x, y, z);
            self.send(idx, tick, &pkt);
            match face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
            let pkt = block_update(world, x, y, z);
            self.send(idx, tick, &pkt);
        }
        // an emptied stack leaves the slot; the slot is re-copied and the menu brought up to date silently
        // (useItemCooldown), then the client is told the slot if what it said it held differs
        let pl = with_player(world, eid, |_w, p| {
            if p.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
                p.inventory.items[sel] = None;
            }
            p.clone()
        });
        // getUseDuration() != 0 (food such as a carrot used on a block, a bow, a sword, milk): no cooldown sync
        if pl.inventory.items[sel].as_ref().is_some_and(|s| mc_core::world::mining::food(s.id).is_some() || matches!(s.id, 261 | 267 | 268 | 272 | 276 | 283 | 335 | 373)) {
            return;
        }
        self.menu_update_player(&pl, idx, false);
        // EnchantingTableMenu.updateListeners (the cooldown holds back the slots only): the three costs
        if let Some(m) = pl.open_menu.as_ref().filter(|m| matches!(m.kind, mc_core::menu::MenuKind::Enchant(..))) {
            self.enchant_data(idx, m.enchant.costs);
        }
        let cur = pl.inventory.items[sel].as_ref();
        // the slot of the current menu that shows the held item
        let menu = pl.open_menu.as_ref().unwrap_or(&pl.menu);
        let (menu_id, menu_slot) = (self.players[idx].open_id, menu.slot_of_inventory(sel) as i32);
        let same = match (cur, &pk.itemInHand) {
            (None, None) => true,
            (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata && a.nbt.is_none() && b.nbt.is_none(),
            _ => false,
        };
        if !same {
            let item = cur.map(crate::tracker::net_item);
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: menu_id, slot: menu_slot, item });
        }
    }
}
