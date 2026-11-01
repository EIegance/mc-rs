# chunk-insert-off-frame (horizon-deep-dive row 9)

No setting: the world a fill leaves is the same, only the thread that builds the columns and the frame the work lands in change.

## What it does
- `Connection::next_item`: a chunk packet (51, 56) is cut out of the receive buffer by its header (`mc_net::packets::chunk_packet_len`), not inflated; the body goes to
  the decoder thread (`net_client/chunk_decode.rs`, one thread, started by the first packet). The worker inflates, splits a bulk packet and builds the `Chunk` of
  every column (`Chunk::empty` + `adopt_bounds` + `update_chunk`: the code the main thread ran).
- `Remote` keeps a FIFO of what was read (`queue`): packets in arrival order, a chunk packet at its place. `tick` and the new per-frame `pump_chunks` (called after the
  ticks of a frame) apply from the head. The pump takes only chunk packets (anything else at the head waits for the tick), so the order of all packets is the old one:
  a block change after a chunk lands after it, an unload after a load, a respawn packet switches the world before the chunks behind it.
- Insertion (`chunks::insert_column`): the finished chunk goes into the world when the world has no such column and still is the world it was built for (`Env`: sky
  light, bounds); else (rewrite of a loaded column, a respawn in between, a short column) the old `apply_column` runs on the packet's data. Same state either way (tests).
- Frame budget: 1 ms of insertion per frame (8 ms while the first-download screen is up), at least one column per frame; a bulk packet goes in column by column.
  Backlog: the read stops at 256 columns waiting (unread bytes stay in the buffer / socket).
- A packet the worker has not started after 20 ms is decoded by the main thread (no stall if the worker is starved); a worker panic becomes a protocol error.
- Also on the way: the receive buffer has a read position (a `drain(..n)` of the front moved megabytes per packet: the 200+ ms hitches of RD 24/32), and the keep-alive
  walk (`take_keepalives`, every tick) passes chunk packets by their header instead of inflating every unread one.

## Measured (PC, release profile, 2 interleaved rounds, background windows, other agents' benches ran on the same PC)
See the report; tool `tools/scripts/chunk_insert_bench.py` (frame log spans `net_parse_chunk`, `net_apply_chunk`, `chunk_pump`, `chunk_build`, `chunk_light`, `chunk_notify`).

## Decisions
- Dedicated server view distance is capped at 15 by the server, so "ded" RD 16/24/32 are one case (961 columns).
- Strict FIFO (non-chunk packets behind a chunk packet wait for it) rather than letting entity packets overtake: simplest to keep the old semantics.
- Non-blocking policy in the game (`Policy::GAME`); the tests use `Policy::SYNC` (the main thread waits / steals) so they are deterministic.
- Not done: `client_light::on_chunk_loaded` and `notify_chunk_arrived` stay on the main thread (they read the neighbours in the world); they are most of what is left.
