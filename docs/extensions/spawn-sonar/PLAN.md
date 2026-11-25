# SPAWN-SONAR: the Sonar block (QUEUE row SPAWN-SONAR)

The user's request (2026-11-03): a balanced way to find caves and spawn spaces for mob farms. "I hate having to Xray to find caves ...
feels like cheating"; it **must not look like the light-level overlay** (EXT-LIGHTOV, `crates/client/src/light_overlay.rs`, F9). Then:
"maybe ... make it an item like a radar type block that highlights through". The QUEUE row already holds the user's design; this plan
follows it. Status: plan only, nothing built. The open decisions are in section 9 (recommendation first).

## 1. What the player gets

- A craftable **Sonar** block (survival recipe, mid-game cost). Right-click it, or give it a redstone pulse (rising edge), to send a
  **ping**: a vanilla sound at the block and an expanding ring drawn from it.
- As the ring passes them, the **dark spawnable pockets** within the sonar's range show **through the ground** as soft, translucent,
  coarse blobs (clusters of cells, never single block faces), coloured by pocket size and height, for a few seconds, then fade.
- Never shown: ores, blocks, block outlines, light numbers, red/green marks, the surface. Only "a mob could spawn about here, and this
  much of it".
- Cooldown per block (default 20 s). A server switch, the cooldown and the radius are settings; single player has the same switch.
- Everyone near the block (same dimension, inside the radius + 32) sees the ping, like a note block's sound. A handheld version may come later
  (section 8).

## 2. Where the work is done: the server (decision 2)

| | Server computes (recommended) | Client computes from its chunks |
|---|---|---|
| Data | Every loaded chunk in range, the authoritative light, the spawner's own rules and its extensions (`monster-spawn-max-light`, the underground split, worldgen heights, the Deep) | Only chunks inside the client's render distance (weak laptops run 6-8 chunks: less than the 8-chunk spawn area); light as last sent |
| Cost | ~20-45 ms of work per ping at radius 128, spread over ~15 ticks (budget below); nothing while idle | The same scan on the weak laptop's CPU, competing with meshing and the frame |
| Multiplayer | One result, the same for everyone near the block; the cooldown is server state anyway | Each client scans on its own; the block's cooldown still needs the server |
| Cheating | The client receives coarse blobs only, never block data it does not already have | The client has all the data anyway |

The light overlay is already a client-side scanner (`light_overlay::scan` over `ChunkGrid`); the sonar deliberately is not: its range (up
to 128 blocks, the despawn sphere) is beyond what a weak client loads, and the spawn rules live on the server.

### The cell rule (what counts as spawnable)

A cell (x, y, z) counts when all of these hold (the hostile spawner's own tests, so the sonar can never disagree with the game):

1. `mc_core::populate::spawn_cells_ok(below, below_meta, feet, head)` (`NaturalSpawner.isValidSpawnPos`: a solid top under the feet, not
   bedrock, feet cell neither solid nor liquid, head cell not solid). `populate::creature_can_spawn(world, x, y, z)` is the world-reading
   form the spawner calls (`world/spawner.rs` `is_valid_spawn_pos`).
2. **Underground**: block sky light 0 (`World::is_underground`, `world/spawner.rs:145`, the PT9-SPAWN rule of the mob-cap split). The night
   surface spawns too, but showing it would paint every field; the sonar is a cave finder.
3. **Dark enough**: raw block light `L <= min(7, monster_spawn_block_light_limit)` (`world/monsters.rs` `block_light_within_limit`,
   `world/random_ticks.rs` `get_raw_block_light`). Underground the vanilla check `brightness <= nextInt(8)` passes with probability
   `(8 - L) / 8`, so each cell carries that **weight** (light 0 = 1.0, light 7 = 0.125). The sonar shows expected spawn weight, not a
   yes/no per block.
4. Not in a biome or dimension without hostile spawns over that cell (mushroom island; the Nether and the End: the sonar does nothing there
   in slice 1, decision 6).

Distance: cells within 24 blocks (3D) of the sonar are kept but flagged **inner** (no mob spawns within 24 blocks of a player standing at
the block: the farm's AFK spot); the client draws them grey. Beyond the radius nothing is scanned.

## 3. Server: the scan job (`crates/mc-server/src/sonar.rs`, new)

- **Trigger.** `mc_core` pushes a request `(x, y, z)` onto a new `World::sonar_requests: Vec<(i32, i32, i32)>` from both the block's use
  (`world/mining.rs` `use_block`: `"SonarBlock"` returns `BlockUse::Used` after pushing, so the arm swings like a note block) and the
  redstone rising edge (`world/liquid.rs:172` neighbour dispatch -> a `sonar_neighbor_changed` next to `note_neighbor_changed` in
  `world/redstone_io.rs`; the powered state lives in metadata bit 0, so no block entity). The server drains the queue after the world tick.
- **Gate.** Switch off: the request is dropped (the block is inert, like Custom Art's blocks). Cooldown: a server map `(dim, x, y, z) ->
  last ping tick` (not saved; a restart clears it; entries older than the cooldown are pruned on insert). A ping inside the cooldown plays a
  dull click (vanilla `random.click`, pitch 0.5) and does nothing else.
- **Chunk order.** The chunks whose box meets the sphere, sorted by horizontal distance of the chunk centre, ties by `(cx, cz)`:
  deterministic, and the scan grows outward like the ring. **Unloaded chunks are skipped, never loaded or generated** (counted as
  `skipped` in the result).
- **Budget.** A fixed number of chunk columns per tick across all jobs (`SONAR_CHUNKS_PER_TICK = 16`, a constant, not a setting: a
  deterministic tick), jobs served first-come. Radius 128 ~ 240 chunks -> ~15 ticks; radius 64 ~ 60 chunks -> 4 ticks. Within a chunk only
  the sections inside the sphere's vertical extent at that distance are read, and a section with no blocks is skipped unless the layer
  below it has a floor.
- **Fast scanner.** `mc_core::sonar::scan_chunk(chunk, below_section_lookup, ...)` reads the section arrays directly (ids, meta, block
  light, sky light) instead of `World::get_block` per cell. Cells whose feet block uses neighbour light (`block::uses_neighbor_light`:
  slabs, stairs, farmland) fall back to the world's `get_raw_block_light` so the light read is the spawner's. An equivalence test pins it
  to `creature_can_spawn` + the light rules (section 7).
- **Binning.** Cells go into 4x4x4 bins (bin coordinates relative to the sonar, -32..32 at radius 128: one `i8` each). A bin keeps
  `weight` (sum of cell weights), `cells`, the integer centroid within the bin, and `inner` (any cell within 24). If a ping yields more than
  6000 bins, it re-bins at 8x8x8 (the message says which).
- **Pockets.** When the last chunk is done: union-find over the non-empty bins (6-neighbour adjacency) gives each bin a pocket id and each
  pocket its total weight. The pocket size drives the colour (a one-cell nook vs a cavern).
- **Send.** To the players in the same dimension within `radius + 32` of the block at ping time: `Begin` at the ping (the ring starts at
  once), `Blobs` messages and `End` when the job finishes. Later arrivals see nothing (it is a moment, not a state).

### Channel `MCRS|Sonar` (server -> client, `crates/mc-net/src/sonar_channel.rs`, new; the `dust_channel.rs` convention)

Big endian, `[VERSION u8][kind u8]...`; a client ignores anything it cannot decode; at most 32767 bytes per packet 250.

| kind | payload |
|---|---|
| 0 `Begin` | ping id u16, x y z i32, radius u8, ring ms u16, show ms u16 |
| 1 `Blobs` | ping id u16, bin size u8 (4 or 8), count u16, then per blob: bx by bz i8, centroid u8 (2 bits per axis), weight u8 (x4, saturating), flags u8 (bit 0 inner), pocket u16 |
| 2 `Pockets` | ping id u16, count u16, then per pocket: weight u32 (x4) |
| 3 `End` | ping id u16, bins u16, skipped chunks u16 |

9 bytes a blob -> ~3600 blobs a packet. New block id + new channel -> **COMPAT bump** (`mc_update::COMPAT`, 26 on main today: the next
number at landing).

## 4. The block (`crates/mc-core/src/sonar.rs`, new; Custom Art is the model)

- **Id**: the first free block id above Custom Art's reserved 232..=239 (240 unless something took it; the builder greps the id tables).
  Class `"SonarBlock"`, `Material::Iron`, hardness 3.0 / resistance 10 (a note-block-like machine), opaque full cube, drops itself,
  pickaxe. Rows through `crate::bp_ext::blocks::row(...)`, registered and placeable like `custom_art::is_block` (`world/mining.rs:682`,
  `world.rs:2426/2716` lists), full-cube collision/explosion shapes (`world/entities.rs:1843`, `world/explosion.rs:1105`), no-op in the
  liquid dispatch except the neighbour edge.
- **Recipe** (decision 4): shaped, iron x4 corners, redstone x3, note block centre-top, nether quartz centre:
  `I N I / R Q R / I R I`. Quartz makes it mid-game (a Nether trip). Recipe present only while the switch is on (`custom_art::craft` /
  `crafts` pattern in `crafting.rs`).
- **Placeholder look** (no texture file may be committed): sprites 1.6.4 already has, e.g. note block sides and the daylight detector's top,
  in `crates/client/src/sonar_block.rs` (the `custom_art_blocks.rs` pattern: render row, item GUI row, creative entry, English name
  "Sonar"). The user's own texture replaces the names later.
- **Strip** (a world leaving the feature for good): Sonar -> note block (`custom_art/strip.rs` pattern).

## 5. Client: drawing the ping

### State (`crates/client/src/sonar.rs`, new)
`net_client/mod.rs` dispatches `MCRS|Sonar` like `MCRS|Dust` (line ~1765) into `SonarState { pings: Vec<Ping> }`. A ping holds its
centre, radius, start time, ring ms, show ms and its blobs. A blob is **revealed** when the ring's radius `r(t) = radius * t / ring_ms`
passes its distance (blobs arriving after the ring passed them fade in at once). Each blob then holds for `show ms` (default 8 s) and fades
over 2 s; the ping is dropped when all are gone. At most 4 pings live (the oldest goes). No per-frame CPU work beyond building the
instance list when a message arrives: the reveal and fade are computed in the shader from one time uniform.

### Look (must not read as the light overlay)
- A blob = a camera-facing soft disc (Gaussian falloff, no edge), world size `bin * (0.6 + 0.4 * sqrt(weight / max))`, additive blend,
  **depth test off** (through the ground), alpha 0.35 at most. Colour by pocket size (a small nook pale teal, a big cavern deep
  violet) and a slight brightness lift above the sonar's height vs below it, so stacked caves read in 3D. Inner blobs (within 24): grey,
  half alpha.
- The ring: a flat quad on the block's horizontal plane, the fragment shader drawing a thin bright band at `r(t)` that thins and fades
  with distance. Plus the ping sound at the block (decision 7).

### Vulkan (the real path): `crates/render-vk/src/sonar/` + `shaders/sonar.wgsl` (new)
Modelled on the native particle pass (`render-vk/src/particles/mod.rs`: instanced billboards, a `record(cmd, slot, extent, state,
batch)` inside the frame's dynamic-rendering scope, reverse-Z depth attachment loaded but never written, WGSL compiled by `build.rs`
through naga). One instanced draw for the blobs (instance: position f32x3, size f32, colour u32, reveal time f32, flags u32 = 24 bytes)
and one quad for each live ring. Wired in `crates/client/src/vk_backend.rs` like `ParticlePass` (made on first use, kept), recorded after
the translucent terrain, the particles and the block outline, before the hand and the GUI (where `Game::render_light_overlay` draws on
GL). **Not recorded at all** while no ping is live: zero cost for the 99 % of frames.

**Weak-laptop cost**: at most 6000 instances; the vertex shader clamps a blob's screen radius to 6 % of the screen height, so overdraw near
the camera stays bounded (worst case ~2.5 M fragments at 1080p, ~0.2 ms on a weak iGPU). Check with `MC_GPU_TIMER=1` on the PC GPU once
(GPU slice, not the VM).

### OpenGL (decision 3)
Recommended: the **simplest overlay**: the same instance list as camera-facing quads in immediate mode, depth test off, no ring band (only
the sound), like `light_overlay::draw`. Reason: the sonar is a survival block on a server; a GL player who crafted one must see something.
The alternative (the standing rule "new graphics features are Vulkan only") is GL draws nothing and the chat shows one line ("Sonar: 3
pockets, 214 spawn spaces").

## 6. Settings (`crates/mc-settings/src/registry.rs`)

| key | page / place | kind | default | apply |
|---|---|---|---|---|
| `sonar` | WorldRules, `.integrated("sonar")`, at Gameplay > "Sonar" | toggle "Sonar Block" | **on** (QUEUE: "on as a survival block"; user decides) | NextWorld |
| `sonar_cooldown` | same, `.integrated("sonar-cooldown")` | slider 5..120 s | 20 s | NextWorld |
| `sonar_radius` | same, `.integrated("sonar-radius")` | slider 32..128, step 16 | 128 (the despawn sphere; the QUEUE's "24-128 blocks") | NextWorld |
| `sonar_show` | QualityOfLife, at Interface > "Sonar" | toggle "Show Sonar Pings" | on | Live |

The server switch has its single-player switch through `.integrated` (same default), per the SP-switch rule. With `sonar` off: no recipe,
placed blocks inert, nothing sent. `sonar_show` off: the client ignores the channel (the sound still plays: it is a world sound).

## 7. Slices and tests

| Slice | Content | Size |
|---|---|---|
| SN-1 | Block id, rows, item, recipe, creative entry, drops, shapes, strip, placeholder render rows, the `sonar` rows, `World::sonar_requests` from use + redstone rising edge, COMPAT bump | M |
| SN-2 | Server scan job: fast scanner, chunk order, budget, binning, pockets, cooldown, recipients, `MCRS|Sonar` channel | M |
| SN-3 | Client: channel decode, `SonarState`, Vulkan pass + `sonar.wgsl`, ring, GL path per decision 3, `sonar_show`; screenshots of a ping in a cave-rich seed for the user | M |
| SN-4 | Look tuning from the user's screenshots (colours, sizes, times); later the handheld (section 8) | S |

Tests (feature lane: the feature's own tests, `preland.py --quick`; no oracle):
- **mc-core** (`crates/mc-core/tests/sonar.rs`): the fast scanner equals `populate::creature_can_spawn` + sky light 0 + the light rule on
  every cell of generated chunks (several seeds, the Deep band, plus a hand-built chunk with slabs, stairs, snow layers, bedrock floors,
  water, lava, a torch-lit room, `monster-spawn-max-light` 0 and 7); weights `(8 - L) / 8`; inner flag at 24; bins, re-bin above 6000,
  union-find pockets on a known shape; recipe present only with the switch; the redstone edge pings once per rising edge; strip maps to the
  note block.
- **mc-net**: `sonar_channel` round trips every kind, refuses wrong VERSION / kind / lengths, blob count fits 32767 bytes.
- **mc-server** (`crates/mc-server/tests/sonar_net.rs`, the `bp_stonecutter_net.rs` / `ca_disc_net.rs` rigs): a dug cave, a ping by the
  use packet -> `Begin`, `Blobs`, `End` to a near player and nothing to a far one or another dimension; a second ping inside the cooldown
  sends nothing; the job never loads a chunk (loaded-chunk count unchanged); per tick at most `SONAR_CHUNKS_PER_TICK` columns; switch off
  -> inert.
- **client**: reveal timing against `r(t)`, fade and expiry, the 4-ping limit, decode -> state; the VK pass in a headless replay (as
  `particles/replay.rs`): a blob behind an opaque wall still colours pixels; `sonar.rs` never reads `ctx.mouse_down` (not a screen, but keep
  the gate test list in mind if a screen is added).

## 8. Later (not in these slices)
- Handheld sonar (an item, "around the player"): the same server job centred on the player, a longer cooldown, durability.
- Visible vs hidden brightness (sample the depth buffer: brighter where the pocket is in plain view). Needs depth as a sampled image in the
  pass; Vulkan only.
- Nether/End rules (decision 6).

## 9. Open user decisions (recommendation first)

1. **Form**: (a) the craftable block pinging around itself, as the QUEUE row says (recommended); (b) a handheld item pinging around the
   player; (c) both, block first.
2. **Who computes**: (a) the server (recommended, section 2); (b) each client from its own chunks.
3. **OpenGL**: (a) the simplest overlay (flat discs through the ground, no ring) (recommended: a survival block must work for every
   player); (b) nothing drawn, a one-line chat summary instead (the Vulkan-only rule).
4. **Recipe**: (a) iron x4, redstone x3, note block, nether quartz (recommended: mid-game); (b) without the quartz (early game); (c) with a
   diamond (late game).
5. **Defaults**: switch on, cooldown 20 s, radius 128, show 8 s (recommended); or radius 64 for less information per ping.
6. **Dimensions**: (a) overworld only, the Deep included (recommended for slice 1); (b) the Nether too (its rules differ: no light check
   for pigmen / ghasts, the fortress lists).
7. **Sound**: (a) a vanilla sound for now (`note.pling` at a low pitch), the user's own sound file later (recommended); (b) silent.
8. **What a ping shows**: (a) only underground cells, sky light 0 (recommended: the cave finder); (b) also the dark surface at night.

## 10. User decisions 2026-11-11 (override sections 1-9 where they differ; SN-1 and SN-2 built on them)

- **Form**: the craftable block (1a). **Computed by the server** with the spawner's own rules (2a). **Recipe**: `I N I / R Q R / I R I` (4 iron, 3 redstone, note block,
  nether quartz; 4a). **Sound**: a low-pitched `note.pling` (7a). **Overworld and the Deep only** (6a). **Only underground dark pockets**, sky light 0 (8a).
  **OpenGL**: graphics features are Vulkan only, so the OpenGL client may draw nothing (3b).
- **No cooldown; redstone dust is the fuel** (replaces the 20 s cooldown and the `sonar_cooldown` setting). The block has a fuel slot (block entity "Sonar"): a right-click
  with dust in hand loads the stack (up to 64), a hopper fills it like a furnace (dust only, any side; a hopper below does not take it out). A ping needs a burning dust:
  one dust burns `BURN_TICKS` = 600 ticks (30 s); while it burns the sonar pings again every `REPING_TICKS` = 160 ticks (8 s = the show time) and every right-click or
  redstone edge pings at once, free. With nothing burning, a ping takes the next dust, or is a dull click without one. A sonar that is **powered** takes the next dust
  when one is used up (a hopper-fed powered sonar projects for good). The rates are constants in `mc_core::sonar`; the user can retune them.
- Settings: `sonar_block` (World Rules, server property `sonar-block`, default off until the client view SN-3 is built (then the default is the user's choice again), single-player switch through `.integrated`). `sonar_cooldown` is dropped; the radius stays 128 (a constant);
  `sonar_show` belongs to SN-3 (the client).
- Not in SN-1/SN-2: the client state, the Vulkan pass and the ring (SN-3). A multiplayer client does not learn the server's switch yet, so its creative list does not
  offer the Sonar (survival crafting works: the server sends the result).

## User decision 2026-11-25 (settings audit)

The user answered: "(1) duplicates: keep one each - drop potion_particles and far_block_particles toggles (slider 0 % = off, map an old `off` to 0 %), drop our `clouds` row (vanilla Clouds does it), drop `uncapped_fps` (Max FPS Unlimited + a vsync switch); (2) one "Fade In" switch for both real chunks and LOD pieces, default ON (old configs: either key on -> on); (3) hide `sonar_block` until SN-3 (FileOnly); (4) keep today's defaults (vk_gpu_pose on, lod_plants on, modern_stats_screen on; entity_parallel stays off) and fix the design docs to match."

For this plan: the `sonar_block` row is `Shown::FileOnly` (on no screen, the key and the server's `sonar-block` stay) until SN-3 builds the view; then remove that one line of the registry row.
