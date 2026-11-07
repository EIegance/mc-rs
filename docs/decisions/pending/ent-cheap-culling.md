# GP-2b ent-cheap-culling (2026-11-07): the BE recipe applied to mobs (see gp2-be1.md)

**Measured** (user's farm spot, RD 20, Vulkan, PC, dist build, `entities` median 3.2 ms; 185 entities in view: ~150 drawn, ~27 skipped, 56 of them item frames / paintings):
verdict proofs 2.0 ms = model-part proof of a mob that stays in view 99 x 11.2 us (1.12 ms), hanging entities' proof 35 x 18 us (0.64 ms), crowded-section union proof
7.7 x 11 us (0.09 ms), the proofs that succeed (~27 of them, 7 us) 0.17 ms. Drawing (`render_entity`, main thread, the emulator draws on its own thread) 0.57 ms = 147 x 3.8 us.
The rest (loops, culler, TAAU note) ~0.65 ms. So 60 % of `entities` is proofs, 18 % is drawing, a failing proof costs 3 x a draw.

**Built** (same switch as the chests: `be_cheap_culling`, label now "Cheap Culling"; merged, not a new row, because the Vulkan page is full):
1. every mob proof (model parts, skip bounds, a hanging entity's bounds, the union of a crowded section) costs at most `occlusion::ENT_BUDGET` = 150 probes; a proof that
   runs out says "in view" (the mob is drawn although hidden: its draw, no pixel). Monotone in the budget (test), so nothing in view is ever hidden or skipped.
2. the answer is kept for the exact bits of the box that was proven, the eye bits and `Source::mask_epoch`. A mob that moved by one ulp has another box and is proven again;
   a stationary one costs a hash lookup. The table keeps this frame's and the last frame's verdicts (a walker's boxes are never asked twice; the BE table clears at 65536).
3. `Query::with_ent_cheap`, `hidden_entity`, `entity_proof` in occlusion.rs; the BE memo code is untouched. `MC_GFX_DIFF=ent_cheap_culling` (`be_cheap_diff.py --key
   ent_cheap_culling`, `--jitter` moves half the scene's mobs before every camera after a frame that kept their old boxes, `--check` proves every kept verdict again).

**Choices**
- Budget 150 from the sweep (farm, RD 20, entities ms / skipped of ~27; full budget without a memo is 3.1 / 27): 0 -> 0.85 / 2, 50 -> 0.88 / 2, 150 -> 0.93 / 13,
  400 -> 1.06 / 15, 1000 -> 1.27 / 19, 3000 + memo -> 1.31 / 25. 150 = the same as for chests, keeps half the skips for the cost of 0.08 ms.
- Exact-box keys, no cell keys: with a capped proof of ~1.5 us a cell table would save ~0.2 ms at most in the farm and would have to prove a padded box (more failures).
- Most mobs of a pen stand still between frames (a standing mob has prev == pos, so its interpolated box has the same bits every frame): the memo alone, at the full
  budget of 3000, takes `entities` from 3.1 to 1.3 ms.
- GL keeps the old path (`vulkan_running()` in `Game::occlusion_query`). Nothing in packets, ids or worlds changed: no `COMPAT` bump.
