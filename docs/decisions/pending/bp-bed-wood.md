# BED-WOOD: beds are wood (bp_bed_wood)

Status: landed on the backport branch, default on (backports are on by default). Queue id BED-WOOD (user 2026-11-04).

## What it does
- Switch `bp_bed_wood` (registry, Backports > Fixes, next world, server key `bp-bed-wood`).
- With it on, the bed (26) takes the planks' sound group (`wood`: `step.wood`, `dig.wood`, place `dig.wood`) for every sound the game plays for a block: step, fall landing, place, dig hit, break effect.
- An axe digs a bed at its tier speed (`tools::tool_speed`), as planks. Hardness stays 0.2 (1.6.4 and modern agree). A bed already drops for any hand (its material needs no tool), so only the speed changes.

## Decisions taken without the spec
- Sound group = planks (block 5), not a copy of numbers: volume 1, pitch 1, as modern `SoundType.WOOD`.
- Client needs the rule: flag bit 22 of `MCRS|Ext` v2 (the client predicts the dig speed and draws the sounds). The bit is new in an existing channel, so `mc_update::COMPAT` goes 14 -> 15: an older client would dig at 1.6.4's speed and hear stone.
- The client's break effect (`audio::block_break`) has no world at hand; it reads the process-wide set (`bp_ext::render::current()`), as the mesher does.
- Hand mining is unchanged (the speed is the vanilla hand speed), no new wear: an axe already wears 1 per block in 1.6.4 on any block.
