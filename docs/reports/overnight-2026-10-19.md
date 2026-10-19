# Overnight 2026-10-19

Minecraft 1.6.4 Rust port. Work since 2026-10-18 18:00 UTC. Source: git log (97 commits on main, 59 without merges),
docs/QUEUE.md, the Vulkan, server performance and not-ported plans.

## Summary
- Vulkan is playable and now faster than OpenGL (about 1.5x in the spin test).
- Terrain and particles run natively in Vulkan; indirect draws and GPU culling cut the CPU cost a lot.
- Launcher options landed: smooth frame limiter, FPS slider, particle culling and amounts, detail toggles, client relight, rod fix.
- Two plans written: server performance (SP0) and clearing the not-ported list (NP0). NP1-NP3 already ran: 7 crash fixes.
- Nothing is blocking you.

## Vulkan
Path: VK7 playable, VK7b native terrain and particles, VK10 indirect draws, VK11 GPU culling.

| Test (FPS, spin / fly) | OpenGL | Vulkan |
|---|---|---|
| view distance 10 | 1046 / 816 | 1560 / 1183 |
| view distance 16 | 640 / 533 | 1224 / 941 |

- Dense scene (8405 sections): frame 1.74 -> 0.76 ms (VK10). Terrain CPU 525 -> 157 us (VK11).
- Validation layers: 0 errors in 255-276 scenes and in live runs on the RTX 4060 Ti.
- Emulator cost per frame: 0.78 -> 0.21 ms.
- N1 instanced entities: zoo scene entity CPU 3.11 -> 1.25 ms (OpenGL 0.80). Next: N1b, a native part-matrix stack.
- Decisions you gave earlier: Vulkan is your primary renderer, GL stays the 1:1 parity reference and the default of oracle and tests.
  Two tiers: Vulkan 1.2 baseline, modern tier detected at start and overridable in the launcher.

## Launcher and client options (both renderers)
| Item | Result |
|---|---|
| Smooth frame limiter (144 cap) | frame-time stddev 1.58 -> 0.05 ms, 1 % low 78 -> 139 FPS. Default: the flattest (your decision). |
| FPS slider | landed |
| Particle culling, particle amounts | landed |
| Detail toggles | landed (sky, clouds, stars, sun/moon, fog scale, name tags, beacon beam, animated textures, FPS overlay) |
| Client relight option | the dark-lighting bug is proven SERVER-side. The client option is off by default (vanilla look). A server mod is queued (SL). |
| Fishing-rod fix | off in GL, on in Vulkan (your decision) |
| No Downloading-terrain screen | on any dimension change (option, default on) |
| Allocation audit | about 140 -> 3-4 allocations per frame |
| P8-1 bone meal sparkles | closed, test landed |

## Server performance (SP0, plan only, not started)
Plan: `docs/SERVER_PERF.md`. Ideas from Lithium, Phosphor and KryptonReno, only where every oracle golden stays identical.
- Measured busy server: entity AI 64 % of the tick, tracker 14 %.
- Measured exploring server: chunk population 40 %, lighting 16.5 %.
- Slices SPB and SP1-SP8, about 3-7 % each.
- Rejected for the core, moved to mods: Phosphor light fixes, Krypton packet skipping, compression level.
- Not started because of the usage budget.

## Not-ported plan (NP0)
Plan: `docs/NOT_PORTED_PLAN.md`. 127 live sites, 8 batches, about 28 agent-hours.
| Batch | Result |
|---|---|
| NP1 audit | 18 sites unreachable, 2 left |
| NP2 | 3 crash fixes (one was a 1 % spider-jockey panic), 9 unreachable, 6 left |
| NP3 | 4 crash fixes, 16 unreachable, 3 left. Iron golem and snow golem against 14 mob kinds: identical to the original with no change. |
- New leads: NP2b skeleton pickup divergence, NP3b idle wither wandering.

## Decisions taken alone overnight
- Radial fog default on NVIDIA (vanilla does that).
- Accepted known wall-clock GLTRACE flakes (ents_end and similar).
- Mutation runs moved to the Oracle VM.
- Agents delete their VM build dirs after merge.
- Killed a stalled 8.5-hour wait loop.

## Problems
- The GCP disk filled several times. Fixed with cleanup rules and `land.py clean-merged`.
- The PC lost power twice. All work was recovered.

## Usage
- Weekly limit 65 % (reset Tue 03:00 UTC, target 95 %).
- The 06:20-11:20 window stayed within its 10 % cap. The current window is at about 8 % of 15 %.

## Open for you
Nothing blocking. Optional look at the screenshots in `.gib/vk-reports/`:
- `relight` (cave A and B, vanilla vs relight)
- `rod-fix` (17 scene folders)
- `details` (10 detail toggle folders)
- `frame-limiter` (charts for 60 / 120 / 144, fixed and moving)
- `vk6-gui`, `vk7-look`, `vk7b-look` (Vulkan screenshots)
