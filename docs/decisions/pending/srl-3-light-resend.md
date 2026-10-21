## D-pending: SRL-3 light-dirty marks and the resend of corrected light (`server-relight`)

What: `World.relight_ext.marks` (per chunk: section mask u16 + world time of the last write), set on every real light change while
`server_relight` is on: `set_light` (value differs; a created section marks all existing sections), `update_height_map`'s column
rewrite (sections from h-16 to max(h, old)), `set_block_in_chunk` creating a section, the corrector's direct nibble writes. Not set
at generation / load (nobody has the chunk then). `mc-server/chunk_map.rs::resend_light` runs at the end of `chunk_map_tick_impl`
after vanilla's holder flush: holders in creation order from a round-robin cursor, send a non-full Packet51 (perf-layer deferred
path too) of the marked sections that exist when `now - written >= 10` and the holder's last light resend is >= 20 ticks old; at most
8 sends per tick and dimension; a holder whose players all still wait for the chunk just has its marks cleared; the marks are also
cleared by a 64-change Packet51 (its sections) and by a full chunk sent to the holder's only non-waiting player. Marks die with the
chunk (`unload_chunk_now`). Off: one `server_relight` bool per hook, no marks, no pass, no extra packet.

Glue added: `Server::set_server_relight(true)` queues the already loaded chunks (the spawn area generated before the host sets the
flag, chunks read from disk) via `World::server_relight_queue_loaded` - without it the corrector never saw them.

Why / alternatives: spec section 4. A per-chunk mask in `World` instead of a field on `Chunk` (no constructor churn); marks only on a
real value change (a write of the same value would resend whole chunks after every re-seed).

Evidence (aws, release): `tests/srl3_light_resend.rs` - budget/timing (40 marked chunks: none before +10, all by +18, <= 8 a tick, 20
tick spacing, a pending chunk gets no partial packet), `lightorigin_client_light` (worldlightorigin flight replayed; packets decoded
by the packet classes' own `read` = the original's Packet51/56 rules and applied with `WorldChunk.update`; off: byte-identical to the
golden for 320 ticks, 106609 received cells differ from the server's; on: 1086 resends, max 8/tick, min gap 20, 0 wrong stored cells
and 0 wrong received cells in 320 settled chunks); mc-core `light_writes_mark_their_sections_only_with_the_option`.

Open: chunks keep being rewritten by vanilla's own random block ticks (leaf decay) -> a resend 10+ ticks later, <= 1 per 20 ticks per
chunk. After 600 hover ticks one stored cell stays 1 low (sky 8 vs 9 at (443,79,244), a vanilla `updateLight` leftover after a leaf
decay that no T-hook queues): SRL-2 territory (re-queue the chunk when a vanilla update leaves it wrong), not SRL-3.
