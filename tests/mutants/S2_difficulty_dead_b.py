"""S2 (second batch, the survivors of the first): the difficulty matrix and the dead-state soak (oracle_diffmatrix, oracle_natdiff, oracle_dead, oracle_deaths)."""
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
    (P_, 'if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 1.0 && difficulty >= 2 {', 'if p.living.health > 10.0 || difficulty >= 3 || p.living.health > 0.5 && difficulty >= 2 {'),
    (J_, 'let divergence = (14 - self.difficulty * 4) as f32;', 'let divergence = (14 - self.difficulty * 3) as f32;'),
    (J_, '(self.difficulty as f32 * 0.11f32) as f64', '(self.difficulty as f32 * 0.1f32) as f64'),
    (C_, '3 => 15,\n                            _ => 0,\n                        };\n                        if seconds > 0 {\n                            self.player_add_effect', '3 => 14,\n                            _ => 0,\n                        };\n                        if seconds > 0 {\n                            self.player_add_effect'),
    (F_, 'let mut c = (spread + 40 + self.difficulty * 7) / (age + 30);', 'let mut c = (spread + 40 + self.difficulty * 70) / (age + 30);'),
    (M_, 'd *= self.difficulty as f32 / 2.0f32;', 'd *= self.difficulty as f32 / 3.0f32;'),
]
