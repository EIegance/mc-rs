## D-pending: VK-L - where the dark patches come from, and the client relight for drawing (`client_relight`, off by default)

**Step 1 - origin (oracle `worldlightorigin`, `oracle_lightorigin`: 13238 packets in 320 ticks identical, analysis identical).** The probe stands at spawn
(seed 3, natural terrain) for 200 ticks, flies 240 blocks east and hovers; at 5 ticks it compares, for every loaded chunk within 6 of the player whose 8
neighbours are loaded (121 chunks, 7.9 M cells), the light the server STORES (what a save or a new chunk packet carries) and the light the client RECEIVED
(last chunk packets, original only) with a full relight of the same blocks (vanilla's `findLight` rule to a fixed point; sky sources from heights recomputed
from the blocks). **Verdict: server-side.** The original server's stored values are wrong, and the port has exactly the same wrong cells (bug for bug).
- Spawn area, tick 200: block light too dark in 16293 cells (lava and cave air beside it, mushrooms, torches in generated structures: the generator places
  them without a light update; `checkBorderLight` fixes 8 cells a tick per chunk, 4096 steps: slow), sky light too dark in 37 (water surfaces), too bright in 181.
  New terrain, tick 320: 7298 / 48 / 621. 7 columns with a stale height map at tick 50 (grass stored as height 63, really 64: stale-bright sky).
- Not chunk borders (the count per distance ring is flat per area), 98 % more than 16 below the sky: caves. Sky dark cells in open air exist too (a descending
  diagonal of dark air cells above flat ground at x 544..553, a big tree's removed branch or similar), rare.
- Received (the packets): sky 20658 too dark / 18661 too bright, block 28566 too dark in the flown-over area at tick 320: chunks are sent before the neighbours'
  population changes their blocks and light, and the server never resends the light. What the client ends with after its own `checkLight` on the block
  changes it receives was NOT replayed here (open; QUEUE: client packet replay of this run).
- A vanilla `updateLight` at each of the 8053 wrong cells at tick 320 leaves 11 wrong: the relight's target is what vanilla shows after block updates.
- Server mod (QUEUE): a Starlight-style light engine for the server, off by default (changes spawning, grass, snow); core stays bug-for-bug.

**Step 2 - the overlay.** `mc-core/src/relight.rs` (pure, `LightGrid` trait, `Dense` for tests and the oracle): `findLight` fixed point; Starlight's increase /
decrease queues for block changes (sky column re-derived from heights), chunk arrival (sources, edge seeding in both directions) and unload (border light
withdrawn). `client/src/client_light.rs`: per-chunk overlay (sky nibbles for all 16 sections, block nibbles lazily, heights), global behind an `RwLock`,
read by `ChunkMapView` (mesher, `light` and `raw_brightness`), `Game::light_color` / `raw_brightness` (entities, hand, particles, name tags) and the rain
splash. Hooks in `net_client/chunks.rs`; `game/remote.rs::client_world` resets it; scenes and viewed worlds load it (`ensure_loaded`). Dirty sections go
to the world's `light_dirty` log. Mesh-ahead workers get a copy of the 3x3 window and `matches` compares it. Option `client_relight` in the VK1 file + launcher checkbox.
- The world's own light and the server are untouched; option off = one atomic load per read, GL scenes unchanged.
- Not known to the overlay: light from beyond the loaded area (the outer 15 blocks are dimmer until the neighbour arrives), a world swapped without `client_world`.
- Read at start (live toggle only in tests). Cost 3.6 ms a chunk arrival (packet decode included); a 100-chunk burst is about 0.36 s; one-slot lookup cache
  and a per-frame budget are the known remedies (not done).
- Slab-corner band (coordinator question): the overlay changes only values and keeps `uses_neighbor_light` and the AO sampling as they are, so a band that
  stays with the option on is AO / slab sampling, not stale light; with it on and a band gone it was stale light. Compare `relight_cave_*`-style on that spot.

**Evidence.** `oracle_lightorigin`; `relight` unit tests (queue = relaxation = incremental after 480 random changes, chunk orders, tower); `client_light` tests
(random chunks, real seed-3 terrain through the packet path, block changes, unload, view reads, option off: hooks silent, window copy); `docs/reports/vk-choices/relight.md`.

**Mutants** (`tests/mutants/vk-l.py`, 40, on the Oracle VM with the relight / client_light / gfx / launcher tests): 31 killed, 9 survived; 2 of those killed after
new tests (client_relight parser and live value), the rest equivalent or benign: `src >= 14` shortcut and `new <= old` (same fixed point), the second
`set_light(src)` push (the survivor rule re-pushes the cell), `LightChunk::new` at `y == h` (the arrival sets it), `has_sky` in `light()` (`brightness()` returns 0 first), the dirty list
keeping section 16 / dropping section 15 of the arriving chunk (the game's `notify_chunk` marks the whole chunk; no test chunk reaches y 255). `oracle_lightorigin` was not in the
mutation run (its golden is on the GCP VM only); it passed there on the final tree before the last test additions.
