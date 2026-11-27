# LONGRUN-FIX-13 (audit packages P1 + P3)

**P1 dirty flag.** `Chunk::should_save` no longer has `|| self.ext.is_some()`. Chunks with bands follow the vanilla rule (dirty, or
entities at the last save; band entities count). The writes that change what is stored mark the chunk dirty: `Chunk::set_block`
(already did), the new `Chunk::ext_mut()` (sets `dirty`, used by every band_load site that changes persisted state: ruin tile
section, wake, sleep, park entity, dormant tick, diverted tick / entity) and `World::set_metadata` of a band row (`mark_dirty`).
Decision: I did NOT make `ext` private (about 30 test and reader sites; a rename only for them). The writes that are NOT marked on purpose:
DEEP-band light writes (a deep band's light is recomputed at load); a core or HIGH-band light write in a chunk with bands (`section_at_light_mut`, y >= 0) does mark the chunk dirty, because a high section is stored with its light and the wg_d9 fuzzer showed stale stored light after a reload; the light engine already marked the chunks it changed. Also not marked: the `touched` /
`wanted_at` bookkeeping (it runs every sweep), and band parsing / generation of pristine sections (deterministic: generated again).
Consequence: a ruin chest in a freshly generated deep band is saved because its tile placement marks the chunk dirty.

**P3.** `World::trim_observation_logs()` once per `tick_server`: each log of the audit (dropped_items, item_spawns,
spawned_falling_blocks, torch_burnout_log, portal_log, spawned_animals / villagers / witches / chest_minecarts, end_entities) keeps
the newest half past 1 << 16. `player_names` is pruned every 100 ticks, but only past 1024 entries, to the loaded players and ghosts
(an arrow in flight from a player who left reads the name through `player_names`; a bare "present players only" prune could break
that). Not done: `Net::former_eids`, `achievement_records` (P5, mc-server).

The wg_d9_fuzz save/load cycle marks the loaded chunks dirty before its second save (it compared against a rewrite of every chunk).
