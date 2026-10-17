"""Subset of B2_nether_mobs.py: 22 mutants (B2 re-run against the stronger tests)."""
MUTS = [
    # crates/mc-core/src/world/nether_mobs.rs:114 (orig #7)
    ('crates/mc-core/src/world/nether_mobs.rs', '        if l.in_water {\n            Self::update_velocity(e, sideways, forwards, 0.02f32);', '        if l.in_water {\n            // (mutant: deleted)'),
    # crates/mc-core/src/world/nether_mobs.rs:123 (orig #8)
    ('crates/mc-core/src/world/nether_mobs.rs', '            e.velocity_y *= 0.5;', '            e.velocity_y *= 0.6;'),
    # crates/mc-core/src/world/nether_mobs.rs:138 (orig #9)
    ('crates/mc-core/src/world/nether_mobs.rs', '        let mut s = sqrt_d(dx * dx + dz * dz) * 4.0f32;', '        let mut s = sqrt_d(dx * dx + dz * dz) * 4.1f32;'),
    # crates/mc-core/src/world/nether_mobs.rs:176 (orig #12)
    ('crates/mc-core/src/world/nether_mobs.rs', '        if d2 < 1.0 || d2 > 3600.0 {', '        if d2 <= 1.0 || d2 > 3600.0 {'),
    # crates/mc-core/src/world/nether_mobs.rs:249 (orig #18)
    ('crates/mc-core/src/world/nether_mobs.rs', '            if g.charge_ticks > 0 {', '            if g.charge_ticks >= 0 {'),
    # crates/mc-core/src/world/nether_mobs.rs:343 (orig #24)
    ('crates/mc-core/src/world/nether_mobs.rs', '                let pitch = 1.0f32 + (f.random.next_float() - f.random.next_float()) * 0.4f32;', '                let pitch = 1.1f32 + (f.random.next_float() - f.random.next_float()) * 0.4f32;'),
    # crates/mc-core/src/world/nether_mobs.rs:352 (orig #25)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    f.random.next_float();\n                    f.random.next_float();\n                    f.random.next_float();', '                    f.random.next_float();\n                    // (mutant: deleted)\n                    f.random.next_float();'),
    # crates/mc-core/src/world/nether_mobs.rs:364 (orig #26)
    ('crates/mc-core/src/world/nether_mobs.rs', '            f.in_water = true;', '            f.in_water = false;'),
    # crates/mc-core/src/world/nether_mobs.rs:373 (orig #27)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    f.base.on_fire_timer = 0;', '                    f.base.on_fire_timer = 1;'),
    # crates/mc-core/src/world/nether_mobs.rs:388 (orig #28)
    ('crates/mc-core/src/world/nether_mobs.rs', '            s.min_z + 0.1f32 as f64,', '            s.min_z + 0.2f32 as f64,'),
    # crates/mc-core/src/world/nether_mobs.rs:398 (orig #29)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    f.base.on_fire_timer = 300;', '                    f.base.on_fire_timer = 301;'),
    # crates/mc-core/src/world/nether_mobs.rs:433 (orig #32)
    ('crates/mc-core/src/world/nether_mobs.rs', '            f.base.velocity_x *= (f.random.next_float() * 0.2f32) as f64;', '            // (mutant: deleted)'),
    # crates/mc-core/src/world/nether_mobs.rs:447 (orig #33)
    ('crates/mc-core/src/world/nether_mobs.rs', '        let area = f.base.shape.expanded(f.base.velocity_x, f.base.velocity_y, f.base.velocity_z).grown(1.0, 1.0, 1.0);', '        let area = f.base.shape.expanded(f.base.velocity_x, f.base.velocity_y, f.base.velocity_z).grown(1.1, 1.0, 1.0);'),
    # crates/mc-core/src/world/nether_mobs.rs:474 (orig #34)
    ('crates/mc-core/src/world/nether_mobs.rs', '                let d = ((p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();', '                let d = ((p.0 - from.0) * (p.0 - from.0) - (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2)).sqrt();'),
    # crates/mc-core/src/world/nether_mobs.rs:493 (orig #36)
    ('crates/mc-core/src/world/nether_mobs.rs', '        while f.pitch - f.last_pitch >= 180.0f32 {', '        while f.pitch - f.last_pitch > 180.0f32 {'),
    # crates/mc-core/src/world/nether_mobs.rs:530 (orig #39)
    ('crates/mc-core/src/world/nether_mobs.rs', '            self.explode_full(None, f.base.x, f.base.y, f.base.z, f.explosion_power as f32, griefing, true);', '            self.explode_full(None, f.base.x, f.base.y, f.base.z, f.explosion_power as f32, griefing, false);'),
    # crates/mc-core/src/world/nether_mobs.rs:549 (orig #40)
    ('crates/mc-core/src/world/nether_mobs.rs', '                2 => z -= 1,', '                3 => z -= 1,'),
    # crates/mc-core/src/world/nether_mobs.rs:612 (orig #42)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    Some(p) => Attacker { id: sid, x: p.0, y: p.1, z: p.2, player: self.player_names.contains_key(&sid), living: true },', '                    Some(p) => Attacker { id: sid, x: p.0, y: p.1, z: p.2, player: self.player_names.contains_key(&sid), living: false },'),
    # crates/mc-core/src/world/nether_mobs.rs:698 (orig #45)
    ('crates/mc-core/src/world/nether_mobs.rs', '                        let hit = self.boat_take_damage(&mut b, amount, Some(&mut sp));\n                        self.entity_map.insert(sid, Entity::Player(Box::new(sp)));', '                        let hit = self.boat_take_damage(&mut b, amount, Some(&mut sp));\n                        // (mutant: deleted)'),
    # crates/mc-core/src/world/nether_mobs.rs:760 (orig #46)
    ('crates/mc-core/src/world/nether_mobs.rs', '        // (WitherSkullEntity.takeDamage: false)\n        if f.small || f.wither || f.base.invulnerable {', '        // (WitherSkullEntity.takeDamage: false)\n        if f.small && f.wither || f.base.invulnerable {'),
    # crates/mc-core/src/world/nether_mobs.rs:792 (orig #48)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    b.velocity_x += (-sin(a) * knockback as f32 * 0.5f32) as f64;', '                    // (mutant: deleted)'),
    # crates/mc-core/src/world/nether_mobs.rs:798 (orig #49)
    ('crates/mc-core/src/world/nether_mobs.rs', '                    Self::player_set_sprinting(p, false);', '                    // (mutant: deleted)'),
]
