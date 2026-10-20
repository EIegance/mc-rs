"""T10b: the NP6 / NP7 / NP8 survivors of the NP campaign (tests/mutants/np-campaign.py indexes 58,59,69,75,76,77,78,88,90,92,94,97,100,108,110,111,112)."""
MUTS = [
    # np-campaign #58
    ('crates/mc-core/src/menu.rs', '            assert!(c.size == n, "a quick move in a horse menu whose inventory is larger than its slots is not ported");', '            assert!(c.size != n, "a quick move in a horse menu whose inventory is larger than its slots is not ported");'),
    # np-campaign #59
    ('crates/mc-core/src/world/horse_inv.rs', '        h.inventory.splice(..items.len(), items.iter().cloned());', '        // (mutant: deleted)'),
    # np-campaign #69
    ('crates/mc-server/src/menu_net.rs', '                    inv.truncate(slots);', '                    // (mutant: deleted)'),
    # np-campaign #75
    ('crates/mc-core/src/world/dimension.rs', '        let wet = living.in_water\n            || self.is_raining_at(floor_d(base.x), floor_d(base.y), floor_d(base.z))\n            || self.is_raining_at(floor_d(base.x), floor_d(base.y + base.height as f64), floor_d(base.z));', '        let wet = living.in_water\n            || self.is_raining_at(floor_d(base.x), floor_d(base.y), floor_d(base.z))\n            && self.is_raining_at(floor_d(base.x), floor_d(base.y + base.height as f64), floor_d(base.z));'),
    # np-campaign #76
    ('crates/mc-core/src/world/dimension.rs', '            damage.push(crate::entity::HazardOp::Fire);\n        }\n        for op in damage {', '            // (mutant: deleted)\n        }\n        for op in damage {'),
    # np-campaign #77
    ('crates/mc-core/src/world/dimension.rs', '                    Self::living_take_damage(self, base, living, 1.0, false, false, None);', '                    Self::living_take_damage(self, base, living, 1.0, true, false, None);'),
    # np-campaign #78
    ('crates/mc-core/src/world/dimension.rs', '                self.living_sound(base, "random.fizz", 0.7f32, pitch);', '                // (mutant: deleted)'),
    # np-campaign #88
    ('crates/mc-server/src/handler.rs', '        let alive = matches!(&world.entity_map[&eid], Entity::Player(p) if p.living.health > 0.0);', '        let alive = matches!(&world.entity_map[&eid], Entity::Player(p) if p.living.health > 0.1);'),
    # np-campaign #90
    ('crates/mc-server/src/handler.rs', '                let exist = world.is_area_loaded_box(fx - 32, 0, fz - 32, fx + 32, 0, fz + 32);', '                let exist = world.is_area_loaded_box(fx - 33, 0, fz - 32, fx + 32, 0, fz + 32);'),
    # np-campaign #92
    ('crates/mc-server/src/tracker.rs', '                    if self.players[idx].dim != world.dimension {', '                    if self.players[idx].dim == world.dimension {'),
    # np-campaign #94
    ('crates/mc-core/src/world/block_entities.rs', '                self.be_pending_notify.retain(|&p| p != (x, y, z));', '                // (mutant: deleted)'),
    # np-campaign #97
    ('crates/mc-core/src/world/dragon.rs', '        if fire > 0 {', '        if fire > 1 {'),
    # np-campaign #100
    ('crates/mc-core/src/world/dragon.rs', '            self.dragon_hit_part(c, d, k, DragonDamage::Other, 4.0f32);', '            self.dragon_hit_part(c, d, k, DragonDamage::Other, 4.1f32);'),
    # np-campaign #108
    ('crates/mc-core/src/world/pistons.rs', '                    Self::piston_tnt_ops(&mut t.base, &ops, fizz);', '                    // (mutant: deleted)'),
    # np-campaign #110
    ('crates/mc-core/src/world/pistons.rs', '                    assert!(damage.is_empty() && !fizz, "an entity of this kind (falling block, arrow, ...) hurt, put out or in a portal while a piston moves it is not ported");', '                    assert!(damage.is_empty() && fizz, "an entity of this kind (falling block, arrow, ...) hurt, put out or in a portal while a piston moves it is not ported");'),
    # np-campaign #111
    ('crates/mc-core/src/world/pistons.rs', '            if self.is_chunk_loaded_at(x >> 4, z >> 4) && self.chunk_at(x >> 4, z >> 4).block_entities.contains_key(&crate::chunk::BlockPos { x: x & 15, y, z: z & 15 }) {', '            if self.is_chunk_loaded_at(x >> 4, z >> 4) || self.chunk_at(x >> 4, z >> 4).block_entities.contains_key(&crate::chunk::BlockPos { x: x & 15, y, z: z & 15 }) {'),
    # np-campaign #112
    ('crates/mc-core/src/world/pistons.rs', '            if self.is_chunk_loaded_at(x >> 4, z >> 4) && self.chunk_at(x >> 4, z >> 4).block_entities.contains_key(&crate::chunk::BlockPos { x: x & 15, y, z: z & 15 }) {', '            if self.is_chunk_loaded_at(x >> 5, z >> 4) && self.chunk_at(x >> 4, z >> 4).block_entities.contains_key(&crate::chunk::BlockPos { x: x & 15, y, z: z & 15 }) {'),
]
