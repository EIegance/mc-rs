"""VK-L mutants (hand-picked from tools/scripts/mutgen.py's output: the relight queues, the overlay's chunk / block / unload paths and dirty marks, the
view reads, the option). Not here: `Game::light_color` / `raw_brightness` and the rain splash reads (a `Game` needs a window; the screens cover
them), the mesh-ahead window check (its test needs the client jar)."""
R = 'crates/mc-core/src/relight.rs'
C = 'crates/client/src/client_light.rs'
B = 'crates/client/src/block_renderer.rs'
K = 'crates/client/src/net_client/chunks.rs'
G = 'crates/client/src/gfx_options.rs'
L = 'crates/launcher/src/game.rs'
MUTS = [
    # --- the rule
    (R, '    if v >= 15 && block::light(id) > 0 {\n        v = 1;', '    if v >= 15 {\n        v = 1;'),
    (R, '            if y >= height {\n                15', '            if y > height {\n                15'),
    (R, '    if v >= 15 || src >= 14 {\n        return src;', '    if src >= 14 {\n        return src;'),
    # --- seeding a changed cell
    (R, '        if new < old {\n            // (the floor', '        if new <= old {\n            // (the floor'),
    (R, '            g.set_light(kind, x, y, z, src);\n            q.dec.push_back((x, y, z, old));', '            g.set_light(kind, x, y, z, 0);\n            q.dec.push_back((x, y, z, old));'),
    (R, '            g.set_light(kind, x, y, z, src);\n            q.dec.push_back((x, y, z, old));\n            if src > 1 {', '            g.set_light(kind, x, y, z, src);\n            q.dec.push_back((x, y, z, old));\n            if src > 99 {'),
    (R, '            for yy in old_height..new_height {\n                let old', '            for yy in old_height + 1..new_height {\n                let old'),
    (R, '                if g.light(Kind::Sky, x, yy, z) < 15 {', '                if g.light(Kind::Sky, x, yy, z) < 14 {'),
    (R, '        if !in_range {\n            self.seed_cell(g, Kind::Sky, x, y, z);', '        if in_range {\n            self.seed_cell(g, Kind::Sky, x, y, z);'),
    # --- a chunk arriving
    (R, '                    top = top.max(g.height(x, z) + 1);', '                    top = top.max(g.height(x, z));'),
    (R, '                        let mut edge = y == h;\n                        if !edge {\n                            for (dx, _, dz) in [DIRS[0], DIRS[1], DIRS[4], DIRS[5]] {\n                                let (nx, nz) = (x + dx, z + dz);', '                        let mut edge = false;\n                        if !edge {\n                            for (dx, _, dz) in [DIRS[0], DIRS[1], DIRS[4], DIRS[5]] {\n                                let (nx, nz) = (x + dx, z + dz);'),
    (R, '        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {\n            let (ncx, nz0)', '        for (dx, dz) in [(-1, 0), (1, 0), (0, -1)] {\n            let (ncx, nz0)'),
    (R, '                        if g.light(kind, x, y, z) > 1 {\n                            self.q[kind as usize].inc.push_back', '                        if g.light(kind, x, y, z) > 14 {\n                            self.q[kind as usize].inc.push_back'),
    (R, '                    (1, 0) => (x0 + 16, z0 + t),', '                    (1, 0) => (x0 + 15, z0 + t),'),
    # --- the queues
    (R, '                if ln <= lvl - opacity_of(id) {', '                if ln < lvl - opacity_of(id) {'),
    (R, '                } else if ln > 1 {\n                    // it stands', '                } else if ln > 2 {\n                    // it stands'),
    (R, '                    if ln > src {\n                        q.dec.push_back', '                    if ln > src + 20 {\n                        q.dec.push_back'),
    (R, '            if l <= 1 {\n                continue;', '            if l <= 2 {\n                continue;'),
    (R, '                let c = l - opacity_of(id);\n                if c > g.light', '                let c = l - 1;\n                if c > g.light'),
    # --- the overlay
    (C, '        (1, 0) => (15, t),', '        (1, 0) => (14, t),'.replace('        (1', '                    (1')),
    (C, '            self.withdraw(cx, cz, &mut r);\n            self.chunks.remove(&(cx, cz));\n            let mut g', '            self.chunks.remove(&(cx, cz));\n            let mut g'),
    (C, '        lc.heights[col] = column_height(c, x & 15, z & 15);', '        lc.heights[col] = lc.heights[col];'),
    (C, '            return (y + 1) as u16;', '            return y as u16;'),
    (C, '                        if (s * 16 + y) as u16 >= h {', '                        if (s * 16 + y) as u16 > h {'),
    (C, '            return 256;\n        }\n        self.map.chunks.get(&(x >> 4, z >> 4)).map_or(256', '            return 0;\n        }\n        self.map.chunks.get(&(x >> 4, z >> 4)).map_or(256'),
    (C, '    *b = if i & 1 == 0 { *b & 0xF0 | v } else { *b & 0x0F | v << 4 };', '    *b = if i & 1 == 0 { *b & 0x0F | v } else { *b & 0xF0 | v << 4 };'),
    (C, '            let edge = |l: i32| if l == 0 { -1 } else if l == 15 { 1 } else { 0 };', '            let edge = |l: i32| if l == 0 { 1 } else if l == 15 { -1 } else { 0 };'),
    (C, '        touched.retain(|t| (0..16).contains(&t.1));', '        touched.retain(|t| t.1 >= 0);'),
    (C, '        touched.extend((0..16).map(|s| (cx, s, cz)));', '        touched.extend((0..15).map(|s| (cx, s, cz)));'),
    (C, '                        if a.heights != b.heights || !(lo..=hi)', '                        if !(lo..=hi)'),
    (C, '    let mut keys: Vec<(i32, i32)> = chunks.keys().copied().filter(|k| !g.has_chunk(k.0, k.1)).collect();', '    let mut keys: Vec<(i32, i32)> = chunks.keys().copied().collect();'),
    (C, '    if g.has_sky != has_sky {\n        *g = LightMap::new(has_sky);\n    }\n    let mut keys', '    if false {\n        *g = LightMap::new(has_sky);\n    }\n    let mut keys'),
    # --- the view
    (B, '            return if sky && !self.has_sky { 0 } else { v };', '            return v;'),
    (B, '                return (if self.has_sky { sky } else { 0 }).max(blk);', '                return (if self.has_sky { sky } else { 0 }).min(blk);'),
    # --- the hooks
    (K, '        crate::client_light::on_chunk_unloaded(world, cx, cz);\n', ''),
    (K, '    if changed {\n        crate::client_light::on_block_changed(world, x, y, z);', '    if !changed {\n        crate::client_light::on_block_changed(world, x, y, z);'),
    (K, '    crate::client_light::on_chunk_loaded(world, cx, cz);\n    Ok(ChunkEvent::Loaded(cx, cz))', '    Ok(ChunkEvent::Loaded(cx, cz))'),
    # --- the option
    (G, '    LIVE[2].store(o.client_relight, Ordering::Relaxed);', '    LIVE[2].store(false, Ordering::Relaxed);'),
    (G, '            Some(b) => o.client_relight = b,', '            Some(b) => o.client_relight = !b,'),
    (L, '("client_relight", if self.client_relight { "on" } else { "off" }.to_string())', '("client_relight", if self.client_relight { "off" } else { "on" }.to_string())'),
]
