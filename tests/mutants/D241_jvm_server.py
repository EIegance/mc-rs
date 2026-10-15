"""Survivor subset of D241_jvm_sites.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/world/dragon.rs', '        let wing = wing * (mc_jvm::java_math::pow(2.0, c.base.velocity_y) as f32);', '        let wing = wing * (mc_jvm::java_math::pow(2.1, c.base.velocity_y) as f32);'),
    ('crates/mc-core/src/world/mining.rs', '        it.base.velocity_x += mc_jvm::java_math::cos(angle as f64) * g as f64;', '        it.base.velocity_x -= mc_jvm::java_math::cos(angle as f64) * g as f64;'),
    ('crates/mc-core/src/world/mining.rs', '        it.base.velocity_x += mc_jvm::java_math::cos(angle as f64) * g as f64;', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/mining.rs', '        it.base.velocity_z += mc_jvm::java_math::sin(angle as f64) * g as f64;', '        it.base.velocity_z -= mc_jvm::java_math::sin(angle as f64) * g as f64;'),
    ('crates/mc-core/src/world/mining.rs', '        it.base.velocity_z += mc_jvm::java_math::sin(angle as f64) * g as f64;', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/mobs.rs', '                *dx = mc_jvm::java_math::cos(a);', '                // (mutant: deleted)'),
    ('crates/mc-core/src/world/mobs.rs', '                *dz = mc_jvm::java_math::sin(a);', '                // (mutant: deleted)'),
    ('crates/mc-core/src/world/pistons.rs', '                let pitch = mc_jvm::java_math::pow(2.0, (e.data - 12) as f64 / 12.0) as f32;', '                let pitch = mc_jvm::java_math::pow(2.1, (e.data - 12) as f64 / 12.0) as f32;'),
    ('crates/mc-core/src/world/the_end.rs', '        e.base.velocity_x = mc_jvm::java_math::cos(angle as f64) * speed;', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/the_end.rs', '        e.base.velocity_z = mc_jvm::java_math::sin(angle as f64) * speed;', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world/vehicles.rs', '                let dx = mc_jvm::java_math::cos(a) * 0.4;', '                let dx = mc_jvm::java_math::cos(a) * 0.5;'),
    ('crates/mc-core/src/world/vehicles.rs', '                let dz = mc_jvm::java_math::sin(a) * 0.4;', '                let dz = mc_jvm::java_math::sin(a) * 0.5;'),
]
