# World generation and World Studio (`mc-worldgen-config`, the worldgen code in `mc-core`, `world-studio`)

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers three things that are one system: the **config crate** (`crates/mc-worldgen-config`, data only), the
**generator** (the worldgen half of `crates/mc-core`), and the **editor app** (`crates/world-studio`, exe `mc-world-studio`).
The server and the client are covered in [./server-and-net.md](./server-and-net.md) and [./client-and-render.md](./client-and-render.md);
the distant-terrain LOD that reuses the generator is in [./lod.md](./lod.md); content packs (`mc-content`) in
[./media-and-content.md](./media-and-content.md).

## 1. Purpose

The user asked (2026-10-26) for "the greatest world gen builder and customizer". The result is one extension, **World Generation**
(`world_gen` setting), made of:

* a serialisable **`GenConfig`**: every number the overworld generator reads, plus the rules of custom biomes, regions, caves,
  formations, features, trees and the Beta 1.7.3 mode. `GenConfig::default()` is exactly vanilla 1.6.4;
* a per-world **`worldgen/` folder** that stores every config version a world ever used, so old chunks keep the config that made them;
* **chunk blending** so a chunk made by config B next to a chunk made by config A has no seam;
* **taller and deeper worlds**: bounds `-128..512`, vanilla bedrock kept at y 0..4, a generated layer ("the Deep") below it, a high band above y 256;
* **vertical biomes** (band biomes in 4x4x4 cells);
* a separate app, **World Studio**, that edits configs on generated parameter pages with a seed map, a 3D preview and a side view, and
  that is turning into the modding tool (entities, spawns, structures, loot, textures, atmosphere) through content packs.

Binaries: `mc-world-studio` (from `crates/world-studio`, Windows-only app; it still compiles off Windows for the test VM).
`mc-worldgen-config` and the mc-core worldgen modules are libraries. Design rule from the user (CLAUDE.md rule 3): extension off = vanilla,
every vanilla golden stays identical; no compatibility with the original 1.6.4 client or world files is required for new work.

## 2. Where it sits

```
 mc-jvm (java.util.Random, deterministic math)
    |
 mc-worldgen-config  (types, canonical JSON + hash, validate, migrations, presets, store, packs, admin protocol)
    |            \_______________________________________________
    |                                                            |
 mc-core  (OverworldGenerator, blend, deep_gen, band_cells,   world-studio (mc-world-studio)
           chunk_bands, worldgen_ext, worldgen_upgrade,        also: mc-update, render-vk, mc-content, mc-model, mc-jvm
           beta/, lod_seed*)
    |
 mc-server (Host, worldgen_admin.rs admin socket), client (bands, biome channel, particles), server-manager, launcher
```

* `mc-worldgen-config` depends on `mc-jvm`, `serde`, `serde_json` (feature `float_roundtrip`: the hash needs exact float round trips) and `zip`
  (packs). It has no game dependencies. mc-core re-exports it as `mc_core::gen_config` / `mc_core::worldgen_ext`.
* `world-studio` depends on `mc-core` (the real generator), `mc-worldgen-config`, `mc-content` (packs, loot, atmosphere), `mc-model`
  (entity models), `render-vk` (Vulkan host for the 3D view; egui is painted by our own winit loop), `mc-update`, `egui` / `egui-winit` /
  `winit`, `rfd` (file dialogs) and `png`. No OpenGL (user decision 2026-11-01: Vulkan only).
* Users of the config crate: mc-core, mc-server, mc-content (`world.rs`: pack world gen part), the client (`ClientBand`, LOD seed), the
  Server Manager (World Gen page, preset list) and the launcher.

## 3. Module map

### 3.1 `crates/mc-worldgen-config/src` (about 21 000 lines)

| File | What it holds |
|---|---|
| `lib.rs` | module list and re-exports; the entry point for everything below |
| `types.rs` | `GenConfig` and its parts: `TerrainConfig`, `SurfaceConfig`, `LayerConfig` (biome table, zooms, `biome_sizes`, placements, rare variants, sub-biome rules), `CarverConfig`, `BiomeDecorator`, `DecorationRules`, `OreSpec`, `BiomeExtras`, `FeatureConfig`, `StructureConfig`, `DeepConfig`, `BandRule`, `BandBiome`, `BetaTerrain`, `BaseKind` |
| `document.rs` | `WorldgenConfig` (the file: `format`, `name`, `base` + keys), load / migrate / save, canonical JSON, content hash, `FORMAT_VERSION`, `MIGRATIONS` |
| `canonical.rs` | canonical compact and pretty JSON (sorted keys, shortest round-trip floats, `-0.0` written `0.0`), SHA-256 helper |
| `validate.rs` | `validate` / `validate_with(Context)`: range errors with the JSON path of the key; `is_generatable_block`, limits such as `MAX_EXTRA_CARVERS` |
| `store.rs` | `WorldGenStore`: the per-world `worldgen/` folder, versions, active pointer, frontier, `GenStamp`, `ENGINE_VERSION`, `ConfigLoader`, `BlendStatus` |
| `frontier.rs` | `Frontier`: bitmap of chunks that existed when a version was activated (`worldgen/frontier/vNNNN.bin`, magic `MCFR`) |
| `bounds.rs` | `WorldBounds` (`-128..512` max), `worldgen/bounds.txt`, one-way `upgrade` |
| `biome_registry.rs` | `BiomeRegistry`: name -> `u8` id (`biome_ids.json`); vanilla 0..22 fixed, custom 40..=254, never reused |
| `presets.rs` + `presets/*.rs` | built-in presets (`PRESETS`, 48 entries) and their builders (`wilds`, `peaks`, `hollows`, `range`, `volcano`, `chalk`, `fjord`, `frontier`, `lands`, `extra`, `kit`) |
| `pack.rs` (+ `pack/tests.rs`) | `.mcwg` / `.mcsp` world gen packs: deterministic zip, read limits, biome id remap (`plan_import`) |
| `admin.rs` | admin socket protocol (`AdminInfo`, JSON-lines messages, blocking client) used by the Studio's live mode |
| `layers.rs`, `graph.rs` | the layers model (terrain / cave layer stacks with masks and blend modes) and the older node graph it compiles into |
| `shaping.rs`, `surface2.rs`, `plateau.rs`, `cone.rs`, `height.rs` | per-biome density terms and surface rules, rock strata and distance conditions, mesa plateau, volcano cone and cavity, height advice |
| `regions.rs` | rare multi-biome regions (`RegionDef`), shore variants, river styles |
| `formations.rs`, `custom_features.rs`, `stamps.rs` | rock formations, the feature builder's primitives, sculpted stamps |
| `caves.rs`, `cave_kinds.rs` | cave builder: `ExtraCarver`, fills, deep stone mix; cheese / noodle / layered / tube / rift / geode / recipe carvers |
| `custom_trees.rs`, `tree_decor.rs`, `tree_shape.rs`, `decoration.rs` | custom trees (vanilla generators with parameters, free-form shape, decorations), per-biome decoration toolkit |
| `ores.rs`, `mobs.rs`, `decimal.rs`, `vanilla.rs` | ore curves and air exposure (WG-G1), per-biome mob modifiers (WG-G2), fractional weights (`PickTable`), the vanilla decorator table |

### 3.2 Generator in `crates/mc-core/src`

| File / dir | What it holds |
|---|---|
| `overworld.rs` | `OverworldGenerator` (port of vanilla `OverworldChunkGenerator`, parametrised by `Arc<GenConfig>`): `generate`, `generate_stages`, `generate_base`, vanilla carvers (`carve_chunk*`), `set_top` for tall columns |
| `overworld/blend_gen.rs` | chunk blending inside the generator: density mix, biome dither, beaches, river continuation, `CarvePlan` |
| `overworld/{shaping,graph_terrain,regions,interior,surface2,formations,custom_features,carve_amounts}.rs` | the config's custom-biome features at generation time (each only built when the config uses it) |
| `overworld/extra_carvers.rs` + `extra_carvers/` | the cave builder's carvers: caverns, noise caves, worms, cavity (volcano), fields, geodes, recipes, placement |
| `blend.rs` | `BlendContext`, `BlendSummary` (per-column summary of an old chunk), distance field, `blend_width` |
| `deep_gen.rs` | `DeepGenerator`: the pure generator of the Deep (y -128..-1) |
| `chunk_bands.rs`, `band_cells.rs`, `world/band_load.rs`, `world/band_biomes.rs`, `world/band_light.rs` | the extension bands in `Chunk.ext`, 3D biome cells and band rules, vertical loading, band light |
| `gen_config.rs`, `worldgen_ext.rs`, `worldgen_upgrade.rs` | re-export + `WorldGeneratorType` -> `BaseKind`; `WorldGenSetup` (open store, config, stamp, blend, bounds); the "upgrade / enable" flows with backup |
| `biome_layer.rs`, `biome_source.rs`, `biome.rs` | the GenLayer stack (`Kind::BiomeSize` etc.), the biome source, biome table; custom biomes added through `custom_biomes()` |
| `beta/` | the Beta 1.7.3 terrain generator (noise, climate, terrain, caves, population, `region.rs` for Beta-inside-a-region) |
| `tree.rs`, `tree_custom.rs`, `tree_shape.rs`, `tree_decor.rs`, `custom_feature.rs` | tree generators and their custom variants; the feature builder's shape engine |
| `perf/terrain.rs`, `perf/deep.rs` | raw terrain and the Deep's pristine sections made ahead of need on worker threads |
| `lod_seed.rs`, `lod_seed/`, `lod_seed_src.rs` | seedgen for LOD: distant terrain sections straight from seed + config, no `World` |
| `deep_beacon.rs` | DEEP-BEACON-2: a beacon at y < 0 counts as seeing the sky up to the Deep's bedrock ceiling |
| `world.rs` (`ChunkSource`) | the server's chunk source: generator, config, stamp, blend context, config loader, structures, Beta generator, `raw_cache` for the Studio |

### 3.3 `crates/world-studio/src` (about 57 000 lines, 83 files)

| Group | Files |
|---|---|
| Window and shell | `main.rs` (`App`, `main`, `Source`, `Action`), `vkhost.rs` (winit loop + egui on Vulkan, key/value storage), `shell.rs` (sidebar groups, search, undo history, help), `dock.rs` (docked layout, workspaces), `theme.rs`, `start.rs` (start screen, recent list), `draft.rs` (crash-recovery draft), `tour.rs`, `framelog.rs` |
| Document | `model.rs` (`Editor`: a `WorldgenConfig` with undo / redo, dirty flag, hash, issues; edits by JSON path), `schema.rs` (`Spec`, `Page`, sections; pages are generated from the config's own JSON), `ui_pages.rs` (`Op`, `Cx`, row widgets), `tweak.rs` (which preview each page drives), `problems.rs`, `checks.rs` |
| World / server I/O | `open.rs` (open a world folder), `live.rs` (admin socket client on a worker thread: `Cmd`, `Msg`), `pack_ui.rs`, `parts.rs` + `parts_ui.rs` (`.mcpart` import / export), `content_ui.rs` (Pack page) |
| Previews | `map.rs` + `map_ui.rs` + `map_overlay.rs` (2D seed map), `gen3d.rs` (3D generation engine), `view3d.rs`, `mesh.rs`, `voxel.rs`, `vk3d.rs`, `atlas3d.rs`, `camera.rs`, `look.rs`, `farfield.rs` + `farfeed.rs` (far terrain clipmap), `side.rs` + `side_ui.rs` (X-Y side view), `blend_preview.rs`, `profile.rs` (height profile of a biome), `flythrough.rs` (throw-away server + game window), `knob_preview.rs`, `block_preview.rs`, `tree_preview.rs`, `feature_preview.rs` |
| Edit pages | `surface.rs` (custom biomes + placement), `vertical.rs` (band rules + band biomes), `layers_panel.rs` (layer stacks), `shaping_ui.rs`, `curve_ui.rs`, `gradient.rs`, `caves_ui.rs`, `caves2_ui.rs`, `decoration_ui.rs`, `tree_decor_ui.rs`, `tree_shape_ui.rs`, `formations_ui.rs`, `features_ui.rs`, `interior_ui.rs`, `strata_ui.rs`, `stamps_ui.rs` + `sculpt.rs` + `gizmo.rs`, `rarity_ui.rs` (rarity simulator), `ore_g1.rs` + `ore_stats.rs`, `region_pick.rs`, `biome_preset.rs`, `biome_refs.rs` |
| Content pages | `structures_ui.rs`, `entities_ui.rs`, `loot_ui.rs`, `atmos_ui.rs` + `atmos_preview.rs` |
| Headless modes and tests | `regen_bench.rs` (`--regen-bench`), `survey.rs` (`--survey`), `exactness_fuzz.rs`, `audit_b_tests.rs` |

## 4. Main types and data flow

### 4.1 Config to chunk

1. **Config document.** `WorldgenConfig { name, base: BaseKind, gen: GenConfig }` (`document.rs`). `GenConfig` fields: `terrain`, `surface`,
   `layers`, `carvers`, `decorators`, `decoration`, `ores`, `biome_extras`, `features`, `structures`, and the optional additions `deep`,
   `bands`, `band_biomes`, `formations`, `custom_features`, `beta`. Optional additions leave the document and the hash while at their
   default (`skip_serializing_if` / strip functions), so a config that does not use them hashes exactly as before.
2. **Load.** `WorldgenConfig::load(text)` parses JSON, runs the migration steps up to `FORMAT_VERSION`, completes missing keys from the
   `base` preset (a 3-line file is a valid config), refuses unknown keys (`deny_unknown_fields`) and runs `validate`. Errors are `ConfigError`.
3. **Store.** `WorldGenStore::open(world_dir)` reads `worldgen/`; `active_config()` gives the config new chunks use; `add_version` /
   `publish` / `activate` change it (section 6).
4. **Setup in the game.** `mc_core::worldgen_ext::WorldGenSetup { store, config: Arc<GenConfig>, stamp: GenStamp, blend: Option<Arc<BlendContext>>, bounds }`.
   `mc-server`'s `Host` holds it (`Host.worldgen`) and builds the `ChunkSource` from it (`ChunkSource::with_config`).
5. **Generate a chunk.** `ChunkSource` -> `OverworldGenerator::generate(cx, cz)`:
   `generate_base` (density grid terrain -> biome ids -> band cells -> surface rules -> formations -> custom surface features -> strata) ->
   carvers (`generate_stages`: vanilla caves + ravines, the cave builder's extra carvers, per-biome amounts, custom cave features) ->
   `RawChunk { blocks, biomes, random_after, bands, meta }`. Population (`populate.rs`, `feature.rs`, `tree*.rs`, structures) then runs on the
   tick thread in vanilla order. With a Beta config the whole chain is replaced by `beta::BetaGenerator` + `world/beta_pop.rs`.
6. **Stamp.** The chunk gets `GenStamp { config: <16 hex>, engine: ENGINE_VERSION }` (NBT `MCRS.Gen`). A chunk with no stamp is a
   vanilla-config, engine-1 chunk (every chunk of a world that predates the extension).

### 4.2 One generator, parametrised

`OverworldGenerator::with_config(seed, Arc<GenConfig>)` is the only constructor the game, the perf workers, the LOD sampler and the Studio all
use (`new` = `with_config` with the vanilla config of a level type). Optional machinery is held as `Option<Box<...>>` fields (`shaping`,
`rules`, `strata`, `formations`, `custom_features`, `regions`, `interior`, `blend`, ...) that are `None` for a config that does not use them,
so the vanilla path is the old code plus a few `Option` tests (budget in `docs/extensions/worldgen/PLAN.md` section 7: <= +3 % raw gen).
The Studio's preview equals the server by construction: it calls the same functions (`exactness_fuzz.rs` checks this).

### 4.3 Chunk blending (WG-C1..C4)

Goal: a new chunk next to chunks an older config version made shows no seam.

* **Frontier** (`mc_worldgen_config::Frontier`): the set of chunks that existed when the active version was switched on, read from the region
  file headers only (location tables, no chunk decompressed). Stored once per activation in `worldgen/frontier/vNNNN.bin` and fixed
  afterwards, so blending does not depend on exploration order. New chunks of one version never blend with each other.
* **Blend summary** (`blend.rs`, `BlendSummary`): per column of an old chunk: natural ground height, water surface, ground block, biome, and the
  chunk's stamp. Built lazily from the chunk on disk, cached in memory and in `worldgen/blend/r.X.Z.bin`, never rebuilt.
* **Distance field** (`BlendContext::field`): for the 5x5 points of a chunk's density grid, the distance to the nearest *foreign* frontier
  column (another stamp). `MAX_BLEND_BLOCKS` = 96, `MIN_BLEND_BLOCKS` = 16, `SEARCH_CHUNKS` = 6. A chunk with none within range costs a few hash
  lookups and then runs the plain generator.
* **Mix** (`overworld/blend_gen.rs`): `density = lerp(new, old, w)`, `w = smootherstep(1 - d / W)`, `W = blend_width(|H_old - H_new|, MAX_SLOPE 0.5,
  BIOME_TERM 8)`. Old side = *exact continuation* (the old stamp's config is run for the same grid) when the old chunk is a pure product of a
  known version, else a *height proxy* from the summary. Biomes are dithered by a noise threshold; beaches only mid-transition; old river biomes
  continue while the old weight is above `RIVER_WEIGHT` (0.3), with a wider blend (`RIVER_WIDTH_MUL`); each carver start belongs wholly to the old or
  the new config (`CarvePlan`). A chunk generated inside a blend zone is flagged (`Chunk::gen_blended`, saved as `Blended` in `MCRS.Gen`): its
  stamp's generator no longer reproduces it, so only its summary describes it.
* **Automatic** (user decision 2026-11-14, PACK-AUTO-FRONTIER): whenever the active version becomes another one (pack added / removed / updated, Studio
  apply, "Activate previous", live publish) the frontier is taken by itself, before the world opens, off the tick thread.
* Caves and the Deep do not blend (user 2026-10-28): a tunnel that stops at an explored chunk's border is accepted.
* Quality is measured, not eyeballed: `crates/mc-core/examples/blend_quality/` and `tests/blend_quality.rs` (thresholds in `harness.rs`).

### 4.4 Tall and deep worlds

* **Bounds** (`bounds.rs`): `min_y` / `max_y`, multiples of 16, must contain `0..256`; at most 8 sections below (`min_y >= -128`) and 16 above
  (`max_y <= 512`). `WorldBounds::TALL` = `-128..512`. Stored in `worldgen/bounds.txt`; widening is one way (never narrows).
* **Chunk bands** (`chunk_bands.rs`): the core band (sections 0..15) stays the vanilla `Chunk.sections` array, untouched for speed and goldens.
  `Chunk.ext: Option<Box<ExtBands>>` holds the **deep band** (sections -8..-1) and the **high band** (16..31), sparse. `Chunk::get_block /
  set_block / section_at` take any y and branch once. A chunk with empty bands is saved exactly as a v1 chunk.
* **Format v2** (`chunk.rs`, `FORMAT_VERSION` = 2): `MCRS.Format`, `MCRS.Bands`, `MCRS.Heights` (u16 heights minus `MinY`), zlib blobs `MCRS.Deep`
  / `MCRS.High` left compressed until `Chunk::ensure_band`, `MCRS.Biomes3D` (cells), `MCRS.Gen`, `MCRS.DeepCfg`. Format 3 and up is refused.
* **Pristine sections are not stored.** Deep sections nobody touched are regenerated on load by `DeepGenerator::sections`, a pure function of
  (world seed, config's `deep` section, bottom). A section becomes stored when a block changes (dirty bit, kept even if empty again). High-band
  sections made by surface generation and population are stored normally.
* **The Deep** (`deep_gen.rs`, stages in order): stone from the bottom to y -1; floor bedrock at the bottom (vanilla's rule upside down); the
  underside of the vanilla bedrock layer (irregular, `deep.ceiling_depth`; the y 0..4 layer itself stays as generated); caves and ravines (vanilla
  carvers with `deep.carvers` numbers and their own seed `carve_seed`, cells below `lava_level` fill with lava); stone mix (WG-F6); lava lakes; ores
  (WG-G1 ore curves and exposure: deep diamonds are placed so strip mining pays nothing, cave walls slightly more). Optional built-in ruins
  (`deep.ruins`). Every feature is order independent (carvers clipped to the chunk, lakes and veins drawn per chunk and applied to nine chunks).
* **Pins**: the Deep must not change under existing chunks. A stamped chunk follows its stamp's version; an unstamped chunk is pinned to the
  version active at its first load (`MCRS.DeepCfg`). Later pack swaps never re-roll it.
* **Tall surface terrain** (WG-D7): the density grid spans `terrain.max_height` (capped by the world top) with a per-column air early-out
  (`NOISE_BOUND` = 1.6); the lower part of a tall column is the vanilla shape (`REFERENCE_ROWS` = 17). Vanilla columns (128) take the old loops.
* **Vertical loading** (`world/band_load.rs`): band states stored -> parsed -> awake -> asleep. Tickets wake a band (player within the load
  distance and near the band vertically, or a falling block / piston / redstone ticket). Entities and ticks of a sleeping band are saved dormant.
* **Protocol v2** (`MCRS|Proto2`, `mc-net/src/proto2.rs`, packet ids 240..247) carries band sections and y-wide block changes; vanilla-bounds
  worlds send v1 packets only. Details: [./server-and-net.md](./server-and-net.md). The client's section grid follows the world's bounds
  (`Game::sync_span`): [./client-and-render.md](./client-and-render.md).
* Not converted on purpose: Nether, End and superflat generators; the vanilla y ranges of ores, lakes, dungeons and springs in the core band.

### 4.5 Vertical biomes

`band_cells.rs`: a column keeps its 2D biome; a chunk may also hold **cells**, per 16-block section a 64-entry palette (4x4x4 cells) naming a
*band biome* where the cell differs from the column biome (`NO_CELL` = 255). `band_cells::evaluate` is a pure function of the config's rules, the
column biomes and the terrain surface heights, so it is identical in the game, the perf workers and the Studio. `GenConfig::bands: Vec<BandRule>`
(`below`, `above`, `where_surface_above`, `parents`; first match wins) names band biomes defined in `GenConfig::band_biomes: Vec<BandBiome>`
(colours, climate, surface blocks, decoration, spawn lists, optional terrain shape and mobs). `World::biome_at(x, y, z)` reads cells and falls
back to the column biome. The client receives definitions and cells over `MCRS|Biomes` v2 (`mc-net/src/biome_channel.rs`, `mc_core::client_bands`).

### 4.6 The Deep (what a newcomer must know)

"The Deep" is the user's name for the world below y 0 in a tall world. It is also a band biome, `the_deep` (`BandBiome::THE_DEEP`; added by
`GenConfig::ensure_deep_biome` as rule `below 0 -> the_deep` with the next free id from 40 when no rule reaches below 0). **User rule (2026-11-06,
11-10): the Deep's void dust (the `depthsuspend` particle in every air cell below y 0, `crates/client/src/particles/display.rs`) and its fog
particles are wanted. Audits must not remove or thin them.** The eased fog edge (`depth_fog.rs`, DEEP-FOG-EDGE) is part of the same look. The
biome atmosphere may replace the dust only through an opt-in profile flag (`replaces_void_dust`). Related Deep rules in other crates: Deep Hunt,
No Deep Portals, Deep Mob Caps (settings in `mc-settings`), beacon sky rule (`deep_beacon.rs`).

### 4.7 Beta 1.7.3 mode

`GenConfig::beta: Option<BetaTerrain>` (empty struct for now; absent = 1.6.4). The whole world is then made by `beta::BetaGenerator` (terrain, caves,
population with Beta's `java.util.Random` draw order, 11 `beta_*` climate biomes from `BandBiome::beta_set`, ids 40..=50), 128 blocks tall, structures
off. Preset `beta-1.7.3` is exact (goldens from a Beta harness; spec `docs/extensions/worldgen/BETA173.md`). `beta/region.rs` (WG-BETA-2) uses the same
generator as the *interior of a region* of the 1.6.4 world, shifted one block down so Beta's sea meets ours; the edge band blends densities per block.

## 5. Threading and timing

* **The generator is `!Send`** (its `Random` is an `Rc<JavaRandom>` shared with population). Every thread that needs one builds its own
  `OverworldGenerator::with_config`. `generate` is a pure function of (seed, config, position) except that it leaves the generator `Random` state,
  which population reads; the perf layer's worker result carries that state and the tick thread copies it in when committing the chunk
  (`perf/terrain.rs`).
* **Server:** population, structure scans, blending lookups and band loading run on the tick thread. Terrain workers (`perf/terrain.rs`) and Deep
  workers (`perf/deep.rs`) run ahead of need; a result made for a config that is no longer the column's (a pin or swap since the submit) is dropped and made inline.
* **Admin socket** (`mc-server/src/worldgen_admin.rs`): connection threads parse, authenticate and queue jobs; the thread that owns the `Host` runs them in
  `AdminServer::poll`, between ticks (`JOBS_PER_POLL` = 8). So `activate` takes effect for the very next chunk and never races generation.
* **LOD seedgen** (`lod_seed_src.rs`): worker threads (setting `lod_seed_threads`: Auto = cores / 4, 1 to 6; manual 1 to 16), below-normal priority, nearest first;
  the frame thread only queues wanted nodes.
* **Studio:** UI thread (winit + egui + Vulkan paint callbacks); 2D map worker pool (cores - 1, 1..8, epoch-cancelled); `Gen3d` raw-chunk pool plus one
  population thread; mesh worker pool; far-field workers (cores / 2, 1..8); one profile worker; one live-connection worker thread; a pack worker. Nothing
  heavy runs on the UI thread. Stale work is dropped by **epochs**: every change of the generation inputs bumps an epoch and results carry their job's epoch.
* **Determinism:** worldgen modules carry `#![deny(clippy::disallowed_methods)]` (no platform libm; use `mc_jvm::det_math`). New procedural choices use
  SplitMix64 hashes of (world seed, owner id, index, lattice cell), never the generator `Random` (PRESETS-2 section 1). Windows client and Linux server
  must generate the same blocks; the frozen goldens run on both.

## 6. Files, formats and versioning

### 6.1 The per-world folder (`<world>/worldgen/`, `store.rs`)

```
engine.txt                    generator engine version that wrote the folder
versions/0000-<hash>.json     every config version, immutable, canonical-ish pretty JSON (file name = number + 16 hex hash)
active.txt                    the version new chunks use ("0001-<hash>")
biome_ids.json                the biome id registry
bounds.txt                    min_y / max_y (two key=value lines); absent = vanilla 0..256
history.log                   one line per version made / activated
frontier/v0001.bin            chunks that existed when that version was activated (magic MCFR, format 1)
blend/r.X.Z.bin               cached blend summaries (written by mc-core)
stamps/<sha256>.stamp         sculpted stamps a config names (WG-T3)
upgrade.txt                   marker written last by the upgrade flow (its presence refuses a second upgrade)
admin.json                    server only: loopback port + token of the admin socket; rewritten at every start, removed on stop
```
Writes go through a temp file and rename (`write_atomic`). A world without the folder generates vanilla and stamps nothing.

### 6.2 Config format and hash

* `FORMAT_VERSION` = 3, `BASE_FORMAT` = 1, `FIRST_FORMAT` = 1 (`document.rs`). A config is **written in the oldest format that holds it** (`WorldgenConfig::format`):
  1 normally; 2 when it uses the lake switches (chance 0 or per-biome lake chance); 3 when it uses per-biome cave / ravine amounts or the per-biome surface
  ruins switch. An older build then says "made by a newer version" instead of misreading a value. `MIGRATIONS = [v1_to_v2, v2_to_v3]` are no-ops today
  (the new keys are simply absent in old files); `from_value_with_migrations` is the hook.
* **Content hash**: SHA-256 of `hash_input()` (format + generation keys, `name` and `base` excluded, defaults stripped by `strip_defaults`, graph editor
  positions stripped); the version stamp is its first 16 hex digits. Vanilla is `15e51225ee32624c` (`tests/config.rs`). Renaming a config keeps its hash.
  `matches_stored_hash` also accepts the short-lived form that kept `deep.ruins: false`.
* `version_file_json()` (SAVE-AUDIT 1115) writes only keys the config really sets, so an older build still opens a world that does not use a newer key.
* **Rule for adding a field**: optional with `#[serde(default)]`, `skip_serializing_if` while default, stripped from the hash while default. Then no old hash,
  stamp or pack changes and no format bump is needed (a bump only when an old build would misread the value).

### 6.3 Engine version and frozen goldens

`ENGINE_VERSION` = 1 (`store.rs`). Once a version has generated chunks, its output must never change. `crates/mc-core/tests/worldgen_frozen.rs` generates the
6x6 chunks around the origin, fully populated, for every preset and seeds 12345 / 7 / 42, and compares an FNV hash with `tests/data/worldgen_frozen.txt`
(226 rows; columns: engine, preset, seed, hash). A change fails with "engine vN output for preset X changed - bump the engine version (old worlds keep vN)
or revert". New rows (a new preset, a new engine version) are recorded with `WORLDGEN_BLESS=1`; blessing never overwrites a row of the same engine version.
Never edit rows by hand. `LEGACY_PRESET_IDS` keeps old preset definitions resolvable because their rows are pinned.

### 6.4 Packs

`.mcwg` (world gen) and `.mcsp` (content pack, superset, `pack_format` 2): deterministic zip (sorted entries, 1980-01-01 timestamps, deflate 6), data only,
nothing is extracted to disk. `.mcwg` entries: `manifest.json`, `config.json`, `biomes.json`, optional `preview.png`. Limits: pack 16 MiB / 32 entries plus stamps
(`.mcwg`), per-entry inflate caps, zip-slip names refuse the whole pack, a newer `pack_format` / `engine` / config format is refused. Import maps biome ids **by
name** (`plan_import`): a name the world has keeps the world's id, else the pack's id if free, else the lowest free id from 40; every reference in the config is
rewritten. `.mcpart` (Studio, `parts.rs`) shares single biomes, structures or loot tables. See `docs/extensions/worldgen/PACKS.md` and `docs/extensions/studio/CONTENT.md`.

### 6.5 Admin protocol (`admin.rs`)

TCP 127.0.0.1, one JSON object per line (max `MAX_LINE` 16 MiB), optional raw bytes after a response. First message must be `hello` with the token from
`admin.json` and `versions: [1]` (`PROTOCOL_VERSION` = 1). Commands: `world_info`, `version`, `chunks` (area, at most 256 chunks, gzip NBT frames), `publish`
(store, do not activate), `activate`, `events`; the Studio also publishes content packs (`PublishContent`). At most 4 clients.

## 7. Settings and extensions read here

| Key (`crates/mc-settings/src/registry.rs`) | Where | Meaning |
|---|---|---|
| `world_gen` (integrated name `worldgen`, server.properties `worldgen`) | `HostConfig.worldgen: Option<String>` (`host.rs`), `integrated.rs` | Extension on: a world with a `worldgen/` folder generates with its config and stamps chunks; a NEW world gets the folder with the chosen preset as version 0. Off (default): nothing read or written, no socket, no file. A world that already has the folder keeps playing with it ("a world with a `worldgen/` folder always plays with it", QUICKSTART). |
| `worldgen-preset` (dedicated only) | `mc_serve.rs`, `worldgen_ext::server_new_world_preset` | preset id, or a pack file name in `<server>/packs/`; an unknown name logs an error and uses `vanilla` |
| `worldgen-height` (`vanilla` / `tall`) | `HostConfig::worldgen_bounds` | bounds of a NEW world (`WorldBounds::TALL`) |
| `lod_share_worldgen` | server net | the server sends its config to clients so their seedgen LOD matches (`MAX_WIRE_CONFIG` 16 MiB) |
| `content_packs` | mc-content | packs with a world gen part become a new worldgen version |
| `deep_view`, Deep Hunt / No Deep Portals / Deep Mob Caps | client, server | Deep-related rules, not read in this crate |

Everything else (biome size, ores, caves, presets, bounds, bands, regions ...) is **data in the config**, not a game setting: the config is the setting, and the
Studio is its editor. The Studio itself is a tool and has no game settings row. The vanilla path with the extension off: `ChunkSource` generates
`GenConfig::vanilla(level type)`, `gen_stamp` and `blend` are `None`, bounds are `0..256`.

## 8. Entry points

* **Library:** `mc_worldgen_config::preset(id)`, `preset_ids()`, `WorldgenConfig::load`, `.validate()`, `.content_hash()`, `WorldGenStore::{create, open,
  add_version, activate, publish, ensure_frontier}`; `mc_core::worldgen_ext::{initial_config, WorldGenSetup, server_new_world_preset, pack_presets}`;
  `mc_core::worldgen_upgrade::{upgrade_world, enable_worldgen}` (backup zip + `worldgen/` folder; used by the Edit World screen, `mc_serve --upgrade-world
  <dir> [--preset <id>] [--range tall|<min_y>:<max_y>]`, the `/worldgen upgrade` command and the Studio's Open world).
* **`mc-world-studio`** (`crates/world-studio/src/main.rs`): `main` parses `--regen-bench <out.txt>` (headless bench) and `--survey <preset> <seed> [--size
  BLOCKS]` (headless: where a preset's places are), else opens the window via `vkhost::run`. Test and screenshot hooks are environment variables:
  `MC_STUDIO_SHOT=file.png` (screenshot and exit), `MC_STUDIO_SIZE=WxH`, `MC_STUDIO_PAGE`, `MC_STUDIO_TAB`, `MC_STUDIO_3D`, `MC_STUDIO_SEED`, `MC_STUDIO_PRESET`,
  `MC_STUDIO_WORLD`, `MC_STUDIO_SERVER`, `MC_STUDIO_LIVE=publish|activate`, `MC_STUDIO_SET` (edits), `MC_STUDIO_FLY_SHOT`, `MC_STUDIO_IMPORT_PACK`,
  `MC_STUDIO_EXPORT_PACK`, `MC_STUDIO_EXPORT_TO`, `MC_STUDIO_FRAMELOG`, `MC_STUDIO_JAR`, `MC_NO_FOCUS=1` (window opens without taking focus; test windows must never take
  focus). A screenshot or sized run starts from defaults, not from stored session state.
* **Opening things:** Open world (a closed world folder; checks `session.lock`; read-only while the game holds it), Open pack, New from preset (start screen),
  Connect to server (live mode via `<server>/worldgen/admin.json`).
* **Applying:** *Apply to this world* stores the draft as a new version and activates it (backup first, frontier taken); *Activate previous* undoes; live mode
  uses Publish and Activate. Details for players: `docs/extensions/worldgen/QUICKSTART.md`.

## 9. The Studio in more detail

* **Document model.** `Editor` owns the `WorldgenConfig`, undo / redo, dirty state and the validator's issues. Every edit is an `Op` on a JSON path
  (`Op::Set`, `Op::Many` for a page reset, `Op::Focus`), so pages are generated from the config's own JSON shape: a new `GenConfig` field appears at once,
  and tests fail until it has a `Spec` and a page (`every_field_has_a_control`, `ranges_match_the_validator`). Lists (rules, biomes, layers, carvers) are
  written back whole with one `Op::Set` so each change is one undo step. The functions that build edits are pure; drawing only calls them.
* **Pages** (`schema::Page::ALL`: Biomes, Ores, Caves, Lakes, Decoration, Structures spacing, Terrain, Sea level, Below bedrock, Vertical bands, Surface
  biomes) plus the content entries of the sidebar (`shell.rs`: Entities, Spawns, Structures, Loot, Textures, Pack, Stamps, Atmosphere) and the placement /
  layers / formations / features editors. Tooltips, vanilla value, range and unit on every row; Ctrl+F search; changed-only filter.
* **Previews.** 2D seed map (biome ids + height from the real generator; stage-aware: a `layers` change redoes everything, `terrain` redoes heights, ore or
  decoration edits touch nothing). 3D view: raw stage (terrain, surface, caves, ravines) on a worker pool, then Full (population through the server's own
  `World` + `ChunkSource::with_config` with `raw_cache` handing in the raw chunks); chunks beyond the central 32x32 are "Far" (terrain + surface only). Side
  (X-Y) view from the Deep's bottom to the top, coloured by the biome the server reads. Rarity simulator, ore stats (diamonds per 1000 mined blocks), height
  profiles, test bed (forces a biome over a whole area), fly-through (throw-away `mc_serve` + the game client). Mesher: face culling with a sky-visibility flood
  fill, ambient occlusion, texture atlas from the user's own jar (never committed).
* **Crash recovery** (`draft.rs`): a `draft.json` + `pages.mcsp` is written every few seconds while something is unsaved and offered after a crash.
* **Atmosphere (ATM-1..8):** `mc-content/src/atmos/` holds the pack formats (`particles/`, `atmosphere/`, `textures/particle/`), a seeded sim, 2-profile blend; the
  Studio page (ATM-5) edits emitters and profiles with a GPU preview; live apply (ATM-6) re-offers the changed pack to connected clients. ATM-4 (Vulkan full fog) was
  code-only when written; ATM-7 (light shafts, off by default) has a decision file; check `docs/QUEUE.md` for what has landed (unverified here).
  Hard rules: no pack or `biome_atmosphere` off = bit-identical picture; the Deep's dust and fog stay unless a profile says `replaces_void_dust`.
* **Toward the modding tool** (`docs/extensions/studio/PLAN.md`): content packs `.mcsp` carry entities (vanilla base mob + texture, scale, attributes, drops, sounds,
  spawn rules), structures from MCEdit `.schematic`, modern-style loot tables with 1.6.4-exact vanilla defaults, stamps, atmosphere. Data only until a mod system
  exists (no new block or item ids). Removing a used pack is safe (content falls back to vanilla).

## 10. Invariants and gotchas

* **Vanilla stays identical.** The vanilla hash, every row of `worldgen_frozen.txt` and the older pins (F2 / CAVES2 / T2 / T3) must not move. New features never draw from
  the generator `Random` or `World.random`; they hash world coordinates (SplitMix64). The one exception is `beta/`, which owns private `JavaRandom`s.
* **Chunk independent.** Every new field is a pure function of world coordinates, built per tile with a margin (interior distance: 128x128-cell tiles + `cap + 1`).
  A chunk made in two windows or orders must be byte identical; each feature has such a test.
* **A change of output needs `ENGINE_VERSION` bump** and blessed rows; changing deep generator code changes untouched deep sections of old worlds silently.
* **A new `GenConfig` field must strip from the hash while default** and be optional; else every stored version file and chunk stamp of existing worlds is renamed.
* **Biome ids are never reused** (a chunk stores ids). Custom ids 40..=254; the registry refuses when full. Pack import remaps by name.
* **Blending depends on the frontier snapshot, not on live disk state;** a blend summary is never rebuilt after a player edits an old chunk.
* **`dry_sides`** (WORLDGEN-FIX-B, user 2026-11-22): extra carvers made by `ExtraCarver::new` leave a rock rim at water; a document without the key keeps the old carve so old
  worlds never change under their chunks. Frozen rows were re-blessed for the cave presets.
* **Biome size** (`layers.biome_sizes`, `Kind::BiomeSize`): bigger means bigger, never rarer (a share draw per coarse cell: Weight is the share). Ocean, mushroom islands and
  land next to ice plains are never resized. Global `zoom_count` is a power-of-two step only.
* **The Deep's dust and fog are wanted** (section 4.6). Do not "fix" them.
* **Surface population is order dependent** near chunk borders (as in vanilla); the Studio's Full preview shows one valid order. Edits near the generator `Random` need care:
  `generate` reseeds it per chunk, and a chunk generated mid-population (cascade) reseeds it, as vanilla does.
* **Studio rules:** the Studio never writes a world the game holds (`session.lock`, `FRESH_LOCK` 60 s); pack imports read into memory only; test windows must never take focus.
  Publish / Apply save only what was sent (audit 1125).
* **Extension-off tests:** `vanilla` preset + vanilla bounds must behave like the base game; check `worldgen_ext.rs` and `worldgen_frozen.rs` after touching shared code.
* **Unconverted on purpose:** vanilla y ranges of ores, lakes, dungeons, springs in the core band; structure y checks stay in the core band (`HEIGHT_STATUS.md`).

## 11. Tests

Heavy jobs normally run on Linux VMs: `python -I tools/scripts/remote.py test -- --profile release -p <crate>` (commands: `docs/ref/COMMANDS.md`). Never run heavy work on the user's PC.

| Where | What |
|---|---|
| `crates/mc-worldgen-config/tests/` (config, store, store_safety, store_stamps, version_hash, version_file_forward, frontier, bands, biome_size, presets_a..e, regions, layers, trees, g1_ores, g2_deep, f1..f6, caves2, t2_graph, surf2, volc, interior_rise ...) and unit tests in `src/` (`pack/tests.rs`) | format, hash pins, migrations, store folder behaviour, validation ranges, presets round trip. `cargo test -p mc-worldgen-config --release`. `tests/data/old_world_nov5` is a stored old world. |
| `crates/mc-core/tests/worldgen_frozen.rs` + `data/worldgen_frozen.txt` | frozen output per preset / seed / engine (needs `WORLDGEN_BLESS=1` for new rows) |
| `crates/mc-core/tests/worldgen_ext.rs`, `worldgen_digest.rs`, `blend_world.rs`, `blend_gen.rs`, `blend_quality.rs` | extension wiring, blending, seam thresholds |
| `wg_d3_game_logic`, `wg_d4_bands`, `wg_d7_tall`, `wg_d8_deep`, `wg_d9_fuzz`, `wg_d9_size`, `wg_tall_320`, `deep_*` | the tall / deep world: game logic at the bounds, band sleep/wake, size budgets, fuzz at band edges |
| `wg_e1_bands`, `wg_bf1_band_features`, `wg_f1_surface`, `wg_f2_shaping`, `wg_f3_testbed`, `wg_f4_decoration`, `wg_f6_caves`, `wg_caves2`, `wg_g1_ores`, `wg_form`, `wg_region`, `wg_surf2`, `wg_layers`, `wg_t2_graph`, `wg_t3_stamps`, `wg_trees`, `wg_volc`, `wg_interior`, `wg_presets_*`, `custom_features`, `beta_world`, `wg_beta_*` | per-feature generator tests |
| `crates/mc-server/tests/worldgen_admin*.rs`, `wg_quick.rs`, `wg_upg.rs`, `pack_deep.rs` | admin socket, enable-on-existing-world, upgrade flow, packs |
| `crates/world-studio/src/*` (`#[cfg(test)]`, incl. `exactness_fuzz.rs`, `audit_b_tests.rs`, tests in each page module) | schema / control / validator agreement; Studio output == server output. `WG_FUZZ_CASES=500` runs more cases (default 25), `WG_FUZZ_SEED=<n>` another stream. `cargo test -p world-studio --release`. |
| `tools/scripts/wgbench.py` | runs `mc-core/examples/worldgen_bench.rs` (stage timings, records per section kind; `--vm` through `remote.py test`); hash column is identical on every machine, compare it first |
| `tools/scripts/blend_quality.py` | `cargo run --release -p mc-core --example blend_quality`: default 84 cases (3 seeds x 7 configs x 4 frontier shapes); `--quick` 4 cases; `--check` exits 1 over a threshold; report to `U:/mcwt/reports/blend-quality` |
| `tools/scripts/wg_gates.py [size\|perf\|fuzz\|client\|all]` | tall-world gates: region bytes (untouched tall <= +3 %, mined deep section 1-3 KB), chunk load / tick instruction counts, band-edge fuzzers (`--seeds 24 --steps 250`), client frame cost (opens a background window) |
| `tools/scripts/studio_bench.py` | runs `mc-world-studio --regen-bench` headless: time to first preview and after an edit for 12 / 16 / 24 / 32-chunk areas, before / after the dirty-region scheduler, plus far-field clipmap rows. Needs a `package_personal.py --no-bump --fast` build |
| golden files | only the oracle goldens (`oracle/golden/`, not committed) matter for vanilla parity; worldgen_frozen is Rust-vs-Rust and committed |

Perf judging (memory): judge server perf A/Bs by tick-thread instruction counts, not wall time. Client perf benches run at render distance 12 / 16 / 24 / 32.

## 12. How to add something

**A new numeric tweak or option on the config (most common).**
1. Add the field to the right struct in `mc-worldgen-config/src/types.rs` (or the feature's file) with `#[serde(default)]` and `skip_serializing_if` while default.
2. Teach `document.rs` to strip it from the hash while default (`strip_defaults` / `ADDED_KEYS`) and, if an old build would misread it, raise `WorldgenConfig::format()` and
   add a `MIGRATIONS` step plus bump `FORMAT_VERSION`.
3. Validate it in `validate.rs` with a path-named error; remap biome ids in `pack.rs` if it references biomes.
4. Read it in the generator (`mc-core/src/overworld.rs` or a submodule), holding the machinery as an `Option` that is `None` for configs that do not use it.
5. Add a `Spec` and a page section in `world-studio/src/schema.rs` / `ui_pages.rs` (the tests list what is missing); decide which preview it drives in `tweak.rs`
   (`Change` / `Change3d` stage awareness).
6. Tests: unit test in the config crate, a generator test (chunk-independent, vanilla unchanged), extend `exactness_fuzz.rs` `random_config` if it is a plain value.

**A new preset.** Add a builder in `mc-worldgen-config/src/presets/<name>.rs` (use `kit.rs`), a `PresetInfo` row in `PRESETS` (and `PLACE_PRESET_IDS` if it uses regions /
layers / formations / carvers), the id to `WORLDGEN_PRESETS` in `mc-settings/src/registry.rs` (a test in mc-server keeps the two lists equal), then run `worldgen_frozen`
with `WORLDGEN_BLESS=1` on a VM to record the new rows (new rows only), and add a preset test (`wg_presets_*`).

**A change of existing output.** Do not edit old code paths. Either gate the change behind a new config key that old documents lack, or bump `ENGINE_VERSION`, keep the
old code runnable, and bless new rows. Never overwrite a frozen row.

**A new Studio page.** Add a `Page` or sidebar entry (`schema.rs` / `shell.rs`), a `*_ui.rs` module registered in `main.rs`, build every edit as an `Op`, wire the preview in `tweak.rs`.

## 13. Presets (the user's places)

48 built-in presets (`PRESETS`, `presets.rs`). Older: `vanilla`, `vanilla-large-biomes`, `more-mountains`, `rare-diamonds`, `wild-caves`, `tall-mountains`, `beta-1.7.3`. Places
(`PLACE_PRESET_IDS`, 41): Dover coast `chalk-coasts` (white chalk cliff beaches, sea stacks, an arch); Teton style range `grand-range` (+ `-tall`); `volcanoes` (+ `-tall`:
cone, crater, hollow with ledges, lava deep down); mesa frontier `frontier`; `beta-lands` (Beta terrain as a rare region); `wonders` / `wonders-plus` (all regions together);
`more-biomes`, `fjordland`, `lush-grottos`, `lava-tubes`, `echoing-chasms`; PRESETS-C `jagged-peaks`, `stony-peaks`, `peaks-and-valleys`, `new-lands`, `winding-caverns`,
`cheese-hollows`, `underground-rivers`, `cathedral-halls`; D: `alpine-tarns`, `maple-ridges`, `terraced-hills`, `red-arches`, `basalt-shore`, `fungal-hollow`, `dune-sea`,
`ice-needles`; E: `cenote-jungle`, `hollow-hills`, `geyser-basin`, `windcut-steppe`, `crevasse-glacier`, `sunken-groves`. Presets named `*-tall` need a tall world. Region
rarity defaults are in `PRESETS-2.md` (about one Grand Range / Volcano per 50-80 km^2). `mc-world-studio --survey <preset> <seed>` finds the nearest region for a seed.

## 14. Further reading

| Path | What |
|---|---|
| `docs/extensions/worldgen/PLAN.md` | the master plan: blending, bands, protocol v2, vertical biomes, slice list WG-A1..F6, user answers (section 12), WG-G1/G2 (section 13), WORLDGEN-FIX-B (section 14); baseline stage timings |
| `docs/extensions/worldgen/QUICKSTART.md` | player steps: enable custom world gen on an existing world, change biome rarity, apply, undo |
| `docs/extensions/worldgen/PACKS.md` | `.mcwg` layout, read checks, id mapping, pack swaps, PACK-AUTO-FRONTIER, Deep pinning |
| `docs/extensions/worldgen/PRESETS-2.md`, `PRESETS-3.md` | layers model, regions, formations, volcano, Dover, Teton; the later presets and the domain warp |
| `docs/extensions/worldgen/BETA173.md` | Beta 1.7.3 generator spec and findings of the port |
| `docs/extensions/worldgen/HEIGHT_STATUS.md`, `HEIGHT_SITES.md` | what the tall / deep slices converted and what was left on purpose (generated site tables) |
| `docs/extensions/worldgen/DESIGN-TOOLS.md`, `CUSTOM-TREES.md`, `STRUCTURES-1.md` | stamps / sculpt tools, custom trees, built-in deep ruins |
| `docs/extensions/wg-biome-size.md` | global and per-biome size |
| `docs/extensions/studio/PLAN.md` | Studio as the modding tool: content folder, `.mcsp`, entities, structures, loot, UI refresh and 3D preview fixes, user answers |
| `docs/extensions/studio/CONTENT.md`, `LOOT.md`, `FEATURE-BUILDER.md` | content packs where-and-how, loot format, custom feature primitives |
| `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md`, `ATM-IMPL.md`, `VOLUMETRICS-RESEARCH.md` | per-biome particles and fog plan, slice instructions, research |
| `docs/decisions/pending/worldgen-fix-b.md`, `worldgen-audit-fixes.md`, `studio-audit*.md`, `atm-*.md`, `wg-perf-*.md` | decisions behind later changes |
