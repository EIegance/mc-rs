# Work queue (ranked)

One row per item: status (`todo` / `running <agent>` / `landed <sha>`), size, model, one-line brief. Details for an item
live in the file it names; write a full brief from `.claude/skills/slice/brief.md` when starting it.

## Running
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| R0 | Land the batch. Wait for the lone worldsoak capture on GCP (`remote.py status --vm gcp`: no oracle.py / ServerProbe; job `ls -dt ~/mcwt/jobs/capture-*` newest, started 02:02 UTC 2026-10-16) to print `deterministic` (if NON-DETERMINISTIC again: keep the golden, it is a known long-run variant; record it). worldnaturaljockey's golden is one variant of a known harness non-determinism (MUTANTS_VM.md:235). Then ONE land: `python -I tools/scripts/land.py worktree-agent-ad8174a94560a2933 worktree-agent-ab3f2b4fe50008d3b worktree-agent-a3274edfa2130e55e worktree-agent-abd5e8bb923806df2 worktree-agent-aa99369f14ce412d8 worktree-agent-a0a36b1687ed4bcce worktree-agent-a686d24e04fbcae9c worktree-agent-a154d2aa802208ee4 worktree-agent-a1e961ded7b81be91` (R1-R10; R7 is inside R9). Expect a scene-list conflict R4/R5 (keep both scenes). If verify fails only on oracle_soak / oracle_naturaljockey, decide (pending note) rather than block. Then R11 alone. After landing: delete the agents' GCP `~/mcwt/{target-,}s-agent-<id>`, drop NOT_PORTED rows for spreadplayers / dragon-part hits. | S | coordinator | waiting on worldsoak capture |
| R1 | Land `worktree-agent-ad8174a94560a2933` (8e9df43): launcher "Performance layer" checkbox (default on; off sets MC_PERF_LAYER=0), package_personal.py layout fixes; launcher tests 21 passed. Based on the unpushed enbt merge: land right after R0, in the same batch. | S | coordinator | waiting on R0 |
| R2 | Land `worktree-agent-ab3f2b4fe50008d3b` (4f8fbf4): `MC|AdvCdm` + zombie/skeleton horse menu (item 4); oracle_advcdm, oracle_horseundead pass on GCP, 17/18 mutants killed. Same batch as R0/R1. | S | coordinator | waiting on R0 |
| R3 | Land `worktree-agent-a3274edfa2130e55e` (122412c): D1 disk guard (remote.py refuses jobs below the free-disk estimate, `--force-disk`, `disk` dry-run, mutate cleans target1..n-1; oracle.py drops matching rerun goldens); test_remote.py 13 OK. Same batch as R0. | S | coordinator | waiting on R0 |
| R4 | Land `worktree-agent-abd5e8bb923806df2` (0642be1): U2 minecart display blocks (furnace/TNT/hopper, TNT fuse, data 20-22, event 10, vehicle shadows); screens 153/153. Chest was already drawn (user may run an old dist build). Open: spawner cart mob, furnace smoke, PrimedTnt / Wither shadow offsets. Same batch as R0. | S | coordinator | waiting on R0 |
| R5 | Land `worktree-agent-aa99369f14ce412d8` (c619d63): U3 F5 head pitch smooth (`updateLocalPlayerCamera` moves last angles too; also first-person lag); scenes view_back_turn / view_front_turn 0.000 %, 152/152 (before R4's scenes). Expect a scene-list merge conflict with R4. | S | coordinator | waiting on R0 |
| R6 | Land `worktree-agent-a0a36b1687ed4bcce` (0a2f0a6): U1 /tp - lang loaders rewrite %d/%.2f to %s (Locale.loadFrom), sandbox tp moves the camera, mc_serve camera prev on every teleport; check_tp_far.py 13/13, oracle_tpfar. Open: missing format arg should print `Format error:`; sandbox tp while riding does not dismount. Same batch as R0. | S | coordinator | waiting on R0 |
| R7 | Land `worktree-agent-ab5cc346e5267a804` (92e3bbf): slice 1.1 host library (`mc_server::host`, mc_serve a shell); export checks OK, crash_safety, 12/12 mutants. Same batch as R0, after R2 (mc_serve.rs line). | S | coordinator | waiting on R0 |
| R8 | Land `worktree-agent-a686d24e04fbcae9c` (e755ee7): item 9 `/spreadplayers` (seed pinned via boot Random `oracle.spreadClass`), throwables / burning arrows / bobbers on dragon parts; oracle_spread, oracle_dragonhits. Open: spreadplayers across dimensions, hooked part of a gone dragon (panic); drop NOT_PORTED rows. `-p mc-server` mutate hit a rustc ICE on oracle_farmland. | S | coordinator | waiting on R0 |
| R9 | Land `worktree-agent-a154d2aa802208ee4` (8ba63ad = 1.1 + 1.2 + Opus review fixes: close point at the 255, wall-clock run loop, packet panic crashes the integrated server). Replaces landing R7 / ab2219112ff681531 separately. | S | coordinator | waiting on R0 |
| R10 | Land `worktree-agent-a1e961ded7b81be91` (db535a2): item 14 pnbt (opt-in; on in zombieattack, walk, effects, potions, tooluse, enchant, pvp, trade, boltmix, armortag, recaptured on GCP); fixes extinguish timer, player eye height; D253 combat mutant killed. MUST land in the R0 batch (shared goldens already have pnbt). Open: respiration underwater. | S | coordinator | waiting on R0 |
| R11 | Land `worktree-agent-ad5d172debe64f15c` (8da2c55, contains D1 = R3): per-worktree golden overlays (`oracle/golden-overlay/`, `golden_paths.py`, mc-golden lookup, land.py promote + `promote-vm`, `remote.py promote`). Land in the batch AFTER R0 (it changes land.py itself). Untested on a real VM; `.claude/settings.json` deny rule covers only `oracle/golden` (user decides on the overlay); `atlas.rs` tests read the shared dir directly. | S | coordinator | after R0 batch |
| R12 | Land `worktree-agent-a47f318ba9d69a620` (d5e6f78): P17 projectiles on end crystals (arrows, fireballs; bobber push on the live object) + FIX for D1's `oracle.py` as_completed bug that crashes every world capture (main has the bug since the R0 batch merge!). crystalhits 400 ticks identical, 507 passed. Land next, before R11 (R11 carries the same buggy D1 code: resolve the oracle.py conflict in favour of this fix). | S | coordinator | next land |

## Playtest 2026-10-16 (user; listed, not started; P17+ from `.gib/Playtest 2 notes/8-15-26.md`)
| # | Item | Size | Model | Notes |
|---|---|---|---|---|
| P1 | running porter. Too many squids, all spawning at once on a fresh world (screenshots: Rust ocean full of squid vs vanilla almost none; E: 18/295 vs 10/133) | M | Sonnet | spawner caps / water creature cap, initial chunk population, `SpawnerAnimals` |
| P2 | FPS capped at 60 in-world, 120 in the Esc menu; want an uncapped option for perf testing (not parity) | S | Sonnet | vsync / limiter, launcher or options toggle |
| P3 | Launcher: RAM slider / limit (investigate whether it matters for the Rust client; at least a setting) | S | Sonnet | launcher crate |
| P4 | Client jitter family: fishing line, items in item frames, riding any vehicle in third person, the hand while riding a minecart (same class as the fixed vehicle / F5 / sheep-head interpolation bugs) | M | Sonnet (Opus diagnosis if it recurs) | partialTicks interpolation of entity render positions / riding offsets |
| P5 | Single-player: one short stutter on every world save | S | Sonnet | save on the main thread; vanilla's timing |
| P6 | Blocks can be placed inside yourself | S | Sonnet | `ItemBlock` / `canPlaceEntityOnSide` entity collision check |
| P7 | Nether portal block (id 90) has no animated texture in hand and inventory | S | Sonnet | item render of animated block sprite |
| P8 | No particles trailing a thrown eye of ender | S | Sonnet | `EntityEnderEye.onUpdate` client particles |
| P9 | No redstone torch burn-out sound | S | Sonnet | `BlockRedstoneTorch` burnout `random.fizz` + smoke |
| P10 | Outer-corner stairs: vanilla's ray trace passes through the missing quarter (you can interact through it); ours is solid (screenshots). Parity (rule 1) | S | Sonnet | `BlockStairs.collisionRayTrace` / bounds iteration |
| P11 | Book and quill: still needs porting (client screen + server) | M | Sonnet | MC|BEdit / MC|BSign exist server-side; check the client |
| P12 | Particle effects on players (potion swirls etc.) | S | Sonnet | `EntityLivingBase.updatePotionEffects` client particles |
| P13 | Arrows, falling blocks and mobs do not travel through dimension portals | M | Sonnet | `Entity.travelToDimension` for non-players |
| P14 | running porter (P14-P16 together). Accepted deviation (user 2026-10-16: keep the Rust behaviour, do not port the glitch; see pending/accepted-glitch-deviations.md). Soak + mutation tests of the surrounding code to find faults in OUR code (not to bring the glitch back), and check no desync / crash / client-server disagreement: powered-rail duplication with pistons pulling rails (vanilla: placed powered rail breaks and drops twice; ours: clean) | M | Sonnet | oracle probe of the contraption + soak / mutants on piston-rail interactions; soak / mutants on the interaction; verify a vanilla client on mc_serve sees no desync |
| P15 | Accepted deviation (same; keep Rust behaviour); soak + mutation tests to find faults in our code: fast piston on a redstone clock + block placement -> vanilla ghost blocks / dupes; ours places cleanly | M | Sonnet | oracle probe + soak on piston / placement timing (client prediction vs server) |
| P16 | Accepted deviation (same; keep Rust behaviour); soak + mutation tests to find faults in our code: boat placed on ground then bumped sinks slightly in vanilla, entering drops you and the boat into the block; ours just pushes it | S | Sonnet | oracle probe of boat entity collisions / `EntityBoat` push |
| P18 | Movement / animation: walk/run limb animation too fast; no interpolation rising from crouch; horses have no slide when ridden; riding animals glitched (screenshots in `.gib/Playtest 2 notes/`); no swing animation breaking blocks while riding | M | Sonnet | limbSwing, sneak eye-height lerp, horse movement |
| P19 | Entities / mobs: leads do nothing (item drops under the entity); staring at an enderman does not anger it; creepers killed by skeletons drop no music disc; breaking monster-egg stone in creative spawns no silverfish | M | Sonnet | many may be sandbox-only: check on mc_serve first |
| P20 | Gameplay: beacons give no effects; no enchanting; no critical hits; command blocks do not execute (known, D-advcdm note); stone pressure plates do not work; pistons lack the start delay; block-break delay between blocks never ends (should be brief, 5 ticks); flying in creative gets stuck in cobwebs | M | Sonnet | check sandbox vs mc_serve; integrated server (item 1) fixes sandbox-only gaps |
| P21 | Containers: cannot open the horse inventory while riding; minecart chest / hopper / furnace inventories cannot be opened | S | Sonnet | |
| P22 | Creative drops: breaking a mob head drops it; breaking a piston via its head drops a piston (vanilla creative drops nothing) | S | Sonnet | |
| P23 | Sounds: no lever sound; buttons and XP orbs pitched slightly up; no fire burning / extinguish sound; no item-burning-in-lava sound | S | Sonnet | pitch: Random draw / float formula |
| P24 | Particles: none when snowballs/eggs hit; none when running (sprint); death smoke should come when the body despawns (20 ticks), not at death; splash potion particles do not spread far enough; no note-block notes; none when shearing a mooshroom | M | Sonnet | |
| P25 | Rendering: handheld fire (id 51) not animated; block-cracking overlay on a cake not fitted to the cake's bounds (screenshot) | S | Sonnet | with P7 (animated portal in hand) |
| P26 | XP bottle orbs spawn late after the throw | S | Sonnet | `EntityExpBottle.onImpact` timing |

## Next
| # | Item | Size | Model | Brief |
|---|---|---|---|---|
| 1.1 | done -> R7. Integrated server slice 1: host library (`mc_server::host` from mc_serve's main) | M | Sonnet | `docs/decisions/pending/integrated-server-spec.md` section 3 |
| 1.2 | done + reviewed -> R9. Integrated server thread + memory pipe, headless, step mode; Opus review of the ordering | M | Sonnet + Opus review | spec 3.2 |
| 1.2b | Integrated follow-ups (Opus review): after a kick mid-queue vanilla keeps handling the queue on the removed player and runs onDisconnect again (port stops); 2501-packet cap per handler tick; slice2 note wording | S | Sonnet | pending/integrated-server-slice2.md |
| 1.3 | running porter. Client on the pipe behind `--integrated` | M | Sonnet | spec 3.3 |
| 1.4 | Integrated rules + IntegratedProbe oracle | M | Sonnet, Opus checks probe | spec 3.4 |
| 1.5 | LAN | S-M | Sonnet | spec 3.5 |
| 1.6 | Default switch, migrate sandbox checks, soak gate | M | Sonnet | spec 3.6 |
| 1.7 | Delete the sandbox | M | Sonnet/Haiku | spec 3.7 |
| 2 | Renderer seam (backend trait) before Vulkan | L | Opus design, Sonnet | REVIEW item 9 |
| 3 | Mod-loader seams: named ids, height constant, entity extension point | L | Opus | REVIEW item 10 |
| 5 | Item sprites from the atlas for GUI items, particles, vehicles, potions, fireballs | S | Sonnet | decisions pending/scene-pixels.md |
| 6 | Client sounds for ticked projectiles / bobbers; bobber hooking a client boat | S | Sonnet | pending/fishing-client.md |
| 7 | `ents_end` scene flaky under GPU load; `leaves_far` (view distance 0) rim 0.012 % | S | Sonnet | pending/leaf-filtering.md |
| 8 | Client mob ticks: enderman teleport, snow golem trail, horse animations, spider climbing, cart blocks, minecart sounds | M | Sonnet | D237 |
| 11 | Mutation runs for slices landed since D240 | S | Haiku (VM) | tools/scripts/mutgen.py, remote.py mutate |
| 13 | Recapture the Oracle VM's goldens after the enbt probe change (all suites with `estate` lines; list: grep on the VM) | S | none (script) | `remote.py capture ... --vm oracle -j 8` |
| 15 | `a_bobber_floats_in_a_pond_and_eases_towards_the_packets` flaky on GCP (2 of 5). Six mc-jvm `java_math.rs` survivors, the other D239 survivors; `a_sandbox_throw_follows_the_original` fails on Linux; `worldnight` nondeterministic on the Oracle VM | S | Sonnet | docs/MUTANTS_VM.md newest section |
