"""S4 mutants: the server.properties keys (tests mc-server/oracle_s4keys, oracle_nonether, oracle_nonpc, s4_startup)."""
MUTS = [
    # allow-nether: only the overworld ticks; nobody goes through a portal
    ('crates/mc-server/src/lib.rs', '            if !exists || !self.net().nether_allowed {', '            if !exists {'),
    ('crates/mc-core/src/world/hazards.rs', '            if nether_allowed {\n                // (`vehicle == null', '            if true {\n                // (`vehicle == null'),
    ('crates/mc-server/src/dimension.rs', '        nether_allowed && p.base.in_portal', '        p.base.in_portal'),
    # spawn-npcs
    ('crates/mc-core/src/world/entities.rs', '        if !self.spawn_npcs {', '        if false {'),
    # texture-pack
    ('crates/mc-server/src/lib.rs', '        if !self.texture_pack.is_empty() {', '        if false {'),
    ('crates/mc-server/src/lib.rs', 'let data = format!("{}\\u{0}{}", self.texture_pack, 16).into_bytes();', 'let data = format!("{}\\u{0}{}", self.texture_pack, 32).into_bytes();'),
    # force-gamemode at login
    ('crates/mc-server/src/lib.rs', '                            if net.force_game_mode && root.compound.get("playerGameType").is_some() {', '                            if false {'),
    # the idle timeout: the int product, the kick
    ('crates/mc-server/src/lib.rs', 'self.idle_timeout.wrapping_mul(1000).wrapping_mul(60) as i64', '(self.idle_timeout as i64) * 60000'),
    ('crates/mc-server/src/lib.rs', 'if last > 0 && self.idle_timeout > 0 &&', 'if self.idle_timeout > 0 &&'),
    ('crates/mc-server/src/handler.rs', '                if self.players[idx].chat_visibility != 2 {\n                    self.touch(idx);', '                if false {\n                    self.touch(idx);'),
    # max-build-height
    ('crates/mc-server/src/interact.rs', '            if y >= self.world_height {', '            if y >= 256 {'),
    ('crates/mc-server/src/interact.rs', '        } else if y < self.world_height - 1 || face != 1 && y < self.world_height {', '        } else if y < self.world_height - 1 || face != 1 && y <= self.world_height {'),
    ('crates/mc-server/src/interact.rs', '&[&self.world_height.to_string()]', '&["256"]'),
    # hardcore of a new world
    ('crates/mc-server/src/host.rs', '                    hardcore: cfg.hardcore,', '                    hardcore: false,'),
    # the hardcore death ban reason
    ('crates/mc-server/src/singleplayer.rs', 'e.reason = "Death in Hardcore".into();', 'e.reason = "Death".into();'),
]
