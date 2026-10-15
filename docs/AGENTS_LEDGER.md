# Agent ledger

The coordinator's list of every agent slice: what it is doing, its branch, and its state. Update it whenever an agent starts, reports or merges. The batching rules are below.

## Merge batching (from 2026-10-14)
- **Merge each report straight away**, in the foreground. Then:
  - Check that `git diff --name-only --diff-filter=U` is empty.
  - Run a quick `cargo clippy --release -p <touched crates> --all-targets -- -D warnings`.
  - Run the slice's own new tests.
  - Record it here as `merged, unverified`.
- **Run one `verify.py HEAD` per batch**, when two or three merges have built up, after about 45 minutes, or before a window reset. If it passes, push and mark the batch `verified + pushed`. If it fails, bisect inside the batch: `verify.py <merge commit>` on each one.
- **Remove a worktree** only after running `cmd //c rmdir` on every `worktree.py` LINKS junction (oracle/golden, vendor-private, reference, tools/rust, tools/jdk, tools/bin) and checking that none are left.
- **Never drop a slice.** A WIP or parked branch stays listed until it is merged or abandoned (with a reason).

## Resumed 2026-10-14 20:03 UTC after the user's play test (pause lifted)

## In flight (started 2026-10-14 20:05 UTC, from the user's play test)
| slice | agent | covers | state |
|---|---|---|---|
| D222 mc_bot headless bots + live soaks (7 servers, ~1480 deaths / respawns): 3 panics fixed (quit while dead, several leaving in one tick, arrow with a gone shooter) | porter | dead_quit, arrow_gone_shooter | merged, unverified |
| mutate.py baseline gate | triage | refuse / exclude failing baseline tests, missing-golden = invalid | merged (900b417), VM-proven; unverified |
| D220 Linux vs Windows goldens: identity-hash stream (probe fix, Linux captures byte-identical) + Linux x87 sin/cos, NaN sign, pow | architect | merged; java_math + furnace/place stale goldens open | merged, unverified |
| D219 arrows vs mobs / plates / endermen, TNT-lit vehicle panic | porter | oracle_plates / arrowmobs / vehhaz identical on GCP; 13/24 mutants (survivors explained) | merged (1fef4ce), unverified |
| D224 dispenser / shooterless arrows (non-living attacker), throwables vs endermen and every mob, dragon parts, creative arrows vs vehicles; blaze eye height of a removed target | porter | 5 oracles identical (GCP); 30/48 mutants | merged, unverified |
| D208 survivors: cmds5 / cmds6 / fixes2 / beds2 / portal2pcmd oracles; tracker panic on a cart destroyed in the pass fixed | porter | 7 -> 21 of 28 killed (7 explained) | merged, unverified |
| D230 minecart variants: furnace, TNT, hopper, chest carts (menus, NBT, items, dispensers, named carts, detector comparator) + hopper partial-pickup and getInventoryAt fixes | porter | 8 oracles identical; 147/214 mutants | merged; spawner cart open |
| D221 every block id places (31 missing arms: beds, doors, signs, cake, repeaters, comparators, skull, ...); drops were already complete | porter | oracle_placeall identical; 10/12 mutants | merged, unverified |
| D225 entities that left the world as ghosts (stale Java objects): creepers, ghasts, endermen, mates, wolves, tempt, golems, villagers, fireball shooters; shooterless fireballs | porter | 12 scenarios identical; 14/42 mutants (survivors explained, AnimalBreed weak) | merged, unverified; leftdragon ignored (End respawn tick 83) |
| Oracle VM mutation reruns with the baseline gate | triage | D208 7/28, D196 21/28, D197 18/38, D193 33/48, D195 10/27, D194 17/24, D204 6/12, D210 14/20, D184 16/33 (89f16f7) | done |
| D223 the Wither (building, entity, heads, skulls, invulnerability, NBT, tracker; DamageTracker kill credit, ranged goal with a removed target fixed) | porter | oracle_witherbuild / witherfight identical (Oracle VM); 95/118 mutants | merged, unverified; client rendering open |
| D226 the scoreboard (objectives, scores, teams, packets 206-209, selectors, scoreboard.dat, friendly fire, wolves taking sides) | porter | 4 oracles identical (GCP); export check OK; 143/157 mutants | merged, unverified |
| Play-test 2 Q1 + Q2 server crash sweep (beacon menu, book and quill, anvil rename / enchanted book, falling anvil on any mob, dragon vs mob, throwables / entities through portals, /summon, chest break) | porter | GCP | started 2026-10-15 |

- PUSHED 2e61378 (VERIFY OK on the PC, 1282 passed, clippy clean): D218-D227 batch (remote.py, mutate baseline, D219-D227)

- PUSHED 2faa92d (D228) and 9f0989c (D229; VERIFY OK, tests + clippy; the screens oracle captures were wiped by the 20:35 incident: re-capturing all 138 scenes, then screens all)

- PUSHED bebb061 (D230 + D231; VERIFY OK). Screens oracle re-captured (138 scenes): ALL 0.000% vs the Rust client (hand_rod needed one re-capture: the original's capture once came out with an empty hand - harness flake); screens.py -j N race on shared synthetic worlds fixed (per-world lock, built once per run)

- D236 performance round 6 (perf-layer): packet 51 compressed on workers (8 players: median tick 36 -> 11 ms, p90 82 -> 39 ms vs the faithful core), client meshes built ahead from checked copies (main-thread meshing 0.77 -> 0.35 ms / section); parity: verify 1372, layer suite 691, server determinism stress (1 / 8 / 16 workers), screens 138 / 138. USER DECISION: ship perf-layer in player builds (launcher / package / play-sandbox build without it today). Found: remote client panic on a mineshaft minecart (scene_entities.rs:170)

- PUSHED 642b674 (D236; VERIFY OK, perf-layer suite 279 passed, screens all 0.000% except one nv_day 0.061% / max 1 under heavy machine load that re-ran 0.000% twice: a load flake to watch)

- D237 client follow-ups (VERIFY OK b12afbd, 1414): remote cart / boat data applied in place (the scene-entity panic), remote mobs run Entity.move (fall / step / swim sounds, splash) and the client mob tick (blaze, enderman, wolf, iron golem, creeper, witch, bat, sheep grazing countdown), body control on the client (likely the head jitter; server head packets proven identical)

- D238 server panics: a creative player in an unloaded End chunk stays in entity_map (as vanilla's object); projectiles over the dragon's parts (fireballs, skulls, burning parts); dragon parts' ids / Randoms after NBT read. Open: throwables / burning arrows on parts

- D239 performance round 7: pending block ticks in time buckets (faithful core; crowd tick CPU -7..8 %, gen -14 %, peak RAM 690 -> 488 MB), ore veins (-1..2 %), client far-section pick per column (95 -> 1.5 us); FOUND: the client perf-layer is not bit-stable in nv_day (2-3 of 8 renders off, already in round 6) - must be fixed before the layer ships to players
- PUSHED dce7827 (D238; VERIFY OK)

## Overnight run 2026-10-15 00:00-09:00 PDT (user asleep; report due ~09:00 PDT = 16:00 UTC)
User: work through every item in .gib/Playtest notes (ledger "User play-test 2 report"), keep each 5 h window paced to ~99%, and keep refining performance (fast chunk rendering + server, 100% parity). PC fully free for tests; VMs too; up to 450 GB under D:\mc-offload.
Window 07:00-12:00 UTC: resumed crash sweep (Q1/Q2) + minecart variants; new: verify-gate fixes (furnace / place / witherbuild / packets), client crashes Q3, client remote rendering Q4a, performance round 5 (architect)
Window 07:00-12:00 UTC result: merged + verified + pushed D227-D234 (2e61378 ... 235e770), screens oracle re-captured (138 scenes, all 0.000%). Weekly usage 69% -> 82%.
Window 12:00-17:00 UTC: resumed Q4b (entity renders) and performance round 5 (architect); then java_math / remote-mob client physics if room; report at ~09:00 PDT
Old plan for this window: Q4b (missing entity renders, leads, pistons, End updates, leftover chunks), Q5 client UX, Q6 server fidelity, Q7 gameplay, java_math, push after a green verify

## INCIDENT 2026-10-14 20:35 PDT (coordinator)
Recovery 2026-10-14 ~22:20 PDT (user: PC free again): Zulu 8.0.504 re-downloaded (SHA-256 checked), Rust stable 1.99 reinstalled (tools/rust/cargo/bin and the toolchains were also wiped; the registry survived), setup_reference.py all stages OK (verify within the baseline); oracle.py -j 10 re-capturing every suite on the PC (background).
`git worktree remove --force` of agent-a2b4c1883e86ab5b5 followed its junctions and emptied the main checkout's oracle/golden (23 GB), reference/, tools/jdk, tools/bin (vendor-private, tools/rust, run/, U:/mcwt intact). Recovery needs the user's go-ahead (PC CPU or a download from the VMs). Rule: remove junctions first (memory: worktree-junction-deletion).

## User play-test 2 report, 2026-10-14 evening (multiplayer; .gib/Playtest notes/, every item tracked here until done)
Slices (S = server, C = client):
- [Q1 CRASH S menus/items] (D228 branch worktree-agent-a8f6d2a92369849d4: DONE beacon over menu, book and quill, anvil default-name rename, /summon (not a 1.6.4 command); NOT reproduced: enchanted book in an anvil, chest/triple-click; NOT in D228: fishing rod) beacon menu over an open menu (menu_net.rs:860); book and quill use; anvil rename to the default name (anvil.rs:304); enchanted book in an anvil not applying; breaking a chest with items / triple-click storage (client + server crash after reload); fishing rod (interact.rs:631 item 346: the fish hook entity, a full port); /summon crash
- [Q2 CRASH S entities] (D228: DONE anvil/falling block on every mob, dragon hurting mobs, throwables/arrows/orbs/boats/minecarts/rockets through nether portals, any entity through end portal blocks incl. falling sand, end portal block in the Nether; NOT done: leashing a saddled pig) falling anvil / block on MushroomCow, Ocelot and every other kind (anvil.rs:95; vanilla is uniform damage); ender dragon hurting a mob (dragon.rs:230); a throwable through a nether portal; leashing a saddled pig (once); entities through a nether portal don't appear on the other side; mobs not coming out of the other side
- [Q3 DONE D229 (End / void respawn: client-world biomes and missing chunks; portal step skipped on a server client; previous dimension's sections dropped; skull helmets; chest metadata 0); not reproduced: chest-with-items / triple-click crash (needs a backtrace)] [Q3 CRASH C] dying in the End / the void and respawning (world.rs:1010 getBiome without a chunk source; world.rs:1180 chunk not loaded); mob skull helmet (equipment_render.rs:183); breaking a chest with items crashes the client
- [Q4a DONE D231: remote riders attached (packet 39 for other players, kept across data packets), boat / cart client interpolation (last_x etc. were never set: shaking, spinning, rubber-banding), pig-ride camera via vehicle_rider_position, remote bow use (flag 4); not reproduced: black players at dusk, head jitter (suspect our server's head packets: compare with the original server)] [Q4b DONE D235: remote crystals / dragon / eye / Wither (+ model, sky) / skulls / falling anvil / item frames / paintings, leads (knot + curve, also single player), client mob tick (chicken wings, squid, dragon, Wither heads, slime squash), pistons from block event 54, End / Nether block changes not meshed (track_dirty) fixed; dispenser fire charge invisible = vanilla (NaN acceleration)] NEW server panics found: creative player entering an End portal -> handler.rs:163 (player left the End entity_map); wither skull near dragon parts -> nether_mobs.rs:402, projectiles.rs:139 / :520 (pseudo ids) [Q4 C remote rendering] player in a vehicle (screenshots); boats shaking / spinning, rubber-banding to the placement point; sheep / other mob heads jitter, not interpolated; remote bow charge animation; ender crystals and the dragon invisible on a server; eye of ender, fire charge, falling anvil entities not rendered; leads invisible; cart glitch Java vs Rust; chicken wing flap when falling; squid swim animation; slime swimming; piston rendering still off; End block updates not shown after travelling there (until a server restart); distant chunks of the previous dimension stay loaded
- [Q5 DONE D232: FOV (sprint / fly / speed / bow), clipboard in text fields, Tab completion (server whitelist lacked packet 203), F7 removed + F4 / F6 / ctrl-sprint inert on servers, inventory night darkness (lightmap left on), creative-tab player model, live inventory model; vanilla allows placing in your own cell; not reproduced: space bar on the death screen] [Q5 C UX] space bar activates death-screen buttons; no FOV change when sprinting / flying; copy / paste in the server address field; tab completion of commands; remove the F7 demo build; inventory items darker at night (survival); creative inventory player model missing; inventory model frozen (not live); placing blocks inside your own hitbox; riding a pig puts the camera inside the pig
- [Q6 DONE D233: fixed - client doDaylightCycle, creative void / kill (entity invulnerable flag), End portal fly (server reads packet 202, client sends it; no step sound when flying), creative portal mining (sandbox ray), sandbox world saving (was none; mc_serve already saved), client explosion velocity packet; vanilla, with oracles - lava levels 5-7 only fizz, portal beside obsidian, sand falling at first load, /tp chunk rate 5/tick] [Q6 S fidelity] worlds don't save location / inventory (check single player and mc_serve); teleporting slow (should be instant); unsupported sand / gravel falls when its chunk first loads (not vanilla); doDaylightCycle false keeps setting time instead of freezing; creative players don't die to the void / kill; flying 3-4 blocks over an End portal enters it; can't break a nether portal block in creative; End portal blocks placeable in the Nether (vanilla allows); falling blocks touching nether / End portal blocks should change dimension; portal not lighting next to unrelated obsidian; water can't turn the lowest lava level into cobblestone; player explosion velocity too high
- [from the screenshots, read 2026-10-14] client sandbox: "a player changing dimension outside the server's tick is not ported" (on screen with the leftover Nether chunks in the overworld sky); remote players drawn pitch black at dusk and a twisted head angle (Q4); minecart rider drawn standing at the track end / floating instead of in the cart (Q4); survival inventory at night: block items too dark, sprite items fine (Q5; the black box behind the player is vanilla); creative inventory tab: the black box has no player model (Q5); End portal block placed in the Nether: "placed outside the overworld by anything but the dragon is not ported" (Q6); falling sand on an End portal block: entities.rs:600 "an entity but an item or an experience orb touching an end portal block" panics until the sandbox pauses (Q6, Q2); lava + flowing water: smoke but no cobblestone at the lowest lava level (Q6); nether portal frame with extra obsidian beside it does not light (Q6)
- [Q7 DONE D234: fixed - sword block pose / bow draw / use slowdown on a server client, squid client animation, sandbox arrow crit trail; vanilla with evidence - ghast aim (spawn 0.5 up, 4 along yaw), passive variety and white sheep (structure reseeding of World.random per region: the original's own goldens show it), pearl sound at the landing place, slime does not swim; open: slime squash / stretch needs remote-mob onGround (client physics for remote mobs, likely also the head jitter)] [Q7 S/C gameplay] ghasts aim above your head; natural spawning mostly sheep (passive variety); sheep colours wrong (none or all the same); no sword blocking; no crit particles behind fully charged arrows; ender pearl damage sound at the old location; TNT minecarts (in the minecart slice); all commands implemented and tested

## Queued for the next window (2026-10-15 07:00 UTC reset)
- Batch check 60e2bb6 on GCP (`remote.py test -p mc-server -p mc-core`, release): 346 passed, 4 failed = math, place, furnace, cmds3 (known); soak (default ticks) passes now
- Porter: oracle_furnace (one packet at tick 257) and oracle_place ("the dirt was placed") fail against FRESH goldens: real divergences hidden by stale PC goldens (D220)
- Sonnet + Opus review: mc_jvm::java_math per platform (D220 plan: linux-x86_64 x87 fsin / fcos below pi/4, glibc NaN sign of %); fixes cmds3 / math / strict_trig on Linux
- GCP verify 6c1eb3f with all suites re-captured (D220 probe): only math, strict_trig, cmds3 (Linux math) and furnace, place (real divergences) fail, both profiles; worldstormsoak capture non-deterministic
- GCP test dd1a7f3: 355 passed, 5 failed = furnace, place, cmds3, math + witherbuild: packets identical (15984 in 780 ticks) but its coverage assert finds 0 charged skulls on the D220-stream capture (the Oracle-VM capture had some): make ScenarioWitherbuild fire a charged skull robustly
- DONE D227 (VERIFY OK 52eabf7, 1282 passed): furnace (pickup sends the furnace / brewing properties, port bug), place (scenario), witherbuild (scenario), packets + sboard goldens captured on the PC. Was: PC verify a746b35 (fresh PC goldens): 1266 passed, 8 failed = furnace, place, witherbuild (coverage assert also on Windows), packets (new after the re-capture: investigate) in both profiles. Fix these 4 first after the reset, then push
- Then `remote.py verify` on GCP as the push gate (D220), and push the verified batch

## Parked
| slice | branch | note |
|---|---|---|
| (cleanup) | .claude/worktrees/agent-a2b4c1883e86ab5b5 | links removed; 181 long-path files left, delete by hand |
| (old) | worktree-agent-ae47bed5d6ae1385e (962685f) | check what it is before removing it |

## Merged, waiting for a batch verify
| slice | merge commit |
|---|---|
| D188 mc_serve save with a player online | verified + pushed |
| D189 heavy-run slots + sccache | verified + pushed (904 passed) |
| D178 particles | verified + pushed |
| D183 PvP | verified + pushed |
| D190 performance study (2 core fixes, PERF.md) | verified + pushed |
| D192 soak 6000 ticks | verified + pushed |
| D187 block use / mining / enchanted tools | verified + pushed |
| D179 part 3 multiplayer vs original | verified + pushed (17f6513) |
| D192 part 2 soak 24000 ticks | verified + pushed (6b868c4) |
| D184 dye / leads / explosions | verified + pushed |
| D193b performance round 2 (core + perf-layer + client) | verified + pushed (9a60323), screens 85/85 0.000% |
| D193 placement gaps + dead-player body | verified + pushed (ebd0440) |
| D194 creative mining / use, helmets, cart NBT | verified + pushed (3fe5828) |
| NOT_PORTED.md refresh (338 -> 298 sites) | pushed (docs only) |
| D196 farmland / beds / beacon / named / thorns / containers | verified + pushed (c70d3f7) |
| D195 client multiplayer gaps | verified + pushed (a37722c) |
| D198 performance round 3 (+ ChunkLookup soundness fix) | verified + pushed (a396ae5) |
| D192 part 3 soak: 300000 ticks identical, streaming, 0.13 GB | verified + pushed (e06054e) |
| D199 cargo oracles for D195 + login vehicle fix | verified + pushed |
| D197 protection enchantments / thorns / named stacks / nether star / End bed | verified + pushed (80fd33f) |
| D201 boat fall passes damage to the rider | verified + pushed |
| D200 thunderstorms + lightning | verified + pushed (02d62d6) |
| D202 animated textures + enchanting book | verified + pushed (9d73067), screens 94/94 |
| D203 enchanted bows / lightning on all entities / mob thorns (+ fizz follow-up) | verified + pushed (49df5cf), screens 94/94 |
| D204 TNT craters (vanilla shape; remote ghost-crater + live seeding fixed) | verified + pushed (c0dc151), screens 94/94 |
| D205 performance round 4 (mods study, same-output adoptions, display-list leak fix, background FPS cap) | verified + pushed (c0dc151) |

## Follow-ups promised to the user
- DONE: performance round 4 report https://claude.ai/artifact/JuWG2YKStyZAv7WhE7Xk2Y
- DONE 16:15 UTC: overnight report https://claude.ai/artifact/Q6qz7LA4QC7wkHC2gNH1be ; test build from 02d62d6 (release mc-client / mc-launcher / mc_serve). Rebuild after D202 and D203 merge and tell the user.
- DONE: performance breakdown published, https://claude.ai/artifact/16eipUp9LWJkx3My6grYfR

## User play-test report, 2026-10-14 ~20:00 UTC (every item tracked here until done)
Goal: the user tests with a friend tonight, so important commands, fewer simulation panics, and the items below first. Later: a private build for the friend and server hosting with simple port forwarding.
- [P1 DONE D215 (p99 34->19 ms, load 10.4->1.2 s); open: integrated-server thread] Client performance: bad frametime / stutter, low average fps vs vanilla; smooths out after a while but is bad again after a settings change or dimension change; world creation / loading much slower than vanilla
- [P2 DONE D211] Lighting: natural overhangs left as black unlit shadows (vanilla has some of this, ours is much worse)
- [P3 DONE D206] Menus (inventory, trade) partly pause the game (movement frozen, water still flows); vanilla only pauses on Esc in single player. The Esc pause makes the body / screen shake fast
- [P4 DONE D206 (sandbox); remote bed packet 17 open] Sleeping: x-ray plus the time-freeze pause glitch, so you never wake
- [P5 DONE D213] Sounds: block placing and many others missing
- [P6 DONE D212] F3 like vanilla, plus a separate debug overlay toggle (fps, frametime, tps, diagnostics)
- [P7 DONE D209] Falling sand rendered darkened (vanilla: normal brightness)
- [P8 DONE D207] No item pickup; Q doesn't drop the held item; xp orbs not absorbed in creative; pick block (middle click) missing
- [P9 DONE D209] Selection boxes: vines, end portal frame, torch, connected panes / iron bars, cake, tripwire hooks show full-block outlines
- [P10 DONE D210] Eye of ender in frames always faces N/S instead of the player's direction; tripwire hooks only place facing south and float when connected in other directions
- [P11 DONE D210] The Nether has no mob population; standing in a nether portal suffocates you
- [P12 DONE D209] Hotbar slots sometimes stretch / shake their item (maybe after crossing dimensions)
- [P13 DONE D209] Night vision does nothing
- [P14a DONE D210; interpolation in D214] Throwables (xp bottles, potions, pearls, snowballs) fly too far / wrong arc; projectiles and arrows have no interpolation (choppy)
- [P15 DONE D214 sandbox; remote pistons open] Pistons pushing: the moving block derenders and flashes instead of an interpolated moving-block render
- [P16 DONE D214; inv_player 0.255% pending] No F5 camera modes; no player model in the inventory
- [P17 DONE D208] Commands for testing (give / tp / gamemode / time / weather / kill / effect / enchant / xp / gamerule / difficulty / spawnpoint / clear / toggledownfall ...); fewer simulation panics (e.g. a mob entering a minecart)
- [P18 DONE D212] Background FPS cap ON by default for agent-run test clients (30 fps is enough)
- [note, low priority] Minecart stress edge cases: mostly vanilla-like (even some of its bugginess); improve edge cases later
- [keep] Dimension crossing is instant with no "loading terrain" screen: the user likes it, don't change it for now
- [prepared] Friend build + hosting: `tools/scripts/package_friend.py` (refuses Mojang material), `docs/HOSTING.md`, friend README (cloud agent, merged). Gaps before hosting: mc_serve has no whitelist / kick / ban (vanilla 1.6.4 has white-list.txt, banned-players.txt, ops.txt); the binaries embed tables generated from Mojang's jar (the user's call before sharing)

## Compute offload plan (user, 2026-10-15: free the PC; VMs do the headless work)
| Job | Where | Notes |
|---|---|---|
| verify.py (full testpar both profiles + clippy) | GCP (48 vCPU) | `tools/scripts/remote.py verify REV` (to build): bundle -> VM, git checkout REV, run, fetch the report; PC runs it only as a fallback |
| mutate.py runs (all slices) | Oracle + GCP | one job per VM at a time, results in docs/MUTANTS_VM.md |
| oracle.py captures (new suites) | GCP (all goldens there) | an agent's new suite is captured on the VM; the agent's tests run there too |
| agent slices that are server / core only (no client) | GCP worktrees | each agent works in a VM worktree over SSH (edit locally, build / test remotely), or fully on the VM |
| soaks (worldsoak long runs, mc_serve live soak with monsters) | Oracle | long and single-threaded |
| perf measurements (perf_probe, regcmp) | GCP | a quieter, dedicated machine gives cleaner numbers |
| screens.py (client screenshots) | PC | needs a GPU and the original client window |
| live client checks (check_multiplayer*, sandbox) | PC | client windows; MC_NO_FOCUS + MC_BG_FPS |
| release builds for the user | PC (or GCP + copy back the exe) | |

## Proposal: platform-dependent goldens (coordinator, 2026-10-15; for the user's decision)
1. **Provenance.** Each golden records its platform in its header (os, cpu vendor and model, JVM build). The test reader warns on a mismatch instead of silently comparing across platforms.
2. **Classify the differences.** A `golden_diff.py` compares one suite's Windows / GCP-Intel / Oracle-AMD captures record by record and buckets each difference: harness (paths, CRLF, order) / math intrinsic (sin, cos, atan2, exp, pow, NaN bits) / OS. Harness differences get fixed so captures become identical across platforms.
3. **Two targets.** The Rust server's reference is **Java-on-Linux-x86** (the production server). The client's reference is **Java-on-Windows** (where players run it). Server suites gate on the Linux goldens on GCP (`remote.py verify`); screens and client-side suites gate on the PC.
4. **`java_math` in mc-jvm.** The few non-MathHelper `Math.*` calls go through it. It reproduces HotSpot's intrinsic for the platform the port runs on (detect the CPU the way HotSpot does: SSE / AVX / FMA paths), falling back to fdlibm `StrictMath`. A Linux mc_serve then behaves like a Linux Java server, and a Windows client like a Windows Java client. Unit tests per platform go against goldens of `Math.*` results captured on each VM, by a probe that sweeps inputs.
5. **mutate.py baseline** (above), so VM mutation results are trustworthy.
6. **Steady state.** GCP = server verify + soaks + captures (Linux reference). Oracle = mutation runs + AMD cross-check. PC = screens + live client checks + release builds.

- DONE 900b417 (tooling): mutate.py must run the unmutated --test list first and refuse when it fails. On the Oracle VM, missing goldens made panics count as kills: D193 / D197 / D199 had 0 valid kills, D208 3 / 28, D196 13 / 28 (docs/MUTANTS_VM.md). Then re-run those slices with goldens present (Haiku)
- Soak on Linux: oracle_soak 300000 failed at tick 32720 with the same values on GCP (Intel) and Oracle (AMD). That golden was captured with the Linux identity-hash stream (D220), so its world differed from the Windows one; worldsoak is being re-captured with the D220 probe on the Oracle VM. Then rerun oracle_soak with SOAK_TICKS=300000 there: a failure left is most likely Linux Math.sin / cos (x87 model, D220 cause 2)
- DONE / OPEN (D220, an Opus): the Linux-vs-Windows golden differences are explained (docs/DECISIONS.md D220, tools/scripts/golden_diff.py).
  1. Harness (fixed in the probe): the Linux JDK draws one identity hash fewer on the main thread before world generation, so every player suite drifted. ServerProbe now makes that draw off Windows (checked: draw 111). Linux captures are byte-identical to the Windows goldens (8 suites checked, incl. packets); the Windows goldens stay valid. Re-captured on GCP: worldadventure, cmds3, death, farmland, furnace, namedkill, naturaljockey, place, protect, protect2, skeleton, survival, wolves, throwarc, bowench, creativeplace, packets.
  2. TODO (Haiku, when GCP is free): re-capture every other player / ticks suite on GCP and Oracle with the D220 probe (`remote.py capture ... -j 8`), incl. the d172_nbt set (worldleader, jockey, silverfish, cavespider, witch, ocelot, spawnernbt) once the mutation runs that use them finish; then `remote.py verify` on GCP.
  3. TODO (Sonnet + review): `mc_jvm::java_math` per platform (D220 plan): on linux-x86_64 x87 fsin / fcos for |x| < pi/4 and glibc's NaN sign for `%`; fixes oracle_cmds3 / oracle_math / oracle_strict_trig on Linux.
  4. TODO (porter): oracle_furnace (sent tick 257) and oracle_place ("the dirt was placed") fail on fresh goldens on any OS: the PC goldens predate D150's probe change (stale). Diagnose / adjust the scenario.
  Gate: after 2, GCP verify can gate pushes with the known-failing list of 3 and 4; until then the PC verify (when the user allows) or GCP verify with that list.
- Remote: install the D218 apt packages on the Oracle VM; remote.py mutate untested
- Mutation gaps from the VMs (docs/MUTANTS_VM.md): D195 17 survivors, D194 7, D204 6, D210 5, D184 16
- Client: remote moving pistons (block event 54); the inv_player scene at 0.255% (the lit Crafting label / armour icons); the creative inventory model; F5 edge cases (D214)
- Soak follow-ups (D219): run the same bots against the ORIGINAL server (run_reference.py) to compare the "Flying is not enabled" kicks and the death counts; the console text of `/tp` prints `%.2f` unformatted (mc_serve); a quit player's arrow (shooter left the server) still panics ("not ported"); a longer soak with 10+ bots and the Nether (`/tp` through a portal); `mc_bot` has no ground knowledge (it falls until the server corrects it)
- Remote projectile simulation between packets; fence gate / cocoa / skull onPlaced (D210)
- Capture the oracle screenshots of D209's 26 new scenes (outline_*, ents_falling*, nv_*, hud_hotbar*) into the main checkout's run/screens: they were captured in the agent's worktree only, so main's screens diff checks 96 scenes (one scene at a time; Haiku)
- Client: the sandbox world ticks on the main thread; vanilla's integrated server has its own thread (frames with a tick are 2-15 ms longer). Needs a deterministic design (D215) - Opus
- Remote sleeping: packet 17 use-bed + wake-up animation on the client; no chunk loading in simulate_world while paused (D206)
- Compute offload: Anthropic cloud routines are not worth it (user; the pilot was blocked by the environment's network policy and the sandbox has 4 cores). Proposed instead: an Oracle Cloud Always Free ARM VM (4 cores / 24 GB) or a Google Cloud $300 burst VM, driven over SSH: no Claude on the VM, just our scripts. Waiting for the user to create the account and VM
- Client frustum geometry differs from vanilla: on the F3 screen the original shows F 895 rendered chunks, the port 805 (same C 441 / E 3378), found by D212. A direct frustum test gives 805, so the geometry (planes / projection / the render-chunk box) diverges. It can change which chunks are drawn; it matters for pixel parity in live play
- DONE (D208): mc_serve whitelist / bans / ops (`--files DIR`, `--op NAME`)
- DONE D217: block-item placement (merged, not yet in a verified batch); open: command block placement
- Live play: the item-scatter pins (pin_after_notify, item branch) make drops scatter the same way every session (D204)
- D203 open: the mob damage tracker (getInitialAttacker), explosions breaking boats / minecarts, arrows vs endermen, arrows vs plates / tripwire / buttons (panic), a mob riding a struck boat / minecart (panic), primed TNT fizz (needs its own Random), an oracle test of the boat / falling block / rocket fizz; NOT_PORTED rows to drop (listed in the D203 report)
- Client: item-frame / map compass and clock; enchanting tables sharing RANDOM in creation order; clean up block entities created at compile time on chunk unload (D202)
- The burn-timer lead at tick 340 (D197)
- Housekeeping: delete oracle/golden/worldsoak.golden (1.31 GB plain) once D197 / D199 (branched before the gz soak) are merged
- worldstormsoak capture non-determinism (identity-hash order diverges at tick 479 / 566 between captures; like D161) - Opus
- Adventure-mode placement (beds.rs:94, hanging.rs:184)
- Container stacks with tags scattering (block_entities.rs:132), skull owner tag (:204), nested double chest (chests.rs:210)
- Items entering the End (items.rs:46), liquid neighborChanged for the other blocks (liquid.rs:172)
- Armour with tags (mining.rs:234)
- Minecart variants other than 0 / 1 on save
- D195 follow-ups: scoreboard / teams in the player list; mc_serve `give` throws; far-away dig.grass events on mc_serve (check against the original)
- Performance round 5: a display list per block entity, Lithium's entity raycast for explosion damage, map texture upload on change, NBT keys from literals; zlib still about 40 % of fly (D205)
- D172 survivors: spawner `Weight` default, the MinecartChest arm
