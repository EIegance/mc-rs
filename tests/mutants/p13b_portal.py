"""Hand-written mutants of P13b (fishing bobber, mobs in their death throes through portals); tests oracle_portalents2, oracle_endtransfer2."""
FISH = 'crates/mc-core/src/world/fishing.rs'
SRV = 'crates/mc-server/src/dimension.rs'
MUTS = [
    # the bobber's base tick asked for a dimension change: the old object goes over unless it is already removed
    (FISH, '            if !t.base.removed {\n                self.bobber_clear_thrower(t.thrower);', '            if t.base.removed {\n                self.bobber_clear_thrower(t.thrower);'),
    (FISH, '                self.queue_dimension_change(Entity::Bobber(t.clone()));\n            }\n            t.base.removed = true;', '                self.queue_dimension_change(Entity::Bobber(t.clone()));\n            }\n            t.base.removed = false;'),
    (FISH, '                self.bobber_clear_thrower(t.thrower);\n                self.queue_dimension_change(Entity::Bobber(t.clone()));', '                self.queue_dimension_change(Entity::Bobber(t.clone()));'),
    # the touch of a nether portal block: the facing comes from where the tick began
    (FISH, 'crate::entity::HazardOp::Portal => t.base.on_portal_block_collision(lx, lz),', 'crate::entity::HazardOp::Portal => {}'),
    (FISH, '        let (lx, lz) = (t.base.x, t.base.z);\n        if self.bobber_base_tick(t) {', '        let (lx, lz) = (t.base.z, t.base.x);\n        if self.bobber_base_tick(t) {'),
    # a thrower in another dimension
    (FISH, '                    !f.alive || !f.holds_rod || dx * dx + dy * dy + dz * dz > 1024.0', '                    !f.alive || f.holds_rod || dx * dx + dy * dy + dz * dz > 1024.0'),
    (FISH, '                    !f.alive || !f.holds_rod || dx * dx + dy * dy + dz * dz > 1024.0', '                    !f.alive || !f.holds_rod || dx * dx + dy * dy + dz * dz < 1024.0'),
    (FISH, '                None => true,\n            },', '                None => false,\n            },'),
    (FISH, '            self.foreign_hook_clears.push(thrower);', '            // (mutant: deleted)'),
    (FISH, 'alive: !p.base.removed && p.living.health > 0.0,', 'alive: !p.base.removed || p.living.health > 0.0,'),
    # the carried-over tail of the bobber's tick
    ('crates/mc-core/src/world/dimension.rs', '            Entity::Bobber(b) => self.bobber_tick(b),', '            Entity::Bobber(_) => {}'),
    # mobs in their death throes: neither added, placed, nor ticked in the destination
    (SRV, '        let alive = Self::entity_alive(&old);\n        let (ox, oy, oz, oyaw) = (old.base().x, old.base().y, old.base().z, old.base().yaw);\n        // PlayerManager.changeDimension: x and z divided', '        let alive = true;\n        let (ox, oy, oz, oyaw) = (old.base().x, old.base().y, old.base().z, old.base().yaw);\n        // PlayerManager.changeDimension: x and z divided'),
    (SRV, '        let alive = Self::entity_alive(&old);\n        let from = world.dimension;', '        let alive = true;\n        let from = world.dimension;'),
    (SRV, '            Entity::Bat(b) => b.living.is_alive(&b.base),', '            Entity::Bat(_) => true,'),
    (SRV, '            Entity::PathMob(m) => m.living.is_alive(&m.base),', '            Entity::PathMob(m) => !m.base.removed,'),
    (SRV, '        if alive {\n            Self::place_entity(&mut old, cx, oy, cz, yaw);\n        }', '        if !alive {\n            Self::place_entity(&mut old, cx, oy, cz, yaw);\n        }'),
    (SRV, '        if alive {\n            let (y, yaw, pitch) = (old.base().y, old.base().yaw, old.pitch());', '        if !alive {\n            let (y, yaw, pitch) = (old.base().y, old.base().yaw, old.pitch());'),
    (SRV, '        if alive {\n            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }', '        if !alive {\n            world.portal_on_dimension_changed(&mut old, ox, oy, oz, oyaw);\n        }'),
    # the harness side that is not a test file: the foreign players of a world
    ('crates/mc-server/src/lib.rs', '            .filter(|p| p.dim != world.dimension)\n            .filter_map(', '            .filter(|p| p.dim == world.dimension)\n            .filter_map('),
]
