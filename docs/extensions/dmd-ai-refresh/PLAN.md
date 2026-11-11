# DMD AI and pathing refresh: plan (DMD-AI)

Part of Dynamic Mob Difficulty (`../dynamic-mob-difficulty-design.md`, `-config.md`, `-playtest.md`). **DMD off = exact vanilla**
(no field read, no Random drawn, the A* bit-identical). Trigger (user 2026-11-11): an enderman stopped chasing when the player hid in
a space too low for it and wandered off; that is vanilla 1.6.4 (below), and DMD only changed speed, damage and detection. User: "It
should differ with the DMD, but maybe they just need a general AI and pathing refresh".

## 1. Why mobs give up today (vanilla, as ported)

| AI | What happens when the target is unreachable | Port |
|---|---|---|
| Old (enderman, pigman, silverfish, spider) | `old_path_to_entity` (range 16, `find_path` returns the node closest to the target, or **None when that node is the start**). With no path and a target the mob re-runs a full A* **every tick** (`old_ai.rs` 289-296) and, the path being None, falls into `mob_ai_tick` (random turns, no walk) at 305-371; with a path it re-paths 1 tick in 20 and drops it 1 in 100. An enderman (3 high) cannot enter a 2-high nook, the closest node is often the nook's roof, not its opening. | `old_ai.rs old_ai_tick`, `ai.rs build_path` 1003 |
| New (zombie, skeleton, creeper, witch) | `MeleeAttack` continues only while `!nav.is_done()` (`mobs.rs goal_should_continue` 4139); at the partial path's end it stops, `canStart` finds no path (closest = start), and `WanderAround` (lower priority) takes over: aimless wandering. Re-path every 4-10 ticks only while seen. Ranged goal: `nav_move_to_entity` every tick out of range. | `mobs.rs` 3549-3604, 4135-4160 |
| Both | A failed search floods every node within range: DMD-PERF measured 4366 nodes per search off and 8212 with DMD's wider range; `find_path` is 73-85 % of the busy tick (`-playtest.md` section 11). | `ai.rs find_path` 859 |

Pathfinder facts (1.6.4): 4 horizontal neighbours, step up 1, fall to `safe_fall`; cost = Euclidean distance only (no malus); fire
and wither roses (BP-12, id 204) are walkable, lava (-2) and fences / gates / walls (-3, an open gate too) are not; water is 2
(passable). Existing helpers to reuse: SRV-FARM `ai/path_memo.rs` (result cache keyed on inputs + section stamps), DEEP-HUNT
`path_budget` (node cap, in the memo key) and `hunt_gate` cadence, the nav's own path smoothing (`nav_trim_path` / `can_move_directly`),
DMD tracking pings (`dmd_sight_tick`, `st.pinging()`), DMD parkour (`dmd_parkour.rs`), `mob_can_see_cached`.

## 2. Behaviour (DMD on; each piece behind `ai.*` keys in `mob-difficulty.properties`)

**2.1 Pursue, then hold.** A mob with a target whose path does not reach it walks the partial path to the **approach point** and
**holds**: stands, faces the target (new AI: the goal's `look.look_at`; old AI: `mob_look_at` and no `mob_ai_tick` turn), never
wanders, re-paths on the cadence of 2.3, resumes the chase the tick a path reaches the target again. New AI: `MeleeAttack`
`shouldContinue` stays true while holding (target alive and kept by the target selector); `canStart` accepts a hold (no path but a
target) so the wander goal cannot start. No goal is added or reordered (the goal list indices and `goal_can_use` stay vanilla).
Creeper: holds at the approach point (fuse rules 2.6). Skeleton / witch: hold at the approach point if it is within range, else
strafe (2.6). Old AI: a `Hold` pursuit state replaces the every-tick re-path and the `mob_ai_tick` fallback.

**2.2 Approach point** (fixes the roof-vs-opening case). When a DMD search does not reach the target, among the visited nodes
pick, in node-index order (deterministic, no hash order): the lowest `horizontal distance + 2 x |dy|` to the target's cell;
then up to `ai.approach-sight-checks` (4) of the best ones are ray-traced to the target's eyes, the first one with sight wins
(else the best by score). The path is rebuilt to that node (`path_from`). An enderman therefore stands at the nook's mouth,
not on its roof.

**2.3 Re-path cadence** (modern `MeleeAttackGoal`): re-path when the countdown ends AND (the target moved >= 1 block from the cell
last pathed to, OR the path is done, OR the nav reports stuck); countdown `4 + r(7)` (DMD AI Random), `+5` beyond 16 blocks,
`+10` beyond 32, `+15` after a failed search; while holding, at most every `ai.hold-repath-ticks` (20) and only when the mob's
or the target's cell changed (else the memo / nothing runs). Ranged goal: the same instead of every tick. Old AI: the same,
replacing the `next_int(20)` re-path and the every-tick search with no path.

**2.4 Pathing (a DMD search mode of the same A*, `SearchMode::Dmd`)**: (a) **node budget** `range x ai.node-budget-factor` (16,
modern `followRange * 16`: 256 at 16, 640 for a zombie) via the existing `path_budget` mechanism; (b) **costs** added to `g`
(modern `costMalus`): fire / lava-adjacent 8, standing in fire 16, water 4 (land mobs), each step up 0.5, each block dropped 0.5
past 1; wither rose and cactus cells blocked (damage); (c) **open fence gates** (meta bit 4) passable (vanilla treats every gate
as a wall); (d) doors as vanilla (`nav.can_open_doors` for zombies / pigmen; door breaking stays Hard-only vanilla). The mode is
a bit of `MemoKey.flags` (cached results never cross modes); the vanilla loop stays a separate monomorphised path
(`build_path::<false>`) so the off tick does not even test a flag. Diagonal moves: later, decision D4.

**2.5 Target memory.** On losing sight the mob stores `last_seen` (feet position, tick). New AI: vanilla drops an unseen target after
60 ticks; DMD keeps it `ai.memory-ticks` (100, rising with level to 300 by the curve of section 3 of the design) walking to
`last_seen`, never to the live position (DMD tracking pings from level 25 stay as they are on top). After the target is
dropped: **investigate** `last_seen` (walk there, look round with DMD AI Random yaws) for `ai.investigate-ticks` (60), then vanilla
idle. Old AI (keeps its target in vanilla): an unseen, unreachable target held longer than `ai.hold-give-up-ticks` (400 = 20 s) is
dropped, then investigate.

**2.6 Per-mob specials**

| Mob | Behaviour | Unlock |
|---|---|---|
| Enderman | Approach point + hold at the opening, facing the player (looking at it still triggers vanilla's stare teleport within 4 blocks, and the > 16 blocks for 30 ticks teleport-to stays). **Blink**: after holding `ender.blink-hold-ticks` (60) with no reachable spot within 2 blocks, teleport to a free, standing, 3-high spot within 3 blocks of the target that sees it (<= 8 candidates from a 7x5x7 cube, picked by DMD AI Random, through vanilla `enderman_teleport_to`: its sound and particles), cooldown 100 ticks. | hold: 0; blink: 40 (D3) |
| Spider, cave spider | Modern `WallClimberNavigation`: when the path is None or ends short and the target is within range, steer straight at it (yaw + forward input); vanilla climbing does the rest. No A* for the climb. | 0 |
| Zombie pigman, silverfish | Old-AI hold + cadence + memory. Blaze, ghast, slime: unchanged. | 0 |
| Creeper | Holds. **Breach fuse**: holding within 3 blocks of an unseen target with only a 1-block wall between (one ray hits exactly one solid block), the fuse keeps burning instead of burning down (vanilla: lit within 3 blocks without sight, then fizzles). | 40 (D2) |
| Skeleton (and the witch's ranged goal) | **Strafe** like 1.9+ `RangedBowAttackGoal`: in sight >= 20 ticks within 0.75 x range: stop the nav, strafe sideways 0.5 (`l.sideways_speed` after `move_control_tick`, as the ocelot hook), flip direction with chance 0.3 every 20 ticks (DMD AI Random), back off below 0.25 x range, close in above 0.75. Firing cadence stays vanilla (plus DMD burst / aim). | 20 (D5) |
| Zombie, witch, wither skeleton | Hold + approach + cadence + memory; DMD parkour (30) runs when the hold sees a gap route (existing `dmd_parkour_tick`). | 0 |

**2.7 Scaling with the DMD level** (target's XP level, recomputed by `dmd_reconcile` as today): pursuit, hold, approach,
cadence, pathing costs and memory from `ai.unlock-level` (0, D1); memory ticks and approach sight checks grow with the level's
curve; strafe 20, tracking pings 25 (existing), parkour / aim 30 (existing), lunge 35, enderman blink and creeper breach 40,
burst 45. Exempt players: vanilla, as every DMD feature.

## 3. Determinism and the off gate

- New stream `DmdWorld.ai_random` (seed `world seed ^ 0x444D_445F_4149_5F52`, "DMD_AI_R"), separate from `DmdWorld.random` so the
  existing DMD tests' draws (pings, parkour noise, lunge chance) do not shift. The refresh never draws `l.random` / `world.random`
  itself; where it replaces a vanilla draw (the melee countdown, the old AI's `next_int(20)` / `next_int(100)`) the vanilla draw is
  skipped, which is DMD-on behaviour (the enderman blink calls vanilla `enderman_teleport_to`, whose particle draws stay vanilla).
- Candidates in node-index / fixed order; no `HashMap` iteration; f64 math with `+ - * /` and the existing `sqrt_d`.
- Gates: (1) off: every oracle test unchanged; (2) on with `ai.enabled=false` (and D1 "level 0" accepted: the `dmd_offgate_*.rs`
  tests set `ai.enabled=false`, or `ai.unlock-level` 1 keeps level-0 probes vanilla): goldens byte-equal; (3) the section-9 A/B
  (off / every `*.enabled=false` / exempt) extended with the `ai.*` switches; (4) `path_ref.rs` differential test and the memo
  `verify` mode green for the vanilla mode; a new differential for `Dmd` mode memo hits vs fresh searches.

## 4. Performance budget (server perf rules; pathfinding is the hot path)

Measured by tick-thread instructions on Oracle (`python -I tools/scripts/remote.py perf --vm oracle --scene survey-busy --rev A
--rev B --rounds 4 --max-load N`; GCP has no PMU), plus the DMD tower scene (`tools/scripts/dmd_tick_bench.py`, run on the VM,
level 0 and 60 arms; its unreachable-player crowd is the worst case).
- DMD off: `insn` within 0.1 % of main (survey-busy).
- DMD on, level-0 players, `ai.enabled=false`: within 0.5 % of DMD on before the refresh.
- DMD on, refresh on, level 60, tower scene: `find_path` instructions **at least 40 % below** today's DMD-on (budget caps the
  4366-8212-node floods at <= 640; the hold re-paths at most every 20 ticks and only on a cell change; old AI no longer searches
  every tick), whole tick no worse than today. Per-mob extra state <= 48 bytes in `DmdMobState` (stays `Copy`).
- Costs are per evaluated node (memoised with the existing `vn` bands); hazard checks read the node's own cells only (no 3x3
  neighbourhood scan as modern does). Approach point: <= 4 ray traces per failed search, cadence-limited.
- A slice that measures slower than its budget is not landed (shelved on its branch).

## 5. Files

`crates/mc-core/src/dmd_ext/config.rs` (keys `ai.*`, `ender.blink-*`, `creeper.breach-*`, `strafe.*`, comments, tooltips,
validation), `state.rs` (`Pursuit { Chase, Hold { since, last_cells }, Investigate { pos, until } }`, `last_seen`, `repath_cd`,
`strafe`, `blink_cd`; `DmdWorld.ai_random`), `curve.rs` (`Unlocks` gains `ai`, `strafe`, `blink`, `breach`); `world/ai.rs`
(`SearchMode`, budget, costs, gates, approach point; `MemoKey.flags` bit 3); new `world/dmd_pursuit.rs` (hold, cadence, memory,
investigate, spider direct chase, enderman blink, creeper breach, strafe); hooks in `mobs.rs` (melee / ranged / creeper goal ticks,
`goal_should_continue`, `goal_can_start`, after `move_control_tick` for strafe), `old_ai.rs old_ai_tick` (289-371), `targets.rs
track_should_continue` (memory), `entity.rs` clone lists; `docs/extensions/dynamic-mob-difficulty-config.md` regenerated (the sync
test), `-playtest.md` section 12, `-design.md` a pointer to this plan.

## 6. Slices (builder agents, `preland.py --quick`, land with `land.py`; one at a time beside other work)

| Id | Slice | Size | Tests (synthetic worlds, `crates/mc-server/tests/dmd_ai_*.rs`, unit tests in `ai/dmd_search_tests.rs`) |
|---|---|---|---|
| AI-1 | Config keys, curves, `Unlocks`, `ai_random`, state fields, `SearchMode` plumbing (inert) | S | config round trip + defaults golden + doc sync; `Unlocks` at 19/20, 39/40; off gate; `ai.enabled=false` A/B identical |
| AI-2 | DMD search mode: budget, costs, gates, wither rose / cactus / fire, approach point | M | fire corridor vs 6-block detour picks the detour; wither rose cell never on a path; open gate crossed, closed not; budget caps popped nodes at range x 16; enderman + 2-high nook: path ends at the mouth with sight (vanilla mode: roof); memo never mixes modes; `path_ref` differential green |
| AI-3 | New-AI pursuit: hold, cadence, no wander, ranged / creeper hold | M | zombie under a 3-high pillar player: holds facing it 600 ticks (vanilla: wanders), searches <= 1 per 20 ticks while nothing moves; chase resumes the tick the player steps down; skeleton out of range holds |
| AI-4 | Old-AI pursuit: enderman / pigman / silverfish hold, cadence, spider direct chase | M | **the user's scenario**: enderman, player in a 2-high nook: reaches the mouth, faces the player >= 600 ticks, follows when the player walks out; searches per tick count drops vs vanilla; spider climbs a 4-high wall to a player with no path |
| AI-5 | Target memory + investigate (both AIs) | S | zombie loses sight behind a wall: walks to `last_seen`, keeps target 100 ticks at level 0, more at 60, then investigates 60 ticks; never paths to the live position below level 25 |
| AI-6 | Skeleton strafe (level 20) | M | strafes after 20 ticks in sight at 0.75 range, flips with the AI stream, backs off below 0.25; level 19 vanilla; firing ticks unchanged |
| AI-7 | Enderman blink + creeper breach (level 40) | S | blink lands within 3 blocks with sight after 60 hold ticks, cooldown; breach: fuse burns through a 1-block wall at 40, fizzles at 39 and through 2 blocks |
| AI-8 | Perf proof (section 4) + playtest checklist + config doc | S | the numbers in `-playtest.md` section 11; QUEUE rows for anything over budget |

Order: AI-1 -> AI-2 -> (AI-3, AI-4) -> AI-5 -> (AI-6, AI-7) -> AI-8. AI-2 gets an Opus review (A* changes); AI-3 and AI-4 both
touch DMD state but not the same files (mobs.rs vs old_ai.rs) and can run in parallel.

## 7. Open user decisions (recommendation first)

- **D1** Where the refresh starts: **from level 0 whenever DMD is on** (the "general refresh"; the level-0-equals-vanilla gate then
  runs with `ai.enabled=false`) / from a level (e.g. 10), keeping level-0 players fully vanilla.
- **D2** Creeper breach fuse through a 1-block wall: **on from level 40** / off.
- **D3** Enderman blink next to a hidden player: **on from level 40** / vanilla teleports only.
- **D4** Diagonal path moves (modern, smoother routes, up to 2x neighbours per node): **later, only if the AI-8 bench has room** / now.
- **D5** Skeleton strafing: **from level 20** / from level 0 / off.

## User decisions (2026-11-11)

- D1: refresh from level 0 with DMD on.
- D2: creeper fuse through walls: off.
- D3: enderman: vanilla teleport rules only (approach and wait at the opening).
- D4: not asked; recommendation stands.
- D5: skeleton strafing from level 20.

## Built (2026-11-11, agent dmdai: AI-1 + AI-2 core + AI-3 + AI-4 + memory of AI-5, new AI only)

Keys `ai.enabled`, `ai.unlock-level` (0), `ai.node-budget-factor` (16), `ai.approach-sight-checks` (8), `ai.hold-repath-ticks` (20),
`ai.memory-ticks` (100). Code: `world/dmd_pursuit.rs` (cadence, hold, aim point, wrappers), `ai.rs dmd_approach` (approach point; a DMD search
is never memoised: it reads sight lines the memo does not track), hooks in `old_ai.rs old_ai_tick`, `mobs.rs` (melee / ranged tick, melee
canStart / shouldContinue / start), `targets.rs` (memory window). Not built: fire / water / gate costs and wither-rose / cactus blocking,
spider direct chase, old-AI memory and give-up, investigate, strafing, blink, breach. Sight for the approach point is a body-high ray (feet + 1)
from the candidate to the target, not eye to eye: a 3-high mob's eyes are above a 2-high tunnel's roof line.
