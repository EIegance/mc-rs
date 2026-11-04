# Overnight / day report 2026-11-03 → 11-04

**Build 0.6.30** (e8940e8b) shipped from `dist/` (gate: verify OK 5772 + perf-layer tests, screenshots skipped at the user's request).
Publish via Server Manager > Builds. COMPAT 10: players and servers must all update.

## Landed
| Item | Commit | Result |
|---|---|---|
| PT10-FOV-FIRST visible sections first | 2eb46da1b | new sections re-culled every frame; out-of-view only gets leftover budget |
| Load hitch (frame-thread priority) | d0d993885 | 2-core PC: frames > 25 ms during a fill 8-12 -> 0 |
| PERF-STREAM | d1791160d | fill meshing off the frame thread, budget vs frame; flight p99 -30..60 %, frames > 4 ms RD12 159 -> 5 |
| PERF-STREAM-2 | aecdd44c1 | async distance re-sort + lists; RD24 p99 5.3 -> 3.4 ms; RD32 frames > 8 ms 130-196 -> 29 |
| PERF-GEN-1 | 71f969abf | sprite catch-up index, log-only reads: frame -16..34 % (forest RD32 626 -> 954 fps) |
| PERF-GEN-2 | 5b3596c2d | dense visible mirror, column cull skips: RD32 -20..24 %, RD16 -8..12 % |
| B4 End-exit drops | 0285e7535 | leaving the End dropped no cursor/crafting items; oracle b4qend identical |
| SET-7 settings reference | 89e316560 | docs/ref/SETTINGS.md generated from the registry |
| Music & Sounds own screen | 0eddfc468 | modern-style window; removed from the big page |
| AIR-BUBBLES | ad824b61e | `bp_air_refill` +4/tick, default on |
| SPECTATOR slice 1 | 9fff8d696 | gamemode 3, noclip/fly, invisible, no interaction; COMPAT 10 |
| LIGHT-HELMET | f24fc048b | Illumination I-III (id 8), cone 12/20/28 blocks, works with Dynamic Lights off (native Vulkan) |
| VOICE V1 | 6334434b8 | pipeline without network (Opus, jitter buffer, mixer, Voice slider, mic test) |
| Plans + user answers | VOICE, LOD, CUSTOM-ART | docs/extensions/{voice,lod,custom-art}/PLAN.md |
| Findings | VK-L2 4e2ef6686, V1 goldens | client relight off by default (no hitch); both VMs hold the same 671 goldens |

## Landing / running
- Landing: VOICE V2 (proximity voice, UDP + TCP fallback, ChaCha20 ~2 us/packet, keys: orbit F4, deposit G; denoise/AGC off; existing servers keep voice off; COMPAT 11) + PERF-GEN-3 (visible bitmap: walking RD32 -25 %, 500 mobs -9 %, Nether -6..10 %).
- Running: stained glass pane z-fighting + CTM not applying (user report 11-04), CUSTOM-ART A1, LOD L1.

## Questions for the user
1. The perf bench builds Windows exes on your PC (cargo, -j4) - there is no cross-compile path. OK to keep doing that for benches only?
2. Not looked at in game yet: Music & Sounds screen, Illumination cones, spectator UI.
