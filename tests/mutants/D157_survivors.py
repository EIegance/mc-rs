"""Survivors of an earlier run, re-run with more tests (from D157_golems.py)."""
MUTS = [
    ('crates/mc-core/src/world/golems.rs', '            let mut g = self.new_snow_golem(0.0, 0.0, 0.0);', '            let mut g = self.new_snow_golem(0.1, 0.0, 0.0);'),
    ('crates/mc-core/src/world/golems.rs', '            self.update_neighbors(x, y, z, 0);\n            self.update_neighbors(x, y - 1, z, 0);', '            // (mutant: deleted)\n            self.update_neighbors(x, y - 1, z, 0);'),
    ('crates/mc-core/src/world/golems.rs', '            let along_z = self.get_block(x, y - 1, z - 1) == 42 && self.get_block(x, y - 1, z + 1) == 42;', '            let along_z = self.get_block(x, y - 1, z - 1) == 42 || self.get_block(x, y - 1, z + 1) == 42;'),
    ('crates/mc-core/src/world/golems.rs', '                self.update_neighbors(x, y - 1, z, 0);', '                self.update_neighbors(x, y - 2, z, 0);'),
    ('crates/mc-core/src/world/golems.rs', '                    self.update_neighbors(x - 1, y - 1, z, 0);', '                    // (mutant: deleted)'),
    ('crates/mc-core/src/world/golems.rs', '                    self.update_neighbors(x, y - 1, z + 1, 0);', '                    self.update_neighbors(x, y - 2, z + 1, 0);'),
    ('crates/mc-core/src/world/golems.rs', '        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;', '        let vz = crate::math_helper::cos(yaw / 180.1f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;'),
    ('crates/mc-core/src/world/mobs.rs', '                (1, Goal::BreakDoor { door: (0, 0, 0), should_stop: false, offset_x: 0.0, offset_z: 0.0, break_progress: 0, previous_break_progress: -1 }),', '                (1, Goal::BreakDoor { door: (0, 0, 0), should_stop: true, offset_x: 0.0, offset_z: 0.0, break_progress: 0, previous_break_progress: -1 }),'),
    ('crates/mc-core/src/world/mobs.rs', '                *should_stop = false;', '                *should_stop = true;'),
    ('crates/mc-core/src/world/projectiles.rs', '                        m.in_love = 0;', '                        m.in_love = 1;'),
    ('crates/mc-core/src/world/zombies.rs', '        let vx = ((door.0 as f32 + 0.5f32) as f64 - e.x) as f32;', '        let vx = ((door.0 as f32 + 0.6f32) as f64 - e.x) as f32;'),
    ('crates/mc-core/src/world/zombies.rs', '            self.set_block_with_metadata(x, y, z, 0, 0, 3);', '            self.set_block_with_metadata(x, y, z, 1, 0, 3);'),
]
