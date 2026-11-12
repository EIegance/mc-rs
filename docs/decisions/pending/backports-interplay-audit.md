# Backports x vanilla systems: interplay audit (2026-11-11)

Read-only audit of the backport blocks / items (`mc-core/src/bp_ext/*`, `world/bp_*.rs`, `jukebox_auto.rs`, the client's
`remote.rs` prediction) against pistons, redstone, hoppers, explosions, fire, liquids, block updates, save/load, creative,
crafting, pathing and client prediction. No cargo run; every finding is from code reading. Ranked, most severe first.

## Findings

### 1. A removed or pushed powered observer leaves its output stuck on (HIGH, confidence high)
- Where: `world.rs:295-296` (`REMOVED_CALLBACK_MAP` has no 203), `world.rs:2471-2520` (`run_removed_callbacks`: no arm for
  the observer), `world/bp_observer.rs:77-95` (`observer_tick` / `observer_update_back`).
- Modern: `reference/modern/.../ObserverBlock.java:114-116` `affectNeighborsAfterRemoval`: a powered observer with its tick
  pending calls `updateNeighborsInFront` with POWERED false, also when it is moved by a piston.
- Scenario: observer -> stone -> redstone lamp, piston or torch on the side of that stone. Break the observer during its
  2-tick pulse, or push it with a piston while it is powered (flying machines, observer clocks next to pistons). The
  observer gives a strong 15 into the block behind (`redstone.rs:231-234`). Only the observer's own six neighbours are
  told (`update_neighbors` of the old cell, `pistons.rs:358-364`), so the stone's other neighbours are not.
- Effect: lamp stays lit, piston stays extended, torch stays off until some unrelated update. The observer is the first
  pushable block that strong-powers through a solid block. Vanilla's repeater breaks when pushed and has its own `onRemoved`.
- Fix: add 203 to `REMOVED_CALLBACK_MAP` and an arm in `run_removed_callbacks`: `old == 203 && old_meta & 8 != 0` ->
  `observer_update_back(wx, y, wz, observer_facing(old_meta))`. This also runs for the flags-4 write that turns the cell
  into a moving block (36). Test: an observer powering a lamp through stone, broken and pushed mid-pulse; the lamp turns off.

### 2. Switching a backport off breaks blocks that are already placed (MEDIUM, confidence high)
PLAN.md 2.1 / user answer 12 say a placed block keeps working with its switch off. Some of these placed variants do not:
- Floor and ceiling buttons (`bp_floor_buttons` off): `redstone_io.rs:184-206` falls back to the 1.6.4 wall-only test,
  so a button with meta 0/5/6/7 drops at the next neighbour update. `redstone.rs:166-167` stops a pressed ceiling button
  powering the block above it. `redstone_io.rs:96-104` sends a ceiling button's updates to y-1, not y+1.
- Levers and buttons on fences, walls and signs (`bp_post_mounts` off): `building.rs:47-53` `floor_mount_ok` -> `redstone.rs:1461,1481-1486`
  drops them.
- Wither rose: `entities.rs:2269` stops the Wither effect when `bp_wither_rose` is off, but the block stays.
- Effect: with a backport switched off, buttons and levers placed with it pop off as items and redstone builds stop
  working. Data loss in the user's worlds.
- Fix: gate only the placement (`mining.rs:960,973,1219,1242`) and the ways to get the block on the switch. Survival,
  shape, signal and neighbour updates should accept meta 0/5/6/7 and posts whatever the switch. 1.6.4 cannot make those
  states (buttons are only 1-4, and nothing floor-mounts on a fence), so vanilla worlds and the oracle stay the same. Or
  record that answer 12 covers only the new block ids.

### 3. Mobs walk into wither roses (LOW-MEDIUM, confidence medium)
- `world/ai.rs:706-760` `blocking_type_raw`: a rose is Plant material, so the cell is open (1) and the path goes through it.
  Modern mobs avoid wither roses (WalkNodeEvaluator gives them a damage path type; that file is not in `reference/modern/`,
  so check it before porting).
- Effect: animals and villagers near a wither-kill site wander into the roses and wither; pens next to rose decorations
  lose animals.
- Fix: return 0 (blocked) for id 204 in `blocking_type_raw`. No 1.6.4 world has id 204, so parity is unaffected. Because
  that changes the path memo key space (`ai/path_memo.rs`), gate it on `bp_wither_rose` or accept it.

### 4. Two sponges next to each other: the second does not absorb (LOW, confidence medium)
- `world/bp_sponge.rs:21-37`: `sponge_busy` makes every sponge that hears about the first one's removals return 0.
  Modern lets the second sponge run its own search inside the first one's `setBlock` loop.
- Effect: a sponge placed in a lake beside an existing dry sponge leaves the second sponge dry until water flows against
  it again. Cosmetic or puzzle-level only.
- Fix: queue the sponges that were refused while busy, and run them after the loop.

### 5. Process-wide load switches are shared by the integrated server and its client (LOW, confidence low)
- `net_client/mod.rs:842-845` sets `set_process_flags` and `set_keep_on_load(!announced.is_empty())` from the *announced*
  subset, which leaves out the server-only features. `host.rs:390-393` sets the same statics for the server, and the
  stamp mask is read once, at open.
- Effect: only if the in-process client ever gets `MCRS|Ext` (LAN host?). With only server-only backports on, the client
  would clear KEEP_ON_LOAD, and a stonecutter placed this session (not in the stamp yet) would be erased when its chunk
  reloads. Check whether the integrated client receives `MCRS|Ext`. If it does, keep server and client statics apart.

## Checked, no finding
- Pistons: `redstone.rs:749-768` (inverted detector immovable through its block entity like 151; rose breaks; glass and
  panes move), `pistons.rs:655-700` (observer landing pulse, powered arrival switched off).
- Observer: scheduled-tick dedup and `liquid.rs:371` dispatch, chunk-border index (`bp_observer.rs:54-75`), save/load of
  bit 8 + TileTicks, worldgen quiet writes, the jukebox / note block hooks, no conduction (`rails.rs:80`).
- Drops (`drops.rs:181-197`): explosions, water washing the rose, silk touch with colour (`mining.rs:577-610`), pick block
  (`pick_block.rs:63,103`), flower pot meta 12.
- Explosion drop-all one-shot flag (`explosion.rs:112,185`, `mobs.rs:2762`, `vehicles.rs:1010`): no leak to other sources.
- Stonecutter menu: shift-click room check, double-click collect, `allowed`, result counting (`menu.rs:1011,1073,1166,1366,1873`).
- Recipes (`blocks.rs:315-325`): no clash with 1.6.4 shapes; vanilla is tried first. Furnace + wet sponge + bucket
  (`redstone.rs:930`) is the modern rule.
- Jukebox automation: insert / eject / break stop the song (`block_use.rs:88-145`, `jukebox_auto.rs`); signal through
  `rails.rs:84`.
- Pane joins: collision, ray shape and mesher share `pane_joins` (`entities.rs:2073`, `explosion.rs:1013`, `special.rs:316`).
- Client prediction: backport block items go through the shared `client_item_use_on` with the announced set
  (`remote.rs:238,324,453`); the detector toggle is predicted as a use (`game.rs:2935`).
- Stats for ids 200+ are excluded (`stats.rs:268`); enchantments 61/62 have rows (`enchant.rs:103,143,156`).
