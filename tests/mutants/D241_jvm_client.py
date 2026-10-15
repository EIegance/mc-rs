"""Survivor subset of D241_jvm_sites.py (D241: the survivors the new tests must kill)."""
MUTS = [
    ('crates/mc-core/src/world/client_mobs.rs', '        let wing = wing * (mc_jvm::java_math::pow(2.0, c.base.velocity_y) as f32);', '        let wing = wing * (mc_jvm::java_math::pow(2.1, c.base.velocity_y) as f32);'),
]
