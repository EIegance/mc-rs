# GP-2 BE-1 (2026-11-07): what w_blockent really is, and what was built instead of the native chest emit

**Finding (user's farm spot, 0.7.0 gnullvm, PC, 659 block entities a frame: ~515 drawn, ~144 skipped; 241-315 chests, 115-185 signs, 9 spawners):**
`w_blockent` 6.3 ms = 5.7 ms of the line-of-sight proofs (`occlusion::Query::hides_block_entity`, ~10 us for each of the 515 that
fail, 1.2 us for each of the 144 that succeed) + 0.3 ms of drawing (chest 0.31 us, sign 1.2 us, spawner 3.3 us, enchant table 2 us each).
The rest (update_chest_shapes 0.09, spawner list 0.01, Drawn::prepare ~0, occlusion query build ~0) is nothing.
A failing proof is 25 to 30 times the cost of the draw it could save, so the planned native chest emit (BE-1) can win 0.1 ms at most
(0.09 ms is all that chests cost now, on the emulator thread); it was **not built**. Chest pairing / ghost-chest risk stays untouched
(no change in `block_entity_render.rs`), so no ghost stress test was added either.

**Built: `be_cheap_culling`** (Performance > Vulkan Optimisations, Live, `MC_GFX_BE_CHEAP_CULLING`, Vulkan only, proposed default ON):
1. a block entity's proof costs at most `occlusion::BE_BUDGET` = 150 probes (the full one is 3000). A proof that runs out says "in view": the block
   entity is drawn although hidden (0.3 us, no pixel). The proof is monotone in its budget (test), so nothing in view is ever hidden.
2. its answer is kept per block entity while the eye bits and `Source::mask_epoch` stay (a standing player: no proof at all). The epoch is a global
   counter made again at every change of what `masks` reads (`replace`, window move, reload, `clear_world`, translucent resort handle, window sorted).
3. exact micro-changes in the proof (no switch, same answers): a per-query section lookup table, the footprint flags on the stack, `floor` without
   the library call (the baseline x86-64 target has no `roundsd`). Together 0.6 ms of the 5.7.

Choices: budget 150 from the curve (farm, no memo; w_blockent / BE skipped of 144): 3000 5.8 / 144, 1000 4.9 / 142, 400 2.8 / 137, 150 1.5 / 126, 0 0.7 / 103.
150 keeps 88 % of the skips for a quarter of the time. The graph rule (`entity_graph_cull`) still runs first and unchanged. GL keeps the old path
(`vulkan_running()` in `Game::occlusion_query`). The new scene `be_grid` was dropped again: a scene needs an oracle capture of its world (not run in this lane).
Entities have the same kind of cost (`entities` 2.7 ms: `Query::verdict` proofs); not touched here, same recipe would apply (open item).
Cross-build pitfall seen: `Query<'a>` must stay covariant (the lookup table holds raw pointers, not `&'a`).
