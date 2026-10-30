# Backports BP-13 (observers, id 203; the brief called it bp12): choices made

Spec: PLAN.md item 28 and the brief. Setting `bp_observer` (New Blocks, default on). Code: `mc-core/src/world/bp_observer.rs`, `bp_ext/blocks.rs`.

- **Facing**: the way the player looks (the piston's `getFacingForPlacement` inverted): the observer watches the side away from the player and its red
  output side is towards the player. Metadata = facing 0-5 (piston numbering), bit 8 = pulsing (modern's `POWERED`). Looking up / down within 2 blocks of the
  cell gives up / down, as pistons.
- **Timing (modern)**: change at tick t -> on at t+2 -> off at t+4 (delay 2, on 2 game ticks = one redstone tick). The brief's "4 game ticks" is the whole
  change-to-off span; the PLAN's "2 ticks delay, 2 ticks on" is what is built. Changes while waiting or pulsing add nothing (modern's `startSignal` /
  `!POWERED` checks).
- **Detection**: any id OR metadata change of a cell, from `set_block_with_metadata` / `set_block_metadata` whatever their flags (incl. flag 2 only, no flag 1),
  so crop growth, wire levels, pistons, fluids and other observers count. A client world and the worldgen features' quiet writes (`quiet_neighbors`) do not.
- **Index**: `World::bp_observer_chunks` (loaded chunks with an observer): filled on placement and by a byte scan of the low id bytes in `insert_chunk`
  (a disk load), emptied on unload. Empty -> the hook is one test. The index reads the core sections and the parsed bands; a band that is still a saved blob is parsed when used and then
  indexed (`bp_index_chunk`, from `band_ready` and the load diverts). Not indexed: an observer at y 256 / -1 watching a core cell while its band sleeps.
- **Output**: `block_signal` 203 gives 15 towards the block behind while pulsing (direct and indirect alike). `get_signal` asks the observer's own output
  before the solid-block relay, otherwise a lamp / piston directly behind it would see the observer as a plain solid cube.
- **Switch off** (answer 12): placed observers keep working; only the recipe, the creative entry (Redstone tab after the dropper, and the search) stop.
- **Arrival powered** (piston / command): switched off at once and its back told (modern `onPlace`); a moved observer loses its tick in this port too.
- **Recipe**: cobblestone x6 round redstone x2 + nether quartz (middle row, either way round), 1 observer.
- **Textures**: 1.13.2 `observer_front/back/back_on/side/top` as `bp_observer_*` (manifest already had them). The manifest fallback of `front` named
  `dispenser_front`, which is no atlas sprite; changed to `dispenser_front_horizontal`. Looking up / down: see the follow-up below.
- **Not done**: no in-window look (no local build); no perf bench (the no-observer cost is one `HashSet::is_empty` per block change).
- **Looking up / down (follow-up)**: the four side faces show `bp_observer_side` turned a quarter turn: rotation 1 looking down, 2 looking up
  (`backport_blocks::observer_face_rotation`, used by the shared mesher `tesselate_observer`, so OpenGL and Vulkan agree). The top / bottom faces
  show front / back unturned. The direction of each turn follows modern's model as remembered, not checked against the arrow in the 16 px side
  texture: flip 1 and 2 if the arrow shows the wrong way.
