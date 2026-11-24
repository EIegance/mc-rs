# LOD-BORDER-METRIC: the level-border step metric, fixed (branch lod-border-metric)

Spec: `U:/mcwt/reports/lod-border-step-rootcause-1124.md`. Rig + metric only (tools/scripts), no game change, no COMPAT bump.

- `lod_look_metrics.level_step2` (the old `level_step` stays, labelled legacy): levels classified by the debug-1 HUE (level colour x face shade, nearest pair), only top|top
  neighbour pairs of two levels, the sample either side the same level's top, all six samples in the mask, nothing in the fog (debug-6 distance >= fog start, plus every
  pair whose coarse level starts beyond the fog: D6 saturates at 1023 blocks). Per level pair: n, |dY| across / beside, signed (coarse - fine). `only_class=1` = foliage only.
- Rig: scene `HC` (200 up over the spawn, pitch 12, lod_distance 256 -> L1 386 / L2 771 / L3 1542 / L4 3084 blocks, fog from 3072 with `--quality fast`),
  `--lod-distance`, `--quality`, `--truth-view`, diag 6 in `--v2`, `leaf` subcommand (forced-level foliage brightness).
- Decision: the fog level comes from the fast-quality thresholds (386 x 2^(k-1)); other qualities rely on D6 only. Summary line shows `excess/signed nN` (top|top).

## Numbers (rig, fast, bench world, same cache per exe; main = origin/main 1ae2cb6c, 5a = 339b603cc; pictures in U:/mcwt/reports/shots/lod-border-metric/)
Excess (across - beside) / signed (coarse - fine) mean dY, top|top, unfogged:

| scene / pair | main | 5a |
|---|---|---|
| DS L0\|L1 (n 408 / 414) | -1.89 / -5.04 | -1.93 / -5.43 |
| FS L0\|L1 (n 6) | -3.83 / +11.17 | -3.83 / +11.17 |
| HC L0\|L1 (n 1041) | +2.52 / -10.83 | +2.52 / -10.83 |
| HC L1\|L2 (n 536 / 539) | -0.40 / -2.32 | -0.15 / -2.32 |
| HC L2\|L3 (n 922 / 922) | +0.31 / -2.26 | +0.52 / -2.25 |
| HC all (n 2499 / 2502) | +1.08 / -5.84 | +1.21 / -5.84 |

5a does not move the level borders on top faces (its bake acts on side faces and foot-of-wall tops): correct and free, not a measured win, stays unlanded.
The real borders are small: L1|L2 and L2|L3 steps are ~0 excess (coarse side ~2 of 255 darker); the only real step is L0|L1 (coarse ~11 darker in HC, ~5 in DS), untouched by 5a.

## Leaf lead (forests 8-10 % brighter at L3): NOT confirmed
No forest border at L2|L3 in HC (foliage-only top|top: 20 pairs, none at L2|L3). Forced levels (`MC_LOD_DEBUG_LEVEL`, FS, view 12, lod 256, shared foliage pixels, ~40k):
L1->L2 +3.8 %, L2->L3 -9.0 % (darker, not brighter), L3->L4 +14.7 %. Geometry-confounded (coarser voxels change the face mix and silhouettes), so no clean
shader-only reading; no fix made (the sign is opposite to the lead). Open: a shader A/B (same frame, L3 leaf branch on / off) would isolate it.
