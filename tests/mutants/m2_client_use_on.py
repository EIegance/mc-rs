"""Curated mutants of the M2 client use-on decision (the production lines of remote.rs: client_item_use_on, right_click_block)."""
R = 'crates/client/src/game/remote.rs'
MUTS = [
    (R, '        381 => world.chunk(x >> 4, z >> 4)', '        382 => world.chunk(x >> 4, z >> 4)'),
    (R, 'c.get_block(lx, y, lz) == 120 &&', 'c.get_block(lx, y, lz) == 121 &&'),
    (R, 'c.get_metadata(lx, y, lz) & 4 == 0', 'c.get_metadata(lx, y, lz) & 4 != 0'),
    (R, 'c.get_metadata(lx, y, lz) & 4 == 0', 'c.get_metadata(lx, y, lz) & 8 == 0'),
    (R, '        355 | 383 | 385 => true,', '        355 | 383 => true,'),
    (R, 'c.get_block(x & 15, y, z & 15) == 84 &&', 'c.get_block(x & 15, y, z & 15) == 85 &&'),
    (R, 'c.get_metadata(x & 15, y, z & 15) == 0)', 'c.get_metadata(x & 15, y, z & 15) == 1)'),
    (R, 'let took = block_uses || held.as_ref().is_some_and(|s| sent && (s.id < 256 ||', 'let took = block_uses || held.as_ref().is_some_and(|s| sent && (s.id < 0 ||'),
    (R, 'let took = block_uses || held.as_ref()', 'let took = held.as_ref()'),
    (R, 'let air = !took && held.is_some();', 'let air = !took;'),
    (R, '    if air {\n        inter.use_item(net, slot, held);', '    if !air {\n        inter.use_item(net, slot, held);'),
]
