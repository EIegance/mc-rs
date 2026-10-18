"""H1: heal never raises the dead (oracle_healdead)."""
E_ = 'crates/mc-core/src/world/effects.rs'
P_ = 'crates/mc-core/src/world/players.rs'
MUTS = [
    (E_, 'if h > 0.0f32 {\n            l.health = (h + amount)', 'if h >= 0.0f32 {\n            l.health = (h + amount)'),
    (E_, 'if h > 0.0f32 {\n            l.health = (h + amount)', 'if h > 1.0f32 {\n            l.health = (h + amount)'),
    (E_, 'l.health = (h + amount).clamp', 'l.health = (h - amount).clamp'),
    (E_, '                Self::living_heal(&mut p.living, 1.0f32);', '                p.living.health = (p.living.health + 1.0f32).clamp(0.0, p.living.max_health);'),
    (E_, '                                Self::living_heal(l, 1.0f32);', '                                l.health = (l.health + 1.0f32).clamp(0.0, l.max_health);'),
    (P_, '            Self::living_heal(&mut p.living, 1.0f32);\n        }\n        // PlayerInventory.tick()', '            p.living.health = (p.living.health + 1.0f32).clamp(0.0, p.living.max_health);\n        }\n        // PlayerInventory.tick()'),
    (P_, 'p.base.ticks % 20 * 12 == 0 {', 'p.base.ticks % 21 * 12 == 0 {'),
    (P_, 'let needs_healing = p.living.health > 0.0 && p.living.health', 'let needs_healing = p.living.health'),
]
