# lod-v2-3: LRU residency for the zoom cone (D1)

Already on main before this slice (L5, `lod-zoom`): focal by the real FOV every frame, view-cone refinement within EXTRA_NODES, the zoomed `too_coarse` rule, GPU walk tests at a zoomed focal
(`cull.rs` `a_zoomed_frame_keeps_the_leaves_of_the_plan_it_applies`). Missing was D1's residency: a zoom end removed every cone section from the renderer, the next zoom re-meshed them.

Built (`client/src/lod_render.rs`)
- A section that leaves the plan *under a leaf* (`unwanted_pyramid` + a plan leaf above it) is not removed: it moves from `layers` to `retained` (still on the renderer, its node not ready, so the walk
  never draws it). `request_missing` takes it back with no mesh job (`revived`). Out of range / under real chunks / stale: removed at once as before.
- Budget: 64 MiB of quads + 12288 sections (of 32768 table slots), oldest plan first, farthest first inside one. A full renderer (`take_failed`) empties the held ones first. Data changes (a changed
  section or its neighbour, server `node_stale`, `restale_up_to`, an evicted region file) give a held section up. `clear` removes them.
- No settings row (lossless, memory only; V2-PLAN "Settings": dev knobs are env): `MC_LOD_RETAIN_MB` (default 64, 0 = old rule); also off with `MC_LOD_KEEP=0`.
- Rig: bench spec `zoom_off` / `zoom2_at` / `zoom2_off`, `MC_LOD_LOG=fine` (a `[lod-ttd]` line every 0.1 s, new fields `retained revived zoomed`), `tools/scripts/lod_zoom_bench.py`.

Decisions
1. Budget fixed at 64 MiB, not by GPU tier (the renderer has no tier object client-side yet; the arenas hold 384 MiB). Revisit with the tier table of GPU-LOD-PLAN 3.8.
2. Retention is not limited to zoom: any section left under a leaf (camera moved away) is held, so walking back is also free.
3. No mesh disk cache (D1: only if meshing > 0.5 s for a zoom view).

Measured (RTX-class PC GPU, 1920x1080, full power (low power never finishes the fill), seed 26, zoom 4x, camera still, creative body; `tools/scripts/lod_zoom_bench.py`, numbers `U:/mcwt/reports/lod-v2-3/numbers.txt`)
| RD | ttd2 old -> LRU (s) | GPU ms normal / zoom old -> LRU | resident peak (sections) |
|---|---|---|---|
| 12 | 1.05 -> 0.45 | 3.41 / 3.13 -> 3.26 / 2.91 | 13624 = 13624 |
| 16 | 1.15 -> 0.15 | 3.21 / 2.99 -> 3.20 / 2.94 | 14377 = 14377 |
| 24 | 1.65 -> 0.25 | 3.19 / 2.96 -> 3.17 / 2.94 | 16235 = 16235 |
| 32 | 1.55 -> 0.25 | 3.20 / 2.83 -> 3.20 / 2.84 | 18623 = 18623 |
ttd2 = seconds from the second zoom press until the plan has the cone and nothing waits (0.1 s lines). Held sections peak at 1762 (the cone's finer sections), all revived by the second zoom with no mesh job; GPU ms
and resident peaks equal within noise (the held ones are not drawn). The first zoom (cold cone) is the same code in both arms: ttd1 0.15-7.5 s, noise from the fill. Pictures: `U:/mcwt/reports/lod-v2-3/zoom-rd*-{lru,old}-t{2380,2980,3060}.png` (normal, zoomed, after the release).
Rig finding: a survival body falls / is pulled back, the plan then flaps every 0.3 s and nothing settles (old arm: 1500+ waiting for ever; LRU hides it: `U:/mcwt/reports/lod-v2-3-flawed-rig`); the rig makes the world creative now.
Not measured: a GPU walk test at a zoomed focal is the existing `cull.rs` `a_zoomed_frame_keeps_the_leaves_of_the_plan_it_applies`; no new GPU code.
