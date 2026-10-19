"""Mutants of the enderman code (old_ai.rs stare and mobTick), sampled from mutgen --files; T6."""
MUTS = [
    # crates/mc-core/src/world/old_ai.rs:136
    ('crates/mc-core/src/world/old_ai.rs', '        let Some(Entity::Player(p)) = self.entity_map.get(&player) else { return false };', '        let Some(Entity::Player(p)) = self.entity_map.get(&player) else { return true };'),
    # crates/mc-core/src/world/old_ai.rs:143
    ('crates/mc-core/src/world/old_ai.rs', '        self.vec3_pool.create_n(4);', '        self.vec3_pool.create_n(5);'),
    # crates/mc-core/src/world/old_ai.rs:147
    ('crates/mc-core/src/world/old_ai.rs', '        let s = crate::math_helper::sin(-yaw * d2r - pi);', '        let s = crate::math_helper::sin(-yaw * d2r + pi);'),
    # crates/mc-core/src/world/old_ai.rs:154
    ('crates/mc-core/src/world/old_ai.rs', '                (0.0, 0.0, 0.0)', '                (0.1, 0.0, 0.0)'),
    # crates/mc-core/src/world/old_ai.rs:164
    ('crates/mc-core/src/world/old_ai.rs', '        if dot > 1.0 - 0.025 / len {', '        if dot >= 1.0 - 0.025 / len {'),
    # crates/mc-core/src/world/old_ai.rs:169
    ('crates/mc-core/src/world/old_ai.rs', '            self.vec3_pool.create_n(2);', '            self.vec3_pool.create_n(3);'),
    # crates/mc-core/src/world/old_ai.rs:553
    ('crates/mc-core/src/world/old_ai.rs', '            l.speed_mods.retain(|x| x.id != ENDER_BOOST_ID);', '            l.speed_mods.retain(|x| x.id == ENDER_BOOST_ID);'),
    # crates/mc-core/src/world/old_ai.rs:557
    ('crates/mc-core/src/world/old_ai.rs', '            l.speed_dirty = true;\n        }\n        s.last_target = m.walk_target;', '            l.speed_dirty = false;\n        }\n        s.last_target = m.walk_target;'),
    # crates/mc-core/src/world/old_ai.rs:562
    ('crates/mc-core/src/world/old_ai.rs', '                if l.random.next_int_bounded(20) == 0 {', '                if l.random.next_int_bounded(21) == 0 {'),
    # crates/mc-core/src/world/old_ai.rs:567
    ('crates/mc-core/src/world/old_ai.rs', '                    if matches!(id, 2 | 3 | 12 | 13 | 37 | 38 | 39 | 40 | 46 | 81 | 82 | 86 | 103 | 110) {', '                    if matches!(id, 3 | 3 | 12 | 13 | 37 | 38 | 39 | 40 | 46 | 81 | 82 | 86 | 103 | 110) {'),
    # crates/mc-core/src/world/old_ai.rs:574
    ('crates/mc-core/src/world/old_ai.rs', '                let x = floor_d(e.x - 1.0 + l.random.next_double() * 2.0);', '                let x = floor_d(e.x - 1.1 + l.random.next_double() * 2.0);'),
    # crates/mc-core/src/world/old_ai.rs:579
    ('crates/mc-core/src/world/old_ai.rs', '                if here == 0 && below > 0 && block::by_id(below).is_some_and(|b| b.is_cube) {', '                if here == 0 && below >= 0 && block::by_id(below).is_some_and(|b| b.is_cube) {'),
    # crates/mc-core/src/world/old_ai.rs:581
    ('crates/mc-core/src/world/old_ai.rs', '                    s.carried_block = 0;', '                    s.carried_block = 1;'),
    # crates/mc-core/src/world/old_ai.rs:593
    ('crates/mc-core/src/world/old_ai.rs', '            if b > 0.5f32\n                && self.has_sky_access(floor_d(e.x), floor_d(e.y), floor_d(e.z))', '            if b > 0.6f32\n                && self.has_sky_access(floor_d(e.x), floor_d(e.y), floor_d(e.z))'),
    # crates/mc-core/src/world/old_ai.rs:598
    ('crates/mc-core/src/world/old_ai.rs', '                l.set_ender_angry(false);\n                s.attacked_by_player = false;', '                l.set_ender_angry(true);\n                s.attacked_by_player = false;'),
    # crates/mc-core/src/world/old_ai.rs:603
    ('crates/mc-core/src/world/old_ai.rs', '        if in_water_or_rain(self, e, l) || e.on_fire_timer > 0 {', '        if in_water_or_rain(self, e, l) || e.on_fire_timer >= 0 {'),
    # crates/mc-core/src/world/old_ai.rs:606
    ('crates/mc-core/src/world/old_ai.rs', '            s.attacked_by_player = false;\n            self.enderman_teleport(e, l);', '            s.attacked_by_player = true;\n            self.enderman_teleport(e, l);'),
    # crates/mc-core/src/world/old_ai.rs:610
    ('crates/mc-core/src/world/old_ai.rs', '            l.set_ender_angry(false);\n        }', '            l.set_ender_angry(true);\n        }'),
    # crates/mc-core/src/world/old_ai.rs:614
    ('crates/mc-core/src/world/old_ai.rs', '            self.mob_look_at(e, l, t, 100.0, 100.0);', '            // (mutant: deleted)'),
    # crates/mc-core/src/world/old_ai.rs:623
    ('crates/mc-core/src/world/old_ai.rs', '                let d2 = dx * dx + dy * dy + dz * dz;', '                let d2 = dx * dx - dy * dy + dz * dz;'),
    # crates/mc-core/src/world/old_ai.rs:626
    ('crates/mc-core/src/world/old_ai.rs', '                        self.enderman_teleport(e, l);', '                        // (mutant: deleted)'),
    # crates/mc-core/src/world/old_ai.rs:632
    ('crates/mc-core/src/world/old_ai.rs', '                    n >= 30', '                    n >= 31'),
    # crates/mc-core/src/world/old_ai.rs:639
    ('crates/mc-core/src/world/old_ai.rs', '                s.target_far_away_ticks = 0;\n            }', '                s.target_far_away_ticks = 1;\n            }'),
    # crates/mc-core/src/world/old_ai.rs:648
    ('crates/mc-core/src/world/old_ai.rs', '        if Self::living_take_damage(self, e, l, 1.0, true, true, None) {', '        if Self::living_take_damage(self, e, l, 1.0, false, true, None) {'),
    # crates/mc-core/src/world/old_ai.rs:666
    ('crates/mc-core/src/world/old_ai.rs', '        let v = (e.x - tx, e.shape.min_y + (e.height / 2.0f32) as f64 - ty + eye as f64, e.z - tz);', '        let v = (e.x - tx, e.shape.min_y + (e.height / 2.1f32) as f64 - ty + eye as f64, e.z - tz);'),
    # crates/mc-core/src/world/old_ai.rs:669
    ('crates/mc-core/src/world/old_ai.rs', '        let r = 16.0;', '        let r = 16.1;'),
    # crates/mc-core/src/world/old_ai.rs:683
    ('crates/mc-core/src/world/old_ai.rs', '        let mut ok = false;', '        let mut ok = true;'),
    # crates/mc-core/src/world/old_ai.rs:690
    ('crates/mc-core/src/world/old_ai.rs', '            while !solid && by > 0 {', '            while !solid && by >= 0 {'),
    # crates/mc-core/src/world/old_ai.rs:692
    ('crates/mc-core/src/world/old_ai.rs', '                if id != 0 && block::by_id(id).is_some_and(|b| b.material.props().blocks_movement) {', '                if id != 0 || block::by_id(id).is_some_and(|b| b.material.props().blocks_movement) {'),
    # crates/mc-core/src/world/old_ai.rs:700
    ('crates/mc-core/src/world/old_ai.rs', '                e.set_position(e.x, e.y, e.z);', '                // (mutant: deleted)'),
]
