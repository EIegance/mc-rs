# Work queue (ranked)

One row per item: status (`todo` / `running <agent>` / `landed <sha>`), size, model, one-line brief. Details for an item
live in the file it names; write a full brief from `.claude/skills/slice/brief.md` when starting it.

## Running
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| R0 | Land the enbt merge: local main is ahead of origin (enbt branch merged, D252/D253). A GCP capture of the 245 enbt suites (all suites with `estate` lines + worldfly/n/w/s + worldlightstream) runs detached on GCP (`oracle.py -j 8 worldadventure ...`). Wait until `remote.py status --vm gcp` shows no oracle.py; check its output (`ls -dt ~/mcwt/jobs/capture-*` on the VM, or `remote.py attach <job>`) says deterministic for every suite; then `python -I tools/scripts/land.py` (verify --perf-layer --export, screens, push). If a suite is missing, `remote.py capture <suite> --vm gcp`. | S | coordinator (zero tokens while waiting) | 243/245 deterministic (01:30 UTC); worldnaturaljockey golden = one variant (known harness non-determinism, MUTANTS_VM.md:235); worldsoak recaptured alone (-j 2, started 02:05 UTC, ~1.5 h, 2 x 5.3 GB) after ENOSPC #3; then land.py R0-R8 |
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

## Next
| # | Item | Size | Model | Brief |
|---|---|---|---|---|
| 1.1 | done -> R7. Integrated server slice 1: host library (`mc_server::host` from mc_serve's main) | M | Sonnet | `docs/decisions/pending/integrated-server-spec.md` section 3 |
| 1.2 | done + reviewed -> R9. Integrated server thread + memory pipe, headless, step mode; Opus review of the ordering | M | Sonnet + Opus review | spec 3.2 |
| 1.2b | Integrated follow-ups (Opus review): after a kick mid-queue vanilla keeps handling the queue on the removed player and runs onDisconnect again (port stops); 2501-packet cap per handler tick; slice2 note wording | S | Sonnet | pending/integrated-server-slice2.md |
| 1.3 | Client on the pipe behind `--integrated` | M | Sonnet | spec 3.3 |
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
