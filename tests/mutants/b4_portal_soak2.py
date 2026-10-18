"""Survivors of the first run of b4_portal_soak.py, run again with every b4 test (see the decision note)."""
S = 'crates/mc-server/src/dimension.rs'
C = 'crates/mc-core/src/world/dimension.rs'
L = 'crates/mc-core/src/world/leash.rs'
N = 'crates/mc-server/src/menu_net.rs'
MUTS = [
    (S, '            -1 => (ox / 8.0, p.base.y, oz / 8.0, p.base.yaw),', '            -1 => (ox / 8.0, p.base.y, oz / 8.0, 0.0),'),
    (S, '        world.ghost_changed_dimension(old, (nx, y, nz));', '        // (mutant: ghost not moved)'),
    (S, '            world.map_player_moved(old, new_eid);\n        } else {', '            // (mutant)\n        } else {'),
    (S, '        old.base_mut().y = 50.0;\n        old.place_at(100.0', '        old.place_at(100.0'),
    (S, '            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }\n        let nbt = mc_core::entity_nbt::write_entity(&old);\n        let new = nbt.map(|nbt| {\n            let mut new = world.read_entity(&nbt).expect("the entity reads back");\n            new.base_mut().portal_cooldown = old.base().portal_cooldown;', '            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }\n        let nbt = mc_core::entity_nbt::write_entity(&old);\n        let new = nbt.map(|nbt| {\n            let mut new = world.read_entity(&nbt).expect("the entity reads back");'),
    (S, '        let alive = Self::entity_alive(&old);\n        let from = world.dimension;', '        let alive = true;\n        let from = world.dimension;'),
    (S, '        Self::place_any(&mut old, ox * 8.0, oy, oz * 8.0, oyaw);', '        Self::place_any(&mut old, ox * 8.0, oy, oz, oyaw);'),
    (S, '        Self::place_any(&mut new, spawn.0 as f64, surface as f64, spawn.2 as f64, yaw);', '        Self::place_any(&mut new, spawn.0 as f64, oy, spawn.2 as f64, yaw);'),
    (S, '        if world.dimension == 1 && to == 0 {', '        if world.dimension == 1 && to == 5 {'),
    (S, '        let alive = from != 1 && Self::entity_alive(&old);', '        let alive = Self::entity_alive(&old);'),
    (C, '        let area = crate::entity::Aabb::new(b.x - 64.0, b.y - 64.0, b.z - 64.0, b.x + 64.0, b.y + 64.0, b.z + 64.0);', '        let area = crate::entity::Aabb::new(b.x - 16.0, b.y - 16.0, b.z - 16.0, b.x + 16.0, b.y + 16.0, b.z + 16.0);'),
    (C, '.filter(|(_, e)| matches!(e, Entity::Player(_))).map(|(id, _)| *id));', '.filter(|(_, e)| matches!(e, Entity::Player(_)) && false).map(|(id, _)| *id));'),
    (C, '            .filter_map(|id| self.entity_map.get(&id).filter(|o| matches!(o, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)))', '            .filter_map(|id| self.entity_map.get(&id).filter(|o| matches!(o, Entity::Player(_) | Entity::PathMob(_)))'),
    (C, '        for (nid, e) in mine {\n            self.refresh_ghost_player(nid, &e);\n        }', '        let _ = mine;'),
    (L, '            let back = self.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::Player(p) if p.base.network_id == nid).then_some(*id));', '            let back: Option<u64> = None;\n            let _ = nid;'),
    (N, '        self.with_menu_of(world, idx, true, |m| m.close());\n        let eid', '        let eid'),
]
