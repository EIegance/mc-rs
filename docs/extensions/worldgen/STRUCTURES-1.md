# STRUCTURES-1: built-in ruins (surface and the Deep)

The user's request (2026-11-12): small structures in the 1.6.4 style that are fun to seek and explore, nothing grand; some rarely
**below y 0** (the Deep, -128..0), some rarely on the surface; terrain-fitting, partly buried, decayed. Idea source: the removed
experimental "exposed stronghold" (a sunken courtyard of mossy, cracked stone bricks in a grassy hillside).

Everything is **data**: `crates/mc-core/src/structure/ruins/data/<name>.txt` (a text schematic: a palette and layers of characters,
format in `ruins/mod.rs`) and `<name>.json` (the same structure definition a content pack uses, `mc_content::structures::StructureDef`,
with the new `decay` and `void_block` keys). No vanilla `Random` is drawn: placement and decay are SplitMix64 hashes of the world seed
and the place (the WG-T3 rule); chunks are independent (a ruin that crosses a chunk border agrees on both sides, test
`deep_ruins_are_a_pure_function_of_seed_and_chunk_and_off_is_the_old_band`, `placing_chunk_by_chunk_equals_placing_at_once`).

## Switches (2026-11-15: worldgen options, no server settings)

User decision 2026-11-15: the ruins are **not** server / game settings that just generate; they are options of the world gen config
(World Studio, the pack's world gen part), **off by default**. The settings `surface_ruins` / `deep_ruins` (rows `surface-ruins`,
`deep-ruins`) are removed; a `server.properties` or `rust-extensions.txt` that still has the keys loads fine (ignored).

| Config key | Studio page | Default | What |
|---|---|---|---|
| `structures.surface_ruins` | Structures: "Surface ruins" | off | The four surface ruins join the structures new chunks can start (the packs' structures stay). |
| `deep.ruins` | Deep: "Deep ruins" | off | The deep generator stamps the four deep ruins (Deep and Tall worlds). |

One checkbox per set (the rarity is the ruin's own data: grid / chance in its `.json`, not a config knob). A key at its default is left out
of the version fingerprint and of the version files (rollback to an older build still opens the world); a version that enables a flag is a
new version, its ruins appear only in chunks that version generates (frontier / blend rules unchanged); existing chunks are never touched.
`ChunkSource` adds the built-in surface set to the packs' structures from the ACTIVE config (`apply_custom_structures`, also on a live
`switch_config`); with the flag off the set stays bound (so saved starts finish placing their pieces) but makes no new starts.

**How to turn them back on** (the server that generated ruins until build 0.7.13 had both on): open the world in World Studio, Structures
page > check "Surface ruins" and Deep page > check "Deep ruins", publish the new version (the live server takes it like any version); only
chunks generated afterwards get ruins. Decision note: `docs/decisions/pending/ruins-studio-only.md`.

## Engine additions (small, generic, unit-tested)

* `StructureDef.decay` (`mossy`, `cracked`, `crumble` + `crumble_max`, `vines`; `structure/decay.rs`): stone bricks go mossy / cracked,
  cobble mossy, walls mossy; a column loses 1..max of its top masonry blocks; air cells next to masonry grow vines (only where the world
  has air). Hashes of (seed, structure salt, world x y z): placing chunk by chunk gives the same ruin.
* `StructureDef.void_block`: a schematic block id that means "clear to air" even with `air: keep` (a pit dug into a hill while the hill
  stays around it). The ruins use 36 (the piston extension).
* The deep generator's stage 8 (`deep_gen.rs`, `DeepConfig.ruins`): the ruins of the chunk and its eight neighbours, clipped to the chunk,
  over the carved, mixed, ore'd column; bedrock is never replaced; metadata goes into the sections; chests and spawners are made when the
  band first materialises (`band_load.rs`), the chest filled from its loot table, and their section is stored from then on (an emptied
  chest never comes back pristine).
* `CustomStructures::with_more` / `ruins::with_surface_ruins`: the built-ins after the packs' structures (a pack key wins).

## The ruins

Sizes are width x height x length. "Spacing" is the temple grid (one start per region of that many chunks, at least `separation`
from its edge, with the region chance); deep ruins are a per-chunk chance. The deep rows `y_min` / `y_max` count from the band's
bottom (12 = y -116, 110 = y -18), kept 8 rows off the floor and 6 off the ceiling.

### Surface (grassy biomes: plains, forest, hills, taiga, swamp, jungle)

| Ruin | Size | Where / how rare | What |
|---|---|---|---|
| **Sunken courtyard** | 13 x 6 x 13, sink 3 | grid 48 / 16, 60 % of regions (one per ~770 blocks, 6 in 10) | A stone brick pit dug three blocks into the ground, a doorway in each wall, four pillars, walls one or two blocks above the ground and crumbling, a chest in a corner (dungeon loot). Mossy 30 %, cracked 15 %, crumble 55 % (up to 2), vines 12 %. |
| **Collapsed watchtower** | 7 x 9 x 7, sink 1 | grid 48 / 16, 60 %; plains, forest, hills, taiga; mirrored at random | A round cobblestone tower, door to the north, ladder up the south wall, a chest on the ground floor, the upper floors fallen on the east side, rubble at the foot. Mossy 35 %, crumble 50 % (up to 3), vines 20 %. |
| **Overgrown well** | 5 x 7 x 5, sink 4 | grid 40 / 12, 70 % | A cobblestone shaft four deep with water, a chest at the bottom (dive for it), fence posts and a wooden slab roof half gone. Mossy 45 %, crumble 50 %, vines 35 %. |
| **Fallen pillar ring** | 11 x 5 x 11, sink 1 | grid 48 / 16, 50 % | Eight stone brick pillars round a small altar (chiseled block + slab), the west pillar lying on the ground, a chest buried under the altar. Mossy 30 %, cracked 20 %, crumble 40 %, vines 10 %. |

Together about one surface ruin per 30 x 30 chunks (~500 blocks apart) in grassy land; none in deserts, oceans, mushroom islands.

### The Deep (any column of a Deep & Tall world whose version has `deep.ruins`)

| Ruin | Size | Chance per chunk | What |
|---|---|---|---|
| **Abandoned miner's camp** | 11 x 5 x 11 | 1 in 400 | A chamber cut into the rock: log posts, plank beams, a board floor in the sleeping corner, two chests (mineshaft loot), crafting table, furnace, torches, a rail line into a blocked tunnel to the south. |
| **Deep crypt** | 9 x 5 x 11 | 1 in 400 | A stone brick vault at the end of a short passage: two sarcophagi with headstones, iron bars beside the door, two torches, a **skeleton spawner**, a chest in the far corner (dungeon loot). Mossy 30 %, cracked 25 %. |
| **Flooded shrine** | 11 x 6 x 11 | 1 in 500 | A stone brick chamber with a round pool, a chiseled pedestal with a glowstone on top (its light shows in a cave), lily pads, doorways north and south, a chest in the floor under the pedestal. Mossy 40 %, cracked 20 %. |
| **Buried library alcove** | 9 x 5 x 9 | 1 in 500 | A room walled with bookshelves at the end of a passage: a table (fence + pressure plate) with two chairs, torches, cobwebs, a chest with the stronghold library's loot. |

Sum 0.9 % per chunk: one deep ruin per ~110 chunks (about one per 170 x 170 blocks of the band). They cut their own cavity into the
rock, like vanilla dungeons; the deep caves and caverns cross them often enough to find.

## Finding them

* The sites of a seed: `remote.py test -- --profile release -p mc-core --lib -- the_doc_seed_has_every_ruin_near_the_origin
  --nocapture` prints `[sites] builtin:<name> at (x, z)` (surface: the grid start's chunk centre; the ruin sits at the ground there)
  and `(x, y, z)` (deep: a cell inside the room) within 60 chunks of the origin for the seed in the test (`DOC_SEED`).
* Seed **20261112** (the screenshots' world: worldgen on, preset vanilla, height tall, both ruins options on in its config):
  surface (x, z; the ruin sits at the ground there): sunken courtyard **(472, 344)**, (408, -504); collapsed watchtower
  **(56, -456)**, (472, 24); overgrown well **(312, -216)**, (648, -440); fallen pillar ring **(56, 152)**, (264, -568).
  Deep (x, y, z; a cell inside the room): miner's camp **(8, -114, -120)**, (200, -102, -56), (376, -57, 24); crypt **(153, -74, -104)**,
  (232, -101, -55); flooded shrine **(24, -55, -40)**, (-8, -41, 328); library alcove **(-55, -55, 121)**, (121, -32, -71).
  With cheats: `/tp @s 472 ~ 344` and so on; a deep site needs digging down (or `/tp` with its y).
* `/locate` does not know the ruins yet (open).

## Screenshots

`U:/mcwt/reports/structures1/` (made by `tools/scripts/ruins_shots.py` with the cross-built client, seed 20261112):
* `courtyard.png` - the sunken courtyard at (472, 344), in a swamp: mossy and cracked walls, crumbled tops, vines, the four pillars.
* `pillar_ring.png` - the fallen pillar ring at (56, 152), in a hill valley: mossy pillars, the fallen one on the ground.
* `well.png` - the overgrown well at (312, -216), at a taiga edge: mossy rim, vines, half the slab roof left.
* `watchtower.png` - the collapsed watchtower at (56, -456), in a forest by a lake (partly behind a tree).
* The deep ruins have no picture yet: a bench-pinned client (`MC_BENCH_SPEC`) keeps the server-side player at the surface spawn, so
  the Deep under the pinned camera never loads (`miners_camp.png` and the other three show the surface). Their placement, chest loot
  and spawner are covered by `deep_ruins_are_a_pure_function_of_seed_and_chunk_and_off_is_the_old_band` and
  `a_deep_world_materialises_the_ruins_chest_with_loot_and_stores_its_section`; to see one in the game: `/tp @s 8 -113 -120` in the
  screenshots' world (seed 20261112, Deep & Tall, the miner's camp).

## Open

* `/locate ruin:<name>` (surface: the grid formula; deep: the chunk hash).
* More ruins are a `.txt` + `.json` pair and a line in `ruins/mod.rs`'s tables; a pack can ship its own with the same `decay` /
  `void_block` keys (the Studio's structure editor does not show the two keys yet).
* The deep ruins' data is part of the band's pure function: changing a `.txt` changes untouched deep sections of worlds that have
  `deep.ruins` (no `ENGINE_VERSION` bump while the feature is new).
