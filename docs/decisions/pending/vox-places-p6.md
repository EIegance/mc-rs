# VOX places P6 (branch vox-places-p6): muster on seats, the hurt rest at home

1. **Muster seats.** `PHASE_MUSTER` at the guard's own bell now claims a heart seat like the garrison at an alarm (`vox_event_goto_as(.., muster = true)`: outer seats, Prio Role, never the bell
   or its floor, >= seat_keep from the bell). The goal's `goto` is that seat; in `vox_group_tick` a mustering member walks to its seat and stands there (the Centurion too: no slot formation
   behind the leader at the bell while mustering; the march formation of the patrol itself is unchanged). A full heart: the goal does not start (guard keeps its own pick), as for shows.
   A muster at a centre that is not the bell (village with no bell) is as before. Seat refresh/eviction runs like the show seats (`schedule.rs` `mine` list).
2. **Sick.** PLACES.md says "hurt (health below half) or sick: it goes home (bed)". Kept that threshold (`HURT_NOW`, below half; cleric heals below 50 % too), not "below max": a villager
   at 19/20 would idle for ever since villagers do not regenerate. New: `vox_sick_pick` (`attend.rs`): in the work hours a hurt villager (not a guard on duty, has a bed, walk home not
   given up) picks `PHASE_EVENT` to its bed (the same walk-and-stand the gathering's `Away::Home` uses) instead of its work. Rest = no work; it ends with the health (cleric, potion) or the
   hours. Healing rate untouched (open user question). Gather/meal/shows already sent the hurt home (P4, R1).
3. No COMPAT bump (runtime only).
4. town_bench dusk state (muster at 12000) re-recorded on purpose; the day and night-raid states are unchanged.
