"""Mutants of B4b (the tail of an end portal crossing, the Riding compound, the bobber, the respawn's menu close)."""
S = 'crates/mc-server/src/dimension.rs'
C = 'crates/mc-core/src/world/dimension.rs'
M = 'crates/mc-core/src/world/mobs.rs'
N = 'crates/mc-core/src/entity_nbt.rs'
W = 'crates/mc-core/src/world.rs'
F = 'crates/mc-core/src/world/fishing.rs'
R = 'crates/mc-server/src/respawn.rs'
MUTS = [
    (C, '        if living.pushes {\n            self.push_away_colliding(base, living);\n        }\n    }\n\n    /// The end of', '        let _ = living.pushes;\n    }\n\n    /// The end of'),
    (C, '                (m.last_x, m.last_y, m.last_z) = (m.base.x, m.base.y, m.base.z);\n', ''),
    (C, '                (m.last_yaw, m.last_pitch) = (m.base.yaw, m.pitch);\n', ''),
    (C, '                (b.last_x, b.last_y, b.last_z) = (b.base.x, b.base.y, b.base.z);\n', ''),
    (C, '            for (x, y, z) in rest {', '            for (x, y, z) in Vec::<(i32, i32, i32)>::new() {\n                let _ = &rest;'),
    (C, '            return self.bobber_after_move(b, None);', '            return;'),
    (M, '        if l.pushes && e.pending_dimension.is_none() {', '        if l.pushes {'),
    (M, '.filter(|ve| matches!(ve, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_)))', '.filter(|ve| matches!(ve, Entity::Bat(_) | Entity::Player(_)))'),
    (N, '    if e.base().rider.is_some() {\n        return None;\n    }\n    write_entity_riding(world, e)', '    if e.base().rider.is_some() {\n        return None;\n    }\n    let _ = world;\n    write_entity_with_rider(e)'),
    (W, '            rb.vehicle = Some(vid);\n', ''),
    (W, '            self.entity_map.get_mut(&vid).expect("the loaded vehicle").base_mut().rider = Some(rid);', '            let _ = (vid, rid);'),
    (F, '                        self.bobber_clear_thrower(t.thrower);\n                        self.queue_end_portal_change(', '                        self.queue_end_portal_change('),
    (S, '        old.base_mut().id = u64::MAX;\n        world.end_portal_tail(&mut old);\n        self.drain_entity_events(world);\n        self.swap_to(world, 1);', '        old.base_mut().id = u64::MAX;\n        self.drain_entity_events(world);\n        self.swap_to(world, 1);'),
    (R, '            self.player_removed_menus(world, idx);\n            self.drain_entity_events(world);\n', ''),
]
