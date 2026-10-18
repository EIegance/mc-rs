"""A1 (part 1): the second batch (the snipe threshold re-aimed at the second skeleton's real distance, wiring of the pickups, the order of the mined statistic and the damage dealt)."""
MUTS = [
    ('crates/mc-core/src/world/mobs.rs', 'if dx * dx + dz * dz >= 2500.0 {', 'if dx * dx + dz * dz >= 1900.0 {'),
    ('crates/mc-core/src/world/players.rs', '17 => Some(1),', '17 => Some(2),'),
    ('crates/mc-core/src/world/players.rs', '334 => Some(14),', '334 => Some(15),'),
    ('crates/mc-server/src/interact.rs', 'if !stat_after_drops {', 'if stat_after_drops {'),
    ('crates/mc-core/src/world/combat.rs', 'stat: 2020, amount: tenths', 'stat: 2021, amount: tenths'),
    ('crates/mc-core/src/world/combat.rs', 'stat: 16908288 + id, amount: 1 });\n                    if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {\n                        p.inventory.items[sel] = None;\n                    }\n                }\n                if id == 329 {', 'stat: 16908288 + id + 1, amount: 1 });\n                    if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {\n                        p.inventory.items[sel] = None;\n                    }\n                }\n                if id == 329 {'),
]
