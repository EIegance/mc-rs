"""Retry of the D224 mutants whose build hit a compiler ICE on the VM."""
MUTS = [
    ('crates/mc-core/src/world/entities.rs', '            _ => 0.0f32,', '            _ => 0.1f32,'),
    ('crates/mc-core/src/world/mining.rs', '        !matches!(self, PlayerDamage::Arrow { living: false, .. })', '        !matches!(self, PlayerDamage::Arrow { living: true, .. })'),
    ('crates/mc-core/src/world/mobs.rs', '                    w.villager_set_attacker(e, l, a);', '                    // (mutant: deleted)'),
    ('crates/mc-core/src/world/mobs.rs', '            if !a.player && a.living {\n                // Entity.onKill of a mob attacker: ZombieEntity.onKill', '            if !a.player || a.living {\n                // Entity.onKill of a mob attacker: ZombieEntity.onKill'),
    ('crates/mc-core/src/world/projectiles.rs', '                Self::living_take_damage_from(self, &mut b.base, &mut b.living, 0.0, false, false, Some(&mut b.roosting), attacker);', '                Self::living_take_damage_from(self, &mut b.base, &mut b.living, 0.0, true, false, Some(&mut b.roosting), attacker);'),
    ('crates/mc-core/src/world/projectiles.rs', '                    if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks < 5) {', '                    if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks <= 5) {'),
    ('crates/mc-core/src/world/projectiles.rs', '                    let took = self.boat_take_damage(b, amount, Some(&mut sp));\n                    self.entity_map.insert(sid, Entity::Player(Box::new(sp)));', '                    let took = self.boat_take_damage(b, amount, Some(&mut sp));\n                    // (mutant: deleted)'),
    ('crates/mc-core/src/world/projectiles.rs', '            return Attacker { id: a.base.id, x: a.base.x, y: a.base.y, z: a.base.z, player: false, living: false };', '            return Attacker { id: a.base.id, x: a.base.x, y: a.base.y, z: a.base.z, player: true, living: false };'),
    ('crates/mc-core/src/world/reinforce.rs', '            target = m.mob.walk_target.filter(|&t| !nonliving(self, t));', '            // (mutant: deleted)'),
    ('crates/mc-core/src/world/projectiles.rs', '            return self.dragon_part_take_damage(did, part, source, amount);', '            return !self.dragon_part_take_damage(did, part, source, amount);'),
]
