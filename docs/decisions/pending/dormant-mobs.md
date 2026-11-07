## D-pending: DORMANT-MOBS (SPX, server rows `dormant-mobs` + `crowd-push-cap`, default ON) - WIP, paused

**Status (2026-11-07).** Finished: tests green (mc-core dormant 15, mc-settings, server-manager, mc-server), A/B below, ROADMAP S8. Overhead with nothing to sleep (hall) +1.7 %.

**What.** `world/dormant.rs` (module doc = the spec). Zombies and creepers sleep through their target selector and goal checks (only `LookAround`, and the
melee goal's look, run) when the path memo answers their target search the same again ("no path", or a path they follow but cannot walk) AND they are crammed
(>= 3 overlaps at the last push scan) AND calm (ground, dry, unhurt, not burning) AND no player / target within N = 10 blocks. Wake: damage, fire, cell change,
target change / move, player or target within 10, crowd < 2, memo entry replaced (serial) or its sections' stamps changed, nav done / melee stopped, safety
re-check every M = 20 entity ticks (runs the full AI, sleeps again on the first confirming answer). Crowd push cap: a mob that overlapped >= 8 (>= 24) others
scans every 2nd (4th) tick with the push x2 (x4); iron golems and players excluded. Linear impulses: same displacement.
Plumbing: `World::mob_perf` (default OFF = vanilla), `World::set_mob_perf`, `ServerConfig.mob_perf`, `settings.rs` (absent key = ON), the single-player
server (`integrated.rs`, `integrated_start.rs`) stays OFF.

**My decisions.** N = 10 (reach 2, creeper swell 3, spider leap 4, look-at-player 8 all inside it). M = 20 ticks, slow checks every 4th tick (player moves 1.1
blocks). Skeleton / spider / villager etc. never sleep (ranged or old AI, no melee path). DMD mobs never sleep. Single-player has no row (would need a Gameplay
page row + `ExtOptions` plumbing; not asked: "server side"). Probe default = ON; flags `--no-dormant`, `--no-push-cap`, `--far-player D` (default 4.5: inside N, so
only the cap acts in the default scenes).

**Measured (GCP VM quiet, load < 3, thread cycles, no PMU so no instruction counts; probe `--far-player 14`, A = `--no-dormant --no-push-cap`, 3 interleaved rounds).**
farm 1.594 -> 1.498 ms (rounds 2-3 on a quiet VM: 1.585/1.594 vs 1.498/1.493; -6 %); end of run 55 of 90 eligible mobs asleep, 51998 of 117000 eligible-mob
ticks asleep, 94307 of 156000 push scans skipped, 9870 wakes (rechecks included). Crowd shape A vs B: mean radius 1.620 vs 1.573, mean x -0.162 vs -0.245 (other
Random stream; both crowds pile at the wall facing the player). sealed 0.768 vs 0.770, hall 1.028 vs 1.045 (+1.7 %), busy 1.985 vs 1.989. Default scene (player
4.5 off, only the cap acts): farm -5.5 %.

**Open / not done.** Single-player has no switch (needs a Gameplay row + `ExtOptions`). Skeletons, spiders, villagers never sleep. No visual screenshot (server-side
change); the scripted tests cover "an opened pen empties and the mobs chase within 5 ticks" and "a block change wakes the sleepers within 4 ticks".
