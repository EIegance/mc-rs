NM = "crates/mc-core/src/world/nether_mobs.rs"
MI = "crates/mc-core/src/world/mining.rs"
WI = "crates/mc-core/src/world/wither.rs"
PO = "crates/mc-core/src/world/potions.rs"
PR = "crates/mc-core/src/world/projectiles.rs"
MUTS = [
    # a shooterless wither skull: MAGIC 5, by kind
    (WI, "self.magic_deal_damage(hid, 5.0f32);", "self.magic_deal_damage(hid, 4.0f32);"),
    (WI, "let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Magic, amount);", "let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Wither, amount);"),
    (WI, "let hit = self.pathmob_take_damage_src(&mut m, None, amount, true);", "let hit = self.pathmob_take_damage_src(&mut m, None, amount, false);"),
    (WI, "Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, true, false, Some(&mut b.roosting), None);", "Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount - 1.0, true, false, Some(&mut b.roosting), None);"),
    # a skull whose shooter is gone: the ghost
    (WI, "let attacker = match self.entity_or_ghost(sid) {", "let attacker = match self.entity_map.get(&sid) {"),
    # a ghast's fireball a player deflected, hitting a player / a mob / a bat / a boat / a minecart
    (MI, "| PlayerDamage::Arrow { player: true, .. } | PlayerDamage::Fireball { player: true, .. } |", "| PlayerDamage::Arrow { player: true, .. } |"),
    (NM, "PlayerDamage::Fireball { shooter: attacker.id, x: attacker.x, z: attacker.z, own, player: attacker.player }", "PlayerDamage::Fireball { shooter: attacker.id, x: attacker.x, z: attacker.z, own, player: false }"),
    (NM, "None => self.boat_take_damage(&mut b, amount, None),", "None => self.boat_take_damage(&mut b, amount / 10.0f32, None),"),
    (NM, "None => self.minecart_take_damage_src(&mut m, amount, None, super::vehicles::CartHit { fire: true, explosive: false }),", "None => self.minecart_take_damage_src(&mut m, amount / 10.0f32, None, super::vehicles::CartHit { fire: true, explosive: false }),"),
    (NM, "let hit = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), Some(attacker));", "let hit = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, true, false, Some(&mut b.roosting), Some(attacker));"),
    # a fireball hit by an arrow / a snowball
    (PR, "if at.living {\n                    let look = self.attacker_look_vector(at.id);", "if !at.living {\n                    let look = self.attacker_look_vector(at.id);"),
    (PR, "                result = match attacker {\n                    Some(a) => {\n                        let look = self.attacker_look_vector(a.id);", "                result = match None::<Attacker> {\n                    Some(a) => {\n                        let look = self.attacker_look_vector(a.id);"),
    (NM, "        f.base.damaged = true;\n        true\n    }\n\n    /// The network id", "        f.base.damaged = false;\n        true\n    }\n\n    /// The network id"),
    # a potion whose thrower is gone / that hits a bat
    (PO, "Some(Entity::PathMob(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true },\n            Some(Entity::Bat(sm))", "Some(Entity::PathMob(sm)) => Attacker { id: tid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: true, living: true },\n            Some(Entity::Bat(sm))"),
    (PO, "Entity::Bat(b) => b.living.is_undead(),", "Entity::Bat(b) => !b.living.is_undead(),"),
    (PO, "Entity::Bat(b) => Self::living_heal(&mut b.living, n as f32),", "Entity::Bat(b) => Self::living_heal(&mut b.living, n as f32 + 1.0),"),
    (PO, "Entity::Bat(b) => self.mob_add_effect(&mut b.living, inst),", "Entity::Bat(_) => {}"),
]
