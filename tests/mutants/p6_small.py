"""P6-small: the pan law and the stereo rule of the mixer, a client's fire flag for projectiles and primed TNT, the client's primed-TNT tick, the Ctrl sprint while flying."""
MUTS = [
    ('crates/client/src/sound_mixer.rs', '    (a.cos(), a.sin())\n}', '    (a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2)\n}'),
    ('crates/client/src/sound_mixer.rs', 'if v.data.channels >= 2 {', 'if v.data.channels >= 3 {'),
    ('crates/mc-core/src/world/projectiles.rs', 'if self.remote_mob_move {\n            // `Entity.baseTick` on a multiplayer client', 'if !self.remote_mob_move {\n            // `Entity.baseTick` on a multiplayer client'),
    ('crates/mc-core/src/world/projectiles.rs', 'if !self.remote_mob_move {\n            // (`!isMultiplayer`: a client\'s flag', 'if self.remote_mob_move {\n            // (`!isMultiplayer`: a client\'s flag'),
    ('crates/client/src/net_client/entities.rs', 'r.entity.base_mut().fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 != 0;', 'r.entity.base_mut().fire_flag = byte(&r.data, 0).unwrap_or(0) & 1 == 0;'),
    ('crates/client/src/net_client/entities.rs', 't.fuse = 80;\n            let a = (self.scratch', 't.fuse = 79;\n            let a = (self.scratch'),
    ('crates/client/src/net_client/entities.rs', '(Entity::PrimedTnt(t), _) => {\n                t.base.fire_flag', '(Entity::PrimedTnt(t), _) if false => {\n                t.base.fire_flag'),
    ('crates/client/src/net_client/entities.rs', 'Entity::PrimedTnt(t) => t.base.removed,', 'Entity::PrimedTnt(t) => false && t.base.removed,'),
    ('crates/mc-core/src/world/client_ticks.rs', 't.base.velocity_y -= 0.04f32 as f64;\n        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);\n        let (_damage, fizz)', 't.base.velocity_y -= 0.05f32 as f64;\n        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);\n        let (_damage, fizz)'),
    ('crates/mc-core/src/world/client_ticks.rs', 'if fuse <= 0 {\n            t.base.removed = true;\n        } else {\n            out.push(part("smoke"', 'if fuse < 0 {\n            t.base.removed = true;\n        } else {\n            out.push(part("smoke"'),
    ('crates/mc-core/src/world/client_ticks.rs', '(t.base.x, t.base.y + 0.5, t.base.z), (0.0, 0.0, 0.0)));', '(t.base.x, t.base.y + 0.6, t.base.z), (0.0, 0.0, 0.0)));'),
    ('crates/mc-core/src/world/client_ticks.rs', 't.base.velocity_x *= 0.98f32 as f64;\n        t.base.velocity_y *= 0.98f32 as f64;\n        t.base.velocity_z *= 0.98f32 as f64;\n        if t.base.on_ground {', 't.base.velocity_x *= 0.98f32 as f64;\n        t.base.velocity_y *= 0.99f32 as f64;\n        t.base.velocity_z *= 0.98f32 as f64;\n        if t.base.on_ground {'),
    ('crates/mc-core/src/world/walk.rs', '&& (p.base.on_ground || p.abilities.flying)', '&& p.base.on_ground'),
    ('crates/mc-core/src/world/walk.rs', '&& (p.base.on_ground || p.abilities.flying)', '&& (p.base.on_ground || p.abilities.allow_flying)'),
]
