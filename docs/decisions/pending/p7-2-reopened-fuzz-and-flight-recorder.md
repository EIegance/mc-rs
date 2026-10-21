## D-pending: P7-2 reopened - randomised differential fuzz, the client flight recorder, two pick fixes

**What.** (A) `crates/client/src/flight.rs`: an always-on, fixed-size in-memory record of the client's last 30 s (rings of fixed-width lines, no
allocation per tick; the hooks cost one relaxed atomic load when `MC_FLIGHT_RECORDER=0`): a line per tick (body feet / box / motion / flags /
angles, held item, keys, mouse, use cooldown, use state, dig state, health, teleports), every packet in and out (id, size, the packet's field
dump read back into values; chunk data and typed chat are not decoded), events (health with its source, hurt-shake triggers, own placements with the
own box and the shape `onPlace` tested, digs, teleports, sounds, input, port diagnostics, panics), per-frame times, and for the last 2 s every
entity draw (id, type, position, yaw, light level and lightmap coordinates, draw order in the frame, GL lighting / rescale / texture / colour).
F3 + R (R free in 1.6.4: F3 + S T F A H B P C D are used; the letter is rebindable) writes `<game dir>/flight-recorder/flight-<date>.txt`
and a screenshot beside it (OpenGL), chat line "Saved flight recorder: <file>"; any panic (rate limited: 5 a session, 5 s apart) and a crash write
`-panic` / `-crash` files by themselves. Launcher: Extensions > Flight recorder (on/off, key, seconds 5-120, open folder, latest captures; env
`MC_FLIGHT_RECORDER/SECONDS/KEY`). Documented in docs/HOSTING.md, tools/friend/README.txt and the personal package README.

(B) Fuzz, three levels. 1. `cargo test -p client a_random_walk...` (`MC_FUZZ_SEEDS=N`): the client's placement path (walk tick + `right_click_block`
with ~60 item ids, random sub-block positions, jumps, sneaks, a late-answering server that refuses blocks overlapping the box it last saw): 3000
seeds x 600 ticks, 0 panics. 2. `tools/scripts/check_p7_2_fuzz.py` (tick for tick against the ORIGINAL client, both on integrated servers; reuses
the P8-6 harness): 30 seeds x 240 ticks of stone / log / glass / planks / sandstone / cobble, 0 body or column/stack differences; 24 more runs with the
performance layer (8 seeds x 3): identical. 3. `tools/scripts/check_p7_2_netfuzz.py` (dedicated `mc_serve` behind the latency proxy, 0 / 60 / 120 ms,
original vs Rust, summaries compared, panics searched): 16 seeds x 3 delays: 2 of 48 differed (a second "teleported back" after the driver's console `tp`;
5 vs 3 position jumps at 120 ms), both gone on a rerun = timing noise.

**Two harness findings (not client bugs).** The server's `EntityVelocity` after a block was placed in the way resets the jump; the original logs
that tick's velocity a tick later than the port (the comparison now takes it from the original). A look change on the tick the button goes down differs
by construction (the original picks with the new look, the script's port click comes with the old): the generator keeps the view still then.

**Fixed (read against `Minecraft.tick` / `GameRenderer.pick` / `World.rayTrace`; not provable by the scripts).** (1) `gameRenderer.pick(1.0F)` runs at the
START of every vanilla tick, before the mouse events, so a click uses the aim of that moment; the port's target was found at the end of the previous
tick: a click while the mouse moved landed where the crosshair had been (up to 50 ms of turning). `Game::pick_for_clicks`, called before the tick's
input when a button went down. (2) The pick is `World.rayTrace`, which runs `updateShape` of every block it crosses and leaves a stair / fence /
slab with those bounds (a stair: octant 7), which `getCollisionShape` - the shape `onPlace` tests - reads; the port's client pick used its own ray and
left the client world's `block_bounds` as the collisions made them (a full cube): a stair next to the feet was refused where the original, whose
crosshair ray had crossed a stair, placed it. The client now also runs the ported `World::ray_trace` on its world for that effect (a panic in it is
caught and noted). The `pillar_*`, `edge_*`, `around`, `selfplace`, `hole`, `sneak_edge` cases and the 12 + 24 fuzz runs stay identical.

**Left (a real divergence, not fixed) - RESOLVED, see p7-2-block-bounds-shared-and-exact-cursor.md: seed 34 was the integrated server's exact cursor, not the renderer.** Fences, slabs and stairs: the original's placement test reads bounds that its RENDERER leaves too (a chunk
rebuild after a placement renders every such block in the section and ends on e.g. a stair's lower half), in a frame timing that decides whether it
happens between the last collision pass and the click. The port's mesher does not touch `block_bounds`, so it refuses (full cube) where the original
places at the hitbox edge: seed 34 (stairs, dedicated server) differs from tick 60 on, deterministically in both harnesses and at 0 / 80 ms. In an
integrated game the original also shares the bounds between client and server threads. Emulating it needs the render leftovers per block class and
the mesh timing; suggested only if the playtest shows stairs/slabs/fences refused at the edge. `FUZZ_SHAPED=1` / `--shaped` run those items.

**Not reproduced.** The reported "input freezes / panics" in any run (cubes: 0 differences, 0 panics, no stuck stretches); `Not ported:` caught panics
stop the movement packets (the tick returns before `send_movement`), which would look like frozen input - the flight recorder's `warn` / `panic` events
now catch that. Next time it happens: F3 + R at once.
