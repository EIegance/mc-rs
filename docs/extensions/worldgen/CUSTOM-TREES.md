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
- Size cap: trunk 32 logs, every block within 12 blocks of the foot horizontally (a leaning trunk is scaled to stay inside), 3 below the
  foot. A tree near a chunk edge may reach into the neighbouring chunks as the vanilla big trees do; keeping radius + lean + branch length
  to about 8 stays inside the chunks a population has loaded.
- Leaves farther than 3 blocks (through leaves) from a log get the "no decay" bit so a big canopy does not erode.

## The preview (`world-studio/src/tree_preview.rs`)
Under each custom tree's rows: "Preview". 4 samples of the tree are grown by the real `place_custom` on a flat world (20 blocks apart,
each from its own seed) and drawn on a grass plate by the software rasteriser of the entity turntable. A value must rest 150 ms
before the samples regrow; "Another sample" reseeds at once. Drag to turn, wheel to zoom (the page does not scroll while the pointer is
on the preview), double-click to reset. Works for every base. Not the Vulkan 3D page: that scene belongs to its own window.
