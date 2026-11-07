## D-pending: DORMANT-MOBS (SPX, server rows `dormant-mobs` + `crowd-push-cap`, default ON) - WIP, paused

**Status.** Code compiles; `remote.py test --vm gcp -- --profile release -p mc-core -k dormant --no-doc`: 15 passed (head e6df0f19 + the docs commit).
NOT done: `preland.py --quick` (never run), clippy, full mob suites, the final A/B table, ROADMAP entry, `mc_update::COMPAT` check (no packet / id / format
change: probably none needed), server-manager / settings tests that count rows (props.rs comment says 80 server rows; now 82: expect test edits), client
`ext_options` is untouched (rows are dedicated-only).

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

**Measured so far (GCP VM, load 4-8, noisy; cycles, no PMU so no instruction counts).** Default scene (player 4.5 off): farm mean 1.66 -> 1.57 ms (-5.5 %,
cap only), sealed +0.9 %, hall +2 %. `--far-player 14`, first (None-only) version: farm 22 of 90 eligible mobs asleep; ms inconclusive (VM noise, a round
swung 1.6 -> 3.2 ms on both sides). Chasing-sleep version (e6df0f19): not measured; the last 5-round run was killed by the pause.

**Next steps.** (1) Re-run `remote.py perf --rev e6df0f19 --rev e6df0f19 --rounds 5 --phases farm sealed hall --probe-args "--far-player 14 --no-dormant
--no-push-cap" --probe-args-b "--far-player 14" --max-load 3` when the VM is quiet; read the probe logs in `~/mcwt/perfbench/s-agent-*/run-B-*.txt` for the
`mob perf:` note (sleeps / sleeps_chasing / wakes) via `remote.ssh`. Also a `busy` run and a push-cap-only run. (2) Check the crowd shape note (mean radius /
mean x) on vs off. (3) Fix the server-manager / registry tests that count rows (`remote.py test -- --profile release -p mc-settings -p server-manager`, `-p mc-server`),
add the two keys to `server-manager` prop_tree "mobs" group if a test asks. (4) `preland.py --quick` -> `PRELAND OK`. (5) ROADMAP entry.
