# Overnight 2026-10-20

Minecraft 1.6.4 Rust port. Landed work since 2026-10-19 13:30 on origin/main: 120 commits (70 without merges).
Sources: git log, docs/QUEUE.md (LAST GCP NIGHT 2026-10-20, Playtest 8, NP / T10 / SP / VK rows), docs/NOT_PORTED.md (generated counts).

## Summary
- Not-ported list: open sites 32 -> 14. 142 sites are kept on purpose, each with evidence.
- Real divergences and crashes fixed: a survival crash (Strength + hitting a boat or minecart), cow love after a fall,
  babies from saves shifted half a width, portal step before the bed check, and more.
- Mutation campaign over NP4-NP8 and stronger probes (T10): all real survivors killed except one rare case.
- Client playtest fixes: pillaring stutter, item-use prediction, own fire, server placement into your own cell.
- Vulkan: distant terrain garbage fixed; fog follows render distance; render distance up to 32.
- Server performance: +6.2 % busy, +8.3 % exploring, tick CPU -3 % / -6 %.
- Anti-aliasing is parked (MSAA showed seam artifacts). Nothing blocking you.

## Not-ported clearing (NP4-NP11)
| Batch | Result |
|---|---|
| NP4 | 2 cleared (mob riders on horses), 11 kept, 5 left |
| NP4b | Cow in love keeps love after falling: real divergence, fixed |
| NP5 | 8 cleared, 3 kept. Survival crash fixed (Strength + hitting a boat / minecart) |
| NP5b | Item AttributeModifiers NBT tag |
| NP6 | 5 cleared, 5 kept. Babies loaded from saves shifted half a width: fixed |
| NP7 | 9 cleared, 6 kept. Portal step ran before the bed check: fixed |
| NP8 | Dragon part in lava / void, dragon saddle, tree-bin explosions, block entities changed while ticking, piston hurting player / TNT |
| NP2b / NP3b | Skeleton kept its bow after picking up a sword; idle wither used the animal wander formula. Both fixed |
| NP9 | Open sites 32 -> 14: 6 whole features, 8 gaps |
| NP10 / NP11 | Running at report time |
| NP-end | docs/NOT_PORTED.md is generated; verify fails on any new unlisted "not ported" panic |

Generated counts (docs/NOT_PORTED.md): 156 game-path sites = 14 open + 142 kept.
The coordinator note said 127 kept; 127 is the NP0 estimate of live sites before the campaign. The file is the source.

## Mutation campaign and probes (T10)
- Campaign over NP4-NP8: 113 mutants, 59 killed, 54 survived (43 real gaps).
- T10a and T10b strengthened the probes: all real survivors killed except one rare case.
- Found and fixed along the way: horse flags metadata dirty after change-back (T10b); attribute-modifier HashSet
  keeps its table size as Java does (T10c); a mob save no longer marks equipment attributes dirty (T10c).
- T10d (follow-range modifiers) running.

## Client playtest (Playtest 8)
| Item | Result |
|---|---|
| P8-6 pillaring | Client predicts block placement locally; 18 cases identical to the original client |
| P8-6b + P8-8 | Local item-use prediction for every item; no hand swing on air clicks; 79/79 identical |
| P8-6c (server) | Cake, repeater, comparator, pot, cauldron, brewing stand could be placed into your own cell. Vanilla refuses: fixed |
| P8-7 | Your own fire shows in first and third person |

## Vulkan and rendering
- P8-4: distant terrain garbage. A region-grow copy raced same-frame uploads with no barrier. Fixed: 9 corrupted sections -> 0.
- P8-5: fog follows the render distance, not the loaded chunks.
- F5: mipmaps and anisotropic filtering, off by default (your decision).
- Fog presets and curve; render distance to 32; server `extended-view-distance`; in-game Rust Graphics screens in your layout.
- Anti-aliasing: F2 (MSAA / FXAA) is built but not landed. MSAA showed seam and outline artifacts. Parked.

## Server performance
| Slice | Result |
|---|---|
| SP1 | +6.2 % busy server |
| SP2 | +8.3 % exploring |
| SP10 | Tick CPU -3 % (crowd), -6 % (busy) |
| SP3, SP8 | Dropped: no gain |

## Infrastructure
- All goldens backed up to D:\mc-golden-backup: GCP 268 files (6.5 GB), Oracle 224 files (21 GB), PC 4505 files.
- GCP disk recovered several times; golden compression saved 32 GB.
- testpar: spawn-protection test 150 s -> 10 s.
- clean_worktrees keeps fresh agent worktrees; mutgen locates candidates by text.

## Usage
- Weekly 83 % at 13:20 UTC (reset Tue 03:00 UTC). Target about 98 % per your temporary raise; hard cap 18 % per 5-hour window.
- One window ran over; agents were paused to recover.

## Open for you
- Nothing blocking.
- Personal builds v0.6.2 and v0.6.3 are in dist/. A new one can be made on request.
