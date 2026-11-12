## D-pending: parity read items 1-3 (map unloaded chunks, creative armour, map centre Z)

What: items of `parity-read-items.md`.
- Item 1 (map over unloaded chunks): already fixed in the base. `maps.rs` `map_paint` calls `chunk_at` (loads or generates like
  `World.getChunk`) when the world has a chunk source and skips the pixel block only for a world without one; test
  `a_held_map_over_unloaded_chunks_loads_them_like_vanilla` (mc-core/tests/map_unloaded_chunks.rs). No assert/panic path remains
  for this (the remaining asserts in maps.rs are client map-packet validation, not reachable from a held map).
- Item 2 fixed: `ArmorItem.startUsing` in creative. New `World::player_equip_armor_use_item` (server `useItem`): the stack that
  `startUsing` emptied gets its old size/damage back (`creative_use_item_restore`), so the hand keeps the armour and the armour
  slot holds the copy. The client's own `useItem` has no creative restore, so `player_equip_armor` (client prediction) is unchanged.
  Probe `creativearmor` (oracle/java/server-src/oracle/ScenarioCreativearmor.java, suite worldcreativearmor), test
  `oracle_creativearmor` identical.
- Item 3 fixed: `getSavedMapData` centre Z = `Math.round(int spawnZ / int size)` (truncating int division, then round of the
  float) `* size`; X stays a float division. Probe `mapspawn` (spawn z 700, then -700; save data `mapnbt` compared too), test
  `oracle_mapspawn` identical.
- Left (not touched, probe needed each): 4 (bow released after its slot emptied: `item_in_use` is a slot index, 49 uses; needs the
  stack object), 5 (potion with unknown effect id), 6 (`ench_level` first-match), 7 (lenient `get_int`/`get_compound`, probably
  "vanilla crashes we do not copy"). Item 8 (2 MiB / depth 64 NBT net limit) is intentional.

Alternatives: restore inside `player_equip_armor` (rejected: the client's prediction must keep emptying the hand).
Evidence: both goldens captured deterministic (same sha256 on two VMs); both differential tests identical.
