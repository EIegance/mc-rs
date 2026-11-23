# vox-cleric-summon (ALPHA, 2026-11-23)

Decisions the brief did not settle (all in `world/vox/minions.rs` constants, easy to change):

- Numbers are constants, not `villagers.properties` keys: lifetime 600 ticks, cooldown 1200, cast 30 ticks, 2 minions (3 at six or more hostiles), idle end 60
  ticks, enemy range 28, safe minimum 6. (Add keys if the user wants to tune them.)
- "Fight" = a guard of the village has a hostile mob as target, or the village's threat is in its `Strike` act; a hostile must also be near the village.
- "Keeps a safe distance": the Cleric only casts with no hostile within 6 blocks; it does not walk away by itself (the vanilla villager flee goals already do).
  It is not frozen while casting.
- Player targets use the existing H3 aggressor list (`rt.aggressors`: strangers that hit a villager; Ledger members are never listed; the grudge lasts 15 s).
  Hostile mobs come first, a player only when no hostile is within reach.
- Pigmen and endermen are not enemies (neutral until hit); creepers are.
- Minions are not saved: a chunk save skips them (they vanish with their chunk).
- A real zombie hit by a minion cannot hit back through its melee goal (it only takes player / villager targets, as vanilla zombies vs skeleton arrows).
- Protocol: metadata slot 29 (byte) for the minion flag and bit 18 of villager metadata 17 for the cast; `COMPAT` 50 (48 and 49 taken by ragdoll-v2 and integ-b31; another branch may also
  take 50).
- `gen_settings_doc.py` does not know the `.ext()` row method (broken before this branch): the SETTINGS.md row was added by hand.
- Review fixes (2026-11-23): minions drop no XP, call no zombie reinforcements, never get a revenge target on a hitter, shoot arrows that pass villagers / golems / minions / every player but their target; a cast ends when the cleric trades; spectator and creative players are never targets.
