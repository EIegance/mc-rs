MUTS = [
    ('crates/mc-core/src/world/mobs.rs', '            if matches!(self.entity_or_ghost(k), Some(Entity::Player(_))) || attacker.is_some_and(|a| a.player && a.id == k) {', '            if matches!(self.entity_or_ghost(k), Some(Entity::Player(_))) || attacker.is_some_and(|a| a.player && a.id != k) {'),
    ('crates/mc-core/src/world/mobs.rs', '            if matches!(self.entity_or_ghost(k), Some(Entity::Player(_))) || attacker.is_some_and(|a| a.player && a.id == k) {', '            if matches!(self.entity_or_ghost(k), Some(Entity::Player(_))) || attacker.is_some_and(|a| a.player || a.id == k) {'),
    ('crates/mc-core/src/world/projectiles.rs', '                    if s != hid && matches!(self.entity_or_ghost(s), Some(Entity::Player(_))) {', '                    if s != hid || matches!(self.entity_or_ghost(s), Some(Entity::Player(_))) {'),
]
