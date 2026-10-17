M = 'crates/client/src/net_client/mod.rs'
G = 'crates/client/src/game/remote.rs'
W = 'crates/mc-core/src/world.rs'
D = 'crates/mc-server/src/dimension.rs'
R = 'crates/mc-server/src/respawn.rs'
MUTS = [
    # the read stops at a respawn packet that changes the dimension: the chunks after it go to the new world
    (M, '            if self.phase == Phase::Closed || self.world_switch {', '            if self.phase == Phase::Closed {'),
    (M, '                if p.dimension != self.dimension {\n                    // handlePlayerRespawn', '                if p.dimension == self.dimension {\n                    // handlePlayerRespawn'),
    (M, '                    self.world_switch = true;\n', '                    self.world_switch = false;\n'),
    (M, '        std::mem::take(&mut self.world_switch)', '        self.world_switch'),
    (M, '                    self.entities.map.clear();\n', ''),
    (M, '                    self.dimension = info.dimension;\n', '                    self.dimension = 0;\n'),
    # game event 4: the credits
    (M, '                    4 => ev.push(Event::Credits),\n', ''),
    (G, '            Event::Credits => r.credits = true,', '            Event::Credits => {}'),
    (G, '        while r.net.take_world_switch() {', '        while false && r.net.take_world_switch() {'),
    # the EmptyChunk of a client world
    (W, '            None if self.empty_for_missing => &self.empty_chunk,', '            None if false => &self.empty_chunk,'),
    (W, '        if self.empty_for_missing && !self.chunks.contains_key(&(cx, cz)) {\n            // (the `EmptyChunk` ignores', '        if false && !self.chunks.contains_key(&(cx, cz)) {\n            // (the `EmptyChunk` ignores'),
    (W, '            self.empty_chunk = Chunk::empty(0, 0);\n            return &mut self.empty_chunk;', '            return &mut self.empty_chunk;'),
    # the server side of the loop
    (D, '        self.players[idx].leaving_the_end = true;\n', '        self.players[idx].leaving_the_end = false;\n'),
    (D, '        self.send(idx, tick, &mc_net::packets_gen::GameEvent { event: 4, data: 0 });\n', ''),
    (D, 'PlayerRespawn { dimension: to, difficulty', 'PlayerRespawn { dimension: 0, difficulty'),
    (D, '        self.chunk_map_add_player(world, new_eid, x, z);\n        self.players[idx].tracked_x = x;', '        self.players[idx].tracked_x = x;'),
    (R, '        sp.leaving_the_end = false;\n', ''),
    (R, 'PlayerRespawn { dimension: 0, difficulty', 'PlayerRespawn { dimension: 1, difficulty'),
]
