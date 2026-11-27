# Glossary

Part of the project handbook (`docs/handbook/README.md`). The project's own words, in alphabetical order. Queue / slice
ids (like `PT22-LOD`, `ATM-4`, `RM-8`) are explained by their prefix under "Row and slice prefixes" at the end.

| Term | Meaning |
|---|---|
| **1.6.4** | Minecraft Java Edition 1.6.4 (2013), network protocol 78: the version this project ports and builds on. |
| **A/B** | A measurement of two builds or two settings on the same scene, interleaved (`*_bench.py`, `perf_ab.py`). Server A/Bs are judged by tick-thread instruction counts, client ones by GPU ms / CPU ms. |
| **Agent (`mc-agent`)** | The one-file Linux daemon that supervises `mc_serve`, backs up, serves files / worlds / updates and is controlled over a paired, Noise-encrypted TCP 25590 link by the Windows Server Manager (`crates/mc-agent`). By default it accepts managers only from private addresses (**LAN-only mode**; `install --allow-internet` or the Host-tab switch "Manage from the internet" opens it). |
| **Advanced Performance** | The settings pages that hold every lossless ("same picture, faster") option, default on (owner 2026-11-09). |
| **Alpha** | A code-first first version of a big feature built with light tests for the owner to play (skill `alpha`). |
| **Apply** | When a setting change takes effect: `Live`, `NextWorld`, `Restart` (registry field). |
| **architect** | The Opus agent for specs, subtle reviews, plans and audits (`.claude/agents/architect.md`). |
| **Audit** | A read-only review of one bug class across the code, with a ranked findings table and fix packages (skill `audit`; reports `*-audit*.md`). |
| **Band** | A vertical range of a tall / deep world outside the vanilla 0..255: the Deep below 0, the high band above 255. Stored in chunk records as `MCRS.Bands`, `MCRS.Deep`, `MCRS.High`; sent with protocol v2. "Band biomes" = vertical biomes in 4x4x4 cells. |
| **Base layer** | Vanilla 1.6.4 behaviour as ported; what you get with every extension off. Never changed except to fix a parity bug. |
| **Blend / blending** | World generation that joins newly generated chunks smoothly to already explored land of an older config (`mc-core/src/blend.rs`; per-world `worldgen/blend/`). |
| **builder** | The Sonnet agent that implements one extension slice (`.claude/agents/builder.md`). |
| **Build gate** | `land.py --full` (verify of the shipped build + one screenshot pass) before every build for the owner. |
| **Checked profile** | Cargo profile `checked`: release speed with overflow checks and debug assertions (D111). |
| **civo, ovh, oracle, akamai** | The Linux build VMs (by provider) in `tools/scripts/remote.py` `VMS` as of 2026-11-27. `gcp`, `aws`, `azure`, `ibm` are retired rows. |
| **Column level / column node** | LOD: a quadtree node of level L covers a square of `32 << L` blocks with its whole stack of sections; "F3 column meshes" draw coarse levels (>= 3) as DH-style columns. See [crates/lod.md](crates/lod.md). |
| **COMPAT** | `crates/mc-update/src/lib.rs` `pub const COMPAT` (56 on 2026-11-27): the compatibility level of our client/server pair. Bumped for new ids, new or changed packet meaning, world format changes. Drives the update offer and the fallback stand-ins; never a kick. |
| **Content pack (`.mcsp`)** | A deterministic zip of typed sections (entities, structures, atmosphere ...) used per world (`<world>/content/`) and sent to clients (`mc-content`). |
| **Coordinator** | The AI session that plans, briefs agents, lands and builds; it does not implement. |
| **Cross build** | Building the Windows exes on a Linux VM with llvm-mingw (`tools/scripts/cross_build.py`). |
| **CTM** | Connected textures (glass, panes, bars join; resource-pack CTM rules). One switch, default on. |
| **D-number (D123)** | An entry of the frozen phase-1 decision log `docs/DECISIONS.md` (D1..D253). Grep, never read whole. |
| **Deep, the** | The generated layer below vanilla bedrock (y < 0, down to -128) in deep worlds, with its own biomes, rules (`deep_hunt`, `deep_no_portals`), mob caps, and its wanted look: void dust in every air cell and fog particles. |
| **DH style / Voxy style** | The look target for LOD: like the Distant Horizons and Voxy mods (no tiled textures on big voxels, subtle noise only). |
| **Differential test** | A test that replays an oracle scenario in Rust and compares every record with the golden. Files `tests/oracle_*.rs`. |
| **dist profile** | Cargo profile for player builds: release + thin LTO + 1 codegen unit (+ PGO when a profile exists). |
| **DMD** | Dynamic mob difficulty extension (`mob_difficulty`). |
| **Emulator (emu)** | `render-vk/src/emu`: a GL-state emulator that turns the client's GL-style calls into Vulkan. The render thread that runs it is EMU-RT (`emu_thread`). |
| **ENCH** | Enchanting / anvil / repair rework extension. |
| **Export (vanilla export)** | The phase-1 check that the original server loads and re-saves a world the Rust server wrote (`check_world_export.py`, `verify.py --export`). |
| **Extension** | Any non-vanilla behaviour, behind its own registry setting. |
| **Fallback / stand-in** | The vanilla block / item / mob an older client (or a rolled-back world) sees instead of a new id (`mc-core/src/fallback.rs`, `mc-server/src/fallback_sub.rs`). `FLOOR_LEVEL` 32 is the oldest level served. |
| **Far ring / far chunks** | Real chunks sent past the view distance at low priority (`MCRS|Far`, `far_chunks`). |
| **Feature lane** | The default work lane: builder, own tests, preland, fast land. |
| **Flake gate** | Preland runs each new or changed test 3 times; `tools/flaky_tests.txt` lists known-flaky tests with reasons. |
| **Flight recorder** | Client ring buffers of ticks, packets, events and frame stages, saved by F3+R or on a panic / stall (`flight.rs`, `docs/ref/FLIGHT_RECORDER.md`). |
| **Frontier** | Worldgen: the boundary between chunks generated by an older config and new ones (per-world `worldgen/frontier/`), used for blending. |
| **Golden** | A recording of the original game's behaviour (`oracle/golden/<suite>.golden[.gz]`), gitignored. |
| **Golden overlay** | A worktree's own `oracle/golden-overlay/` for new captures; promoted into the shared golden dir by `land.py`. |
| **GP-n, GPU plan** | Rows of `docs/extensions/perf/GPU-PLAN.md` (GPU-side performance work). |
| **Hard rules** | The `CLAUDE.md` rules: offline only, never commit Mojang material, extensions behind settings, record decisions, update PROGRESS / QUEUE. |
| **Heavy / light job** | `remote.py` job size classes: light = 1-2 small crates or a filtered test; heavy = workspace, client, cross builds, captures. |
| **INTEG (INTEG-n, integ-bNN)** | An integration branch that merges several ready branches (usually settings branches that collide on key lists), runs one preland, and lands as one (skill `land-batch`, `integ-brief.md`). |
| **Integrated server** | The server thread inside the client process that runs single player, joined by `MemoryPipe` (same `Host` / `Net` as `mc_serve`). |
| **Junction** | A Windows directory link from a worktree into the main checkout (`oracle/golden`, `vendor-private`, `reference`, `tools/rust`, `tools/jdk`, `tools/bin`; `worktree.py link`). Deleting a worktree without removing them first deletes the shared data. |
| **Land** | Merging a branch into main with a check and pushing (`tools/scripts/land.py`); prints `LANDED <sha>` or `LAND FAILED at <step>`. |
| **Lease** | A file under `U:/mcwt/leases/` that protects a checkout's VM directories from the disk GC while a PC process uses them. |
| **Level L (LOD)** | One LOD voxel = 2^L blocks; a section covers `32 << L` blocks a side; levels 0..7. |
| **LOD** | Level of detail: distant terrain drawn past the render distance (`mc-lod`, `lod_*` settings). |
| **Lossless** | An optimisation that gives the byte-identical picture or identical behaviour, proved by a picture gate or tests. |
| **MCRS / `MCRS|*`** | The project's prefix: plugin channel names (`MCRS|Lod`, `MCRS|Vox` ...), NBT tags (`MCRS.Format`), files (`mcrs/`, `data/mcrs_*.dat`), "Minecraft 1.6.4 RS" (the suite's product name). |
| **`.mcu`, `.mcl`, suite** | Signed client update bundle, signed Linux server bundle, and the signed suite (manifest + content-addressed files) used by the installer and launcher updates (`mc-update`). |
| **`.mcwg`** | A World Studio world generation pack. |
| **Mutant / mutation testing** | A deliberate small code change the tests must catch (`mutgen.py`, `mutate.py`, `tests/mutants/`). A survivor is a change no test noticed. |
| **Not ported** | A vanilla path deliberately left as a panic with "not ported" instead of guessing; listed in the generated `docs/NOT_PORTED.md`. |
| **Offline account** | The chosen username is the identity; no Mojang / Microsoft login, ever. |
| **Oracle** | The original 1.6.4 jars run headlessly by Java probes to record goldens (`oracle/`, `tools/scripts/oracle.py`). Also "the screenshot oracle" (`screens.py`). |
| **Owner (user)** | The person the project belongs to, who decides features, defaults and looks, and playtests builds. |
| **Pair code / fingerprint** | The 30-minute, single-use code `mc-agent install` or `mc-agent pair` prints and the Manager types to pair; the fingerprint is a short hash of the agent's key, shown after pairing and by `mc-agent status`. |
| **Parity / parity bug / parity lane** | Behaving exactly like vanilla; a mismatch with every extension off; the lane that fixes it against the oracle ([PARITY.md](PARITY.md)). |
| **Pause When Empty** | Server extension (`pause-when-empty-seconds`, default 300): an empty dedicated server saves and stops ticking until the next login; the Manager shows "Paused (no players)". |
| **Perf layer** | Cargo feature `perf-layer` (on in shipped builds): pure work precomputed on worker threads and committed in vanilla order. |
| **PGO** | Profile-guided optimisation of the `dist` build (`pgo_collect.py`, profile `vendor-private/pgo/mc.profdata`). |
| **Phase 1 / phase 2** | Phase 1 (2026-10-09 .. 10-26): the bug-for-bug port. Phase 2 (since 10-26): the owner's game through extensions. |
| **Picture gate** | A check that an option's frames are byte-identical on and off (`MC_GFX_DIFF=<key>:...`, `*_diff.py`). |
| **Playtest** | The owner playing a build with a checklist (`docs/playtest/PLAYTEST-<v>.md`) and writing notes (`NOTES-<v>.md`). |
| **porter** | The Sonnet agent of the parity lane (`.claude/agents/porter.md`). |
| **Preland** | `tools/scripts/preland.py --quick`: the agent's check before reporting (clippy + tests of touched crates and dependents + python tests + not-ported check + flake gate) on a VM. Last line `PRELAND OK` / `PRELAND FAILED`. |
| **Probe / scenario / suite** | Java code run against the original jar (`oracle/java/`); a scripted situation (`Scenario<Name>.java`); a named capture (`oracle/suites/world<name>.json`). |
| **Protocol v2 (proto2)** | The connection mode for tall / deep worlds, switched by `MCRS|Proto2`; adds packets 240..247, 249. |
| **Real vs Seed (LOD)** | LOD data voxelised from real chunks ("Real") always wins over data generated from the world seed ("Seed", seedgen). |
| **Reference** | The decompiled, remapped 1.6.4 source in `reference/` (gitignored, read-only, never copied). |
| **Relaunch on GPU Reset** | Client setting `relaunch_after_gpu_reset` (default on): after a lost Vulkan device the game saves and restarts in the same world; 3 losses in 10 minutes use OpenGL for that run. |
| **Registry** | `crates/mc-settings/src/registry.rs`: the one table of every non-vanilla setting. |
| **remote.py** | The driver that sends heavy jobs to the Linux VMs (`sync`, `test`, `clippy`, `verify`, `capture`, `status`, `gc` ...). |
| **reviewer** | The read-only Fable agent for workflow / tooling reviews. |
| **RM** | Remote manager: the Windows Server Manager driving servers on Linux machines through `mc-agent` (RM-0..RM-10). |
| **`rust-extensions.txt`** | The single settings file of the client and launcher in the game folder (format 2, non-default keys only). |
| **Screens / scenes** | The screenshot oracle (`tools/scripts/screens.py`) and its scene files (`tools/screens/scenes/*.txt`; 422 compared). `rustonly=1` scenes are never compared. |
| **Seam** | LOD: the boundary where real chunk meshes end and LOD begins (and between LOD levels); the hardest look problem (holes, overlaps, colour steps). |
| **Seedgen** | The client generating LOD terrain itself from the world seed and the server's generator config (`MCRS|Gen`), so LOD works on any server (`lod_seed`). |
| **Shelved** | A branch that measured slower or gained nothing: kept, never landed (owner rule). |
| **Sidecar** | A file of ours next to the vanilla world files (`mcrs/fallbacks.json`, `data/mcrs_villages.dat`, `worldgen/`, `custom_art/` ...), each with its own version. |
| **Sink** | A trait that separates what the client draws from how (`TerrainSink`, `EntitySink`, `ParticleSink` ...): GL and native Vulkan implementations. |
| **Skirt** | LOD: extra vertical faces at node edges that hide cracks between levels. |
| **Slice** | One unit of work for one agent, landed as one branch (skill `slice`). |
| **Soak** | A long run of servers and bots looking for crashes and leaks (`soak_night.py`, `soak_serve.py`, `mc_bot`). |
| **SP switch** | The single-player twin of a server-side setting (`.integrated(...)` in the registry). |
| **SPX** | The server perf extension idea: behaviour-changing server optimisations as a toggled extension, default off (vanilla-identical ones go in core). |
| **Stamp (preland stamp)** | `U:/mcwt/reports/preland-ok/<git tree hash>.txt`, written by a clean preland; `land.py` skips its check for a branch whose merged tree has one. Also: the **world stamp** (`mcrsBuild` in `level.dat`) and the **gen stamp** (`MCRS.Gen` in chunks). |
| **Studio** | World Studio, `mc-world-studio.exe`, the world generation editor. |
| **Suite** | The whole set of programs ("Minecraft 1.6.4 RS": game, launcher, Manager, Studio) installed and updated together. |
| **Tier (VM / GPU)** | `remote.py` `AUTO_TIER`: the VM overflow order. `vk_tier`: the GPU class picked from the one-time GPU bench. |
| **triage** | The Haiku agent for mechanical chores. |
| **Vanilla** | The original Mojang 1.6.4 behaviour (bugs included). |
| **VERSION** | The repo-root file with the next build's version (`0.MINOR.PATCH`). |
| **VOX** | The villager overhaul extension (villagers, guards, places, Cleric). |
| **Worktree** | A separate git checkout per agent (`.claude/worktrees/agent-<id>` or `U:/mcwt/<name>`), linked to shared data by junctions. |

## Row and slice prefixes

| Prefix | Area |
|---|---|
| `ATM-n` | biome atmosphere (World Studio + client) |
| `BP-n`, `bp_*` | backports |
| `DMD-n`, `DMD-AI` | dynamic mob difficulty |
| `ENCH-n` | enchanting rework |
| `F1..F6` (fallbacks), `F1..F4` (LOD PT22 look) | depends on the doc: `fallbacks/SPEC.md` or `lod/PT22-PLAN.md` |
| `GP-n`, `G1..G7` | GPU plan; LOD GPU items (`docs/decisions/pending/lod-l4.md`) |
| `HZ-n`, `SOD-n`, `SP-n`, `PERF-n`, `C1..C9`, `S1..S4` | performance rounds (HZ, Sodium-inspired SOD, server SP, PERF-ROADMAP client C / server S) |
| `INST-n` | installer suite |
| `L1..L12` | LOD plan slices or the owner's numbered LOD notes (check the doc) |
| `MT-n` | mouse tweaks |
| `P7-n`, `PT8-n`, `PT22-*`, `PLAYTEST-<v>` | items from the owner's playtest notes (playtest 7, 8, build 0.7.22 ...) |
| `RM-n` | remote Linux manager |
| `SET-n`, `SET-UI` | settings registry and settings UI |
| `SN-n` | spawn sonar |
| `SRV-UPDATE` | client updates from servers |
| `V1..V6` (voice), `V2-n` (LOD v2) | voice slices; LOD version 2 slices |
| `VK3`, `VK4`, `VK-A`, `EMU-RT` | Vulkan renderer slices |
| `WG-*` | world generation (WG-B, WG-C4 blend quality, WG-D9 tall / deep gates, WG-UPG upgrade) |
