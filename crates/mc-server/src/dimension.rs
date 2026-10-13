//! A player walking through a nether portal: `Entity.baseTick`'s portal step calls `ServerPlayerEntity.changeDimension`
//! (in the middle of `tickPlayer`, so the rest of that tick runs in the new world), which is
//! `PlayerManager.changeDimension(player, dimension)`: the respawn packet, the entity leaving the old world and joining
//! the new one at the coordinates scaled by 8 (the `PortalForcer` then finds or builds a portal there), the chunk map
//! following, the teleport, the world's time, the menu, the status effects.
//!
//! The port runs the portal step at the start of `server_tick_player` (nothing before it in `tickPlayer` touches the
//! world when the player is neither eating nor sleeping) and carries on in the other world: [`Net::swap_world`] puts the
//! destination into the caller's `world`.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::world::World;
use mc_net::packets::{GameMode, PlayerRespawn, GEN_DEFAULT};

impl Net {
    /// Whether the player's base tick would call `changeDimension` this tick (see `World::portal_step`).
    pub(crate) fn portal_due(p: &PlayerEntity) -> bool {
        let max = if p.abilities.invulnerable { 0 } else { 80 };
        p.base.in_portal && p.base.portal_time >= max
    }

    /// The portal step of `Entity.baseTick` when it changes the player's dimension: the counters, then the transfer; the
    /// base tick that follows (in the destination) skips its own step.
    pub(crate) fn portal_travel(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        let from = world.dimension;
        let to = if from == -1 { 0 } else { -1 };
        {
            let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { unreachable!("the player") };
            assert!(p.living.health > 0.0, "a dead player changing dimension is not ported");
            assert!(p.item_in_use.is_none() && !p.living.sleeping && p.sleeping_time == 0, "a player eating or sleeping in a portal is not ported");
            assert!(p.open_menu.is_none(), "a player with a menu open changing dimension is not ported");
        }
        assert!(self.other.is_some(), "the Nether is not enabled: a portal was used");
        let change = with_player(world, eid, |_w, p| {
            let invulnerable = p.abilities.invulnerable;
            World::portal_step(&mut p.base, invulnerable)
        });
        assert!(change, "the portal step was due");
        self.change_dimension(world, idx, to);
        // the base tick of the rest of tickPlayer has had its portal step
        world.portal_step_done = true;
    }

    /// `ServerPlayerEntity.changeDimension(dimension)` (the Nether and the overworld; the End is not ported).
    pub(crate) fn change_dimension(&mut self, world: &mut World, idx: usize, to: i32) {
        let tick = self.ticks;
        let from = world.dimension;
        assert!(matches!((from, to), (0, -1) | (-1, 0)), "changing dimension from {from} to {to} is not ported");
        let old = self.players[idx].eid;
        let nid = self.players[idx].network_id;
        self.drain_entity_events(world);
        // incrementStat(Achievements.ENTER_THE_NETHER): also for the way back (vanilla's else branch)
        self.send(idx, tick, &mc_net::packets_gen::Stat { statId: 5242880 + 18, value: 1 });
        // PlayerManager.changeDimension(player, dimension)
        let game_mode = match &world.entity_map[&old] {
            Entity::Player(p) => p.game_mode,
            _ => unreachable!(),
        };
        // (the difficulty is the old world's; the height `getHeight()` is 256 in every dimension)
        self.send(idx, tick, &PlayerRespawn { dimension: to, difficulty: world.difficulty, worldHeight: 256, gameMode: Some(GameMode::by_id(game_mode)), generatorType: Some(GEN_DEFAULT) });
        // removeEntityNow(player) in the old world (the trackers forget it, the others are told), and onChangedDimension's
        // first half: the old chunk map lets go of the player
        self.carry_tracking = true;
        self.on_entity_removed(world, old);
        self.carry_tracking = false;
        self.chunk_map_remove_player(world, old);
        if let Some(k) = world.player_ids.iter().position(|&e| e == old) {
            world.players.remove(k);
            world.player_ids.remove(k);
        }
        world.update_players_sleeping_status(None);
        let mut p = match world.remove_entity_now(old) {
            Some(Entity::Player(p)) => p,
            _ => unreachable!("the player entity"),
        };
        p.base.removed = false;
        // PlayerManager.changeDimension(entity, ...): `entity.dimension` is already the destination, whose x and z are
        // the old ones divided by 8 (into the Nether) or multiplied by 8; the old world's `tickEntity(entity, false)`
        // (its chunk bookkeeping: not modelled, the entity is in no list of it)
        let (ox, oy, oz, oyaw) = (p.base.x, p.base.y, p.base.z, p.base.yaw);
        let (nx, nz) = if to == -1 { (ox / 8.0, oz / 8.0) } else { (ox * 8.0, oz * 8.0) };
        let (y, yaw, pitch) = (p.base.y, p.base.yaw, p.living.pitch);
        World::set_position_and_angles(&mut p.base, &mut p.living, nx, y, nz, yaw, pitch);
        // the placing: the destination takes the player (the coordinates clamped as ints), its forcer finds or builds a portal
        let cx = (nx as i32).clamp(-29999872, 29999872) as f64;
        let cz = (nz as i32).clamp(-29999872, 29999872) as f64;
        self.swap_world(world);
        p.base.dimension = to;
        let (px, py, pz) = (p.base.x, p.base.y, p.base.z);
        let new_eid = world.add_player_entity(Entity::Player(p));
        world.players.push((px, py, pz));
        world.player_ids.push(new_eid);
        world.update_players_sleeping_status(None);
        self.players[idx].eid = new_eid;
        self.players[idx].dim = to;
        // (notifyEntityAdded: the destination's tracker takes the player on, at the unclamped position)
        self.drain_entity_events(world);
        with_player(world, new_eid, |_w, p| {
            let (y, yaw, pitch) = (p.base.y, p.base.yaw, p.living.pitch);
            World::set_position_and_angles(&mut p.base, &mut p.living, cx, y, cz, yaw, pitch);
        });
        world.tick_entity_unforced(new_eid);
        with_player(world, new_eid, |w, p| w.portal_on_dimension_changed(p, ox, oy, oz, oyaw));
        self.drain_entity_events(world);
        // onChangedDimension's second half: the new chunk map takes the player, the chunk it stands in is loaded
        let (x, y, z, yaw, pitch) = match &world.entity_map[&new_eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        if let Some(k) = world.player_ids.iter().position(|&e| e == new_eid) {
            world.players[k] = (x, y, z);
        }
        self.chunk_map_add_player(world, new_eid, x, z);
        self.players[idx].tracked_x = x;
        self.players[idx].tracked_z = z;
        world.load_chunk((x as i32) >> 4, (z as i32) >> 4);
        // networkHandler.teleport, sendWorldInfo, sendPlayerInfo, the status effects
        self.handler_teleport(world, idx, x, y, z, yaw, pitch);
        self.send_world_info(world, idx, tick);
        self.send_menu_contents(world, idx);
        let slot = match &world.entity_map[&new_eid] {
            Entity::Player(p) => p.selected_slot,
            _ => unreachable!(),
        };
        self.send(idx, tick, &mc_net::packets_gen::SelectSlot { slot });
        let fx: Vec<_> = match &world.entity_map[&new_eid] {
            Entity::Player(p) => p.living.effects.values().map(crate::tracker::effect_packet_of(nid)).collect(),
            _ => unreachable!(),
        };
        for pkt in fx {
            self.send(idx, tick, &pkt);
        }
        // ServerPlayerEntity.changeDimension's tail: the client is told health, food and experience again
        let sp = &mut self.players[idx];
        sp.last_sent_xp = -1;
        sp.last_health = -1.0;
        sp.last_hunger = -1;
        self.drain_entity_events(world);
    }
}
