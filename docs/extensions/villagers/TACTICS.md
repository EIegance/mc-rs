# Guard tactics: where a guard stands in a fight, and when it moves

Status: `vox-tactics` (Fable, uncompiled) finished on `vox-h3t`: compiled, rules and the hold-the-wall / watch / prune cases tested. Code: `crates/mc-core/src/world/vox/tactics.rs`.
User request (2026-11-16): guards that can "hold down the village by shooting arrows from walls or just holding a position. But not all the
time", "fun dynamic AI".

## Scope and the line to the bow rules

The bow rules (slice H3 on `vox-hard`: situational bows, which weapon is in the hand, the aimed pose, the arrow) are not touched and not
copied. Tactics only decide **position and moment**: stay, run to a place, wait, break off, linger. They read one fact from the bow rules,
"this guard can shoot now" (`World::vox_tactics_bow` = `archers::can_shoot_now`: a kit in the post store, the enemy 3.5-20 blocks away).

No settings (user 2026-11-16: "don't make each behavior a setting, just make it all a part of the same overhaul"). The tactics are on whenever
the villager overhaul's guards are on; no registry row or config key was added (none had been). The tuning numbers are the `const` block at
the top of `tactics.rs`. With the overhaul off every entry returns at its first line: vanilla, no Random draw made or skipped.

## The stances

A guard takes **one stance per engagement**, chosen when it gets a target, from what is true at that moment. Everything not listed is `Free`:
the attack goal's own chase, exactly as before.

| Stance | When (all must hold) | What the player sees | Ends |
|---|---|---|---|
| **Hold the wall** | can shoot; standing on its post (2.5 blocks); 3+ blocks above the enemy | The guard stays on its tower or wall, bow raised, turning with the enemy and shooting down. It does not come down to brawl. | Out of arrows (comes down, sword out); enemy out of sight 3 s (under the wall, behind a house); enemy climbed up. |
| **Man the wall** | the bell's alarm rings; can shoot; its post is high, within 24 blocks; enemy 10+ blocks away and further from the post than the guard | At the alarm some guards run *away* from the monsters, up to their posts, then turn and shoot. | Arrives (becomes Hold the wall); enemy within 5 blocks or going for someone else (turns and fights); 10 s. |
| **Stand the ground** | not out on patrol; within 8 blocks of its post (anywhere during an alarm); enemy 6-16 blocks away, about level, a monster that is coming for *this* guard; not a skeleton or witch unless the guard can shoot; **mood roll**: 40 % of engagements, 70 % during an alarm; always against a creeper when it can shoot | The guard plants itself, weapon up, facing the monster, and lets it come (shooting while it comes, if the bow rules give it a bow). Two guards at a gate may do different things: one waits, one charges. | Enemy within 4.5 blocks (the fight); the enemy turns on a villager (the guard charges to the rescue); the enemy walks away (the chase); 4-7 s (it advances). |
| **Fall back** | once per fight; below 30 % health (user 2026-11-17; a guard goes home at 25 %) with the enemy within 5 blocks, or a creeper within 6 blocks of a guard that can shoot; its post or the bell is 4+ blocks away and not behind the enemy | A wounded guard breaks off, runs to its post (else the bell, where others gather), and turns round there. A bow guard backs away from a creeper. | Arrives; 5 s. |
| **Watch** | the fight ended while it held a wall or its ground for 2+ s | The guard stays where it held for 3-6 s before going back to its round. | The time. |

Note (H3 finish): a guard with the bow out stands and shoots as soon as its target is in range and in sight (the ranged goal's skeleton advance of 20 ticks is skipped for
villagers), so a hold on a wall starts before the guard can walk off the edge.

## Why it is occasional, not constant

- **Situations are rare by themselves**: a wall hold needs a bow, arrows, a high post and the guard on it; manning the wall needs the alarm.
- **The mood roll**: `mood(guard, enemy, day)` is a hash, 0-99, fixed for that pairing on that day. The same guard stands against one zombie and
  charges the next; guards side by side differ; tomorrow differs again. No Random draw.
- **One stand per fight**: after a stand or a wall hold ends there is a 20 s cooldown; the fall-back is used once until 10 s without a target.
- **Events break stances**: the enemy turning on a villager, arriving, leaving, hiding, the arrows running out. A stance is always left towards
  the plain fight, never into another wait.
- Players: guards never stand and wait in front of a player (a player would exploit it); the wall and the fall-back apply.
- A patrol member out at night keeps the patrol's formation; only the fall-back applies to it.

## Cost (50-villager town)

- A villager without a target and without a record: one hash lookup per tick (`vox_tactics_tick`), nothing else.
- A fighting guard: every 10 ticks one O(1) situation build (two entity lookups by id, the alarm lookup, up to 12 block reads for the standing
  cell beside its post, one hash); while holding a wall one line-of-sight check through the existing per-tick cache. No entity query, no
  village scan, no path search beyond the walk helper's own budgeted one (`vox_walk_to`) for the two running stances.
- State: `VoxRuntime.tactics`, one small record per guard that fights or just fought; runtime only (a reload starts every guard free), pruned
  every 60 s.

## Hooks in shared files (each marked `VOX-TACTICS hook`)

- `world/mobs.rs`: (1) `vox_tactics_tick` after `vox_archer_tick`; (2) and (3) `vox_tactics_move` as the first branch of the pursuit chain of
  the ranged and of the melee attack goal (only the walk is replaced: look, strike and shot run on).
- `world/vox/guards.rs` `vox_guard_pick`: the watch cell.
- `world/vox/duty.rs`: `vox_alarm_here` made `pub(in crate::world)`.
- `vox_ext/mod.rs`: the field `VoxRuntime.tactics`. `world/vox/mod.rs`: `pub mod tactics`.

## Tests

Written (pure rules, in `tactics.rs`): each stance's triggers and non-triggers, each ending, the fall-back's once and its retreat point, the
creeper, the mood's spread over guards and days, overhaul off. Outlined (`TODO(first compile)` in the same module): the world-level cases (no
record for non-guards, a tower guard keeps its cell, the watch length, pruning, an unreachable post, a vanished target).

## Open

- First compile: see the report's list of unsure spots. No play test yet; the constants are first guesses.
- "High posts get bows first" is H3's delivery order (`vox_archer_posts`).
- Not built (ideas for a later slice): a guard that holds a *gate* cell (needs a cheap gate index), archers that leave the wall together when
  the last enemy is inside, a horn-less "rally" where free guards drift to the one standing its ground.

## User decisions 2026-11-18
- Guard arrows may hit a stranger player (the arrows still never hit villagers, golems or guards; Ledger members are passed). No pass-through change for players.
- A guard forgives a player about 15 s (300 ticks, like a vanilla golem) after that player's last hit on a villager or guard; each hit renews the grudge; death still ends it (`archers::AGGRESSOR_FORGIVE`).
- The grace period for new villages (no siege in the first days) stays as it is (the user likes it).

## User decisions 2026-11-22 (playtest 0.7.19 P19-V1..V5, branch vox-guard-fight-3)
1. **Creepers: never the sword.** A guard without a bow never strikes a creeper and never takes one as its target; it keeps out of the blast range and keeps fighting the
   other monsters. Only guards with a bow shoot creepers (D1 of 2026-11-21 stays; the combat review's "bait and stab" is declined).
2. **A lit fuse:** every guard steps out of the blast radius (9 blocks, straight back, one retreat cell for the whole fuse) and comes back once the fuse is out. An unlit
   creeper is a constraint on where a fighting guard stands, never a reason to stop fighting (`menace.rs`: only a lit fuse pulls a fighting guard away; a guard with no
   target still keeps 6.5 blocks from an unlit one).
3. **Every guard can use a bow** once the fletcher supplied one (a bow and arrows in its post store: `flag::ARCHER`). For a creeper, or a monster no swordsman can reach
   (high up, across water), the guards with a bow switch to it and shoot: such a monster with no bow on it yet is 24 blocks cheaper in their choice, and a bow guard that is
   not striking its own target hands it over for it (`combat.rs` `BOW_FIRST_BONUS`, `vox_guard_spread_keep`).
