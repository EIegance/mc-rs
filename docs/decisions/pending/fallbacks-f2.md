# Fallbacks F2: simulation tolerance (decisions)

- `block::by_id` / `item::by_id` now answer the placeholder (`fallback::unknown_block_for` / `unknown_item_ref`) for ids above vanilla that this build lacks
  (blocks 174..4095, items 174..=255 and 2300..=32000). The old lookup is `block::registered` / `item::registered`. Those 61+ `expect("registered")` sites
  need no change. Vanilla gaps (block ids 1..173 without a block, item ids 422..2255, 2268..2299, > 32000) stay `None` as before.
- `registered` is used where "this build has it" is the question: the vanilla static arrays (`is_solid_render`, `is_translucent`, `uses_neighbor_light`;
  so the oracle "unregistered id" rows still hold: an unknown block is lit and culled like air, but collides as a solid cube), stats / modern_stats /
  loot / flat / pick-block / `give` / item-name parsing (enumerations and user input must not offer placeholders).
- Behaviour change on load (always on, no setting, as F1): a chunk of the server loader no longer erases unregistered block ids
  (`validate_block_counters` used `by_id`); they stay as the raw id and are saved back. Light opacity of an unknown block stays 0 (table arrays are the
  vanilla ones); a rolled-back server lights through it. Recorded as a known limit.
- A block entity of a placeholder block (`Chunk::add_block_entity`) is moved to `kept_block_entities` as its written NBT (re-serialised, contents and
  unknown item stacks kept; not the original bytes: the barrel's `Chest` round trip is byte-equal in the test).
- A pending tick of a placeholder block is never fired: `do_scheduled_ticks` re-queues it with `time = max(time, now + 1)`, so it is saved with the chunk
  (relative delay becomes 1 once it was due).
- A `Vox` compound with `V` above the build's version is kept raw (`vox_raw`) and written back untouched; `vox_villager_tick` does nothing for such a villager.
  A broken record of a known version is still treated as new.
- Not done here (F3/F4): packets for old clients, the client mesher (an unknown block is still invisible), item icon / name.
