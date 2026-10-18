"""S2: the difficulty matrix and the dead-state soak (oracle_diffmatrix, oracle_natdiff, oracle_dead, oracle_deaths)."""
P_ = 'crates/mc-core/src/world/players.rs'
E_ = 'crates/mc-core/src/entity.rs'
N_ = 'crates/mc-core/src/entity_nbt.rs'
H_ = 'crates/mc-server/src/handler.rs'
T_ = 'crates/mc-server/src/tracker.rs'
V_ = 'crates/mc-core/src/world/vehicles.rs'
C_ = 'crates/mc-core/src/world/combat.rs'
Z_ = 'crates/mc-core/src/world/zombies.rs'
M_ = 'crates/mc-core/src/world/monsters.rs'
F_ = 'crates/mc-core/src/world/fire.rs'
J_ = 'crates/mc-core/src/world/projectiles.rs'
MUTS = [
    # the matrix: starvation limits, peaceful regeneration, skeleton arrows, cave spider poison, conversion, fire spread, local difficulty
    (P_, 'if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 1.0 && difficulty >= 2 {', 'if p.living.health > 9.0 || difficulty >= 3 || p.living.health > 1.0 && difficulty >= 2 {'),
    (P_, 'if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 1.0 && difficulty >= 2 {', 'if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 0.5 && difficulty >= 2 {'),
    (P_, 'p.base.ticks % 20 * 12 == 0 {', 'p.base.ticks % 21 * 12 == 0 {'),
    (J_, 'let divergence = (14 - self.difficulty * 4) as f32;', 'let divergence = (14 - self.difficulty * 3) as f32;'),
    (J_, '(self.difficulty as f32 * 0.11f32) as f64', '(self.difficulty as f32 * 0.1f32) as f64'),
    (C_, '3 => 15,\n                            _ => 0,\n                        };\n                        if seconds > 0 {\n                            self.player_add_effect', '3 => 14,\n                            _ => 0,\n                        };\n                        if seconds > 0 {\n                            self.player_add_effect'),
    (Z_, 'if self.difficulty < 2 || !victim_l.is_villager {', 'if self.difficulty < 1 || !victim_l.is_villager {'),
    (Z_, '        if self.difficulty == 2 {\n            let r = self.killer_random', '        if self.difficulty == 3 {\n            let r = self.killer_random'),
    (F_, 'let mut c = (spread + 40 + self.difficulty * 7) / (age + 30);', 'let mut c = (spread + 40 + self.difficulty * 70) / (age + 30);'),
    (M_, 'd *= self.difficulty as f32 / 2.0f32;', 'd *= self.difficulty as f32 / 3.0f32;'),
    # the dead state: the player's NBT keeps the health boost as a modifier, the health entry after a round trip, the move's events in
    # place, the destroyed boat's rider (attach packet), a viewer that left, the player's own movement among the chunks' entities
    (N_, '("generic.maxHealth", l.health_base.unwrap_or(l.max_health as f64), l.health_mods.clone()),', '("generic.maxHealth", l.max_health as f64, Vec::new()),'),
    (H_, '        // (what the move made - a burn in lava or fire: its damage, the statistic - is sent where it happens)\n        self.drain_entity_events(world);\n', ''),
    (E_, 'if self.health != v {\n            self.health_version += 1;\n        }', 'if self.health == v {\n            self.health_version += 1;\n        }'),
    (T_, 'if l.health_version != t.health_version {', 'if l.health_version == t.health_version {'),
    (T_, 't.synced.mark_dirty(6);', 't.synced.mark_dirty(7);'),
    (V_, 'self.vehicle_nid_hint = Some((vehicle, vehicle_nid));', 'self.vehicle_nid_hint = None;'),
    (V_, '.or(self.vehicle_nid_hint.filter(|h| h.0 == v).map(|h| h.1))', '.or(None)'),
    (P_, 'let stand_in = !self.entity_map.contains_key(&p.base.id);\n        if stand_in {\n            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));\n        }\n        let (arm_swinging', 'let stand_in = false;\n        if stand_in {\n            self.entity_map.insert(p.base.id, Entity::Player(Box::new(p.clone())));\n        }\n        let (arm_swinging'),
]
