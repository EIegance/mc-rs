# Work queue (ranked)

One row per item: status (`todo` / `running <agent>` / `landed <sha>`), size, model, one-line brief. Details for an item
live in the file it names. Features: `builder` agent, brief from `.claude/skills/slice/feature-brief.md`, fast land.
Parity bugs: `docs/ref/PARITY.md`, brief from `.claude/skills/slice/brief.md`, `land.py --full`.
Open rows only (a row <= ~250 chars; details live in the plan / decision file). Closed rows (landed / done / closed / dropped)
are moved verbatim to `docs/history/queue-YYYY-MM.md` by `python -I tools/scripts/queue_archive.py` (run it after each land
batch); find an old id with `grep -n ID docs/history/queue-*.md`. Edit this file with `Read offset/limit` around the grep'd row.

## TOP OF QUEUE (2026-11-16; order: bugs > perf > LOD > features; open rows only, details in the plan / decision files)
State: main 61f3aa1e0 (batches 10-13 landed, COMPAT 38). Build 0.7.14 (1c0b5fa6) on the user's PC; build 0.7.15 (batch 13: UUID lead-reload crash fix) gate running. Batch 14 next. Ledger: `U:/mcwt/reports/coord-night-notes-1111.md`.
| ID | Task | Size | Agent | Status |
|---|---|---|---|---|
| BUILD-0715 | 0.7.15 from 61f3aa1e0 (batch 13: entity UUID fix, villager spike fix, A5-0/1/7, netio trace test): `land.py --full --no-bisect` + `package_personal.py`, then BUILDS.md, VERSION, PLAYTEST-0.7.15.md | M | coordinator | running (coord-build-0715.txt) |
| BATCH-14 | INTEG: vox-a5-2 4f86cb27d, vox-a5-3 5f727cfca, vox-a5-4 698bc81d9, vox-a5-5 610136707 (add the `vox_prod_loss` line in `vox_farm_act` Work::Harvest), vox-a5-6 when ready, lod-seam after PC shots, lod-v2-2 after its fix | L | builder (INTEG) | next (after the 0.7.15 build) |
| UUID-LEAD-WARN | Until the user runs 0.7.15: don't save/quit while holding a leashed mob on a 0.7.14 server (all entities had UUID 0,0; fixed fae517b61 in batch 13) | S | user | open (until 0.7.15) |
| WORLDGEN-0005-RENAME | When the user installs 0.7.12+ and stops the server: rename MinecraftU worldgen/versions/0005-272c1bcb39b0a419.json back to 0005-206971192855eddd.json before its first start (user asked) | S | coordinator | open (user install; check if done) |
| IBM-VM-DELETE | Delete the IBM VM `ibm` ~2026-11-20 ($200 credit); never STOP it (NVMe wiped); move running agents' work off first | S | coordinator | todo (11-20) |
| ORACLE-DISK | Oracle VM (193 GB) can't hold a full preland (~96 GB a target) - prelands there die ENOSPC; grow it or use it only for oracle captures (user call) | S | user | open |
| LEFTOVERS-1101 | From the 11-01/02 notes: INST-2 build_host resume test flaky under load (make deterministic); foliage/decor min/max Y limits (trees done 29349d618); ENCH Unbreaking-all key defaults off (user said on) | S | Haiku | todo (low) |

## VILLAGER ALPHA 5 (VOX-A5; plan + user answers docs/extensions/villagers/ALPHA5.md; landed batch 13: A5-0 contract, A5-1 guards fight + duty, A5-7 1.14-style UI)
| ID | Task | Size | Agent | Status |
|---|---|---|---|---|
| A5-2 | Guard look: villager model + arms, poses, swing, armour layers, badge (shot: `screens.py rust vox_guards`) | M | builder | ready vox-a5-2 4f86cb27d (batch 14) |
| A5-3 | Stores + deliveries: armourer delivers gear to the post, essentials weighted, armour wear + repair at the smith | L | builder | ready vox-a5-3 5f727cfca (batch 14) |
| A5-4 | Meeting area: small groups on open ground near the heart block, spots move every 30 s, food tossed by farmer/butcher/fisherman | M | builder | ready vox-a5-4 698bc81d9 (batch 14) |
| A5-5 | Farmers 1.14 (harvest, replant, bone meal at L3) + butchers breed and cull (named animals never) | M | builder | ready vox-a5-5 610136707 (batch 14) |
| A5-6 | Trade XP levels + shared village day frame + duty of the day + moon week (rest day / double watch) + Masters as elders (was A5-4b) | M | builder | running vox-a5-6 (ibm) |
| A5-1-WEAR | A5-1 left hit wear unapplied; check after A5-3 (armour wear) lands, bench guards by instructions (oracle disk was full) | S | builder | todo (after batch 14) |
| A5-8 | Looks: hat per profession + level badge, face templates (`vox_templates.py`; the user draws them); after A5-2 | M | builder | todo |
| A5-9 | Fletchers make bows for guards | S | builder | later (after the alpha 5 playtest) |
| A5-BUILD | Alpha 5 build + user checklist (ALPHA5.md section 5) once A5-2..A5-6 land | S | coordinator | todo |

## LOD V2 (docs/extensions/lod/V2-PLAN.md + answers rounds 1-3; tech: BEST-LOD-TECH.md, LOD-TECH-2-HORIZON.md, LOD-TECH-HARDENED.md; discrete GPUs only)
Build order (HARDENED): rig -> seams + skirts -> fast refine + T7 -> format 4 bump -> T1 morph -> T4 -> T3 -> T2 GPU mesher -> zoom / population / T5 / gate. V2-0 rig landed (batch 12).
Shelved (not landed): lod-v2-1 e660e7b4a (no seam win, +0.06 ms), LK-7 worktree-agent-a3c4d90a (no seam win, +3-7 % GPU), LK-6 plant cards (dE worse; retune in V2-8), GEN-POOL-WIDE a659b58a (no gain).
| ID | Task | Size | Agent | Status |
|---|---|---|---|---|
| LOD-SEAM | Seam root cause (`U:/mcwt/reports/lod-seam-diagnosis.md`): water top 8/9, boundary walls closing the real-chunk cut, water mip light + format bump, rig cameras + settle + high ocean camera | M | builder | running lod-seam (gcp); PC shots before landing |
| LOD-SEAMLESS | Fable study: visually seamless LODs (user 11-16) -> `lod-seamless.md` | S | reviewer (Fable) | running |
| V2-2 | Fast refine + T7 horizon field: sharp time 60.9 -> 16.75 s, but frame thread 79 -> 774 us/tick; move work off the frame thread (<= ~120 us), measure T7 on mountains, else flag it off | M | builder | running lod-v2-2 7e6ab7b3a (rework) |
| V2-3..V2-11 | Zoom + LRU (L5), fill plane + format (L11), shading bricks, level crossfade (L6), populated seed (L3), plants far (L9), grain tier (L10), GPU mesher, tuning | L | builder | todo (one `lod.wgsl` builder at a time) |
| LOD-IGPU-SERVER | Weak iGPUs: small server-hosted LOD (6-16 chunks) instead of the standard LOD (user 11-15) | M | builder | later (low) |

## PLAYTEST-1115 (user notes on 0.7.13: docs/playtest/NOTES-0.7.13.md)
Landed in 0.7.14: M1-M8 (RD 80 slider, locate teleport, Manager groups, doWeatherCycle, F3 day counter, spectator, instant Tab, dynamic-light curve), L1, L4, L8, L12, V1, V3-V6, V15 (Ledger setup); V8 UI = A5-7, V10 fight = A5-1 (batch 13).
| ID | Task | Size | Agent | Status |
|---|---|---|---|---|
| PT1115-LOD | L2 seams -> LOD-SEAM; L7 refine -> V2-2; L3 population, L5 zoom, L6/L11 gradual tiers, L9 grass, L10 grain -> V2-3..V2-11 | L | builder | todo (LOD V2 rows) |
| PT1115-VOX | V2 meeting area -> A5-4; V7/V12 butchers + farmers -> A5-5; V9 looks -> A5-8; V10 look -> A5-2; V11 bows -> A5-9; V13 stores -> A5-3; V14 trade XP -> A5-6 | L | builder | todo (VOX-A5 rows) |

## OLDER OPEN ITEMS
| ID | Task | Size | Agent | Status |
|---|---|---|---|---|
| STUDIO-PRESETS-3 | Terrain presets (11) + ruins (8) in 3b; iterate with the user's feedback from the Studio (in-cave / massif shots showed unloaded-chunk see-through) | M | builder | later (after the user looks) |
| BIG-OAK-STATE | Big-oak per-process state (decision parity-superflat-end-reentry) | S | porter | later (deferred) |
| VANILLA-PACKET-DROP | Vanilla packet-drop behaviour in the tracker (tracking parity read 0030daa41) | M | porter | later (regular play first) |
| MOB-PARITY-PROBES | docs/decisions/pending/parity-read-mobs.md: 4 rare suspected mismatches -> oracle probes first | S | porter | todo (low) |

## USER ROADMAP 2026-11-03 (optimisation first; then features in this order, lower rows much lower; memory roadmap-2026-11-03)
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| PERF-FLIGHT-1104 | User flight record 2026-11-04 15:44 (v0.6.30, Vulkan, RD 32, remote server, uncapped, vsync off): frames 15-20 ms of WORK (avg 16.4 ms, p99 22 ms) - ~10x our RD32 benches (1.4 ms). Find where it goes on the user's machine: add a per-stage frame breakdown to the flight recorder (main + render thread spans), then compare with gen_bench at RD32 on a remote-server world with 200+ entities | M | builder | partly: per-stage frame breakdown in the flight recorder 67151611f; 1 ms Windows timer at startup 4e2d295a7 (lead: 15.6 ms timer tick); needs a new F3+R record from the user if it recurs |
| BIOME-ATMOSPHERE | World Studio: custom particles + fast volumetric fog per biome (user 2026-11-10); plan docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md, slices ATM-1..8 | L | builder | ATM-1 9e71e050f, ATM-2 976710c30; ATM-3..8 todo |
| GP-3..GP-6 | Entities (C8, then pose on the GPU), terrain culling leftovers, rain/snow on the GPU, iGPU memory path - see GPU-PLAN.md | M-L | builder | GP-4 T-1 + T-3 DONE b73022a95; GP-3 C8 DONE ac39a8716 as entity_parallel DEFAULT OFF (identical frames, main CPU -13..22 %, but the emulator thread is the bottleneck: frame time up to 8 % worse at 360 mobs; revisit after E-2); GP-5, GP-6 todo |
| PERF-ROADMAP | User 2026-11-05: "we own the game, engine and pipeline ... a million nearly lossless techniques" - architect profiles client + server end to end and writes a ranked plan of lossless perf techniques (GPU-driven entity instancing/animation, GPU particles, persistent buffers + multi-threaded command recording, SIMD culling, frame pacing / tick-render decoupling, server tick parallelism, ...) with gain/effort per item -> slices | M (plan) | architect (Opus) | plan d8622ac6f (docs/extensions/perf/ROADMAP.md); landed C2 7b655ea1b (anim mips cached, ~0.1-0.2 ms/tick), C3 2fb32f29b (block entity list + hidden skip), C4 d6d3f4898 (hidden frames/paintings skipped; GL fallback not re-gated - check in the next screens gate), C5 ac4d3a967 (net-decode thread, small gain; dense entity table = next lever); C7 running; C1 needs a 0.6.33+ F3+R at the farm; C6/C9/S4 need user decisions |
| VOICE | Full proximity voice chat (plan + user questions first) | L | architect -> builder | plan + answers; V1 6334434b8; V2 c7e4c1c5b; V3 caebbb6ee; V4 8219ea68f (groups normal/isolated + password, whisper 8 blocks no default key, voice-off icon, COMPAT 14); voice POP at talk start being fixed (quick patch 0.6.32); V5 (Server Manager router help) .. todo |
| CUSTOM-ART | Custom music discs + paintings uploaded to the server, managed in game: easel block (pick size, upload image, downsample filter), disc-writer block (upload a sound file); files hosted on the server (plan first) | L | architect -> builder | plan + answers; A1 ebf2d8fbf (blocks/items/recipes, COMPAT 12); A2 9164aae48 (MCRS| plan + answers; A1 ebf2d8fbf; A2 9164aae48; discs + Disc Lathe 0129f8e81 (COMPAT 15); dispenser->jukebox 31b516ecb; paintings/Easel running |
| LOD-G3..G5,G7 | LOD: mesh shaders (add-on path), bindless one buffer, async compute selection, impostors past L4/L5 - see lod-l4.md; after G6/G1/G2 and real-GPU numbers (L12) | M-L | builder | todo |
| SHINE | Shine-inspired, all configurable on a settings page: coloured light tint on lit blocks (vanilla style), emissive glow for things visible in the dark (xp orbs, redstone...), optional masked-pixel bloom | M | builder | PLAN docs/extensions/shine/PLAN.md; slice 1 emissive glow landed fa1990da9 (shine_emissive off, shine_glow 100; Vulkan terrain only; held/dropped items, tint, bloom = next slices) |
| REPLAY | Replay mod + editor app (plan first) | L | architect -> builder | todo |
| SPAWN-SONAR | Balanced cave/spawn-space finder for mob farms (user 2026-11-03: "I hate having to Xray to find caves ... feels like cheating"; must NOT look like the light-level overlay; then: "maybe ... make it an item like a radar type block that highlights through"). Design: a craftable **Sonar block** (survival recipe, mid-game cost e.g. redstone + iron + note block/quartz; placeholder 16x16 texture until the user makes one): right-click it (or give it a redstone pulse) to send a ping - an expanding ring sound/visual from the block, then for a few seconds the dark spawnable pockets (block light <= 7, solid floor, 2-high air, per 1.6.4 hostile spawn rules) within mob-spawn distance of the block (24-128 blocks) show THROUGH the ground to nearby players as soft translucent coarse blobs (clustered cells, colour/opacity by pocket size/depth), then fade; never shows ores/blocks; cooldown per block (e.g. 10-30 s); server switch + cooldown setting. Possibly a handheld version later. New block id -> COMPAT bump. Default: on as a survival block (user decides) | M | builder | SN-1/2 in 3b (default OFF until SN-3); SN-3 client view todo; PLAN docs/extensions/spawn-sonar/PLAN.md |

## EXTENSION enchanting rework (ENCH; off by default; design docs/extensions/enchanting-rework-design.md)
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| ENCH-9 | export report lines + an export check with tagged items and above-max levels loaded by the original server | M | Sonnet | todo |

## PLAYTEST 7 (user, 2026-10-21, server playtest notes; screenshots .gib/playtest7/7-9.webp) — next client/server fixes
Rule: compare each against the original client/server with an oracle probe or scene; vanilla glitches stay (never hand-coded).
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| P7-1 | CRASH: joining a server right after the game starts crashes the client | S-M | Sonnet | diagnostics landed (crash-reports/ + early-join harness; not reproduced; need a crash report) |
| P7-2 | Own player hitbox vs a block placed on its edge: input freezes / "panics" (vanilla fine); recheck pillaring prediction | M | Sonnet | partly: fuzz identical for cubes; pick-at-tick-start + vanilla trace landed; caught 'not ported' panic skipping the move packet is the lead (flight recorder logs it); fence/slab/stair bounds open |

## PLAYTEST 8 (user, 2026-10-21 evening) — regressions first
| # | Item | Size | Model | Status |
|---|---|---|---|---|

| PT8-5 | LOW PRIORITY (user: 'on a second look isn't really too bad'): note block + repeater music felt laggy on mc_serve and could slow the server for others; agent stopped early, partial work in worktree agent-a81bf376ae5953d21 (measure vs the original server first) | M | Sonnet | low priority |

## Next
| # | Item | Size | Model | Brief |
|---|---|---|---|---|
| B4 | partly (beb6b57f: 26 of 28 scenarios; 2 left). Was: **NEXT (user 2026-10-17): extreme portal / dimension soak + mutation**: portal blocks 90 (nether portal) and 119 (end portal) placed where vanilla never puts them (nether portal in the End, end portal in the Nether / overworld without a frame, portals at chunk borders, at y 0 / 255, stacked, broken mid-crossing), players and many entity kinds (items, mobs, riders + vehicles, minecarts with chests, falling blocks, arrows, xp orbs, pearls, leashed mobs, dying mobs) crossing in every direction, logging out / dying / respawning in transit; every tick vs the original server, then mutation runs on the transfer code. Try to break it: record how the original behaves (incl. its own crashes) and match it | L | Sonnet | next window (19:10 UTC) |
| B2 | **User 2026-10-17: a future window should try hard to BREAK things.** Edge-case soaks on the VMs (long randomized worldsoak / edgesoak variants: redstone + pistons + hoppers + carts at chunk borders, many players joining / leaving / changing dimension, mob farms, TNT chains, saves + reloads mid-action, integrated server pause / LAN open, kicked mid-queue) compared tick for tick with the original server; and broad mutation runs (`mutgen.py` over whole modules landed since D240, `remote.py mutate` on both VMs) - every survivor killed by a stronger test or explained | L | Sonnet x2 + Opus review | docs/MUTANTS_VM.md, oracle/suites |
| K1 | (low priority, user 2026-10-17) Launcher-profile skins are only seen by yourself: other connected players see the default skin. Vanilla 1.6.4 clients fetch skins by name from Mojang's skin URL, so offline / launcher skins cannot reach them; an extension could share them between Rust clients (custom payload channel relayed by mc_serve / the integrated server, cached per player; vanilla clients keep the default). Check first what the Rust client fetches for remote players today | M | Sonnet | later |
| 1.7 | Delete the sandbox | M | Sonnet/Haiku | spec 3.7 |
| 2 | PARKED (user 2026-10-18: stats / achievements and client perf first); spec docs/decisions/pending/item2-renderer-seam.md (slices S0-S6, V0-V4). Was: Renderer seam (backend trait) before Vulkan | L | Opus design, Sonnet | REVIEW item 9 |
| 3 | Mod / extension system: DESIGN LANDED c2d72b73, all user questions answered (docs/decisions/pending/item3-mod-system.md "User answers"); next: slice M1 (brief in the doc), then M2 ...; add a slice for prebuilt mod packages + launcher import, and the in-game mod settings manager; was: mod-loader seams: named ids, height constant, entity extension point | L | Opus | after the Vulkan track (user 2026-10-18) |
| 5 | Item sprites from the atlas for GUI items, particles, vehicles, potions, fireballs | S | Sonnet | decisions pending/scene-pixels.md |
| 6 | Client sounds for ticked projectiles / bobbers; bobber hooking a client boat | S | Sonnet | pending/fishing-client.md |
| 7 | `ents_end` scene flaky under GPU load; `leaves_far` (view distance 0) rim 0.012 % | S | Sonnet | pending/leaf-filtering.md |
| 8 | Client mob ticks: enderman teleport, snow golem trail, horse animations, spider climbing, cart blocks, minecart sounds | M | Sonnet | D237 |
| 11 | Mutation runs for slices landed since D240 | S | Haiku (VM) | tools/scripts/mutgen.py, remote.py mutate |
| 15 | `a_bobber_floats_in_a_pond_and_eases_towards_the_packets` flaky on GCP (2 of 5). Six mc-jvm `java_math.rs` survivors, the other D239 survivors; `a_sandbox_throw_follows_the_original` fails on Linux; `worldnight` nondeterministic on the Oracle VM | S | Sonnet | docs/MUTANTS_VM.md newest section |
