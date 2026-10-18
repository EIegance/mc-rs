"""Mutants of B4 (portal soak): the dimension transfer in crates/mc-server/src/dimension.rs, the ghosts / limbo / foreign references in
crates/mc-core/src/world/dimension.rs, the leash holder across worlds (leash.rs), the menu closing at a crossing (menu_net.rs).
Tests: mc-server/oracle_b4limbo, b4end90, b4zoo, b4zoo2, b4zoo3, b4mp, b4mp2, b4qleash, b4qmenu, b4qmap, b4qmap2, b4qdead, b4qeat, b4qwater."""
S = 'crates/mc-server/src/dimension.rs'
C = 'crates/mc-core/src/world/dimension.rs'
L = 'crates/mc-core/src/world/leash.rs'
N = 'crates/mc-server/src/menu_net.rs'
MUTS = [
    # change_dimension (the player)
    (S, '        if from == 0 && to == 1 {\n            // incrementStat(Achievements.ENTER_THE_END)', '        if from == 0 && to != 1 {\n            // incrementStat(Achievements.ENTER_THE_END)'),
    (S, '5242880 + 22, value: 1', '5242880 + 18, value: 1'),
    (S, '5242880 + 18, value: 1 });\n        }\n        // an open window', '5242880 + 22, value: 1 });\n        }\n        // an open window'),
    (S, '        if from == 1 {\n            // `PlayerManager.changeDimension(entity, dimension, ..)` is given the OLD dimension',
     '        if from == 99 {\n            // `PlayerManager.changeDimension(entity, dimension, ..)` is given the OLD dimension'),
    (S, '            1 => (100.0, 50.0, 0.0, 90.0f32),', '            1 => (100.0, 50.0, 0.0, 0.0f32),'),
    (S, '            -1 => (ox / 8.0, p.base.y, oz / 8.0, p.base.yaw),', '            -1 => (ox / 8.0, p.base.y, oz / 8.0, 0.0),'),
    (S, '            _ => (ox * 8.0, p.base.y, oz * 8.0, p.base.yaw),', '            _ => (ox * 8.0, p.base.y, oz / 8.0, p.base.yaw),'),
    (S, '        self.player_removed_menus(world, idx);\n        // (the trackers forget it', '        // (mutant: menus not closed)\n        // (the trackers forget it'),
    (S, '        world.ghost_changed_dimension(old, (nx, y, nz));', '        // (mutant: ghost not moved)'),
    (S, '            world.map_player_moved(old, new_eid);\n        } else {', '            // (mutant)\n        } else {'),
    (S, '            world.map_player_moved(old, new_eid);\n            // (notifyEntityAdded', '            // (mutant)\n            // (notifyEntityAdded'),
    # transfer_to_end
    (S, '        old.place_at(100.0, 50.0, 0.0, 90.0, 0.0);\n        self.swap_to(world, 1);', '        old.place_at(100.0, 50.0, 0.0, 0.0, 0.0);\n        self.swap_to(world, 1);'),
    (S, '        old.base_mut().y = 50.0;\n        old.place_at(100.0', '        old.place_at(100.0'),
    (S, '            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }\n        let nbt', '        }\n        let nbt'),
    (S, '            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }\n        let nbt = mc_core::entity_nbt::write_entity(&old);\n        let new = nbt.map(|nbt| {\n            let mut new = world.read_entity(&nbt).expect("the entity reads back");\n            new.base_mut().portal_cooldown = old.base().portal_cooldown;',
     '            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }\n        let nbt = mc_core::entity_nbt::write_entity(&old);\n        let new = nbt.map(|nbt| {\n            let mut new = world.read_entity(&nbt).expect("the entity reads back");'),
    (S, '        let alive = Self::entity_alive(&old);\n        let from = world.dimension;', '        let alive = true;\n        let from = world.dimension;'),
    # transfer_from_end
    (S, '        Self::place_any(&mut old, ox * 8.0, oy, oz * 8.0, oyaw);', '        Self::place_any(&mut old, ox * 8.0, oy, oz, oyaw);'),
    (S, '        Self::place_any(&mut new, spawn.0 as f64, surface as f64, spawn.2 as f64, yaw);', '        Self::place_any(&mut new, spawn.0 as f64, oy, spawn.2 as f64, yaw);'),
    (S, '        if world.dimension == 1 && to == 0 {', '        if world.dimension == 1 && to == 5 {'),
    # transfer_entity (nether portal)
    (S, '        let alive = from != 1 && Self::entity_alive(&old);', '        let alive = Self::entity_alive(&old);'),
    (S, '        let (nx, nz) = if to == -1 { (ox / 8.0, oz / 8.0) } else { (ox * 8.0, oz * 8.0) };', '        let (nx, nz) = if to == -1 { (ox / 8.0, oz / 8.0) } else { (ox * 4.0, oz * 4.0) };'),
    (S, '        world.adopt_foreign_players(players);', '        let _ = players;'),
    # ghosts, limbo, foreign references
    (C, '        let area = crate::entity::Aabb::new(b.x - 64.0, b.y - 64.0, b.z - 64.0, b.x + 64.0, b.y + 64.0, b.z + 64.0);', '        let area = crate::entity::Aabb::new(b.x - 16.0, b.y - 16.0, b.z - 16.0, b.x + 16.0, b.y + 16.0, b.z + 16.0);'),
    (C, '.filter(|(_, e)| matches!(e, Entity::Player(_))).map(|(id, _)| *id));', '.filter(|(_, e)| matches!(e, Entity::Player(_)) && false).map(|(id, _)| *id));'),
    (C, '            .filter_map(|id| self.entity_map.get(&id).filter(|o| matches!(o, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)))', '            .filter_map(|id| self.entity_map.get(&id).filter(|o| matches!(o, Entity::Player(_) | Entity::PathMob(_)))'),
    (C, '        for (nid, e) in mine {\n            self.refresh_ghost_player(nid, &e);\n        }', '        let _ = mine;'),
    (C, '        self.limbo_player_ids.push(id);', '        // (mutant)'),
    (C, '        self.entity_map.insert(id, e);\n        self.limbo_player_ids.push(id);', '        self.entity_map.insert(id, e);\n        self.entity_order.push(id);\n        self.limbo_player_ids.push(id);'),
    # leash holder across worlds
    (L, '        self.entity_or_ghost(id).is_none_or(|e| e.base().removed)', '        self.entity_map.get(&id).is_none_or(|e| e.base().removed)'),
    (L, '            let back = self.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::Player(p) if p.base.network_id == nid).then_some(*id));', '            let back: Option<u64> = None;\n            let _ = nid;'),
    # menus
    (N, '        self.with_menu_of(world, idx, true, |m| m.close());\n        let eid', '        let eid'),
    (N, "        let home = self.players[idx].menu_dim.filter(|&(id, d)| id == self.players[idx].open_id && d != world.dimension).map(|(_, d)| d);", "        let home: Option<i32> = None;"),
]
