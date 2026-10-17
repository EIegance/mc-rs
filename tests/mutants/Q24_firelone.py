NM = "crates/mc-core/src/world/nether_mobs.rs"
MI = "crates/mc-core/src/world/mining.rs"
HZ = "crates/mc-core/src/world/hazards.rs"
MUTS = [
    (MI, "PlayerDamage::Arrow { living: false, .. } | PlayerDamage::Fireball { own: 1..=2, .. })", "PlayerDamage::Arrow { living: false, .. })"),
    (MI, "PlayerDamage::Fireball { own: 0, .. } => \"fireball\",", "PlayerDamage::Fireball { own: 1, .. } => \"fireball\","),
    (MI, "PlayerDamage::Fireball { .. } => \"onFire\",", "PlayerDamage::Fireball { .. } => \"fireball\","),
    (HZ, "(PlayerDamage::Fireball { own: 1, .. }, _) => (\"Fireball\", false, false),", "(PlayerDamage::Fireball { own: 1, .. }, _) => (\"Fireball\", true, false),"),
    (HZ, "(PlayerDamage::Fireball { own: 2, .. }, _) => (\"Small Fireball\", false, false),", "(PlayerDamage::Fireball { own: 2, .. }, _) => (\"Fireball\", false, false),"),
    (NM, "let own = if shot { 0 } else if f.small { 2 } else { 1 };", "let own = if shot { 0 } else if f.small { 1 } else { 2 };"),
    (NM, "let own = if shot { 0 } else if f.small { 2 } else { 1 };", "let own = if !shot { 0 } else if f.small { 2 } else { 1 };"),
    (NM, "other.base.damaged = true;\n                    true", "other.base.damaged = false;\n                    true"),
    (NM, "other.base.damaged = true;\n                    true", "other.base.damaged = true;\n                    false"),
    (NM, "} else if other.small || other.wither || other.base.invulnerable {", "} else if other.wither || other.base.invulnerable {"),
    (NM, "None => Attacker { id: f.base.id, x: f.base.x, y: f.base.y, z: f.base.z, player: false, living: false },", "None => Attacker { id: f.base.id, x: f.base.x + 1.0, y: f.base.y, z: f.base.z, player: false, living: false },"),
    (NM, "None => Attacker { id: f.base.id, x: f.base.x, y: f.base.y, z: f.base.z, player: false, living: false },", "None => Attacker { id: f.base.id, x: f.base.x, y: f.base.y, z: f.base.z, player: true, living: false },"),
]
