# VOXA-FIX (villager audit 1127: F1-F4)
- F1: one `nearest_record` helper (smallest d2, ties to the lower index) behind `World::vox_record_nearest`; the 7 distance lookups use it with their old limit/metric. `vox_village_at` still re-centres the record it matched, now the nearest one.
- F2: in the due daily pass, a record no villager row maps to and whose centre chunk is loaded gets adults = guards = guard_morale = 0 and guard_watch / porters cleared. Happiness, tier, chronicle stay; unloaded records stay frozen. Caveat (accepted, spec): a loaded centre chunk whose villagers sit in not-yet-loaded neighbour chunks reads as empty for that dawn; the next pass restores the census.
- F3: `vox_guards_by_record` (one entity pass); `vox_patrols_muster_all` / `vox_patrols_dusk_all` replace the per-record loops. `vox_patrols_muster(cfg, vi)` / `_dusk` stay as thin wrappers (tests).
- F4: `vox_rt_prune_ids` at the start of the muster pass: squad_home, next_goto and threat.quota keep ids in entity_map; quota also only today's day.
- VOX off: none of this runs (all behind `self.vox`); no setting, no packet or format change, no COMPAT bump.
