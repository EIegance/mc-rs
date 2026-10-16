"""Mutants of the integrated server slice 6 (single player on the integrated server by default): the server thread's crash flag and how the
client reads it (`MemoryPipe::crashed`, `Connection::fill`, `Failure::from_closed`), the migrated unit tests of the mining machine
(`Interaction`) and the rules the migrated server tests hold (`player_drop_item`).
Tests: the mc-server lib tests (`integrated::tests`), mc-server/singleplayer_migrated, the client's net_client tests (incl. interaction)."""
MUTS = [
    ('crates/mc-server/src/integrated.rs', '        self.0.crashed.store(true, Ordering::SeqCst);\n        self.fail(message);', '        self.0.crashed.store(false, Ordering::SeqCst);\n        self.fail(message);'),
    ('crates/mc-server/src/integrated.rs', '        self.0.crashed.load(Ordering::SeqCst)', '        !self.0.crashed.load(Ordering::SeqCst)'),
    ('crates/mc-server/src/integrated.rs', '                self.link.pipe.fail_crash(message.clone());', '                self.link.pipe.fail(message.clone());'),
    ('crates/mc-server/src/integrated.rs', '                        pipe.fail_crash(message.clone());\n                        Err(message)', '                        pipe.fail(message.clone());\n                        Err(message)'),
    ('crates/client/src/net_client/conn.rs', '                        Some(message) if pipe.crashed() => format!("{SERVER_CRASH}{message}"),', '                        Some(message) if !pipe.crashed() => format!("{SERVER_CRASH}{message}"),'),
    ('crates/client/src/net_client/mod.rs', '            if message.contains("not ported") {', '            if !message.contains("not ported") {'),
    ('crates/client/src/net_client/mod.rs', '                Failure::Crashed(message.to_string())', '                Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![message.to_string()]) }'),
    ('crates/client/src/net_client/mod.rs', '        if let Some(message) = reason.strip_prefix(conn::SERVER_CRASH) {', '        if let Some(message) = reason.strip_prefix(conn::SERVER_ERROR) {'),
    ('crates/client/src/net_client/interaction.rs', '        (self.progress * 10.0f32) as i32 - 1', '        (self.progress * 10.0f32) as i32'),
    ('crates/client/src/net_client/interaction.rs', '                self.finish(world, b, creative, x, y, z);\n                self.progress = 0.0;\n                self.cooldown = 5;', '                self.finish(world, b, creative, x, y, z);\n                self.progress = 0.0;\n                self.cooldown = 4;'),
    ('crates/client/src/net_client/interaction.rs', '            self.progress += world.player_mining_speed(b, x, y, z);', '            self.progress += world.player_mining_speed(b, x, y, z) * 1.1;'),
    ('crates/mc-core/src/world/mining.rs', '        it.pickup_delay = 40;\n        let pi = std::f32::consts::PI;\n        let (yaw, pitch) = (p.base.yaw, p.living.pitch);\n        let f = 0.3f32;', '        it.pickup_delay = 39;\n        let pi = std::f32::consts::PI;\n        let (yaw, pitch) = (p.base.yaw, p.living.pitch);\n        let f = 0.3f32;'),
    ('crates/mc-core/src/world/mining.rs', '        let (yaw, pitch) = (p.base.yaw, p.living.pitch);\n        let f = 0.3f32;', '        let (yaw, pitch) = (p.base.yaw, p.living.pitch);\n        let f = 0.31f32;'),
    ('crates/mc-core/src/world/mining.rs', '        it.base.velocity_y += ((r.next_float() - r.next_float()) * 0.1f32) as f64;', '        it.base.velocity_y += ((r.next_float() + r.next_float()) * 0.1f32) as f64;'),
    ('crates/mc-core/src/world/mining.rs', '        let y = p.base.y - p.base.eye_height as f64 - 0.3f32 as f64 + 1.62f32 as f64;', '        let y = p.base.y - p.base.eye_height as f64 + 0.3f32 as f64 + 1.62f32 as f64;'),
]
