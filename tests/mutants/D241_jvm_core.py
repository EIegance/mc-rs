"""Survivor subset of D241_jvm_sites.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/nether.rs', '            *c = mc_jvm::java_math::cos(k as f64 * std::f64::consts::PI * 6.0 / sy as f64) * 2.0;', '            *c = mc_jvm::java_math::cos(k as f64 * std::f64::consts::PI * 6.1 / sy as f64) * 2.0;'),
    ('crates/mc-core/src/nether.rs', '            *c = mc_jvm::java_math::cos(k as f64 * std::f64::consts::PI * 6.0 / sy as f64) * 2.0;', '            // (mutant: deleted)'),
    ('crates/mc-core/src/tree.rs', '                    let bx = floor_d(len * java_math::sin(angle) + self.origin[0] as f64 + half);', '                    let bx = floor_d(len * java_math::sin(angle) - self.origin[0] as f64 + half);'),
    ('crates/mc-core/src/tree.rs', '                    let bz = floor_d(len * java_math::cos(angle) + self.origin[2] as f64 + half);', '                    let bz = floor_d(len * java_math::cos(angle) - self.origin[2] as f64 + half);'),
]
