# TERRAIN-CLUSTER-CULL (2026-11-10): measured, recommendation NO-LAND (nothing implemented beyond a slope experiment, reverted)

Rig: `gpu_gate.py`, cross-built client (dist) of main fbc73c5a, RTX 4060 Ti, 1080p, bench world, medians of 2 rounds, GPU ms.

## Baseline (this session; matches the GP-8 note)
| RD | LOD | GPU frame | terrain | lod pass | water | rest | CPU render |
|---|---|---|---|---|---|---|---|
| 16 | off | 0.58 | 0.43 | - | 0.02 | 0.13 | 0.48 |
| 16 | on | 0.97 | 0.45 | 0.39 | 0.02 | 0.10 | 0.51 |
| 32 | off | 0.59 | 0.33 | - | 0.11 | 0.15 | 0.83 |
| 32 | on | 1.10 | 0.47 | 0.38 | 0.12 | 0.13 | 0.91 |

## What exists
The 7 + 6 facing buckets per section already give the backface-by-direction test (per section, eye vs the bucket's nearest plane), plus the section frustum test,
in `terrain_cull.wgsl`; occlusion (box raster) is per section. A cluster cull adds only (1) frustum per cluster, (2) a tighter per-cluster plane for the backface test.
(2) matters only for an eye inside a section's vertical extent (rare). (1) removes the quads of straddling sections that lie outside the frustum: about 2 of ~12 sections
across the frustum width at 200 blocks, half outside = ~8-15 % of the drawn quads at best. Quads inside a bucket are in mesher order (y-major slabs of 16x16), so tight
spatial clusters need a Morton re-sort of the quads inside each bucket, which changes the draw order of coplanar ties (the byte compare would need re-proving).
Per-cluster occlusion would need ~10x the boxes of the raster pass (3.3 k sections -> tens of thousands): not cheap.

## Slope: what one fewer quad is worth
- Experiment (`MC_VK_CULL_DIV=n`, draws 1/n of each run; branch commit 612aea9ff, reverted): terrain 0.43 -> 0.35 (n=2) -> 0.15 ms (n=4) at RD 16 LOD off. It is **confounded**: holes
  also remove the visible surface's fragments (and let the LOD pass shade more: 0.39 -> 0.56 / 0.67), so it bounds P+G, not geometry. Useless as a vertex slope.
- Clean slope from the GP-8 split: occlusion off adds ~2.6 M hidden quads at RD 32 for +0.8 ms terrain = **~0.3 ns per hidden quad** (vertex fetch + 4 x place() + raster, early-z rejected).
- Cluster cull removing 10-15 % of the 427 k drawn quads = 43-64 k quads x 0.3 ns = **0.013-0.02 ms of 1.10 ms (1-2 %)** on the RTX at RD 32; under the gate's noise (+-0.01 ms).
  CPU: not lower (more commands per section, bigger cap), render thread +0.0x ms at best.
- Weak iGPU: the per-quad cost scales with ALU / vertex throughput: Vega 8 ~20x, UHD 620 ~50x slower than the 4060 Ti -> 0.3-1 ms of an iGPU frame that is 8+ ms (3-10 %), best case; not measurable here (no iGPU on the PC).

## Indexless vertex pulling (b), by analysis, not built
Index bytes 24 B / quad = 10 MB at 427 k quads = 0.035 ms of bandwidth at most on the RTX, mostly cache hits (the same index prefix every draw). Pulling by `vertex_index / 4` shades 6 vertices a quad
instead of 4 (the post-transform cache no longer shares them): +50 % vertex ALU, which is the weak iGPU's limit. Net loss on the target hardware. Needs the arena as a storage buffer and every terrain pipeline reworked.

## Decision
Neither (a) nor (b) is worth landing: <= ~0.02 ms (RTX) for a mesher re-sort, a larger cull table, more indirect commands and a new tie-order risk. No setting added. Revisit only with a measurement
on a real iGPU showing the terrain vertex stage above ~30 % of GPU ms (`MC_VK_DEVICE` + gate rig), and then do the Morton re-sort + frustum-only clusters first.
