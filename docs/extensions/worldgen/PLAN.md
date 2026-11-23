# World gen builder and customizer - plan (2026-10-26)

The user's request (condensed, their intent): "the greatest world gen builder and customizer, built specifically for this project".
Prerequisites: (1) chunk blending, (2) a taller and deeper world (about 512 high, -128 deep; bedrock kept, stone and caves BELOW
it; nothing loaded or saved that nobody needs), (3) vertical biomes. Then (4) a server extension plus a separate app with full
control: part 1 vanilla-like tweaks, part 2 a builder with a live 3D preview that runs the game's own generator and makes new
biomes that plug into vanilla generation with a rarity. No seed parity needed; performance matters.

**Scope rule (user, 2026-10-26):** this is our game now. No vanilla 1.6.4 client, server or export compatibility for anything in
this plan. Chunk/region format and packets may change freely (versioned). What must keep working: old worlds of OUR game (load and
upgrade), and the core's vanilla behaviour with the extension off (every golden stays identical).

Plan only: no code until the user answers the questions at the end.

## 0. What the code looks like today (measured / read 2026-10-26)

| Area | Where | Facts that shape the plan |
|---|---|---|
| Terrain | `mc-core/src/overworld.rs` (`OverworldGenerator`) | 1.6.4 `ChunkProviderGenerate`: 5x17x5 density grid (cells 4 x 8 x 4 blocks), 7 Perlin octave sets, biome-weighted height (5x5 kernel = +-8 blocks of biome transition), constants in code. Pure function of (seed, type, cx, cz) up to population; already run on worker threads by the perf layer (`perf/terrain.rs`). |
| Biomes | `biome_layer.rs` (GenLayer stack as an enum tree), `biome_source.rs`, `biome.rs` (23 biomes, `&'static`) | `BiomeInit` picks uniformly from a fixed list with `nextInt(len)`: integer weights all 1 reproduce it draw for draw. Biome ids are `u8` in storage, 23 used. |
| Caves | `overworld.rs` `Carver` (caves + ravines) | Deterministic per (seed, chunk); a carver only writes the chunk being generated, reaching 8 chunks out for starts. |
| Population | `populate.rs`, `feature.rs`, `tree.rs`, `decorator_table.rs` (generated static table of attempt counts per biome) | Needs a `World`; order-dependent (writes into neighbours, reads `World.random`), as in vanilla. |
| Structures | `structure/` | Starts saved as vanilla `SavedFeatureData` ("Features"), so old structures keep extending from saved starts whatever the config. |
| Storage | `chunk.rs`, `anvil.rs`, `region.rs` | `Chunk.sections: [Option<Box<Section>>; 16]`; empty sections are not saved (vanilla Anvil). HeightMap `int[256]`, Biomes `byte[256]` (2D). |
| Protocol | `mc-server/src/data.rs` `write_chunk_data`, `mc-net` | 0x33/0x38 section mask is 16 bits; block change 0x35 and dig/place 0x0E/0x0F carry y as a byte; multi-block 0x34 packs y in 8 bits. Extension channels exist (`MCRS|Ench`, `MCRS|Skin`, packet 250, REGISTER handshake). |
| Client | shares `mc_core::Chunk`/`World`; `render_world.rs` slot grid `count_x * 16 * count_z`, `section_graph.rs`, `occlusion.rs`, `region_cull.rs`, Vulkan `terrain/octree.rs` (`[8,16,8]` levels), `client_light.rs`, `net_client/chunks.rs` (`0..256` checks) | 16 sections tall is baked into both renderers. |
| Apps | `launcher`, `server-manager`: eframe 0.36 (egui, glow), launcher already links `mc-core` | Server Manager edits extension files as text pages from `mc-settings` schemas; it talks to the server only through stdin/stdout. No admin socket exists. |

**Speed (PC, release, one thread, seed 12345, 900 chunks, temporary example, not committed):** raw chunk (terrain, surface,
caves, ravines, biome bytes) **0.50 ms** = ~2 000 chunks/s/core: terrain density 0.29, biomes + surface 0.11, caves 0.08, ravines
0.01. Biome map only: **0.018 ms/chunk** (55 000 chunks/s). Full generation incl. population and lighting was 8.2 ms/chunk
(docs/PERF.md table, before the perf layer): population dominates, raw terrain is ~19 %.

**Size of the height change, honestly:** literal `256` / `255` / `y >> 4` / `0..256` occur in ~120 Rust files (mc-core 53 files,
client 75, render-vk 19, mc-server 9); the vanilla sources have ~250 height-sensitive sites. Removing colour/x-z false positives,
expect **200-300 real sites** to audit, across both renderers. It is the largest single extension so far: 6-8 slices, two of
them L.

## 1. Architecture overview

```
 world-studio.exe (new app, egui)                    mc_serve / integrated server
 +---------------------------------+  admin socket   +-------------------------------------+
 | tweak pages | builder | preview |<--------------->| worldgen extension                  |
 | runs mc-core gen (same code)    |  127.0.0.1+token| - GenConfig versions per world      |
 +----------------+----------------+                 | - blending, bands, vertical biomes  |
                  | reads/writes <world>/worldgen/   | - protocol v2 to our client         |
                  +----------------------------------+-------------------------------------+
                                  shared: mc-worldgen-config (serde types, validation, migrations)
                                          mc-core (generator parametrised by GenConfig)
```

Principle: **one generator, parametrised.** The vanilla generator becomes `Generator<GenConfig>` whose `Default` is exactly
vanilla (all goldens identical, gated). Tweaks are vanilla code with other numbers; builder features are additions the vanilla
preset never triggers. The app links the same code, so its preview is the server's output by construction (tested byte for byte).

Principle: **generator output is frozen per version.** Every chunk records which config version (and engine version) made it.
Once a version generated chunks in a world, its output must never change: old versions are needed for blending (exact
continuation) and for regenerating pristine below-bedrock sections. Enforced by Rust-vs-Rust golden hashes per released engine
version (N chunks per preset), like the oracle goldens.
Test `crates/mc-core/tests/worldgen_frozen.rs` (WG-A5): the 6x6 chunks at the origin, fully populated, for every preset and seeds
12345/7/42, against `crates/mc-core/tests/data/worldgen_frozen.txt` (rows: engine, preset, seed, hash). A changed output fails
"engine vN output for preset X changed"; the fix is a new `ENGINE_VERSION` (old worlds keep vN), then `WORLDGEN_BLESS=1` records
the new rows. Blessing never overwrites a row of the same engine version. Rows are never edited by hand.

## 2. Chunk blending

Goal: a chunk made by config B next to a chunk made by config A (or by vanilla, or edited by players) shows no seam; the transition
width adapts to how different the terrain is; cost bounded and independent of world size.

**Inputs.**
- *Frontier:* the set of chunks that existed when the active config version was switched on. Taken once at activation from the
  region file headers (existence bitmap, 128 bytes per region, no chunk decompressed) into `worldgen/frontier/v<N>.bin`. Fixed
  afterwards, so blending does not depend on load or exploration order. New chunks of the same version never blend with each
  other (same generator, seamless).
- *Old field, two qualities:*
  1. **Exact continuation** when the neighbouring frontier chunk was made by a single known version (every chunk of our old
     worlds: v0 = vanilla generator of that seed and type). The old generator is evaluated at the new chunk's positions: its
     density, biomes and carvers continue exactly across the border.
  2. **Height proxy** otherwise (chunk itself was a blend, imported, or heavily edited): a per-column *blend summary* of the
     frontier chunk (natural-terrain height, ignoring logs/leaves/player blocks; water surface; biome), cached in
     `worldgen/blend/`. Outside the frontier the summary is extended by nearest-border-column and blurred, giving
     `d_old(x,y,z) = (H_old(x,z) - y) * s` as a density.
- *Distance field:* distance `d` from each new 4-block cell to the nearest frontier column (bounded search, max 6 chunks).

**Blend.** At the density-grid resolution (cheap: 5x17x5 points per chunk, more with taller worlds):
`density = lerp(new, old, w)`, `w = smootherstep(1 - d / W)`. The width `W` varies along the border:
`W = clamp(|H_old - H_new| / max_slope + biome_term, 16, 96 blocks)`, smoothed along the border (max-filter then blur over 3
cells) so it never jumps. Flat-to-flat borders blend over one chunk; a vanilla plain meeting a 400-block custom mountain gets six
chunks. Terrain above 256 near old chunks is ramped down by the same weight.

**Biomes and surface.** Column biome = old biome where `w > 0.5 + 0.2 * noise(x,z)` else new: an organic, dithered boundary
instead of a straight line. Surface/filler blocks and decoration follow the chosen biome. Coast rule: where the blended height is
within 2 of sea level between land and ocean, beach blocks. Old rivers reaching the border continue (the old biome layer's river
mask is applied while `w > 0.3`).

**Caves.** Both carver sets run in the zone: old carvers where `w_old >= 0.5` (tunnels continue from the old chunk), new carvers
elsewhere, each with radius scaled down near the switch so tunnels taper to natural dead ends. Ravines likewise.

**Structures.** No new structure starts inside the zone. Old saved starts keep generating their pieces into new chunks (vanilla
already does this from `SavedFeatureData`).

**Cost.** Exact continuation doubles terrain noise in the zone only (~+0.3 ms per zone chunk); the proxy is cheaper. Budget: zone
chunk <= 2x raw time, non-zone chunks +0.

**Prior art (ideas, no code):** Mojang 1.18 `Blender` (old chunks expose heights/biomes at their edges, new density is pulled toward
them by distance, carvers are masked near old chunks); we can do better than height sampling because every old chunk's generator is
known and deterministic (exact continuation). WorldPainter/TerraForged: blend in height space with smooth falloff curves.

## 3. Taller and deeper world: bands, sparse storage, vertical loading

**Bounds per world** (`level.dat`: `MCRS.World.MinY`, `MaxY`, multiples of 16; default vanilla 0..256; target -128..512). A world
can be extended later, one way (automatic backup first).

**Bands.** The column is split into the *core band* (sections 0..15, y 0..255, the vanilla array, untouched for speed and goldens)
and *extension bands*: the **deep band** (sections -8..-1) and the **high band** (sections 16..31), held in
`Chunk.ext: Option<Box<ExtBands>>` (sparse map of sections). With the extension off or vanilla bounds, `ext` is `None` and every
code path is today's. Accessors branch once: `y in 0..256` -> core array (as today), else `ext` (or air / out of world).

**What is always loaded (column record, cheap):** heightmaps as `u16` over the whole range (so sky light in the core band is right
even when a floating island at y 300 is not loaded), the 2D biome array, gen stamp (config + engine version), band presence/dirty
bits, per-band summary (top non-air y, has-lava, has-entities).

**What is loaded on demand:** band contents. The server loads a column's deep band only when a player (or a ticket: loaded
entity, redstone, a falling block) is within `deep-load-distance` (default 6 chunks horizontally) AND within 2 sections of y 0;
the high band only when it has content and a player is within the view distance and within 4 sections of y 256, or when someone
builds there. Unloaded band = treated like an unloaded chunk (vanilla rules: block updates, fluids, entity movement into it wait;
pending ticks stay stored with the band). Entities, block entities and pending ticks are stored with the band they are in (Cubic
Chunks' lesson: anything with a position belongs to the storage unit that holds it).

**Pristine sections are not stored.** The deep layer is generated by a pure function of (seed, config version, engine version,
section) with order-independent features (see 4), so an untouched deep section costs 0 bytes and is regenerated on load. A section
becomes stored the first time a block in it changes (dirty bit). High-band sections made by surface generation and population are
stored normally (population is order-dependent), but most columns have none. Empty sections are never stored (as today).

**Format v2.** One region record per column, as today (atomic: a column and its bands are always written together, crash-safe).
New tags: `MCRS.Format = 2`, `MCRS.Gen` (u16 version, u16 engine), `MCRS.Heights` (u16 x 256 per heightmap kind), and per band a
nested **compressed blob** (`MCRS.Deep`, `MCRS.High`): the region read stays one read, the band blob is only inflated and parsed when
the band loads. Records without `MCRS.Format` are today's format and load unchanged; they are rewritten as v2 only in extended
worlds. Anvil's 1 MB record limit is far above a full 40-section column (~40 x 3-5 KB compressed).

**Light.** Bedrock (opacity 255) keeps sky light 0 below y 0; deep sections need block light only (lava, torches), computed on
materialisation, not stored when pristine. A hole through the bedrock: on band load, the border-light check (vanilla
`next_border_light_check` idea) re-propagates sky light down the hole. Sky light above the core band is 15 in empty sections
(not stored).

**Generation.** The density grid spans the world's bounds, but each column gets an upper bound of its possible surface from the
biome heights and the noise amplitude, and cells guaranteed to be air are skipped: the core-band cost stays at today's 0.29 ms
unless the biome really reaches up. The deep band is generated only when it is first loaded.

**Below bedrock** (details from the user later): stone body, its own caves and ravines (negative y ranges), ores table, lava level,
optional deep biome(s) (vertical biome, 5). The vanilla bedrock layer at y 0..4 stays exactly as generated; its underside is the
deep layer's ceiling. Floor at `MinY`: see question 6.

**Game logic audit (server):** build limit and "Height limit" message, item use (buckets, `ItemBlock`'s y == 255 rule), pistons,
falling blocks (vanilla drops them outside 1..256), explosions, void damage (vanilla: below y -64; becomes `MinY - 64`), teleport
clamps, pathfinding bounds, lightning/rain (precipitation heights), fluids into unloaded bands, redstone, structures' y checks.
**Mob spawning:** vanilla picks y in `0..topFilledSection+16`, so a 400-block mountain would quietly dilute spawning in that chunk.
Keep the vanilla formula over the core band, and give each loaded extension band its own spawn pass with its own rules (deep:
caves-like; high: like the surface).

**Protocol v2** (our client and server only, negotiated at login; an extended world refuses a client without it, with a clear
message): `ChunkColumnV2` (column summary + any set of sections with signed `sy`, 3D biomes), `SectionsUnload`, `BlockChangeV2`
(i32 y), `MultiBlockChangeV2` (i16 y), `DigV2`/`PlaceV2`/`UseBedV2`/`EffectV2` (i32 y). New packet ids registered only after
negotiation; vanilla-bound worlds keep today's tested packets. **Vertical send window:** deep sections are sent only within the
deep-load distance of a player below y 32; high-band sections within the view distance. A player at the surface receives the same
bytes as today plus the high band where mountains exist.

**Client:** section grid from `MinY..MaxY` in both renderers (`render_world`, `section_graph`, `occlusion`, `region_cull`,
`mesh_queue`, Vulkan `octree`/`book`), client light, sky/void fog (kept relative to bedrock), clouds (question 8), particles and
weather bounds, F3. Sparse slots so a 40-section-tall grid does not cost 2.5x memory for empty air.

**Prior art:** Bedrock -64..320 and Java 1.18 (`min_y`/`height` per dimension, heightmaps sized to the range, 4x4x4 biomes);
Cubic Chunks (16^3 cubes, column + cube storage, vertical tickets; its pain points were lighting across unloaded cubes, 3D
population order and mod compatibility - avoided here by keeping columns, keeping the heightmap column-global and loading only two
extra bands, not arbitrary cubes). Distant-Horizons-style LOD is not needed for this project (separate perf track).

## 4. Vertical biomes

Model: **column biome** (2D, from the layer stack, as today) + **band rules** in the config: e.g. `{biome: "deep_caves", below: 0}`,
`{biome: "frozen_peaks", above: 200, where_surface_above: 200, parents: [extreme_hills, my_mountains]}`, evaluated at generation
per 4x4x4 cell. Storage: 3D biomes only where they differ from the column biome, as a 64-entry palette array per section (1.18
resolution) in the column record; no data = column biome. API `biome_at(x, y, z)`.

Uses: surface rules and snow placement, decoration (biome at the feature's y), mob spawning (biome at the spawn y), weather (snow vs
rain decided by the biome at the precipitation height), client grass/foliage/water colours at the block's y, sky/fog colour by the
camera's biome, F3. 1.6.4 has no altitude temperature, so snowy peaks come from band biomes (one mechanism, question 14).

Biome definitions (custom ids, colours, temperature, rainfall, names) are synced to our client over the extension channel when it
joins; ids are a per-world registry (`worldgen/biome_ids.json`, never reused).

## 5. The worldgen extension and its data

Extension `worldgen` (Server Manager toggle, default off; new worlds can pick a preset in Create World). Per-world, because it is
tied to world data:

```
<world>/worldgen/
  engine.txt                  engine version that wrote this folder
  versions/0000-vanilla.json  immutable, canonical JSON, named by number + hash
  versions/0001-<hash>.json
  active.txt                  version used for new chunks
  biome_ids.json              name -> u8 id registry (vanilla 0..22 fixed; custom from 40)
  frontier/v0001.bin          chunks existing when v1 was activated
  blend/                      blend summary cache
  history.log                 who/when/which app published each version
```

**Config format** (crate `mc-worldgen-config`, serde, shared by server, app and client): `{format, name, base: "vanilla-default" |
"vanilla-large-biomes", terrain{coordinate/height scales, noise scales, sea level, biome kernel}, layers{biome size (zooms), river
size, weights per biome, rare-variant layers}, biomes{<name>: height/variation, temperature, rainfall, colours, surface/filler,
decorator counts, trees mix, plants, spawn lists, shaping, vertical bands}, ores[{block, count, size, y range, distribution,
biomes}], carvers{caves: frequency, size, y range, lava level; ravines: rarity, size, y range; deep}, features{lakes, dungeons,
gravel/sand/clay patches with y ranges}, structures{village/temple spacing, stronghold count/distance, mineshaft chance},
deep{...}, vertical{bands}}`. Missing keys = the base preset's values (a 3-line file is a valid config). `format` is migrated
forward by code; validation gives ranges and clear errors. Packs (`.mcwg` zip of a config + its custom biomes) for sharing.

**Applying a new version on a running server:** validated, written as a new immutable version, frontier snapshot taken, then new
chunks use it immediately (no restart). "Undo" = activate the previous version again (chunks made meanwhile keep their stamp and
are blended against).

## 6. The app: World Studio

New exe `world-studio` (eframe/egui like the launcher and Server Manager, same theme; question 10). Links `mc-core` and
`mc-worldgen-config`; no game window needed.

**Connections.** (a) *Offline:* opens a world folder or a pack (respects `session.lock`). (b) *Live:* the server's worldgen extension
opens a loopback admin socket (127.0.0.1, random port and a token in `<server>/worldgen/admin.json`; Server Manager can launch the
app pre-connected). JSON-lines messages plus binary frames: `hello{versions}`, `world_info{seed, bounds, versions, players}`,
`frontier(region)`, `chunks(area)` (real saved chunks, to preview blending against the user's actual world), `publish(config)`,
`activate(version)`, `events` (chunk counts, errors). (c) Singleplayer worlds: offline mode on the save folder (game closed) or
live through the integrated server.

**Part 1 - Tweaks** (pages generated from the config schema: value, vanilla value, range, reset, tooltip): biome size and per-biome
rarity, rivers, ores (per ore and per biome: count, vein size, y range, distribution), caves and ravines (frequency, size, y range,
lava level), lakes and dungeons, decoration counts and y ranges (gravel/sand/clay patches, flowers, grass, trees mix),
structures, sea level, terrain scales. Each page shows its effect in the preview.

**Preview.** A worker pool runs the real generator; a parameter change bumps an epoch and cancels stale work. Only the affected
stages rerun (biome params -> all; cave params -> caves + population; ore params -> population only). Views:
- 2D map: biomes + hillshade, 64x64 chunks and more (biomes 0.018 ms/chunk: a 4 096-chunk map in ~75 ms on one thread).
- 3D: N x N chunks (user-chosen, 4..48) meshed with face culling, game textures from the user's jar (question 9), simple sun
  shading; orbit/fly camera, Y cut-away slider, X/Z slice, caves x-ray, ore highlight, biome tint overlay; progressive: terrain +
  caves first, decoration after. Far chunks of big previews as heightmap meshes.
- Rarity simulator: samples the biome layers over e.g. 10 000 x 10 000 blocks in seconds and reports frequency, mean region size
  and distance between occurrences.
- Fly-through: one button starts `mc_serve` on a throw-away world with the draft config and our client joins in creative: the
  exact in-game look, at the cost of a few seconds.

**Part 2 - Builder.** New biomes (stable ids), placement (weighted pick in BiomeInit; rare-variant layer like mushroom islands with
odds, parent/neighbour constraints and minimum size; sub-biome rules like hills), shaping (extra density terms per biome:
ridged/billow noise, height curve editor, terraces, cliffs, overhang amount, peak height up to `MaxY`), **wide biome blend
kernel** (vanilla's +-8 block transition makes 300-block mountains into walls; a per-biome influence radius up to 64 blocks,
separable blur on the noise-biome grid), surface rules (by altitude, slope, depth, noise), decoration with vanilla features and
their parameters, spawn lists, colours, vertical bands, cave builder (carver presets, extra carver types as extensions), deep layer
editor. A *test bed* view forces the biome at the centre with vanilla around it, so its blending is judged in 3D before the
rarity puts it somewhere random. Only 1.6.4 blocks until the mod system exists (question 15).

**Exactness:** the preview = the server for terrain, biomes, caves and the deep layer, byte for byte (fuzz test over random
configs). Decoration is the same code, but 1.6.4 population depends on exploration order near chunk borders: the preview shows one
valid order (question 12).

## 7. Performance budgets and how they are measured

| What | Budget | Measured by |
|---|---|---|
| Vanilla path with extension off | 0 behaviour change; <= +1 % raw gen, tick MSPT unchanged | all oracle goldens; `worldgen_bench` (new, slice A1); `perf_probe` fly |
| Parametrised generator, vanilla preset | goldens identical; raw gen <= +3 % (0.50 -> <= 0.52 ms) | same |
| Blend-zone chunk | <= 2x raw gen; zone width <= 6 chunks | `worldgen_bench --blend` |
| Extended world, player at the surface | MSPT <= +5 %, chunk bytes sent <= +10 % (mountains only), core-band load time unchanged | `perf_probe` fly on an extended world vs vanilla bounds |
| Deep band first load | <= 1.5 ms per column (gen + light), off the tick where possible | bench |
| World size, untouched extended world | <= +3 % vs vanilla bounds (column summary, no pristine deep data) | region bytes per 1 000 chunks |
| Mined deep section | ~1-3 KB each (compressed) | same |
| App, 16x16-chunk 3D preview, terrain+caves | <= 150 ms on 8 threads after a slider change; decoration <= 2 s | app timing overlay + bench |
| App, 2D map 64x64 chunks | <= 100 ms | same |

Benches run on the PC for latency numbers and on the Oracle/AWS VM for throughput, per the usual rules.

### Baseline (WG-A1)

`worldgen_bench` (`mc-core/examples/worldgen_bench.rs`, run with `python -I tools/scripts/wgbench.py [--vm aws]`; stage timers in
`mc-core/src/gen_timing.rs`, one relaxed atomic load per scope when off: +0.7 % on the full pipeline, A/B 4 interleaved rounds).
Setup: vanilla settings, structures on, one thread, no perf layer, a 21x21-chunk area around the origin (441 chunks generated,
400 populated) per seed, seeds 12345 / 1 / 424242 / -8675309, 5 runs (a timers-off and a timers-on pass each), mean of the per-seed
medians. Stage times are exclusive and have the timers' own cost taken off (about 55 ns per scope, calibrated; the stage sum
ends 5 % below the timers-off wall time). Raw stages are per generated chunk, population stages per populated chunk, so the column
sums to the steady-state cost of one finished chunk. The hash of every seed is the same on the PC and on AWS (same chunks).

| Stage | PC ms/chunk | chunks/s/core | AWS (EPYC 9R14) ms/chunk | share |
|---|---|---|---|---|
| biome layers (all lookups) | 0.067 | 15 000 | 0.071 | 4.6 % |
| terrain noise (density grid) | 0.312 | 3 200 | 0.337 | 21 % |
| surface | 0.117 | 8 500 | 0.097 | 8 % |
| caves | 0.099 | 10 100 | 0.113 | 6.7 % |
| ravines | 0.016 | 64 600 | 0.017 | 1.1 % |
| height map + initial sky light | 0.122 | 8 200 | 0.112 | 8.3 % |
| **raw chunk total (these six)** | **0.733** | 1 360 | 0.747 | 50 % |
| structure starts + placement | 0.024 | 41 600 | 0.018 | 1.6 % |
| lakes + dungeons | 0.015 | | 0.016 | 1.1 % |
| ores (veins) | 0.369 | 2 700 | 0.402 | 25 % |
| trees | 0.021 | 48 400 | 0.022 | 1.4 % |
| plants, patches, flowers, cane, cacti | 0.035 | 28 800 | 0.030 | 2.4 % |
| springs (water + lava `LiquidFall`) | 0.169 | 5 900 | 0.169 | 11.6 % |
| animals + snow/ice | 0.018 | | 0.018 | 1.2 % |
| light updates (`updateLight`, vanilla path) | 0.075 | 13 300 | 0.082 | 5.1 % |
| unscoped (world bookkeeping) | 0.008 | | 0.005 | 0.5 % |
| **full pipeline, timers off** | **1.548** | **646** | **1.589** | |

Findings that shape the plan: the raw chunk (0.73 ms incl. the height map) is half of the finished chunk, not the 0.50 / 19 % of
section 0 (that figure left out the height map and sky light and used another area); **ores (0.37 ms) and springs (0.17 ms) are the
two biggest population costs, trees are small** (0.02, more in forests: spread 22 % over the seeds); light updates are only 5 %
with vanilla light. The WG-B1 "raw gen <= +3 %" budget is therefore relative to 0.73 ms, not 0.52.

Records (1 600 populated chunks of the four seeds, saved as the game saves): per chunk 11.0 of the 16 sections are empty (not
saved), **0.00 are stone-only**, 4.96 are mixed (0.08 of them with >= 95 % stone) - population, caves, dirt/gravel and ores leave
no pure-stone section in the vanilla height, so a sparse "uniform stone" section kind only pays in untouched deep bands. Resident
51.8 KB per chunk; saved NBT 79.8 KB raw / 4.5 KB zlib per chunk; zlib of one saved section's arrays 422 bytes on average
(45..1 866; raw 10 240), i.e. the plan's 1-3 KB per mined deep section is an upper bound for sections with real variety.

## 8. Compatibility

- Old worlds of our game: load unchanged; no `MCRS.Gen` = version 0 = the vanilla generator of the world's seed and type (exact
  continuation for blending). Nothing is rewritten until the world uses an extended feature; extending bounds is one way with an
  automatic backup.
- Extension off: the core is today's code (goldens). Flat, Nether, End: untouched in phase A-C; Nether/End bounds later if wanted.
- Clients: custom biomes on vanilla-bound worlds work over today's packets plus the biome-definition sync; extended worlds need
  protocol v2 (our client only, by the user's scope rule).
- Old configs: `format` migrations; old engine versions kept runnable (frozen-output goldens).

## 9. Risks

1. A missed height site: crash (index out of range) or a silent rule change. Mitigation: audit script + checklist (D1), debug
   assertions on every accessor, a fuzzer placing/breaking/flowing/exploding at the band edges, all suites at vanilla bounds.
2. Pristine regeneration drift: if deep-generator code changes, untouched deep sections change silently. Mitigation: engine
   version stamp; frozen-output golden hashes per engine version; a code change that alters output must bump the version.
3. Blending is judged by eye: seam metrics (height steps, slope histogram, cave dead ends at the frontier) plus screenshot sets for
   the user to accept (graphics-crossroads rule).
4. Order-dependent population: the preview's decoration may differ from the server's near borders (question 12).
5. Two renderers (GL and Vulkan) to change for the section grid; both must stay pixel-identical at vanilla bounds.
6. Light across bands (high-band overhangs shading the core band, bedrock holes) - covered by the column-global heightmap and
   border checks; tested with targeted scenarios.
7. Scope: the builder can grow without end; each phase ends with something the user can play.
8. Priority: QUEUE says this is slightly below the perf track; phases are independent enough to interleave.

## 10. Roadmap (slices; S < 1 day of agent work, M 1-3, L more)

**Phase A - foundations** (no visible change)
| id | slice | size | needs |
|---|---|---|---|
| WG-A1 | `worldgen_bench` example (stages, population, light, record sizes by section kind) + baseline in this file | S | - |
| WG-A2 | `GenConfig` parametrises terrain, layers (weighted BiomeInit), carvers, decorator table, ores, features, structures; Default = vanilla; goldens identical, <= +3 % | M | A1 |
| WG-A3 | crate `mc-worldgen-config`: types, canonical JSON + hash, validation, migrations, presets | S | A2 |
| WG-A4 | per-world `worldgen/` folder, versions, `MCRS.Gen` stamp, biome id registry, extension toggle, Create World preset choice | M | A3 |
| WG-A5 | frozen-output goldens (hash of N chunks per preset per engine version) | S | A4 |

**Phase B - World Studio v1: tweaks** (the user's "app first"; applies to new worlds until phase C)
| id | slice | size | needs |
|---|---|---|---|
| WG-B1 | app shell (open world / pack, generated parameter pages, undo, save pack) | M | A3 |
| WG-B2 | 2D biome + height map, worker pool, cancel epochs, stage-aware regeneration | M | B1 |
| WG-B3 | 3D preview (mesher, textures, camera, cut-away, x-ray, overlays) | L | B2 |
| WG-B4 | all part-1 tweak pages wired to the preview | M | B3, A2 |
| WG-B5 | admin socket in the server + live mode in the app (world info, publish, activate) | M | A4, B1 |
| WG-B6 | fly-through button (throw-away server + our client) | S | B1 |
| WG-B7 | exactness fuzz: app output == server output for random configs | S | B2 |

**Phase C - chunk blending**
| id | slice | size | needs |
|---|---|---|---|
| WG-C1 | frontier snapshots, blend summaries, distance field | M | A4 |
| WG-C2 | density blending (exact continuation + proxy), variable width, biome dither, beaches | L | C1 |
| WG-C3 | carver blending, river continuation, structure rules, decoration in the zone | M | C2 |
| WG-C4 | blend quality harness (metrics + screenshot sets) on v0 worlds with extreme configs | M | C2 |
| WG-C5 | app: preview blending against the real world around a chosen point | S | C2, B5 |

**Phase D - world height engine**
| id | slice | size | needs |
|---|---|---|---|
| WG-D1 | audit script + categorised checklist of every height site (all crates) | S | - |
| WG-D2 | bounds per world, `Chunk.ext` bands, accessors, u16 heightmaps, format v2 with lazy band blobs, upgrade | L | D1 |
| WG-D3 | server game-logic audit (limits, items, pistons, falling blocks, void, spawning passes, weather, fluids, commands) | L | D2 |
| WG-D4 | vertical loading (band tickets, dormant entities/ticks, light on band load) | M | D2 |
| WG-D5 | protocol v2 + negotiation + vertical send window; client chunk store | M | D2 |
| WG-D6 | client: section grid in both renderers, light, sky/fog/clouds, weather, particles, F3 | L | D5 |
| WG-D7 | generator over the full range with per-column air early-out | M | D2, A2 |
| WG-D8 | below-bedrock generator (pure function, pristine sections not stored, dirty bits) | M | D4, D7 |
| WG-D9 | perf + size gates, fuzzer at band edges | S | D3-D8 |

**Phase E - vertical biomes**
| id | slice | size | needs |
|---|---|---|---|
| WG-E1 | 3D biome palette per section, band rules, `biome_at`, server uses (surface, snow, decoration, spawning, weather) | M | D2 |
| WG-E2 | client: biome-definition sync, 3D colours, sky/fog by camera biome, rain/snow by y | M | E1, D6 |
| WG-E3 | app: band editor + side (X-Y) view by biome | S | E1, B3 |

**Phase F - builder**
| id | slice | size | needs |
|---|---|---|---|
| WG-F1 | custom biome registry + placement (weights, rare-variant layer, sub-biomes) + rarity simulator | M | A4, B2 |
| WG-F2 | shaping toolkit (density terms, height curves, terraces, cliffs, overhangs) + wide biome blend kernel + surface rules | L | F1, D7 |
| WG-F3 | builder UI: biome editor, curve editors, test-bed view | M | F2, B3 |
| WG-F4 | per-biome decoration, spawn lists, colours (client sync from E2) | M | F1 |
| WG-F5 | packs: export/import, migrations | S | A3 |
| WG-F6 | cave builder + deep layer editor | M | D8, B3 |

Order recommended (question 1): A1-A5 -> B1-B7 (the user can tweak new worlds) -> C (tweaks on existing worlds) -> D (the
heavy one) -> E -> F. F1/F4 can start right after B if the user wants new biomes before the height change (they work at 0..256).

## 11. Questions for the user (recommendation first)

1. **Order:** you said "build the app first". Recommended: the small engine foundation (phase A, parametrised generator +
   versions, ~4 slices) then the app with part-1 tweaks for new worlds (B), then blending (C) so tweaks also work on existing worlds,
   then height (D), vertical biomes (E), builder (F). Alternative: engine prerequisites (C, D, E) first, app after.
2. **Existing worlds:** should tweaks/new biomes apply to your existing worlds (new chunks only, blended) - recommended yes, from
   phase C on - or only to new worlds?
3. **World bounds:** one fixed range (-128..512) for every extended world, or chosen per world at creation (multiples of 16,
   -128..0 and 256..512)? Recommended per world, default -128..512 once phase D is stable.
4. **Default for new worlds:** vanilla bounds until phase D has been played for a while, then extended - recommended.
5. **Extending existing worlds:** allow a one-way upgrade of an old world to the taller/deeper range (backup first)? Recommended yes.
6. **Bottom of the world:** a second bedrock floor at -128 (recommended; nothing falls out of the world) or open void below.
7. **Build limit:** building allowed up to the top (511)? Recommended yes.
8. **Clouds** with mountains up to ~480: keep vanilla cloud height 128 (mountains pierce the clouds) with an option to raise it?
   Recommended keep 128 + option.
9. **Preview look:** game textures from your jar with simple lighting (recommended) or flat colours (faster to build, uglier).
10. **App:** a new separate exe "World Studio" (recommended, as you said) that also opens singleplayer worlds, launchable
    pre-connected from Server Manager and the launcher. Any name preference?
11. **Remote servers:** live connection only to a server on the same PC (recommended first), or also over LAN/internet with a
    token later?
12. **Decoration order:** accept that decoration near chunk borders can differ between preview and the real world (vanilla's
    exploration-order effect; recommended), or make custom worlds' population order-independent (exact preview everywhere, a later
    M-L slice and some generation cost)?
13. **Below bedrock:** you will explain it. Until then: stone, caves, ores, lava lakes at the bottom, hostile mobs spawn like in
    caves - recommended as the placeholder.
14. **Snowy peaks:** as vertical band biomes (one mechanism for everything vertical; recommended) or a per-biome "snow above y" rule.
15. **Blocks:** custom biomes use only 1.6.4 blocks until the mod system exists - recommended.
16. **Publishing to a running server:** new chunks use a published config immediately, with "undo" = re-activate the previous
    version (recommended), or only after a restart.

## 12. User answers (2026-10-26)

- **Q1 Order:** foundation (phase A) first, then the app with part-1 tweaks (B), then blending (C), height (D), vertical
  biomes (E), builder (F) - as recommended.
- **Q2 Existing worlds:** yes - tweaks / new biomes apply to existing worlds' new chunks, blended, once phase C lands.
- **Q6 Bottom:** a second bedrock floor at y -128. ALSO: the existing (upper) bedrock layer gets a 1-2 block noise pattern on its
  UNDERSIDE, so seen from below it is not a flat bedrock ceiling (the top side and the existing bedrock stay as they are).
- **Q12 Preview:** the builder's live preview does not need to show any vanilla biomes: it is a tool for building one biome and
  previewing what that biome's world gen looks like from the settings entered (the preview area is all the biome being
  designed). So the decoration-order question is moot for the builder; plugging the biome into the real world (rarity,
  blending with neighbours) is checked in-game, not in the preview.
- **Builder preview (user, 2026-10-26):** an ISOMETRIC-style 3D view of a slice of world gen featuring the biome being built,
  updating in real time as values change; the user can switch the seed and the coordinates to see how the biome's gen looks on
  different seeds / places. (So: isometric camera over a chunk area cut as a slice, re-generated incrementally on each edit;
  seed + coordinate inputs; the preview budget must allow interactive edits - regenerate only what a changed value affects.)
- **Tweaks vs builder (user, 2026-10-26):** tweaking vanilla world gen (part 1) and the 3D biome builder (part 2) are separate
  tools. The tweak tool gets its own previews: a **2D seed map** (top-down biome map of a seed / area) to see how a world looks
  with less of certain biomes or larger biomes (biome rarity / size / layer settings), and a **3D viewer** for population
  edits (trees, ores, gravel patches, caves... per biome or global, on the real vanilla terrain of the chosen seed + coordinates).
  The 3D viewer is shared code with the builder's isometric preview. Phase B therefore includes the 2D map early (cheap: the
  biome layer stack runs at ~0.018 ms/chunk) and the 3D population view.
- **Vanilla compatibility (rule, 2026-10-26):** none required - our client and server only (CLAUDE.md rule 3).
- The other questions (3-5, 7-11, 13-16) take the recommendations above unless the user says otherwise.
- **Cave and deep-layer blending (user, 2026-10-28):** caves and the below-bedrock layer do not need to blend with old chunks;
  only terrain/surface blending matters. A cave or noise tunnel that stops at an already-explored chunk's border is fine.

## 13. Ore balance by height and air exposure, the Deep biome (user, 2026-10-28)

User goal: the normal world (0..256) stays best for strip mining diamonds (traditional y 11). The below-bedrock region
(-128..0) is about exploring dangerous caves - custom caves, stronger mobs (later imported mobs) - for *slightly* better
diamond rates, but only on blocks exposed to air, so strip mining down there does not pay. Below 0 is its own biome (one
biome for now; more deep biomes later).

**WG-G1 - ore curves + air exposure (M).** Per `OreSpec` (surface and `DeepConfig::ores`), all optional, absent = today:
- `curve`: piecewise-linear points (y -> relative density) inside `min_y..max_y`; vein heights are drawn from it
  (inverse CDF, the chunk's random), so the rate can be shaped across Y (e.g. a peak at y 11, a tail, a second band).
- `exposure { exposed, hidden }`: multipliers per ore block: a block with air (cave, ravine, cavern, lake air) on any of
  its 6 sides counts as exposed. Ores are placed in population, after carving, so exposure is known. Implementation: veins
  are attempted `count * max(exposed, hidden)` times, and each block is kept with probability `multiplier / max`; the
  expected rates are exactly the multipliers, deterministic with the chunk's random. Liquids count as exposed? (option,
  default no: water/lava-filled caves don't count).
- World Studio: the ore editor gets a rate-vs-Y chart with draggable points (the F3 curve widget) and an **ore stats**
  tool: over N chunks of the seed, ore blocks per y, exposed vs hidden, and two numbers per layer the user balances by:
  diamonds per 1000 blocks strip-mined and per 1000 cave-wall blocks seen.
- Recommended deep defaults (tunable): deep diamonds exposed 1.5x the y-11 density, hidden 0.25x; surface ores vanilla.
  Vanilla config byte-identical.

**WG-G2 - the Deep biome + biome mob modifiers (M).** A deep world gets a default band rule `below 0 -> the_deep` (a
band biome: own spawn list, darker fog/sky, no surface decoration; editable like any band biome, more deep biomes later).
Per biome (band or column), optional `mobs { health, damage, speed, follow_range, knockback_resistance, spawn_weight,
elite_chance, elite { same multipliers } }`, applied at spawn through attribute modifiers with fixed UUIDs (the DMD 2.2
mechanism) and stacking with DMD (multiplicatively; recorded in wg-g2.md). Imported/new mobs come with the mod system.


## 14. WORLDGEN-FIX-B: user decisions (2026-11-22)
- **Rock rim at water (`ExtraCarver::dry_sides`)**: ON for every cave carver made by `ExtraCarver::new` (all cave presets, the deep carvers,
  new Studio carvers): a cell with water at one of its four sides is not carved, as the vanilla carvers skip any step touching water. A document
  without the key (a world made before) keeps the old carve, so an old world never changes under its chunks. Per-carver switch: the key
  `dry_sides` (Studio: "Rock rim at water" in each carver's rows); false turns it off for that carver. Frozen rows re-blessed (engine 1, new
  preset definitions): echoing-chasms 7, cheese-hollows 7, cavebuilder-swiss-cheese 7, cavebuilder-big-caverns 7, cavebuilder-long-tunnels 7,
  cavebuilder-echoing-chasms 7, deep-cavebuilder 12345 / 7 / 42, more-biomes+karst_spires 101, hollow-hills+hollow_hills 0,
  windcut-steppe+windcut_steppe 0, crevasse-glacier+crevasse_glacier 1.
- **Biome Size (grow)**: a bigger Size means bigger, never rarer, patches: each coarse cell is decided by a share draw (Weight is the share), so
  "rare but large" = low Weight + high Size. Size 4 gives a patch (the one a cell of the biome lies in) 13 to 15 times the area of size 1; under
  0.05% of its cells lie in patches under 16 cells. Rivers and the later layers were measured and need no extra protection: the small
  pieces left are river cuts (bridged in the statistics) and mountain-edge rings, both also in vanilla.
