//! `ServerPlayerInteractionManager` (survival mining) and the hand packets of `ServerPlayNetworkHandler`
//! (`handlePlayerHandAction`, `handleEntityAnimation`), with the world listener's `updateBlockMiningProgress` and
//! `doEvent` for the other players.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets_gen::{BlockMiningProgress, EntityAnimation, WorldEvent};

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

pub use mc_core::stats::{broken_stat, mined_stat, used_stat};

impl Net {
    /// `bp_more_stats`: `player.incrementStat(stat, amount)` of a counter of `mc_core::bp_ext::stats`, as packet 200 for the player at `idx`.
    /// Nothing with the backport off.
    pub(crate) fn bp_stat(&mut self, world: &World, idx: usize, stat: i32, amount: i32) {
        if amount != 0 && world.more_stats() {
            self.send_stat(world, idx, stat, amount);
        }
    }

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
        for i in 0..self.players.len() {
            if Some(self.players[i].network_id) == source || !self.in_world(world, i) {
                continue;
            }
            let (px, py, pz) = Self::player_pos(world, self.players[i].eid);
            let (dx, dy, dz) = (x as f64 - px, y as f64 - py, z as f64 - pz);
            if dx * dx + dy * dy + dz * dz < 64.0 * 64.0 {
                self.send_world_event(world, i, WorldEvent { event, data, x, y, z, global: false });
            }
        }
        // (CUSTOM-ART: a jukebox's event starts or ends a Custom Disc's playback; nothing with Custom Art off)
        if event == 1005 {
            self.disc_event(world, x, y, z, data);
        }
    }

    /// `handleInteractEntity`: the target by network id; within 6 if the player sees it (a ray from its eyes to the
    /// target's), else 3; action 0 interacts (an empty hand does nothing on the ported mobs), 1 attacks (items, orbs,
    /// arrows and the player itself get the player kicked).
    pub(crate) fn handle_interact_entity(&mut self, world: &mut World, idx: usize, target: i32, action: i32) {
        let eid = self.players[idx].eid;
        // a part of an ender dragon: its network id follows the dragon's own (`ServerWorld.entitiesById` holds the parts)
        // (a dragon's part k is network id + 1 + k: the dragon is looked up by each of the seven, not by a scan of the world)
        let part = (1..=7).find_map(|k| {
            let id = world.entity_by_network_id(target.wrapping_sub(k))?;
            matches!(world.entity_map.get(&id), Some(Entity::PathMob(m)) if m.kind == mc_core::entity::MobKind::EnderDragon).then_some((id, (k - 1) as usize))
        });
        if let Some((did, k)) = part {
            let (px, py, pz) = Self::player_pos(world, eid);
            let Some((_, (tx, ty, tz))) = mc_core::world::dragon_part_shape(world, mc_core::world::dragon_part_id(did, k)) else { return };
            world.vec3_pool.create_n(2);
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
        let Some(tid) = world.entity_by_network_id(target) else { return };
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
        world.vec3_pool.create_n(2);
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
                Entity::Player(p) => p.inventory.items[p.held_idx()].as_ref().map(|s| s.id),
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
            self.send_block_update(world, idx, x, y, z);
            return removed;
        }
        // the held item: canMineBlock decided before it wears; ItemStack.mineBlock (the broken-item stat, then the
        // used-item stat), an emptied stack leaves the hand
        let (can, used, broken, held_id) = with_player(world, eid, |w, p| {
            let held = p.inventory.items[p.held_idx()].clone();
            let can = World::player_can_mine_with(held.as_ref(), id);
            let (used, broken) = if held.is_some() { w.held_item_mine_block(p, id) } else { (false, false) };
            (can, used, broken, held.map(|h| h.id))
        });
        self.drain_entity_events(world);
        if let Some(hid) = held_id {
            if broken {
                if let Some(stat) = broken_stat(hid) {
                    self.send_stat(world, idx, stat, 1);
                }
            }
            if used {
                if let Some(stat) = used_stat(hid) {
                    self.send_stat(world, idx, stat, 1);
                }
            }
            with_player(world, eid, |_w, p| {
                let sel = p.held_idx();
                if p.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
                    p.inventory.items[sel] = None;
                }
            });
        }
        if removed && can {
            // afterMinedByPlayer: the mined-block stat (sent first, or after the drops for the snow layer), fatigue, drops
            let stat_after_drops = with_player(world, eid, |w, p| w.player_after_mined(p, x, y, z, id, meta));
            if let Some(stat) = mc_core::bp_ext::stats::of(mc_core::bp_ext::stats::MINED_ANY, id) {
                self.bp_stat(world, idx, stat, 1);
            }
            if !stat_after_drops {
                if let Some(stat) = mined_stat(id) {
                    self.send_stat(world, idx, stat, 1);
                }
            }
            self.drain_entity_events(world);
            if stat_after_drops {
                if let Some(stat) = mined_stat(id) {
                    self.send_stat(world, idx, stat, 1);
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
        // (updateLastActionTime: done by the dispatch, `Net::touch`)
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
            if y >= self.build_limit(world) {
                return;
            }
        }
        match action {
            0 => {
                if !self.is_spawn_protected(world, idx, x, z) {
                    self.start_mining_block(world, idx, x, y, z, face);
                } else {
                    self.send_block_update(world, idx, x, y, z);
                }
            }
            2 => {
                self.finish_mining_block(world, idx, x, y, z);
                if world.get_block(x, y, z) != 0 {
                    self.send_block_update(world, idx, x, y, z);
                }
            }
            1 => {
                self.stop_mining_block(world, idx);
                if world.get_block(x, y, z) != 0 {
                    self.send_block_update(world, idx, x, y, z);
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
        // (updateLastActionTime: done by the dispatch, `Net::touch`)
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

    /// `ServerPlayerInteractionManager.useItem` after a stack changed: with no item in use, `setMenu(playerMenu)`, the player's own
    /// menu (networkId 0) and the cursor, whatever menu is open (the open menu stays open). The contents go out now.
    fn send_player_menu(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        if !with_player(world, eid, |_w, p| p.item_in_use.is_some()) {
            with_player(world, eid, |w, p| w.player_menu_snapshot(p));
            self.drain_entity_events(world);
        }
    }

    /// `DedicatedServer.isSpawnProtected(world, x, y, z, player)`, without the block: the radius within which the player may not modify
    /// the world (`None`: the player may, anywhere). The integrated server has no spawn protection; on a dedicated one only the overworld
    /// has it, only while the operator list is not empty, not for an operator, and only for a positive `spawn-protection`.
    pub(crate) fn spawn_protection_radius(&self, world: &World, idx: usize) -> Option<i32> {
        if !self.dedicated || world.dimension != 0 || self.ops.is_empty() || self.is_op(&self.players[idx].name) || self.spawn_protection <= 0 {
            return None;
        }
        Some(self.spawn_protection)
    }

    /// The build limit of the packet handlers: `max-build-height` (`getWorldHeight()`), or the top of the world when it is taller than vanilla
    /// (WG-D3: an extended world builds up to `max_y - 1`; the property's vanilla range 64..256 cannot describe it, so it does not apply there).
    pub fn build_limit(&self, world: &World) -> i32 {
        if world.bounds().has_bands() {
            world.max_y()
        } else {
            self.world_height
        }
    }

    /// `isSpawnProtected(world, x, y, z, player)` for the player `idx`.
    fn is_spawn_protected(&self, world: &World, idx: usize, x: i32, z: i32) -> bool {
        match self.spawn_protection_radius(world, idx) {
            Some(radius) => {
                let (sx, _, sz) = world.spawn_point;
                x.wrapping_sub(sx).wrapping_abs().max(z.wrapping_sub(sz).wrapping_abs()) <= radius
            }
            None => false,
        }
    }

    /// `ServerPlayNetworkHandler.handlePlayerUse(packet)`: right-clicking a block (or the air: face 255). The items that ask
    /// `World.canModify` (buckets, a glass bottle, a lily pad, a spawn egg) see the player's spawn protection.
    pub(crate) fn handle_player_use(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets::PlayerUse) {
        self.touch(idx);
        world.spawn_prot = self.spawn_protection_radius(world, idx);
        self.handle_player_use_inner(world, idx, pk);
        world.spawn_prot = None;
    }

    fn handle_player_use_inner(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets::PlayerUse) {
        let eid = self.players[idx].eid;
        let tick = self.ticks;
        let (mut x, mut y, mut z, face) = (pk.x, pk.y, pk.z, pk.face);
        let (sel, held_id, held_meta, yaw, sneaking) = match &world.entity_map[&eid] {
            Entity::Player(p) => (
                p.held_idx(),
                p.inventory.items[p.held_idx()].as_ref().map(|s| s.id),
                p.inventory.items[p.held_idx()].as_ref().map_or(0, |s| s.metadata),
                p.base.yaw,
                p.base.sneaking,
            ),
            _ => unreachable!(),
        };
        let mut updates = false;
        // `server-hardening`: a block use is answered with the block at its coordinates (and the neighbour), which loads (and may generate) the chunk
        // there; one far away, or in a chunk that is not loaded, is ignored (the use itself needs the player within 8 blocks)
        if self.hardening && face != 255 {
            let (px, py, pz) = Self::player_pos(world, eid);
            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));
            if dx * dx + dy * dy + dz * dz > crate::hardening::MAX_USE_DIST_SQ || !world.is_chunk_loaded_at(x >> 4, z >> 4) {
                return;
            }
        }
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
                    self.send_player_menu(world, idx);
                }
            } else if id == 381 {
                // EnderEyeItem.startUsing (D163), then ServerPlayerInteractionManager.useItem: a changed stack is stored and,
                // with no item in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_ender_eye(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if splash {
                // PotionItem.startUsing (a splash potion): the stack, the sound, the PotionEntity; then
                // ServerPlayerInteractionManager.useItem sets the slot and, with no item in use, sends the menu again
                let used = with_player(world, eid, |w, p| w.player_throw_potion(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 374 {
                // GlassBottleItem.startUsing, then useItem: a changed stack is stored and the menu sent again
                let used = with_player(world, eid, |w, p| w.player_use_glass_bottle(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if matches!(id, 325..=327) {
                // BucketItem.startUsing (D145), then ServerPlayerInteractionManager.useItem: a changed stack is stored and,
                // with no item in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_bucket(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 111 {
                // LilyPadItem.startUsing (a block item that looks at the water), then useItem: a changed stack is stored and,
                // with no item in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_lily_pad(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 398 {
                // CarrotOnAStickItem.startUsing, then ServerPlayerInteractionManager.useItem
                let used = with_player(world, eid, |w, p| w.player_use_carrot_stick(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 383 {
                // SpawnEggItem.startUsing (an egg used on water), then ServerPlayerInteractionManager.useItem: a changed stack is
                // stored and, with no item in use, setMenu(playerMenu) - the player's own menu (id 0) whatever menu is open, which
                // stays open. The mob's spawn and its ambient sound go out first (drained before the menu is set).
                let used = with_player(world, eid, |w, p| w.player_use_spawn_egg(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 395 {
                // EmptyMapItem.startUsing, then ServerPlayerInteractionManager.useItem: the slot is set and, with no item in use,
                // the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_empty_map(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 333 {
                // BoatItem.startUsing, then ServerPlayerInteractionManager.useItem: a changed stack is stored and, with no item
                // in use, the player's menu is sent again
                let used = with_player(world, eid, |w, p| w.player_use_boat(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if id == 346 {
                // FishingRodItem.startUsing (the cast, or the line reeled in with the rod's wear), then
                // ServerPlayerInteractionManager.useItem: a changed stack is stored and, with no item in use, the player's menu
                // is sent again
                self.reel_in_other_dimension(world, eid);
                let used = with_player(world, eid, |w, p| w.player_use_fishing_rod(p));
                self.drain_entity_events(world);
                if used {
                    self.send_player_menu(world, idx);
                }
            } else if sword {
                with_player(world, eid, |_w, p| mc_core::world::World::player_start_using(p, 72000));
            } else if milk {
                with_player(world, eid, |_w, p| mc_core::world::World::player_start_using(p, 32));
            } else if mc_core::world::mining::armor_item(id).is_some() {
                // ArmorItem.startUsing: into the empty armour slot (the stack consumed); the player's menu is sent again
                // (setMenu(playerMenu): nothing in use); an occupied slot changes nothing
                let equipped = with_player(world, eid, |w, p| w.player_equip_armor_use_item(p));
                if equipped {
                    self.send_player_menu(world, idx);
                }
            } else if mc_core::world::mining::use_not_ported(id) {
                // (NP4, unreachable: every item with a `startUsing` is handled above; tests/np4_unreachable.rs checks the registry)
                panic!("using item {id} is not ported");
            }
            if food || id == 261 || sword || milk {
                // getUseDuration() > 0 (32, 72000): the stack counts as used; without an item in use the player's menu is
                // sent again (setMenu(playerMenu)); the slot sync below is for items with no duration only
                self.send_player_menu(world, idx);
                return;
            }
        } else if y < self.build_limit(world) - 1 || face != 1 && y < self.build_limit(world) {
            let (px, py, pz) = Self::player_pos(world, eid);
            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));
            if self.players[idx].teleported && dx * dx + dy * dy + dz * dz < 64.0 && !self.is_spawn_protected(world, idx, x, z) {
                // interactionManager.useBlock (not sneaking): the block's use(), then the item's useOn
                use mc_core::world::mining::BlockUse;
                // (not sneaking, or nothing in hand: the block's use() comes first)
                let nid = self.players[idx].network_id;
                let note_block = world.get_block(x, y, z) == 25;
                // (`bp_dust_dots`: a redstone dust takes the click after the held item had its turn, as in the modern game; see below)
                let dust_after = held_id.is_some() && world.get_block(x, y, z) == 55;
                // (VOX-UI: a function-less workstation shows a client that has it the station screen; its use takes the click)
                let station = !(sneaking && held_id.is_some()) && self.vox_station_takes(world, idx, x, y, z);
                let used = if station {
                    BlockUse::Used
                } else if (sneaking && held_id.is_some()) || dust_after {
                    BlockUse::Nothing
                } else if world.block_use_needs_player(x, y, z) {
                    with_player(world, eid, |w, p| w.block_use(x, y, z, nid, yaw, Some(p)))
                } else {
                    world.block_use(x, y, z, nid, yaw, None)
                };
                // (the sounds and events of the use go out as they happen, before the block updates below)
                self.drain_entity_events(world);
                if station {
                    self.vox_open_station(world, idx, (x, y, z));
                }
                if note_block && used == BlockUse::Used {
                    self.bp_stat(world, idx, mc_core::bp_ext::stats::TUNE_NOTEBLOCK, 1);
                }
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
                } else if let BlockUse::OpenStonecutter(sx, sy, sz) = used {
                    self.open_stonecutter(world, idx, (sx, sy, sz));
                } else if let BlockUse::OpenLedger(lx, ly, lz) = used {
                    self.vox_open_ledger_block(world, idx, (lx, ly, lz));
                } else if let BlockUse::OpenEasel(ex, ey, ez) = used {
                    self.open_easel(world, idx, (ex, ey, ez));
                } else if let BlockUse::OpenDiscLathe(lx, ly, lz) = used {
                    self.open_disc_lathe(world, idx, (lx, ly, lz));
                } else if let BlockUse::OpenEnderChest(ex, ey, ez) = used {
                    self.open_ender_chest(world, idx, (ex, ey, ez));
                } else if used == BlockUse::Used {
                    // (the block's use took the click; TntBlock.use with flint and steel wears the item: a broken one counts)
                    if let Some(id) = held_id.filter(|&i| i == 259) {
                        let gone = with_player(world, eid, |_w, p| p.inventory.items[sel].as_ref().is_none_or(|s| s.size == 0));
                        if gone {
                            if let Some(stat) = broken_stat(id) {
                                self.send_stat(world, idx, stat, 1);
                            }
                        }
                    }
                } else if held_id.is_some() {
                    // ServerPlayerInteractionManager.useBlock: in creative mode the stack's damage and size are put back after useOn
                    let creative = self.is_creative(world, idx);
                    // `bp_pick_nbt`: a creative player's stack with block data gives it back to the block it places (command blocks: operators only)
                    let pick_data = creative && self.backports.is(mc_backports::Feature::PickNbt);
                    let may_op = pick_data && self.source_can_use(&crate::commands::Source::Player(self.players[idx].conn), 2, "");
                    let (used, editing) = with_player(world, eid, |w, p| {
                        let mut st = p.inventory.items[sel].take().expect("the held stack");
                        let (kept_damage, kept_size) = (st.metadata, st.size);
                        let data_at = (pick_data && mc_core::bp_ext::pick_nbt::tag_of(&st).is_some()).then(|| mc_core::bp_ext::pick_nbt::placed_at(w, x, y, z, face));
                        // SignItem.useOn (the sign editor is opened for the player), else BlockItem.useOn
                        let (used, editing) = if st.id == 323 {
                            w.sign_item_use_on(p, &mut st, x, y, z, face)
                        } else if st.id == 355 {
                            (w.bed_item_use_on(p, &mut st, x, y, z, face), None)
                        } else if (2256..=2267).contains(&st.id) || st.id == mc_core::custom_art::CUSTOM_DISC {
                            (w.music_disc_use_on(&mut st, x, y, z), None)
                        } else {
                            (w.block_item_use_on(p, &mut st, x, y, z, face, pk.faceX, pk.faceY, pk.faceZ), None)
                        };
                        let mut editing = editing;
                        if let Some((px, py, pz)) = data_at.filter(|_| used) {
                            // (a sign that came with its text needs no editor)
                            if mc_core::bp_ext::pick_nbt::apply_placed(w, px, py, pz, &st, may_op) && st.id == 323 {
                                editing = None;
                            }
                        }
                        if creative {
                            st.metadata = kept_damage;
                            st.size = kept_size;
                        }
                        p.inventory.items[sel] = Some(st);
                        (used.then_some(sel), editing)
                    });
                    self.drain_entity_events(world);
                    // `bp_dust_dots`: an item that did not place anything leaves the click to a lone redstone dust
                    if used.is_none() && dust_after && !sneaking && world.dust_use(x, y, z) {
                        self.drain_entity_events(world);
                    }
                    if used.is_some() && held_id.is_some_and(|i| (2256..=2267).contains(&i) || i == mc_core::custom_art::CUSTOM_DISC) {
                        self.bp_stat(world, idx, mc_core::bp_ext::stats::PLAY_RECORD, 1);
                    }
                    // ServerPlayerEntity.openSignEditor: OpenSignEditorPacket(0, x, y, z) (before the item-used statistic)
                    if let Some((ex, ey, ez)) = editing {
                        self.send(idx, tick, &mc_net::packets_gen::OpenSignEditor { action: 0, x: ex, y: ey, z: ez });
                    }
                    // ItemStack.takeDamageAndBreak: a broken tool counts as broken (before the used-item stat)
                    if let Some(id) = held_id {
                        let gone = with_player(world, eid, |_w, p| p.inventory.items[sel].as_ref().is_none_or(|s| s.size == 0));
                        if gone && used.is_some() {
                            if let Some(stat) = broken_stat(id) {
                                self.send_stat(world, idx, stat, 1);
                            }
                        }
                    }
                    // ItemStack.useOn: the used-item stat (the stack's id)
                    if let Some(id) = held_id {
                        if self.players[idx].teleported && used.is_some() {
                            if let Some(stat) = used_stat(id) {
                                self.send_stat(world, idx, stat, 1);
                            }
                        }
                    }
                }
            }
            updates = true;
        } else {
            // the top face of a block at the height limit (`getWorldHeight() - 1`; 256 unless `max-build-height` says less): "build.tooHigh", in red
            let json = crate::chat::translatable("build.tooHigh", Some("red"), &[&self.build_limit(world).to_string()]);
            self.send(idx, tick, &mc_net::packets_gen::ChatMessage { message: mc_net::JString::from(json.as_str()), system: true });
            updates = true;
        }
        if updates {
            self.send_block_update(world, idx, x, y, z);
            match face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
            // (`server-hardening`: the neighbour may be in the next chunk, which need not be loaded)
            if !self.hardening || world.is_chunk_loaded_at(x >> 4, z >> 4) {
                self.send_block_update(world, idx, x, y, z);
            }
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
            self.enchant_data(idx, m.window_costs());
        }
        let cur = pl.inventory.items[sel].as_ref();
        // the slot of the current menu that shows the held item
        let menu = pl.open_menu.as_ref().unwrap_or(&pl.menu);
        let (menu_id, menu_slot) = (self.players[idx].open_id, menu.slot_of_inventory(sel) as i32);
        let same = match (cur, &pk.itemInHand) {
            (None, None) => true,
            // ItemStack.matches(selected, packet.itemInHand): the selected stack is `this` (the packet's tag carries the name it was
            // written under)
            (Some(a), Some(b)) => {
                let theirs = b.nbt.as_ref().map(|n| {
                    let mut c = n.compound.clone();
                    c.name = n.name.clone();
                    c
                });
                a.size == b.size && a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches(a.nbt.as_ref(), theirs.as_ref())
            }
            _ => false,
        };
        if !same {
            let item = cur.map(crate::tracker::net_item);
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: menu_id, slot: menu_slot, item });
        }
    }
}

impl Net {
    /// `FishingRodItem.startUsing` with the bobber in another dimension (`player.fishingBobber` survives `transferPlayerToDimension`: the
    /// player is the same object): `retrieve()` runs on that bobber in its world - the fish appears there - and the experience orb in the
    /// thrower's world (`thrower.world.addEntity`). The wear goes to `World::player_use_fishing_rod` (`foreign_reel`). Nothing to do when the
    /// bobber is in the player's world (or in no world: the use drops the hook).
    pub(crate) fn reel_in_other_dimension(&mut self, world: &mut World, eid: u64) {
        let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { return };
        let Some(bid) = p.fish_hook else { return };
        if world.entity_map.contains_key(&bid) || world.stranded_bobbers.contains_key(&bid) {
            return;
        }
        let Some(dim) = self
            .others
            .iter()
            .find(|o| matches!(o.world.entity_map.get(&bid), Some(Entity::Bobber(_))) || o.world.stranded_bobbers.contains_key(&bid))
            .map(|o| o.world.dimension)
        else {
            return;
        };
        // (the thrower's own fields are not changed by the reel in the bobber's world: a copy gives its position)
        let mut thrower = (**p).clone();
        let home = world.dimension;
        self.swap_to(world, dim);
        let (mut b, in_map) = match world.entity_map.remove(&bid) {
            Some(Entity::Bobber(b)) => (b, true),
            _ => (world.stranded_bobbers.remove(&bid).expect("the bobber found above"), false),
        };
        let modern = b.modern.is_some();
        world.foreign_spawns = Some(Vec::new());
        let wear = world.bobber_retrieve(&mut b, &mut thrower);
        let orbs = world.foreign_spawns.take().unwrap_or_default();
        if in_map {
            world.entity_map.insert(bid, Entity::Bobber(b));
        }
        self.drain_entity_events(world);
        self.swap_to(world, home);
        for orb in orbs {
            world.add_entity(orb);
        }
        world.foreign_reel = Some((wear, modern));
    }
}
