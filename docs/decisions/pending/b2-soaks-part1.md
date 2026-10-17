## D-pending: B2 edge-case soaks against the original (chunk borders, many players, mob crowd, saves) and what they found

**What.** Nine soak suites with a probe variant each (`oracle/java/server-src/oracle/Scenario{Bordersoak,Savesoak,Crowdsoak,Crowdsoak3,Mpsoak,Mpsoak2,Redfuzz,Firefuzz}.java`,
`MpPlayers.java`, suites `oracle/suites/world{bordersoak,bordersoak2,savesoak,savesoak2,crowdsoak,crowdsoak2,crowdsoak3,mpsoak,mpsoak2,redfuzz,redfuzz2-4,firefuzz,firefuzz2}.json`), tests
`oracle_{bordersoak,savesoak,crowdsoak,mpsoak,redfuzz,firefuzz}.rs`. Every tick: the blocks of the area (`cdelta`), every entity (`estate`, `enbt`), every packet of every connection
(`sent`, `sent2`.. `sent<n>`), the world's Random / pending ticks / ticking-chunk order. New replay pieces: `tests/common/mp.rs` (extra players: `mplogin/mpkt/mpquit/mpat/mphealth/mpgive/
mpkill/mpmob/mpitem/mpboat`), `Cells` with a box taken at a later iteration that skips unloaded chunks, `mob_run` ops `ctnt/citem/putlate`, `stage` ops `wweather`, `chestset` through
`world_edit_at`, `p2dbg` (the second player's state, compared when the golden has it).

| soak | ticks | result | found / fixed / open |
|---|---|---|---|
| bordersoak, bordersoak2 | 1200 | identical (10460 cell changes; 164 falling-block ticks; hopper chain items 134 over the x border; 2 carts across x, 2 across z) | none |
| savesoak, savesoak2 | 1000 / 900 | identical (57257 packets; 441 chunks + ~350 entities unload and come back, 2 + 3 times, `save-all` mid-stroke) | none |
| crowdsoak (night, thorns, TNT chain), crowdsoak2 (day, rain, lava, slimes..), crowdsoak3 (spawner farm, 12 block fall) | 900 each | identical, with the two items below | 1 fixed, 1 open |
| mpsoak, mpsoak2 (portal2p + 4-5 more players: death, respawn, boat, logout riding, relog, through the portal, logout/login in the Nether) | 500 each | identical | 2 fixed |
| redfuzz 1-4 (random redstone: comparators, repeaters, hoppers, chests, plates, note blocks, pistons) | 500-600 | identical | none (harness fix only) |
| firefuzz 1-2 (random fire, TNT, lava, water, rain, bolt) | 600 | identical with the pool mask below | the open item |

**Fixed (each first seen as an oracle difference):**
1. `ZombieEntity.takeDamage` runs for EVERY damage, a fall or fire included: a hurt zombie (pigman) with a target on hard difficulty draws its reinforcement roll from its own Random.
   The port ran it only for attacker damage (`living_take_damage` of an environment damage skipped it): the Random drifted from a zombie's first fall (crowdsoak, 12 block fall, tick 749).
   `LivingBase.view_attack_target/view_walk_target` carry the mob's targets into `living_take_damage`.
2. A mob that holds a reference to a player who changed dimension (an angry pigman after its target went home through the portal) sees the player as it is now (the same Java object, moved):
   the port's `ghosts` kept a stale copy (pitch at tick 232, mpsoak). `Net::refresh_ghost_players` before each world's entity pass.
3. A viewer that left (still in the trackers' sets until its body is swept) keeps receiving the trackers' packets on its closed connection: the original's Fake logged them, the port dropped them
   (an arm swing after a clean quit, mpsoak tick 340). `Net::send_departed`.

**Open (follow-up, large):** the player velocity in an explosion packet is `Vec3d(x*impact, ..)` from `Vec3dPool.create`: a NEW vector normalizes -0.0 to 0.0, a CACHED one (`setComponents`, once the pool
has grown past the tick's creations: nearly always after the first heavy tick) keeps the -0.0 (bytes `80000000` in the packet). The port always normalizes (right early in a run: endcrystal tick 37
and ~20 older goldens need it). Failing: crowdsoak tick 311 (x), firefuzz tick 443, firefuzz2 tick 142. A faithful fix counts every `Vec3dPool.create` of the tick (ray traces, block density, look vectors,
AI goals: ~80 sites) and the pool's trimming (every 300 ticks, 2000); `World::vec3_pool_warm` is the mask the soaks set from the first tick they need (crowdsoak 300, firefuzz 430 / 135).
Only the sign bit of a zero in a packet differs; no client can see it.

**Non-determinism in the ORIGINAL (pinned):** `ScenarioPortal.before` calls `ChunkIo.waitUntilFinished()` every tick, which re-opens the probe's IO gate for the whole tick; with more IO (3+ other players,
the first Nether unload at tick 232) the File IO Thread wrote chunks while the server thread still worked: one capture in two drew one identity hash more (every later `tickorder`, then random ticks, differ).
`ScenarioMpsoak*` closes the gate again after `super.before` (4 of 4 captures identical afterwards). The other portal-family goldens have little IO and stay deterministic; a portal scenario with more players
needs the same lines. `PlayerProbe.drainIo` could do it for every scenario.

**Harness notes:** `chestset` beside a comparator drops an item: the replay now logs its packets at the tick (`world_edit_at`). A test line `min_packets` / chunk counts in each test proves the coverage.
