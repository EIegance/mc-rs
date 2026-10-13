//! `ServerPlayNetworkHandler.handleClientStatus` (status 1: respawn) and `PlayerManager.respawn(player, 0, false)`: the
//! dead player's entity leaves (the trackers, the chunk map, the list, the world), a new `ServerPlayerEntity` takes its
//! network id and connection at the world's spawn, and the client is told everything again.

use crate::{abilities_packet, apply_game_mode, Net};
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets::{GameMode, InventoryMenuContent, PlayerRespawn, GEN_DEFAULT};
use mc_net::packets_gen::{InventoryMenuSlotContent, PlayerXp, SpawnPoint};

impl Net {
    /// `handleClientStatus(packet)` in the game: status 1 asks to respawn (only a dead player does; not hardcore, not
    /// leaving the End).
    pub(crate) fn handle_client_status(&mut self, world: &mut World, idx: usize, status: i32) {
        if status != 1 {
            return;
        }
        let eid = self.players[idx].eid;
        let health = match &world.entity_map[&eid] {
            Entity::Player(p) => p.living.health,
            _ => unreachable!(),
        };
        if health > 0.0 {
            return;
        }
        self.respawn(world, idx);
    }

    /// `PlayerManager.respawn(player, 0, false)`.
    pub(crate) fn respawn(&mut self, world: &mut World, idx: usize) {
        let tick = self.ticks;
        let old = self.players[idx].eid;
        let nid = self.players[idx].network_id;
        // EntityMap.onPlayerRespawn: every tracked entity forgets the player (it is told to remove them)
        for k in self.entity_map.entities.key_list() {
            if let Some(Some(t)) = self.entity_map.entities.get_mut(&k) {
                if t.players.contains_key(&nid) {
                    t.players.remove(&nid);
                    self.players[idx].removed_entities.push(k);
                }
            }
        }
        // EntityMap.onEntityRemoved(player): its own tracking ends (the others are told)
        self.on_entity_removed(world, old);
        self.chunk_map_remove_player(world, old);
        // players.remove; world.removeEntityNow (removed; the world's player list)
        let mut sp = self.players.remove(idx);
        if let Some(k) = world.player_ids.iter().position(|&e| e == old) {
            world.players.remove(k);
            world.player_ids.remove(k);
        }
        let (game_mode, old_spawn, old_forced, ender_items) = match world.remove_entity_now(old) {
            Some(Entity::Player(p)) => (p.game_mode, p.spawn_point, p.respawn_forced, p.ender_items.clone()),
            _ => unreachable!("the dead player's entity"),
        };
        // PlayerManager.respawn(player, 0, ..): the new player lives in the overworld, wherever the old one died
        if world.dimension != 0 {
            self.swap_world(world);
        }
        sp.dim = 0;
        // new ServerPlayerEntity (its constructor's spawn search and Random; the network id it takes is replaced)
        let spawn = world.spawn_point;
        let name = sp.name.clone();
        let mut p = world.new_server_player(&name, spawn, self.spawn_protection, 0);
        // copyFrom(player, false): keepInventory is off (the ender chest only); lastSentXp, lastHealth, lastHungerLevel
        // reset; the removed-entity list carries over (it is the connection's here)
        p.ender_items = ender_items;
        sp.last_sent_xp = -1;
        sp.last_health = -1.0;
        sp.last_hunger = -1;
        // copyGameMode: setGameMode(the old mode), then setGameModeIfNotSet(the level's): each syncs the abilities
        p.game_mode = game_mode;
        sp.eid = 0;
        self.players.push(sp);
        let i = self.players.len() - 1;
        apply_game_mode(&mut p);
        let pkt = abilities_packet(&p.abilities);
        self.send(i, tick, &pkt);
        apply_game_mode(&mut p);
        let pkt = abilities_packet(&p.abilities);
        self.send(i, tick, &pkt);
        // the spawn point (a bed): PlayerEntity.loadSpawnPoint loads the chunks around it
        if let Some(pos) = old_spawn {
            for (ax, az) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
                world.load_chunk((pos.0 + ax) >> 4, (pos.2 + az) >> 4);
            }
            let found = if world.get_block(pos.0, pos.1, pos.2) == 26 {
                world.bed_spawn_point(pos.0, pos.1, pos.2, 0)
            } else {
                let m0 = world.get_material(pos.0, pos.1, pos.2).props();
                let m1 = world.get_material(pos.0, pos.1 + 1, pos.2).props();
                let free0 = !m0.solid && !m0.liquid;
                let free1 = !m1.solid && !m1.liquid;
                if old_forced && free0 && free1 {
                    Some(pos)
                } else {
                    None
                }
            };
            match found {
                Some(v) => {
                    mc_core::world::World::update_position_and_angles(
                        &mut p.base,
                        &mut p.living,
                        (v.0 as f32 + 0.5f32) as f64,
                        (v.1 as f32 + 0.1f32) as f64,
                        (v.2 as f32 + 0.5f32) as f64,
                        0.0,
                        0.0,
                    );
                    p.spawn_point = Some(pos);
                    p.respawn_forced = old_forced;
                }
                None => self.send(i, tick, &mc_net::packets_gen::GameEvent { event: 0, data: 0 }),
            }
        }
        // the spawn chunk is loaded; out of any block
        let (cx, cz) = ((p.base.x as i32) >> 4, (p.base.z as i32) >> 4);
        world.load_chunk(cx, cz);
        while !world.collisions_empty(&p.base.shape.clone()) {
            let (x, y, z) = (p.base.x, p.base.y + 1.0, p.base.z);
            p.base.set_position(x, y, z);
        }
        self.send(i, tick, &PlayerRespawn { dimension: 0, difficulty: world.difficulty, worldHeight: 256, gameMode: Some(GameMode::by_id(p.game_mode)), generatorType: Some(GEN_DEFAULT) });
        // networkHandler.teleport(x, y, z, yaw, pitch) on the new entity
        let (x, y, z, yaw, pitch) = (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch);
        {
            let sp = &mut self.players[i];
            sp.teleported = false;
            sp.teleport_target = (x, y, z);
        }
        mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch);
        self.send(i, tick, &Self::teleport_packet(x, y, z, yaw, pitch));
        self.send(i, tick, &SpawnPoint { x: spawn.0, y: spawn.1, z: spawn.2 });
        self.send(i, tick, &PlayerXp { levelProgress: p.xp_progress, xp: p.xp, level: p.xp_level });
        self.send_world_info(world, i, tick);
        // chunkMap.addPlayer, then world.addEntity (the trackers), then players.add (done above: the list order is the
        // same), initMenu
        let new_eid = world.next_entity_id + 1;
        self.players[i].eid = new_eid;
        self.players[i].menu_tracked = vec![None; 45];
        self.players[i].open_id = 0;
        self.players[i].open_tracked.clear();
        self.players[i].menu_synced = true;
        world.players.push((x, y, z));
        world.player_ids.push(new_eid);
        self.chunk_map_add_player(world, new_eid, x, z);
        self.players[i].tracked_x = x;
        self.players[i].tracked_z = z;
        world.preset_network_id = Some(nid);
        world.add_entity(Entity::Player(Box::new(p)));
        assert_eq!(*world.entity_order.last().expect("the player was added"), new_eid, "the new player's entity id");
        self.drain_entity_events(world);
        // initMenu: the 45 empty slots, then the cursor
        self.send(i, tick, &InventoryMenuContent { menuId: 0, items: Some(vec![None; 45]) });
        self.send(i, tick, &InventoryMenuSlotContent { menuId: -1, slot: -1, item: None });
        // setHealth(getHealth()): unchanged
    }
}
