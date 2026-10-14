"""D210 mutants (tools/scripts/mutgen.py from 3a17687 and 844b6ad, reviewed, and four by hand).

Tests: mc-server/oracle_placeframe, mc-server/oracle_throwarc (placement, hooks, throws), and the client's survival / usage unit tests
(the sandbox's eyes); the spawning flags are covered by mc-server/nether_spawning_live and tools/scripts/check_d210.py.
"""
MUTS = [
    ('crates/mc-core/src/world/mining.rs', '    120, 131,', '    121, 131,'),
    ('crates/mc-core/src/world/mining.rs', '            131 => {\n                (face == 2 && self.is_solid_block(x, y, z + 1))', '            132 => {\n                (face == 2 && self.is_solid_block(x, y, z + 1))'),
    ('crates/mc-core/src/world/mining.rs', '            131 => {\n                (face == 2 && self.is_solid_block(x, y, z + 1))', '            131 => {\n                (face != 2 && self.is_solid_block(x, y, z + 1))'),
    ('crates/mc-core/src/world/mining.rs', '                    || (face == 5 && self.is_solid_block(x - 1, y, z))\n            }\n            // LadderBlock.canBePlaced', '                    || (face != 5 && self.is_solid_block(x - 1, y, z))\n            }\n            // LadderBlock.canBePlaced'),
    ('crates/mc-core/src/world/mining.rs', '            131 => {\n                let mut m = 0;', '            132 => {\n                let mut m = 0;'),
    ('crates/mc-core/src/world/mining.rs', '                if dir == 2 && self.is_solid_blocking_cube(x, y, z + 1, true) {\n                    m = 2;', '                if dir == 2 && self.is_solid_blocking_cube(x, y, z + 1, true) {\n                    m = 3;'),
    ('crates/mc-core/src/world/mining.rs', '                    m = 0;', '                    m = 1;'),
    ('crates/mc-core/src/world/mining.rs', '                if dir == 4 && self.is_solid_blocking_cube(x + 1, y, z, true) {\n                    m = 1;', '                if dir == 4 && self.is_solid_blocking_cube(x + 1, y, z, true) {\n                    m = 2;'),
    ('crates/mc-core/src/world/mining.rs', '                if dir == 5 && self.is_solid_blocking_cube(x - 1, y, z, true) {\n                    m = 3;', '                if dir == 5 && self.is_solid_blocking_cube(x - 1, y, z, true) {\n                    m = 4;'),
    ('crates/mc-core/src/world/mining.rs', '                let m = ((quarter & 3) + 2) % 4;\n                self.set_block_metadata(x, y, z, m, 2);', '                let m = ((quarter & 4) + 2) % 4;\n                self.set_block_metadata(x, y, z, m, 2);'),
    ('crates/mc-core/src/world/mining.rs', '                if block == 131 {', '                if block != 131 {'),
    ('crates/mc-core/src/world/mining.rs', '                    self.hook_update_state(x, y, z, block, meta, false, -1, 0);', '                    self.hook_update_state(x, y, z, block, meta, true, -1, 0);'),
    ('crates/mc-core/src/world/redstone.rs', '        self.hook_click_sound(x, y, z, attached, powered, was_attached, was_powered);', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/redstone.rs', '            ("random.click", 0.7f32)', '            ("random.click", 0.8f32)'),
    ('crates/mc-core/src/world/redstone.rs', '            ("random.bowhit", 1.2f32 / (self.random.next_float() * 0.2f32 + 0.9f32))', '            ("random.bowhit", 1.3f32 / (self.random.next_float() * 0.2f32 + 0.9f32))'),
    ('crates/mc-core/src/world/projectiles.rs', '        let y = p.base.y - p.base.eye_height as f64 + 1.62f32 as f64 - 0.1f32 as f64;', '        let y = p.base.y - p.base.eye_height as f64 + 1.63f32 as f64 - 0.1f32 as f64;'),
    ('crates/mc-core/src/world/hazards.rs', 'let offset = if p.living.sleeping { 0.0 } else { p.base.eye_height as f64 };', 'let offset = if p.living.sleeping { 0.0 } else { 0.0 };'),
    ('crates/mc-core/src/world/projectiles.rs', 'let y = shooter.base.y - shooter.base.eye_height as f64 + 1.62f32 as f64 - 0.1f32 as f64;', 'let y = shooter.base.y + 1.62f32 as f64 - 0.1f32 as f64;'),
    ('crates/mc-core/src/world/hazards.rs', 'self.is_submerged_in_water_eyes(&p.base, eyes) {', 'self.is_submerged_in_water(&p.base, &p.living) {'),
    ('crates/mc-core/src/world/mobs.rs', 'self.is_in_wall_eyes(e, e.y + l.eye_height(e) as f64)', 'self.is_in_wall_eyes(e, e.y - l.eye_height(e) as f64)'),
]
