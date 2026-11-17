# fix-tree-t1 (audit worldgen-new-code-audit 2026-11-17, package A)

- Shape tree reach 12 -> 7 (`MAX_SHAPE_REACH`): a population's foot lies 8..=23 into its 2 x 2 loaded chunks, so a tree within 7 (and a
  decoration beside it at 8) never loads a chunk and never depends on the exploration order. Canopy radius 8 and branch length 10 stay
  allowed in the config; whatever lies beyond 7 is cut flat. Existing Shape trees change shape (the cap was applied by clipping).
- Decorations read the cells the tree generator wrote (`tree::record_writes`, a thread-local log in `tree::set`, off unless a decorated
  custom tree grows) instead of diffing two 74k-block scans gated on loaded chunks. Every decoration read/write stays within 8 blocks of the
  foot (`DECOR_REACH`), plus the old loaded-chunk guard for saplings and the Studio (never trips inside a population).
- Shape trees place logs first, then leaves; the no-decay bit counts only the logs actually placed (`tree_shape::far_leaves`).
- The no-decay bit only on 18/161, the log axis bits only on 17/162 (wool leaves, plank logs keep their meta).
- `leaf_keep` on the jungle and swamp trees: a dropped leaf still draws the vanilla leaf's four vine rolls (no vine), so the decorator's
  random stays the vanilla one and the rest of the chunk is unchanged.
- Fallen leaves need a base that grew leaves, fallen logs one that grew logs (huge mushroom, dead tree, fallen log). The foot block refuses
  fluids, falling blocks, fire, portals and tile-entity blocks (`validate::is_unsafe_ground_block`).
- Studio: a tree with `problems()` shows "No preview: <field>: <problem>"; the shapeless-tree hover text no longer says it grows.
