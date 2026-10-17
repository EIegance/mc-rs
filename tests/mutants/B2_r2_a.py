"""Subset of B2_nether_mobs_s1.py: 4 mutants (B2 re-run against the stronger tests)."""
MUTS = [
    # crates/mc-core/src/world/nether_mobs.rs:352 (orig #25) (orig #6)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    f.random.next_float();\n                    f.random.next_float();\n                    f.random.next_float();', '                    f.random.next_float();\n                    // (mutant: deleted)\n                    f.random.next_float();'),
    # crates/mc-core/src/world/nether_mobs.rs:388 (orig #28) (orig #9)
    ('crates/mc-core/src/world/nether_mobs.rs', '            s.min_z + 0.1f32 as f64,', '            s.min_z + 0.2f32 as f64,'),
    # crates/mc-core/src/world/nether_mobs.rs:530 (orig #39) (orig #15)
    ('crates/mc-core/src/world/nether_mobs.rs', '            self.explode_full(None, f.base.x, f.base.y, f.base.z, f.explosion_power as f32, griefing, true);', '            self.explode_full(None, f.base.x, f.base.y, f.base.z, f.explosion_power as f32, griefing, false);'),
    # crates/mc-core/src/world/nether_mobs.rs:792 (orig #48) (orig #20)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    b.velocity_x += (-sin(a) * knockback as f32 * 0.5f32) as f64;', '                    // (mutant: deleted)'),
]
