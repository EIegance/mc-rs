"""Mutants of the enderman code (old_ai.rs stare and mobTick), sampled from mutgen --files; T6."""
MUTS = [
    # crates/mc-core/src/world/old_ai.rs:574
    ('crates/mc-core/src/world/old_ai.rs', '                let x = floor_d(e.x - 1.0 + l.random.next_double() * 2.0);', '                let x = floor_d(e.x - 1.1 + l.random.next_double() * 2.0);'),
    # crates/mc-core/src/world/old_ai.rs:606
    ('crates/mc-core/src/world/old_ai.rs', '            s.attacked_by_player = false;\n            self.enderman_teleport(e, l);', '            s.attacked_by_player = true;\n            self.enderman_teleport(e, l);'),
    # crates/mc-core/src/world/old_ai.rs:610
    ('crates/mc-core/src/world/old_ai.rs', '            l.set_ender_angry(false);\n        }', '            l.set_ender_angry(true);\n        }'),
    # crates/mc-core/src/world/old_ai.rs:623
    ('crates/mc-core/src/world/old_ai.rs', '                let d2 = dx * dx + dy * dy + dz * dz;', '                let d2 = dx * dx - dy * dy + dz * dz;'),
    # crates/mc-core/src/world/old_ai.rs:626
    ('crates/mc-core/src/world/old_ai.rs', '                        self.enderman_teleport(e, l);', '                        // (mutant: deleted)'),
    # crates/mc-core/src/world/old_ai.rs:639
    ('crates/mc-core/src/world/old_ai.rs', '                s.target_far_away_ticks = 0;\n            }', '                s.target_far_away_ticks = 1;\n            }'),
    # crates/mc-core/src/world/old_ai.rs:648
    ('crates/mc-core/src/world/old_ai.rs', '        if Self::living_take_damage(self, e, l, 1.0, true, true, None) {', '        if Self::living_take_damage(self, e, l, 1.0, false, true, None) {'),
]
