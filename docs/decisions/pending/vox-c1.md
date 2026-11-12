# VOX WP-C1 (world runtime, everything except guards) - decisions

- **Where it lives:** `crates/mc-core/src/world/vox/{rules,poi,scan,schedule,food,eval,village_data,nbt}.rs`. The pure rules are in `rules.rs` (levels,
  decay, happiness, mourning, food points, the day's activity); WP-A's `vox_ext/{needs,levels,happiness}.rs` are their final home, merge by calling those.
- **Hooks (all start with `self.vox`):** `observers_saw` (POI index), `chunk_cache` unload, `World::tick` (`vox_tick`), `villager_ai_tick`, goal dispatch in
  `villagers.rs`/`mobs.rs`, `villager_die_hook`, `zombie_on_kill` / `zombie_convert_to_villager`, `entity_nbt` (the `Vox` compound), `host.rs`
  (`data/mcrs_villages.dat`, read after `set_villager_overhaul`, not overwritten when its version is newer).
- **One schedule goal** `Goal::VoxSchedule` (priority 2, controls 3), appended to a villager's goal list at its first VOX tick (`vox_ensure_goal`), so
  villagers made before the switch or loaded from a save get it too. Door-based vanilla mating is off while VOX is on; the vanilla stay-indoors still
  runs for a bedless villager at night.
- **Offers:** WP-A rolls them. C1 clears `Vox.Offers` and sets `Vox.Cycle` at the first dawn of a cycle (only for a villager that reached its job in the
  closing cycle) and on level up/down; the roll call is the one line to add in `eval.rs` (`vox_dawn_eval`, "the bi-daily cycle").
- **Village identity:** a `VoxVillage` is matched to the vanilla village by stored centre within radius + 16 (no `VoxId` in `villages.dat`); the record
  stores `center`/`radius` for it.
- **Claims** are read from the villagers themselves (a box query for another villager with that `job`/`bed`), not a registry, so a dead villager frees its
  claim at once; a villager in an unloaded chunk does not hold one.
- **Balance review applied:** 6 decor categories (lighting + window merged), room cells count by "block at y not a full cube, y+1 passable"; librarian shelves
  per librarian; L5 reached at H >= 60 and kept at 45; the first bad day only warns, later ones halve progress; a flag set on either of the last two days
  counts; a slept-through night (clock jump over the night) counts as slept; no dawn judgement for a villager that was not loaded at dawn.
- **Simplified for alpha:** the freedom check is a bed-rooted walk capped at 3,072 cells (a capped walk counts as open; ~1 ms); happiness has no jukebox or
  garden part yet and "attacks" are the vanilla village's attacker list; sharing moves the item directly (no thrown item); the food chest is a chest (54/146)
  within 8 blocks of the bell (barrels follow with WP-B's block entity); fish and meat points (3 / 4 / 4 / 3) are the designer's.
- **Pens:** at dawn, with the basic role met and a pair in the work area, a shepherd / fletcher / butcher / leatherworker adds one baby of the kind with the
  fewest (cap = advanced target + 2); a butcher at the cap slaughters one of a kind that has 3 or more and keeps the meat (cooked) in its inventory, which
  it stocks into the bell chest.
- **Not in C1 (C2):** guards (goals, targeting, patrol, morale, gear). `Prof::Guard` is never claimed; the Master's "1 guard per 12 villagers" needs guards, so
  with the guards part on L5 is unreachable until C2 lands (the part switch `vox_guards` off lifts it).
- **Open for the user:** the Ledger's validity (>= 40 effective floor cells and a bell within 16) is checked when a Consul claims it; later breakage of the
  room does not unclaim it. Kings/members are WP-D.
