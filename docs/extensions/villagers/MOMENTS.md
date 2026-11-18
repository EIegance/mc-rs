# VOX village-life moments

Status: code written 2026-11-17 on branch `vox-moments` (on top of `vox-threats`), **not compiled, not run**. No new setting: everything is
under `events.moments` (and `vox-village-life`); with it off no moment becomes due and no hook does anything.

Occasional scenes at the bell, each triggered by real state, told only by what the villagers do: where they walk, their pose, what is in the
hand. No text, no GUI, no new particles (rockets and the bell are the existing ones). Rules: `mc-core/src/vox_ext/moments.rs`; world side:
`mc-core/src/world/vox/moments.rs`.

## The moments

| Moment | Trigger (real state) | What the player sees | Window |
|---|---|---|---|
| Feast of thanks | A threat ended (`Act::Aftermath`) with no villager or guard lost, fewer than 3 animals lost and fewer than 12 blocks still broken | The evening after: everyone at the bell celebrating with the food of their trade in the hand (bread, pork, fish, apples, cookies), one rocket (no gifts, user 2026-11-17) | meal start .. 13500 |
| Vigil | A threat ended and a villager or a guard died | The evening after (the funeral of each death stays the existing gather event): everyone at the bell in the mourning pose with a torch in the hand, three low tolls | meal start .. 13000 |
| (subdued day) | A threat ended with nobody dead but the pens or walls paid | Nothing at the bell: no feast. The masons repairing the wall are the scene | - |
| Harvest dance | The moon week's rest day (new moon), and the bell chests hold clearly more food than at the last rest day (+25 % + 8 points, and 2 per adult) | In the gather: the village dances at the bell with food in the hand, one bell ring | gather |
| After the rain | The rain stops by day | The children (only they) run to the bell and jump about for 45 s; the adults go on with their day | now, 900 ticks |
| The master's day | A villager reached level 5 at the dawn evaluation | In the gather: the new master stands at the bell in its work pose with its tool, the others cheer; one rocket and the level-up chime | gather |

Guards never join (they keep their watch); bandit (hostile) villages have no moments.

## How it runs

- A moment is a show kind (8..12) above the alpha-2 ones, so the existing machinery does the walking: `vox_events_pick` -> `PHASE_EVENT` -> the
  walk to the villager's bell -> the part at the bell. As for every show, it plays only with a player within `events.show-range` of the bell.
- A moment never takes a major event's day: it becomes **due** (one per village, priority vigil > thanks > master > harvest > rain) and starts in
  its own window once the village's show slot is free, no threat is in its tell or strike, no alarm rings, and a player is near the village. A due
  moment waits 2 days (the harvest dance only its rest day, the rain only the moment it stops), then it is forgotten. So after a costly siege the
  funeral is at the gather and the vigil the same evening.
- A waiting moment is saved with the village (`VoxVillage::life`, key `Life`, villages file V5): the due moment, the answered threat and the harvest
  mark. The master is kept as its UUID and found again among the loaded villagers when the moment starts (not found: forgotten). A due rain is never
  saved. The step counters, the star and the rain mark are runtime (`VoxRuntime::life`). No packet changes, no client change (pose = the existing
  activity byte, the hand = equipment slot 0). A spectator is no audience for the start.
- **Defenders' prices (user 2026-11-17):** a player who kills a threat mob of a village (`rt.threat.mobs`) pays less at that village's traders: 2 % per
  kill, 6 % more when a villager stood within 8 blocks of the mob (saved), together at most 20 %, through the day after the last kill (1-2 days). Saved
  as `Defend` (name, last day, percent); pruned at the village dawn; folded into the personal step of the price (`explain::PriceFactors::with_defender`).
  No setting; part of `events.moments`.
- Cost: dawn = a few field reads per village; every 20 ticks one weather compare, plus one pass over the village records only while a moment is
  due or the rain just stopped; the show tick only for villagers standing at a bell. No Random draws.

## Hooks in shared files (each marked `VOX-MOMENTS hook`)

`village_data.rs` (20-tick step, dawn slot), `events.rs` (who joins; the part at the bell), `vox_ext/events.rs` (`window`), `show.rs`
(`tick_held`, `is_show_item`), `eval.rs` (level-up), `vox_ext/mod.rs` (`VoxRuntime::life`, the module), `world/vox/mod.rs` (the module).

## Tests

`vox_ext/moments.rs` (mood, windows, priority, steps, the saved life, the defenders' discount, harvest and rain rules, who joins and the hand) and `world/vox/moments.rs`
(6: aftermath -> thanks / vigil once, subdued / hostile / off, the start conditions, the rain, the master and the harvest, empty worlds).
Missing: a full walk test (villagers with a bell reach it and hold the bread); needs the arena-village fixture of `events.rs`.

## Ideas not built (for the user to pick)

- The player's deeds: children run to greet a well-liked player who returns after days away; a cured zombie villager is welcomed home.
- First night after a wedding: lanterns (torches in hands) on the walk home.
- A thunderstorm night: the neighbours of a child gather in its house.
- The feast of thanks only thanks players who fought (needs a per-player kill count in the threat state).
