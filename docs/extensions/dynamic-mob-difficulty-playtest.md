# Dynamic Mob Difficulty: playtest checklist (DMD-8)

Setup: a dedicated server with `mob-difficulty=true` in `server.properties` (or single player with the Extensions row on, in a
new world), operator rights for yourself, and a night or a dark cave. The keys and what they do: `docs/extensions/dynamic-mob-difficulty-config.md`.
Write what you see next to each line. A difference from what is written here goes to QUEUE, not into the code: the numbers
are tuned with the knobs at the end.

Getting a level: on a dedicated server, `/xp 30L <yourname>` adds 30 levels (the `L` makes it levels, not points).
Check it with `/mobdifficulty info`, which prints your level and the bonuses you have. Use `/xp -30L <yourname>` to lower it again.

## 0. Off and on

- [ ] Start with `mob-difficulty=false` (the default): `/mobdifficulty info` says the extension is off; no
      `mob-difficulty.properties` file appears next to `server.properties`. Mobs behave as in vanilla.
- [ ] Set `mob-difficulty=true` and restart. The console prints that the file did not exist and was written with the defaults.
      Open it: every key has a comment above it, grouped by section.
- [ ] `/mobdifficulty info` now prints your level and, at level 0, `speed +0.0 %, damage +0.0 %, detection +0.0 blocks`.
- [ ] Add a line `level.cap=40`, then `/mobdifficulty reload`: the console and the reply say reloaded; an invalid line (`speed.max=abc`)
      prints `line N: speed.max: ...` and the old values stay (check with `info`).

## 1. Speed (level 30 and above)

- [ ] Level 0: a zombie walks at its normal pace towards you. Level 30 (`/xp 30L`): it closes the same gap clearly faster; `info`
      shows `speed +12.5 %`.
- [ ] Walk away on flat ground at a sprint: zombies and skeletons keep up at high level, not at level 0.
- [ ] Spiders and cave spiders: the speed change is there too (they are in `mobs=`).

## 2. Damage

- [ ] Let a zombie hit you at level 0, note the health lost; repeat at level 60 (`info`: `damage +33.3 %`). The hit is clearly bigger.
      Your health is never scaled: the same mob has the same health.
- [ ] Skeleton arrows hit harder at high level (`damage.arrows=true`); set `damage.arrows=false`, reload, and the arrows return to vanilla.

## 3. Detection (level 40 and above)

- [ ] Level 0: a zombie 16 to 20 blocks away in the open does not notice you. Level 40 (`info`: `detection +8.0 blocks`): a zombie
      at 20 blocks does, and turns to you.
- [ ] Sneak at level 40: the same mob notices you only from about 0.8 of that range (the vanilla sneak rule).
- [ ] `exempt`: `/mobdifficulty exempt add <yourname>`, then the same mob does not notice you from farther (its mobs are vanilla).

## 4. Tracking (level 25 and above)

- [ ] At level 30, let a zombie see you, then break line of sight with a wall. It keeps coming towards the wall for a while
      (`tracking.memory-ticks=200`, about 10 s), where vanilla gives up after about 3 s.
- [ ] Walk more than 32 blocks away (`tracking.max-distance`): it gives up at once.
- [ ] `tracking.hear-range` (default 0 = off): set it to 6, reload; a mob that cannot see you behind a wall still turns to you within 6 blocks.

## 5. Parkour (level 30 and above)

- [ ] Build a two-block gap in a corridor. At level 30 zombies and spiders try to jump it, or go round it. At level 0 they stop at the edge.
- [ ] A one-block step: a zombie jumps up onto it when you stand on the top.
- [ ] A 2-block gap: the zombie takes off with a visible run-up (horizontal speed, a long arc) and lands inside the far block, not on its edge.
- [ ] Stand on a ledge 5 to 10 blocks below a mob that already chases you: it steps or jumps off to reach you (a wounded mob only as far as its health allows, `parkour.max-drop`).
- [ ] A wall with a gap behind it and an opening at one end: the mob walks round the wall to the brink, then leaps.
- [ ] Watch for a mob that jumps forever at a wall: that is a bug, note it in QUEUE with the level and the block layout.

## 5a. Skeleton aim (level 30 and above)

- [ ] At level 29 a skeleton shoots as in vanilla (over your head at 10 to 15 blocks, and at where you are).
- [ ] At level 30 and above run sideways across its line at 12 to 15 blocks: its arrows go ahead of you and hit far more often; stand still and the arrows hit the body, not the air above you.
- [ ] Level 45 and above: the three arrows of a burst lead too.
- [ ] Too hard: `aim.lead-strength` down, `aim.inaccuracy-reduction` down (0 = vanilla spread), or `aim.enabled=false`.

## 6. Creeper lunge (level 35 and above)

- [ ] Light a creeper's fuse by standing 3 to 5 blocks from it at level 35. Between 2 and 6 blocks away, while the fuse is burning,
      the creeper leaps at you, 0.5 blocks a tick forward and a small hop up. Not a lunge closer than 2 or farther than 6 blocks.
- [ ] The same creeper does not lunge again for 80 ticks (4 s).
- [ ] At level 0 the creeper never leaps: its fuse and its walk are vanilla.

## 7. Skeleton burst (level 45 and above)

- [ ] At level 45, a skeleton shoots three arrows in quick succession (`burst.shots=3`, 6 ticks apart), then waits longer to reload.
- [ ] The follow-up arrows spread a little more than the first (`burst.divergence-scale=1.5`).
- [ ] At level 44 the same skeleton shoots single arrows.

## 8. Creeper blast (level 30 and above)

- [ ] At level 30 a creeper explosion looks like vanilla (power 3). At level 60 the blast adds +0.6 (power 3.6): a crater a
      little wider. At level 80 and above the growth stops at +1.0 (`blast.max-bonus`, power 4).
- [ ] Check blocks next to the crater: the difference is small; a big difference is a bug.

## 9. Mob list and exemptions

- [ ] Remove `creeper` from `mobs=`, reload: creepers at high level behave as in vanilla, while zombies still scale.
- [ ] `/mobdifficulty exempt list` shows your name after `add`; `remove` clears it; the file keeps its comments.
- [ ] A second player at the same level as you, with you exempt: their mobs chase them with the bonus, yours do not.

## 10. Feel and balance (write the first impression)

- [ ] Is the extension noticeable but fair at level 30 (speed and damage)? At level 60? At level 80 and above?
- [ ] Do the mobs feel smarter (tracking, parkour) or cheating (through walls, over gaps you cannot cross)?
- [ ] Does a big crowd at night make the server stutter? Tick cost: section 11.

## Knobs, if it feels off

| It feels | Turn |
|---|---|
| Too fast from level 30 | `speed.max` down (0.25 to 0.15), or `speed.half-level` up (30 to 60) |
| Too hard to hit | `damage.max` down (0.5 to 0.3); `damage.arrows=false` for arrows only |
| Mobs see you from across the map | `detection.max-blocks` down (16 to 8); `detection.unlock-level` up |
| Tracking through walls is cheating | `tracking.enabled=false`, or `tracking.memory-ticks` down (200 to 100) and `tracking.inaccuracy` up |
| Parkour is silly | `parkour.enabled=false`, or `parkour.max-speed-factor` down (1.6 to 1.2) |
| Lunges are too frequent | `lunge.chance` down (1.0 to 0.3), or `lunge.cooldown-ticks` up |
| Bursts are too strong | `burst.shots=2`, or `burst.damage-scale` down (1.0 to 0.6) |
| Creepers blow up too big | `blast.max-bonus` down (1.0 to 0.5) |
| Everything is too much at once | `level.cap` (40 caps every bonus at level 40) |

Each change: edit the line (or `/mobdifficulty exempt` for the exempt list), `/mobdifficulty reload`, and check with `info`.

## 11. Tick cost (measured)

Measured on the PC (Windows, release build, `tools/scripts/dmd_tick_bench.py` over `perf_probe`'s busy phase). A night,
monsters and animals around a standing player, 16 repeater clocks, 60 zombies and skeletons on a ring 6 to 12 blocks from the
spawn, world seed 7, 1200 ticks per run. The player is at level 60 in the on arm. Both arms let the mobs chase the
player (`--vulnerable`), so the control has the same chase work; 3 rounds, the arms alternated (off on, on off, ...). The
numbers are the tick thread's CPU time per tick, ms.

| Arm | Round 1 mean | Round 2 mean | Round 3 mean | Median of the means | Median p95 |
|---|---|---|---|---|---|
| Off (vanilla) | 7.17 | 6.50 | 6.94 | 6.94 | 15.0 |
| On, level 60 (defaults) | 14.91 | 16.11 | 15.81 | 15.81 | 42.0 |

- 149 entities at the end in both arms; 29 mobs carry the speed bonus in the on arm (from `perf_probe`'s note).
- **On / off, mean tick: 2.28 (+128 %, about +9 ms a tick).** The on arm is still well under 50 ms a tick.
- Bookkeeping only (on at level 0: no bonus, the scans and the reconciliation still run): off 7.14 ms, on 6.69 ms (median
  of the means, -6 %), inside the round-to-round spread (6.5 to 7.2 ms). The extension's per-tick scans cost nothing visible here.
- **Where the +9 ms goes (DMD-PERF, `remote.py perf --callgraph` on AWS Linux, same scene, 3 rounds, `perf record` of the tick
  thread):** 8.12 ms off, 16.66 ms on. `find_path` (the A* in `World::find_path`, called from the goal selector) is 73 % of the
  off tick (5.9 ms) and 85 % of the on tick (14.2 ms): **+8.2 of the +8.5 ms is path finding**. Everything else is 2.2 ms off
  and 2.5 ms on; the extension's own work (reconcile, detection scans, sight ticks, attribute churn) is not visible in the
  profile (+0.3 ms at most, inside the noise).
- Why path finding: counting the A* (calls, nodes popped) per busy run gives off 4713 searches and 4366 nodes per search
  (follow range 28.1 on average), on 5349 searches and 8212 nodes (range 38.4). Nodes per search grow with the range squared
  ((38.4 / 28.1)^2 = 1.87, measured 1.88), the number of searches by 13 % (more mobs target the player, so more re-paths on the
  vanilla 4 to 11 tick timer). 1.88 x 1.13 = 2.1 x the nodes, 2.0 x the time. Both are the wider follow range itself.
- Why every search is a full flood in this scene: the probe's standing player hovers 2 blocks above the ground (the position
  packets keep it at spawn y + 2), so the target block is never reachable; 98 % of the searches end without finding it and
  expand every node inside the range ("closest node" result, as in vanilla). A reachable player costs next to nothing (the
  rare found paths took 3 to 13 nodes). So +9 ms is the worst case, a crowd that cannot reach its target; it appears in play
  when a player stands on a tower, in water or behind walls with many mobs awake around.
- Verdict: inherent to "more mobs chase from farther" with vanilla's A*; no code changed. Making the search itself cheaper
  (`blocking_type` 39 % and `valid_node` of the on tick, the node hash map) would help vanilla and the extension alike and is
  a pathfinder optimisation, not a DMD one. Lever for a server owner: `detection.max-blocks` down (the cost follows the
  squared range).
- An earlier run without `--vulnerable` (the off arm invulnerable, so no mob chased) read 9.3x: that comparison measured the
  chase, not the extension, and is not the number above.

Reproduce: `python -I tools/scripts/dmd_tick_bench.py --probe <release perf_probe.exe> --rounds 3 --level 60 --mobs 60 --seed 7`
(build the probe with `cargo build --release -p mc-server --features perf-probe --example perf_probe`).
