## D-pending: Client movement audit (the own player's chain, original client vs Rust client, tick for tick)

**What.** `tools/scripts/check_move_audit.py` (GPU job, PC): the P8-6 harness (SceneShot `sim=` drives the original's player, `act:` steps drive the port, each on its
own integrated server) over a new world `movecourse` (`tools/screens/move_course.py`: eight 28x28 arenas - ladders/vines, water, lava, ice/soul sand/webs/snow/carpet/
farmland, stairs/slabs/fences/gates/walls/panes/trapdoors/doors/cauldrons, sneak ledges, trenches/pillars/ceilings/half steps, a random mix). A case = (arena, seed):
a seeded start spot and a seeded 300-400 tick schedule (walks, double-tap sprints, sprint jumps, strafes, sneaks, jump spam, double-tap-jump flights, turns while
walking; odd seeds "calm": no sprint). Per tick compared: x y z, motion, ground, angles, fall distance, collision flags, sprint/sneak, in-water, web, walk
distances (as growth), double-tap and jump-twice timers, and the `sent*` memory of `sendMovement` (equal memories each tick = equal packets 10-13). The original
logs these in `SIM` (`simMove`), the port in `[p86]` (`MC_TRACE_P86`). Goldens: `oracle/golden-overlay/screens/mv_<case>` (not committed).

**Table: case | vanilla | ours (before) | gap**

| case | vanilla | ours before | gap / now |
|---|---|---|---|
| fall distance while sneaking, stepping, landing | `checkFallDamage(dy, onGround)` inside `Entity.move` with the move's own `dy` | the client ran it after the tick with the tick's `y` difference (eye offset easing, step-down included) | FIXED: `LivingBase.client_fall` runs the accounting inside `living_move_by`; landing sounds from `landed_fall` |
| fall distance in a cobweb | accrual in the move, then `onCobwebCollision` resets it | accrual after the reset (0.0039 left over) | FIXED (same change) |
| flying player in a cobweb | `PlayerEntity.onCobwebCollision`: ignored (no slow, no reset) | held and slowed | FIXED (`player_move` / tick set `ignores_cobweb = abilities.flying`; also the server's player) |
| sprint flag echo of the server | `EntityDataPacket` over the memory connection carries the server's live `SyncedData.Entry` objects: the client applies the flag the server has when it handles the packet | not applied at all | FIXED: `Event::SelfSprint`, value read from the pipe's `owner_flags` (server publishes the owner's flags byte at the end of each tick) |
| order of the client tick | `tickEntities` (player) before `ClientWorld.tick` (weather, time, `networkHandler.tick()`, `tickChunks`) | network step first | FIXED: the network step, `tickChunks` and the events come after the body's tick |
| movement packets 10-13 cadence (`sent*`, 20-tick resend, sprint/sneak actions) | `sendMovement` | same | vanilla (0 differences in every case) |
| step height, sneak-edge clamp, collisions of stairs/slabs/fences/gates/walls/panes/bars/trapdoors/doors/cauldrons/farmland/soul sand/snow/carpet, ladders, vines, water/lava pools, ice, web, jump/sprint-jump, double-tap sprint rules, creative flight, pushOutOfBlocks | - | - | vanilla (0 differences) |
| anvil collision box | shared `Block` singleton bounds as last set by the chunk renderer (`tesselateInWorld` -> `updateShape`) | the constructor's cube / last ray trace | LEFT: depends on the original renderer's chunk rebuild order; removed from the course |
| riding (boat, cart, pig, horse): `mobTick` still runs (sprint timers, double tap, `pressedJumpTwiceTimer`, portal) | yes | `tick_riding` skips `WalkClient.tick` | LEFT, not fuzzed (needs a vehicle scenario); effect: stale sprint/jump state for the first ticks after a dismount |
| server/vanilla phase | the integrated server's tick phase against the client's differs per run | - | the sprint echo is the only place it shows; the harness stops a case at the first tick where the sprint state differs ("raced") |

**Why / how verified.** Each FIXED row first showed as a first-difference in the fuzz (fall distance at tick 1 and on every sneak/step; `web` flag after a double jump; `spd` and
`spr` after a quick sprint start/stop; the original's own server log `ssp=`/`sspd=` showed the echo's timing). Regression tests: `remote.rs`
`the_fall_distance_grows_by_the_moves_own_dy_not_by_the_eye_offset`, `a_cobweb_resets_the_fall_distance_after_the_accrual_of_the_same_move`.

**Evidence (final harness state).** Creative `movecourse`: 48 cases x 300 ticks (seeds 0-5), 64 x 400 (seeds 6-13) and the cacti arena 8 x 400: every tick identical (a few
cases stop early at a "raced" tick, see the table, and are identical up to it; with the live sprint flag 8 of 9 earlier-raced cases ran the full 300 ticks, the 9th too after
a recapture). Survival `movecourse_survival` (the server checks every move; arenas without lava): 24 x 300, all identical (one case differed against a stale golden whose
vanilla run had an extra server velocity packet; its recapture was identical: the original is not deterministic there either). Left, not fuzzed: flowing water
(`handleMaterialAcceleration` is shared, oracle-verified code), riding (needs vehicle scenarios), anvil/chest collision boxes (stale renderer-set singleton bounds), the Rust-only Ctrl
sprint (accepted deviation). Regression check of the tick-order change: 13 of 14 P8-6 inside-block cases identical (the 14th was a failed capture), tests of client / mc-core /
mc-server (preland). Phase note: the original's integrated server ticks at its own phase against the client, so the sprint echo reaches the client at a tick that varies between
runs; the harness compares up to the first tick where the sprint state (flag, speed attribute, sent sprint flag) differs.

**Alternatives.** Keep the post-tick fall check and subtract the eye offset (no: the web order and step-down remain wrong). Apply the packet's flag value instead of the live one
(no: it showed as a stale sprint in the port that the original does not have).
