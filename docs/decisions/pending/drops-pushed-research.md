# Drops pushed out of a kill chamber (FARM-DROPS-SCATTER) - research, 2026-11-10

Verdict: vanilla 1.6.4 behaviour, ported faithfully. Not the crowd push: `push_away_fused` only pushes
player / mob / boat / minecart classes (`crates/mc-core/src/world/mobs.rs:1294`), never items or orbs.

## Cause (vanilla path, our port)
1. The drop spawns at the mob's feet: `Entity.dropItem` -> `ItemEntity::new(b.x, b.y + offset, b.z)`
   (`crates/mc-core/src/world/entities.rs:1194`), a 0.25 box centred on that y (yOffset = height / 2).
   A mob standing in the hopper bowl has its feet at hopper y + 0.625, so the item's centre is in the
   hopper cell and its box (y+0.5..y+0.75) overlaps the 0.625 floor box.
2. Every tick `ItemEntity.tick` calls `noClip = pushAwayFrom(x, midY, z)` (vanilla `ItemEntity.java:64`,
   `Entity.java:1389-1406`; port `crates/mc-core/src/world/items.rs:34`, `items.rs:387-432`). It fires when
   the box meets ANY block collision box OR the centre cell `isFullCube`. A hopper counts as a full cube:
   `HopperBlock.addCollisions` ends with `setShape(0,0,0,1,1,1)` (`HopperBlock.java:41-53`), and
   `getCollisionShape` reads those bounds (port `entities.rs:2165`, id 154; `is_full_cube` at `items.rs:435`).
3. The push picks the nearest side whose neighbour is not a full cube (west/east/north/south/up; down is
   computed but never used) and sets 0.1-0.3 velocity, with `noClip = true`: the next `move` ignores all
   collisions. A crammed mob stands near a wall (x frac 0.3), so a side beats up (0.3 < 0.375) whenever the
   hopper's neighbour on that side is air, a chest, slab, sign, fence, water... The item then flies sideways
   through the hopper rim and the chamber wall. Once inside a full block it is pushed again every tick
   towards that block's nearest open face, so it tunnels outward until it reaches open air.
4. Even pushed up, the item only reaches the hopper's pickup box late: vanilla `HopperBlockEntity.getItem`
   takes items in (x, y+1, z)-(x+1, y+2, z+1) only (`HopperBlockEntity.java:232, 346`; port
   `crates/mc-core/src/world/hoppers.rs:850`); an item resting in the bowl (max y + 0.875) is not in it and
   relies on the push-up bounce to be collected.

## Modern behaviour (what fixes it)
- 1.13 (voxel shapes): the hopper's collision shape is its real bowl, so it is no longer a "full cube";
  the hopper sucks from its INSIDE shape (bowl, 2..14 x 11..16 px) plus the block above, so items resting
  in the bowl are taken (items on top of hoppers: fixed 15w41a). From memory of the modern code.
- Modern `ItemEntity.tick`: `noPhysics = !level.noCollision(this, box.deflate(1e-7))`, then
  `moveTowardsClosestSpace` only when actually inside a collision shape, testing neighbours with
  `isCollisionShapeFullBlock` (no "centre cell is a full cube" clause). Items glitching through solid blocks:
  MC-143403, fixed 19w14a; still open nearby: MC-184992, MC-184941, MC-255891 (bugs.mojang.com).

## Proposed extension (server-side, single-player switch, same default; user decides the default)
Row `bp_item_push_out` in Backports > Building (`bp(...)` + `.integrated("bp-item-push-out")`,
`crates/mc-settings/src/registry.rs`, like `bp_jukebox_automation` at line 1145), "Modern Item Push-Out":
1. `push_away_from` for items / XP orbs: trigger only when the (1e-7 deflated) box meets a collision box;
   a neighbour is "open" when its collision shapes do not cover the full cell (hopper, chest, slab: open
   only if the item fits; simplest: treat hopper / chest / slab / stairs as not-open neighbours).
2. A hopper is not a full cube for that test (bowl shape), and `hopper_pull_at` also takes items whose
   box meets the bowl (x+0.125..x+0.875, y+0.6875..y+1).
Off = today's code byte for byte. Draws: keep the one `nextFloat` per push so seeds stay comparable.

## Test scenario (mc-core unit test, both settings)
Flat world; hopper at (0,64,0) pointing into a chest at (1,64,0) (not a full cube), stone around the
hopper's other sides, a 1x1 stone shaft (0,65..67,0) above. Spawn 20 zombies in the shaft, kill each with
`attack` (or set health 0) over 200 ticks, then run 400 ticks. Assert with the extension on: every dropped
item is in the hopper / chest, none outside the shaft footprint. Off: record the escaped count (> 0 at
mobs placed at x frac 0.3) so the vanilla path stays pinned.
