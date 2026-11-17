# Custom trees: the "Custom shape" base and the live preview (World Studio)

Alpha, 2026-11-16. Custom trees (WG-TREES) are the vanilla generators with bounded numbers (`mc-worldgen-config/src/custom_trees.rs`,
`mc-core/src/tree_custom.rs`). This slice adds a free-form base and a live preview. Vanilla bases are untouched: a custom tree with no
parameters is still the vanilla tree block for block (the `wg_trees` tests).

## The user's answers (2026-11-16)
- Wanted now: a shape builder, a live preview. Wanted next (slice T1, not built): more knobs on the vanilla bases, tree decorations.
- Preview: a live panel next to the tree's settings, 3 to 5 sample trees, regrown when a value changes.

## `TreeBase::Shape` ("Custom shape")
Document: `{"name": "t", "base": "shape", "height": [5, 8], "shape": {...}}`. The Studio writes the **full** `shape` (every number) and the
height when it creates the tree, so a later change to the defaults never reaches a tree already in a config (compat audit, item 6). A `shape` tree
without a `shape` key is a validation error; an old file that has one still grows from the FROZEN v1 table (`TreeShape::frozen_v1`, a literal
checked by a test, never `Default`). Unknown keys are refused. The ordinary tree parameters apply: `height` (trunk logs, 3 to 32), `log`,
`leaves`, `soil`, `weight`. Other bases have no `shape` key and load unchanged (no format bump).

| Group | Key | Meaning (default) |
|---|---|---|
| trunk | `thickness` | 1 or 2 (2 x 2) (1) |
| | `style` | `straight`, `bent`, `forked` (straight) |
| | `lean_angle` | bent: lean above the bend; forked: lean of each top; 0-60 degrees (30) |
| | `bend_height` | bend / fork height as a fraction of the trunk, 0.1-0.9 (0.5) |
| | `tops` | forked: 2 or 3 (2) |
| | `random_lean` | whole trunk leans 0..N degrees toward a random side, 0-30 (0) |
| branches | `count` | `[min, max]` 0-12 ([0, 0]: none) |
| | `length` | `[min, max]` blocks, 1-10 ([3, 5]) |
| | `angle` | degrees up from horizontal, 0-80 (35) |
| | `start` | lowest start as a fraction of the trunk, 0-0.9 (0.45); the rest spread up to the top |
| canopy | `shape` | `sphere`, `blob`, `cone`, `umbrella`, `droopy`, `layered` (blob) |
| | `radius` | `[min, max]` blocks, 1-8 ([2, 3]) |
| | `height` | rows of leaves, 1-16 (4); an umbrella has 1-3 |
| | `density` | share of leaf cells that grow, 0-1 (1); the core around the trunk top always does |
| | `at_branch_ends` | a canopy 3/5 the size on every branch end (false) |
| roots | `roots` | `none`, `flare` (logs round the foot, 1-2 high), `exposed` (3-5 root logs over and into the ground) |

Notes
- Branch and root logs lie along their line with the 1.6.4 log axis bits (4 east-west, 8 north-south, 0 up); a custom log block other than
  17 keeps its metadata.
- Droopy: strands of leaves hang 1-4 blocks from the edge columns of a blob.
- The generator draws from its own `JavaRandom` seeded by one `nextLong` of the decorator's, so the same seed grows the same tree and
  vanilla trees see no change.
- Space: the trunk (and the ground under its foot) must be clear or the tree does not grow; a branch that meets a solid block ends there;
  leaves never replace solid blocks.
- Size cap: trunk 32 logs, every block within 7 blocks of the foot horizontally (a leaning trunk is scaled to stay inside; a population loads the 2 x 2 chunks around a foot 8 to 23 blocks in, so a tree never leaves them and grows the same whichever way the world was explored), 3 below the
  foot (2026-11-17 fix: was 12, which loaded neighbouring chunks and made trees depend on the exploration order). A bigger canopy or branch is
  cut off flat at 7.
- Leaves farther than 3 blocks (through leaves) from a log that was actually placed (a branch cut by a solid block holds nothing up) get the
  "no decay" bit so a big canopy does not erode. The bit only goes on leaf blocks (18, 161), the log axis bits only on logs (17, 162).

## The preview (`world-studio/src/tree_preview.rs`)
Under each custom tree's rows: "Preview". 4 samples of the tree are grown by the real `place_custom` on a flat world (20 blocks apart,
each from its own seed) and drawn on a grass plate by the software rasteriser of the entity turntable. A value must rest 150 ms
before the samples regrow; "Another sample" reseeds at once. Drag to turn, wheel to zoom (the page does not scroll while the pointer is
on the preview), double-click to reset. Works for every base. Not the Vulkan 3D page: that scene belongs to its own window.

## Slice T1: more knobs on the vanilla bases and tree decorations (2026-11-17)

Every new field is optional; with all of them unset a tree is block for block the tree it was (tests: `mc-core/tests/wg_trees.rs`, `tree_t1.rs`).

### New knobs
| Key | Bases | Meaning |
|---|---|---|
| `leaf_radius` | + pine (1-6), giant jungle (1-5), big oak (2-4) | pine: the crown's widest layer (the vanilla draw is still made, so the rest draws the same); giant jungle: the top canopy ring (2); big oak: the middle layers of each leaf cluster (3, the ends one less) |
| `height` | + jungle bush (1-4) | the number of logs of the bush (vanilla 1); the leaves sit on the last log; a range of one number draws nothing |
| `leaf_keep` | every leafy base but the shape | the share of leaves that grow, 0-1 (absent = all). Dropped by a random of its own seeded from the *state* of the decorator's random: the tree and the random stay vanilla |

### Decorations: `decor` (any base, the shape and the huge mushroom included)
`{"decor": {"vines": {...}, "cocoa": {...}, ...}}`, a group absent = off; every number has a frozen default and the Studio writes all of them when a
decoration is switched on. They run after the tree grew, on the tree's own logs and leaves (the cells the tree's generator wrote, recorded as it
writes: no scan of the area), each from its own random (seeded from the random's state: nothing is consumed, the tree and the later trees are
unchanged), only within 8 blocks of the foot (always loaded in a population, so never cut at a chunk border). A base that grew no leaves (huge
mushroom, dead tree, fallen log) drops no fallen leaves; one with no logs drops no fallen logs.

| Group | Numbers (default) | What |
|---|---|---|
| `vines` | `trunk` 0.3, `leaves` 0.15, `length` 4 (1-10) | vines on free sides of upright logs above the first row; vines hanging from free leaf sides |
| `cocoa` | `chance` 0.2 | pods on the free sides of upright jungle logs (log 17, meta 3), from the third row up, at most 6 |
| `mushrooms` | `chance` 0.3, `kind` brown/red/both, `at` base/trunk/both | base: small mushrooms on the ground within 2 blocks (at most 6); trunk: mushroom blocks (meta 14) against the lower 4 rows (at most 4) |
| `snow` | `mode` cold/always, `chance` 1 | a snow layer on every leaf with air above it; cold = biome temperature 0.15 or less (the preview always shows it) |
| `fallen_leaves` | `chance` 0.4, `radius` 3 (1-6) | the tree's leaf block with the no-decay bit on the ground |
| `fallen_logs` | `count` 1 (1-4), `chance` 0.7 | logs of the tree's own block, 2-3 long, lying 2-4 blocks away on level ground |
| `base_block` | `block` 48:0, `radius` 1 (0-3), `chance` 0.6 | the block under the trunk always, the ring around it by chance |

The Studio editor shows the new rows under each custom tree ("Decorations"), and the preview regrows with them.
