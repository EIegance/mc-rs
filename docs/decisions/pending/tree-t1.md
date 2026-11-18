# tree-t1 (alpha, 2026-11-17)
- Random of the new features: seeded from the **state** of the decorator's `JavaRandom` (it draws nothing), not from a `nextLong`. So `leaf_keep` and the
  decorations leave the vanilla tree and every later draw unchanged (stronger than "a Random of its own").
- `leaf_keep` (0-1, "Leaf density" in the editor) is a new key: the big oak's existing `leaf_density` (0.3-1.6) is the foliage thickness and stays. The shape
  base has its own `canopy.density`, so it does not take `leaf_keep`.
- Leaf radius on the pine: the crown's widest layer replaces the drawn width (the draw is kept); the crown has 4-5 layers, so a radius above 3 reaches 3.
- Jungle bush height = number of logs (1 = vanilla), leaves sit on the last log.
- Decorations find the tree's own blocks by scanning the area before and after the base generator (the difference); a leaf or log of a neighbouring tree is not
  decorated. Cost only when a decoration is on.
- Cocoa needs jungle logs (17, meta 3); no validator error otherwise (the row's tooltip says so).
- Small ground mushrooms may pop off in bright light (vanilla plant rule) at a later block update; the trunk ones are blocks and stay.
- Snow "cold" uses the biome temperature at the foot (<= 0.15), not the leaf height; the preview forces it on.
- Fallen leaves carry the no-decay bit (otherwise they would rot away).
- No `mc_update::COMPAT` bump: no new block, item or packet; config gains optional keys (an older engine refuses a config that has them).
