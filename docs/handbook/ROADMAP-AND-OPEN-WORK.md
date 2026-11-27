# Roadmap and open work

Part of the project handbook (`docs/handbook/README.md`). A snapshot of 2026-11-27 (main `b2b1c6d3b`). Open work is
tracked live in `docs/QUEUE.md` (ranked, open rows only); this file explains it, adds the parked ideas that are not in
the queue, and lists the documents that were found out of date. **Queue rows lag behind git**: before starting a row,
`git log --oneline --grep <ROW-ID>` to see whether it already landed.

## 1. The owner's roadmap, in order

The roadmap of 2026-11-10 (it replaced the 2026-11-03 order): **finish the last features and QoL, then optimise the
server and especially the client, then the best-looking LODs.** On 2026-11-27 the owner added: polish before LOD (the
LOD look slices SEAM-LOOK and F4 were deprioritised). The standing priority order is bug-class audits > their bugs >
optimisation > features. Milestones: builds are `0.MINOR.PATCH`; the 0.7 series runs now; **1.0 was defined as "parity
plus the first mod system"**.

## 2. The night of 2026-11-27 (landed on main, goes into build 0.7.24)

The night of 2026-11-27 aimed at build **0.7.24** (needed by the owner's next afternoon): land the running fixes, a long
soak, then `land.py --full` and `package_personal.py`. Running or just landed that night (coordinator ledger
`U:/mcwt/reports/coord-night-notes-1111.md`, not in git):

All of the following is on main (`git log 83a028f8e..origin/main`, the commits after the 0.7.23 build); the build gate and packaging of 0.7.24
are the coordinator's next step. Decision notes are in `docs/decisions/pending/`.

- **Remote Linux manager, finished:** RM-8 (restore with the old world kept as `<world>.before-restore-<stamp>`, upload overwrite prompt,
  resumable zip downloads, remote Content tab, "New server" on the Host tab; `rm-8.md`), RM-9 (end-to-end test on a real Ubuntu VPS, Debian 12
  and Fedora 43; Pair again button, IPv6 listener, the game jar copy box; `rm-9.md`), RM-10 (the Linux guide, now checked against the code), and
  the audit `rm-audit-1127` packages A-E (`rm-fix-a.md` .. `rm-fix-e.md`): transport and handshake fairness, update probe / armed trial / fsync,
  **LAN-only agent by default** (`--allow-internet`, Host-tab switch, Tailscale counts as local), root-owned `/usr/local/bin/mc-agent`, privilege
  drop for `pair` / `unpair` / `status`, hardened unit and the systemd rollback unit, firewalld rules, hourly retry of a crashed server, backup
  free-space check, untrusted agent names, async unpair.
- **Pause When Empty** (SERVER-PAUSE, `server-pause.md`): default 300 s, 0 = off.
- **KEYBIND-MOUSE**: every key binding can be a mouse button.
- **PT22 slice 4 WATER** (world-tiled, still far water; ice keeps its surface in the mips).
- **DIMS-PANIC**: a mesh-ahead panic after a Nether death and overworld respawn, found by the new night soak (`soak_night.py`).
- **Audits and their fixes:** villagers (VOXA-FIX), save safety (SAVE-FIX-D), multiplayer sync (MPS-FIX), render robustness (RENDER-FIX
  A-F: swapchain / surface retry, device pick, memory budget, GPU-reset relaunch, hi-res memory check), voice / sound (TCP voice frames,
  SOUND-CAP 28), install / update (INSTALL-FIX-A..D: error boxes, Vulkan init crash guard, launcher single window, update lock), settings
  (labels, hidden rows, server clamps, `SETTINGS.md` check in preland), the code new in 0.7.23 (mesh cache, column bounds, ragdoll seed).
  The long-running-server audit's own fixes are in these (agent idle loops, save writer retry); no separate LONGRUN commit exists.

Still open from that night: PT22 slice 5 (SEAM-LOOK) and F4; the owner's HDR screen test; the list in section 3 "Owner decisions waiting".
Check `git log` for a row's id before assuming its state.

## 3. Open queue rows by area (`docs/QUEUE.md`)

**Bugs and audits**
| Row | What | Notes |
|---|---|---|
| RAGDOLL-AUDIT-FIXES, RAGDOLL-AUDIT-S | M1 tunnelling on long falls / noclip, M2 idle kick of a limp player panics the tick; S1-S8 (low-ceiling eyes, crawl exploit, save while limp, kick on gravity / fire, impact on reversal, teleport confirm, O(bodies x entities) scan) | `docs/decisions/pending/ragdoll-audit-1124.md` (or the archive) |
| PLACES-AUDIT-FIXES, VOX-REST-HEAL | villager places S1-S9 (double-booked queue cells, unreachable muster seat ...); hurt villagers heal while resting (~1 HP / 600 ticks) | `places-audit-1124.md`, `docs/extensions/villagers/PLACES.md` |
| LODSVC-AUDIT-2 | LOD service S3-S6 (commit errors counted, state file fsync, first-player store wipe on the tick thread, replan aborts the running region) | `lod-service-audit-1124.md` |
| PT22-RAG R6 | a high fall into water freezes the ragdoll; not reproduced | waits for the owner's report |
| P7-1, P7-2 | client crash joining right after start (diagnostics landed, not reproduced); own hitbox vs a block placed on its edge (fence / slab / stair bounds open) | the flight recorder logs the lead |
| PT8-5 | note block + repeater music laggy on `mc_serve` (low; measure against the original first) | partial work in an old worktree |
| B2, B4 | "try hard to break things": edge-case soaks compared tick for tick with the original; extreme portal / dimension soak (26 of 28 scenarios done) | QUEUE "Next" |
| 6, 7, 8, 15 | client sounds for projectiles / bobbers; two flaky scenes; client mob ticks (enderman teleport, spider climbing, horse animations ...); flaky / platform-specific tests and mutation survivors | `docs/MUTANTS_VM.md` |

**Parity (vanilla mismatches)**: BIG-OAK-STATE, VANILLA-PACKET-DROP, MOB-PARITY-PROBES (see [PARITY.md](PARITY.md)
section 5), mutation runs for slices since D240 (row 11).

**LOD** ([crates/lod.md](crates/lod.md))
| Row | What |
|---|---|
| PT22-LOD | slice 5 SEAM-LOOK (tall grass, leaves, L1 tint) and F4 tuning (`docs/extensions/lod/PT22-PLAN.md`); deprioritised 2026-11-27 |
| LOD-V2-5-REST | coarse-level bricks, merge-key relax, half-res planes; fence rails, stair / slab shapes |
| V2-3..V2-11 | zoom + LRU, fill plane + format, shading bricks, level crossfade, populated seed, plants far, grain tier, GPU mesher, tuning (`V2-PLAN.md`; several are already in the code: the row lags) |
| LOD-G3..G5, G7 | mesh shaders, bindless single buffer, async compute selection, impostors past L4 / L5 |
| LOD-IGPU-SERVER | weak iGPUs: a small server-hosted LOD (6-16 chunks) instead of the standard one (low) |
| PT1115-LOD | the owner's 0.7.13 LOD notes mapped onto the V2 rows |

**Features**
| Row | What | Doc |
|---|---|---|
| BIOME-ATMOSPHERE | ATM-1..7 landed; ATM-8 open (the QUEUE row still says ATM-3..8 todo) | `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md` |
| SHINE | slices after emissive glow: coloured block light, masked bloom, held / dropped items | `docs/extensions/shine/PLAN.md` |
| SPAWN-SONAR | SN-3: the client view (the block exists, hidden) | `docs/extensions/spawn-sonar/PLAN.md` |
| VOICE | V5 Server Manager router help, V6 | `docs/extensions/voice/PLAN.md` |
| CUSTOM-ART | paintings / Easel follow-ups | `docs/extensions/custom-art/` |
| REPLAY | replay mod + editor app (plan only) | `docs/extensions/replay/PLAN.md` |
| ENCH-9 | enchanting export report | `docs/extensions/enchanting-rework-*.md` |
| VOX-PLACES-P5 | optional places slice | `docs/extensions/villagers/PLACES.md` |
| STUDIO-PRESETS-3 | 11 terrain presets + 8 ruins, waiting for the owner's look | `docs/extensions/worldgen/PRESETS-3.md` |
| Mod system (row 3) | design landed (`docs/decisions/pending/item3-mod-system.md`, owner's answers in it); next slice M1; a draft modder's guide exists (`docs/modding/README.md`, `AGENTS.md`) | the 1.0 milestone |
| Renderer seam (row 2) | parked; spec `docs/decisions/pending/item2-renderer-seam.md` (the sink traits in the client are the de-facto seam today) | - |

**Performance**: PERF-FLIGHT-1104 (the owner's 15-20 ms frames at RD 32: needs a new F3+R flight record if it recurs);
PERF-ROADMAP C1 (needs a flight record at the farm), C6 / C9 / S4 (need owner decisions), C7; GP-6 (iGPU memory
path); GP-3 entity parallel stays off until the emulator thread is no longer the bottleneck (E-2).
`docs/extensions/perf/ROADMAP.md`, `GPU-PLAN.md`.

**Owner decisions waiting** (`USER-QUESTIONS` and the 2026-11-27 night): biome tuning (Windcut, Maple, Basalt,
Terraced); LOD detail by screen resolution; Alpine Tarns turquoise water; code signing of the exes; a wgpu fallback for
the GUI apps (`install-fix-a.md`: not done); HTTPS on 443 for the update host (the HTTP client refuses https rather than downgrade,
`update-security-audit.md`); voice activation sending in menus / unfocused (`voice-audit.md` finding 8: option of a Mute Microphone key or
muting while paused / unfocused); Bluetooth headset quality when the mic opens; a backup of the update-signing key (the owner's call);
GPU-reset relaunch default (built ON, 3 losses in 10 minutes -> GL for that run; the owner is to confirm); HDR screen test of 0.7.23;
ORACLE-DISK (grow the 193 GB Oracle VM or keep it for captures).

**Housekeeping**: WORLDGEN-0005-RENAME (rename a worldgen version file of the owner's MinecraftU world before its first
0.7.12+ server start; check if done); PLAYTEST-0722 items to fold into the next playtest file.

## 4. Parked ideas (not queue rows, or only mentioned in passing)

| Idea | State and notes |
|---|---|
| **Machine sleep / Wake-on-LAN** for a home Linux server | Owner 2026-11-27: experimental, off by default (agent suspend + a Wake button in the Manager sending WoL + a wake helper on an always-on device). Dropped for now because the owner has no always-on device; later options: router WoL, scheduled `rtcwake`. Only SERVER-PAUSE (pause ticking when empty) was built. The Linux guide already explains manual Wake-on-LAN (`docs/guides/LINUX-SERVER.md` "Power"). |
| **ARM (aarch64) agent** | The agent and `mc_serve` Linux builds are x86_64 only; `mc-agent install` refuses ARM. The machine-sleep idea wanted an aarch64 build for a Raspberry Pi as the always-on wake helper. Goldens must still be captured on x86_64 (the original jar's results differ on aarch64, `docs/CLOUD.md` "Arm"). |
| **Matrix server** | Owner idea 2026-11-27: host a Matrix chat server on the always-on Pi rather than on the sleeping game server. Nothing designed. |
| **LOD seam look** | PT22 slice 5 (SEAM-LOOK) and F4 tuning deprioritised 2026-11-27 ("polish > LOD"). Earlier seam experiments were shelved: lod-v2-1 (`e660e7b4a`, no seam win, +0.06 ms), LK-7 (no seam win, +3-7 % GPU), LK-6 plant cards (worse colour error), GEN-POOL-WIDE (no gain), LOD-MEM-C (no measurable effect). Branches kept, not landed. |
| **HDR highlights beyond 0.7.23** | Owner 2026-11-18: "not worth it unless doable well in one evening"; the 2026-11-25 HDR10 + tonemap scope shipped; light shafts stay as they are. |
| **Villages arena growth** | Vanilla's village arena grows per session (noticed in the VOX audit); a core queue line was proposed. |
| **Server-built LOD for weak systems** | See LOD-IGPU-SERVER. |
| **Studio as the modding tool** | The plan to make World Studio edit entities, spawns, structures from schematics, loot and textures, plus a UI refresh (`docs/extensions/studio/PLAN.md`, `FEATURE-BUILDER.md`, `LOOT.md`). Partly built. |
| **Modern backports, more** | The 29-feature list is built; new ones follow `docs/extensions/backports/PLAN.md`. |

## 5. Documents found out of date

Fixed on 2026-11-27 (DOCS-REFRESH): the root `README.md` (rewritten as a short intro), `docs/ref/COMMANDS.md` and `docs/ref/WORKFLOW.md` (current VMs:
civo and ovh preferred, then oracle, akamai; 422 screenshot scenes), `docs/HOSTING.md` section 2 (no setting stops the start any more; Pause When Empty),
`docs/CLOUD.md` (auto tiers: civo 0, ovh 0, oracle 2, akamai 3), `docs/guides/LINUX-SERVER.md` (every `TODO(coordinator)` resolved against the landed code).

Still out of date (not fixed here):

| Document | What is stale |
|---|---|
| `docs/QUEUE.md` | RM-0..RM-7 lists gaps RM-8 closed; PT22-LOD still says WATER running (landed); V2-3..V2-11 and BIOME-ATMOSPHERE lag behind git; K1 (skin sharing) is built as `share_skins`. The coordinator owns the file |
| Code comments | `crates/mc-net/src/lod_channel.rs` shows `[2]` as the first byte of its layout while `VERSION` is 9; `crates/mc-lod/src/codec.rs` says "format version (1)" while `FORMAT` is 8; `crates/render-gl/build.rs` and `docs/CLIENT_PERF_VULKAN.md` cite `docs/decisions/pending/vk3-*` / `vk4-*` files that were archived |
| `.claude/agents/builder.md` | still says "the 414-scene gate" (422 now) and "one agent game session at a time" (`docs/ref/WORKFLOW.md`: up to 3 sessions, benches exclusive) |
| `tools/scripts/nightly.py`, `land.py --help` | the nightly's docstring says it runs on "the Azure VM"; land's usage names `--vm civo|oracle` only (ovh and akamai also work) |
| Decision-file pointers | many docs and comments name `docs/decisions/pending/<slug>.md` files that `archive_pending.py` has since moved into `docs/decisions/archive/YYYY-MM.md`: grep the archive for the slug or its heading |
| `docs/PROJECT_BRIEF.md` | the original Java-first plan; superseded by the Rust decision (its status box says so) |

## 6. Where each kind of note lives

- Open work: `docs/QUEUE.md`; closed rows: `docs/history/queue-YYYY-MM.md`.
- Designs and the owner's answers: `docs/extensions/<feature>/`.
- Audit reports and recent decisions: `docs/decisions/pending/*.md`, older `docs/decisions/archive/YYYY-MM.md`.
- Playtest checklists and the owner's notes: `docs/playtest/`.
- Builds: `docs/BUILDS.md`; perf history: `docs/perf/STRESS-HISTORY.md`, `docs/PERF.md`, `docs/SERVER_PERF.md`.
- The coordinator's running ledger (not in git): `U:/mcwt/reports/coord-*.md` / `.txt` on the owner's PC; agents' full
  reports `U:/mcwt/reports/agent-<id>.md`.
