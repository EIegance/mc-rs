"""Second retry of the D224 mutants whose build hit a thin-LTO ICE on the VM."""
MUTS = [
    ('crates/mc-core/src/world/mobs.rs', '            if !a.player && a.living {\n                // Entity.onKill of a mob attacker: ZombieEntity.onKill', '            if !a.player || a.living {\n                // Entity.onKill of a mob attacker: ZombieEntity.onKill'),
    ('crates/mc-core/src/world/projectiles.rs', '                    if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks < 5) {', '                    if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks <= 5) {'),
    ('crates/mc-core/src/world/projectiles.rs', '            return Attacker { id: a.base.id, x: a.base.x, y: a.base.y, z: a.base.z, player: false, living: false };', '            return Attacker { id: a.base.id, x: a.base.x, y: a.base.y, z: a.base.z, player: true, living: false };'),
]
