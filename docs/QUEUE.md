# Work queue (ranked)

One row per item: status (`todo` / `running <agent>` / `landed <sha>`), size, model, one-line brief. Details for an item
live in the file it names; write a full brief from `.claude/skills/slice/brief.md` when starting it.

## Running
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| R0 | landed 2a4e19b; R12 (end crystals + oracle.py capture fix) landed e3e7f6f (2026-10-16 04:40 UTC): enbt merge + R1-R10 + two fixers (863b12f, d3cb664) + flaky bobber test; verify OK, screens 155/155, pushed. worldsoak / worldnaturaljockey goldens are one variant each (known non-determinism). |
| R11 | Land `worktree-agent-ad5d172debe64f15c` (8da2c55, contains D1 = R3): per-worktree golden overlays (`oracle/golden-overlay/`, `golden_paths.py`, mc-golden lookup, land.py promote + `promote-vm`, `remote.py promote`). Land in the batch AFTER R0 (it changes land.py itself). Untested on a real VM; `.claude/settings.json` deny rule covers only `oracle/golden` (user decides on the overlay); `atlas.rs` tests read the shared dir directly. | S | coordinator | after R0 batch |
| R13 | Land `worktree-agent-ade04533954ac4b63` (768485f, on top of R12): P1 squids - the sandbox cleared `world.players` before `tick_entities`, so nothing ever despawned (`World::tick_sandbox`); server path already vanilla (oracle_squidocean 890 ticks identical; vanilla itself overshoots the water cap, ~20 squid). 509 passed, 4/4 mutants. | S | coordinator | after R12 |
| R14 | Land `worktree-agent-ac93b07233aec624a` (81f96f9): slice 1.3 client on the integrated server behind `--integrated [DIR]` (transport enum, loading stages, pause, Save and Quit joins); check_multiplayer_net --server integrated 24 scenarios, screens 155/155, 788 passed. | S | coordinator | after R13 |
| R15 | Land `worktree-agent-a938dbf87ce7490ac` (8cfd5ba): P4 jitter - billboards use lerped camera angles (fishing line, drops, xp, name tags), item-frame item at tickDelta 0 + birch borders, sandbox + server riding interpolation (`ride_tick`, `seat_rider`); screens 161/161, 282 client tests, 15/15 mutants. Hand-in-minecart not reproduced. Open: entity frustum culling missing; lead holder reads the sandbox mirror. | S | coordinator | after R14 |

## Playtest 2026-10-16 (user; listed, not started; P17+ from `.gib/Playtest 2 notes/8-15-26.md`)
| # | Item | Size | Model | Notes |
|---|---|---|---|---|
| P2 | FPS capped at 60 in-world, 120 in the Esc menu; want an uncapped option for perf testing (not parity) | S | Sonnet | vsync / limiter, launcher or options toggle |
| P3 | Launcher: RAM slider / limit (investigate whether it matters for the Rust client; at least a setting) | S | Sonnet | launcher crate |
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
| 1.3 | done (81f96f9) -> R14. Client on the pipe behind `--integrated` | M | Sonnet | spec 3.3 |
| 1.4 | running porter. Integrated rules + IntegratedProbe oracle | M | Sonnet, Opus checks probe | spec 3.4 |
| 1.3b | From slice 1.3: `pvp` scenario fails on `--server rust` (victim health 19.0 vs 17.0: critical hits? see P20) - check on the base commit; `remote_dragon`: a dragon part in water panics (not ported); create-world in `--integrated` shows not ported | S | Sonnet | pending/integrated-server-slice3.md |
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
