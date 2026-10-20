"""Mutants of P8-5 (client): the fog distance. Run with `--testpar "-p client -k rd_state"` (the bench ones with `-k bench::`). Not covered by any test: the
`Game` plumbing in game.rs (`ctx.multiplayer` passed to `fog_far`, the reset of `served_radius` at a new connection)."""
MUTS = [
    ('crates/client/src/rd_state.rs', '    radius.max(seen)\n', '    seen\n'),
    ('crates/client/src/rd_state.rs', '    radius.max(seen)\n', '    radius\n'),
    ('crates/client/src/rd_state.rs', '    if !custom || !in_world || !on_server {', '    if !custom || !in_world {'),
    ('crates/client/src/rd_state.rs', '    if !custom || !in_world || !on_server {', '    if !custom || !on_server {'),
    ('crates/client/src/rd_state.rs', '    if !custom || !in_world || !on_server {', '    if custom || !in_world || !on_server {'),
    ('crates/client/src/rd_state.rs', '    blocks.min(served.max(MIN_SERVED) * 16)', '    blocks.min(served * 16)'),
    ('crates/client/src/rd_state.rs', '    blocks.min(served.max(MIN_SERVED) * 16)', '    blocks.max(served.max(MIN_SERVED) * 16)'),
    ('crates/client/src/rd_state.rs', 'pub const MIN_SERVED: i32 = 2;', 'pub const MIN_SERVED: i32 = 3;'),
    ('crates/client/src/bench.rs', '        if s.back && k > s.fly as f64 / 2.0 {', '        if s.back && k < s.fly as f64 / 2.0 {'),
    ('crates/client/src/bench.rs', '            k = s.fly as f64 - k;', '            k = s.fly as f64 + k;'),
    ('crates/client/src/bench.rs', '        back: get("back", 0.0) != 0.0,', '        back: get("back", 0.0) == 0.0,'),
]
