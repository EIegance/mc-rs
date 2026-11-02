# observer-modern (BP-13 follow-up, user playtest 2026-11-02)

Reference: Mojang 26.3 client jar decompiled on the Azure VM (`~/mc-rs/reference/modern`, git-ignored; also `assets/.../blockstates/observer.json` of 1.11.2).

1. Dust: modern `ObserverBlock.shouldRedstoneWireConnectTo` = `direction == FACING`: a dust connects to the back only. Done in
   `World::wire_should_connect_to` and the client's `wire_connects_to`. Same in 1.11.2 as far as the user saw.
2. Arrow: the modern/1.11.2 model has `up` face `uv [0,16,16,0]`, so the arrow points to the model's south (the back) on top and bottom;
   the old table pointed it at the front. All arrow faces now take 180 degrees more. CONFLICT with modern: the user wants vertical observers'
   arrow faces to follow the placement yaw; neither 1.11.2 nor 26.x store anything for that (blockstate = facing + powered, x 90/270 only).
   Done as the user asked: a vertical observer placed looking east/west has metadata 6 (down) / 7 (up) instead of 0 / 1
   (`bp_ext::blocks::observer_facing` folds them back; every rule reads the folded facing). Old observers keep 0 / 1 (arrows N/S).
3. Chain into a sticky piston: cause was not scheduling. Our observer is a solid cube, so the observer before the last one powered it strongly
   and it relayed that to the piston beside it one pulse early (a 3-tick extended piston, wool pulled back). Modern: `Blocks.OBSERVER` has
   `.isRedstoneConductor(Blocks::never)`. Now `World::get_signal` gives an observer's own output only, and `is_conductor` (not `is_solid_block`)
   decides the dust climbing/crossing rules. Placement/attachment rules still treat it as solid. The client's generated dust-shape code
   (`block_renderer/generated.rs`) still uses plain solid for the diagonal climb over an observer (rare, cosmetic).
4. Landing: modern `PistonMovingBlockEntity` lands the block with `Block.updateFromNeighbourShapes`, which runs the observer's `updateShape` for all
   six sides, so an unpowered observer pulses on every landing (`World::observer_landed`, from both landing paths incl. the 0-tick finish).
   A powered one arrives switched off (`onPlace`) without a new pulse.
5. `mc_update::COMPAT` 8 -> 9 (metadata 6 / 7, dust rule): an older client would draw/connect them wrongly.
