"""P27 mutants (hand-written): the client's block-change light path (chunks.rs set_block / set_block_in_chunk, the border-light
restart on chunk packets) and the client's tickChunks (tick.rs client_tick_chunks). Single-line `old` strings, each once in its file."""
C = 'crates/client/src/net_client/chunks.rs'
T = 'crates/mc-core/src/world/tick.rs'
R = 'crates/client/src/game/remote.rs'
MUTS = [
    # set_block_in_chunk
    (C, '    if y >= chunk.precipitation_height[col] - 1 {', '    if y > chunk.precipitation_height[col] - 1 {'),
    (C, '    if chunk.get_block(lx, y, lz) == id && chunk.get_metadata(lx, y, lz) == meta {', '    if chunk.get_block(lx, y, lz) == id || chunk.get_metadata(lx, y, lz) == meta {'),
    (C, '        if id == 0 {', '        if id != 0 {'),
    (C, '        created = y >= old_height;', '        created = false;'),
    (C, '    s.set_metadata(lx, y & 15, lz, meta & 15);', '    // (mutant: deleted)'),
    (C, '        chunk.populate_height_map(has_sky);', '        // (mutant: deleted)'),
    (C, '        if block::opacity(id & 4095) > 0 {', '        if block::opacity(id & 4095) == 0 {'),
    (C, '            if y >= old_height {', '            if y > old_height {'),
    (C, '                world.update_height_map(cx, cz, lx, y + 1, lz);', '                world.update_height_map(cx, cz, lx, y, lz);'),
    (C, '        } else if y == old_height - 1 {', '        } else if y == old_height {'),
    (C, '            world.update_height_map(cx, cz, lx, y, lz);', '            // (mutant: deleted)'),
    (C, '    if changed && world.track_dirty {', '    if world.track_dirty {'),
    # chunk packets: resetBorderLightChecks
    (C, '    if !p.full || dimension != 0 {', '    if !p.full && dimension != 0 {'),
    (C, '        if dimension != 0 {', '        if dimension == 0 {'),
    # ClientWorld.tickChunks
    (T, '        if self.last_ticking_chunks.len() == now.len() {', '        if self.last_ticking_chunks.len() != now.len() {'),
    (T, '            if done >= 10 {', '            if done >= 5 {'),
    (T, '            if self.chunks.contains_key(&(pos.x, pos.z)) {', '            if true {'),
    (T, '        self.last_ticking_chunks.retain(|k| now.contains(k));', '        self.last_ticking_chunks.retain(|k| !now.contains(k));'),
    (T, '        if !players.is_empty() {', '        if players.is_empty() {'),
    (T, '            let (px, py, pz) = players[i];', '            let (px, py, pz) = players[0];'),
    (T, '                self.check_border_light(pos.x, pos.z);', '                // (mutant: deleted)'),
    # the client's tick
    (R, '        world.client_tick_chunks(&players);', '        // (mutant: deleted)'),
]
