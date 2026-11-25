# LOD zoom detail (L5, V2-3 part 1) - design note

Branch `lod-zoom` (from `lod-next`). Playtest note L5: "Voxy renders distant full-block detail when the client zooms in". User answer
(V2-PLAN Q1, 2026-11-15): **2 px at the real FOV**. Code: `crates/mc-lod/src/zoom.rs` (the rule, pure), `select.rs` (the walk),
`client/src/lod_render.rs` (plan, priorities), `lod_draw.rs` + `game.rs` (the frame's view), `render-vk/src/lod/mod.rs` (`Inner::frame_select`).

## The rule

`focal = 771.2 px x factor`, `factor = shape(tan(35 deg) / tan(fov_y / 2))`, `fov_y` the frame's real vertical field of view (FOV option, movement,
water, death, zoom divisor, orbit view). 771.2 = 540 / tan(35 deg), the base rule of before (70 deg on 1080 rows).

`shape`: exactly 1 up to a raw 1.25, a linear ramp 1 -> 1.5 between raw 1.25 and 1.5, then the raw factor, capped at 12.

| view | fov_y | raw | factor | level 0 reaches (2 px) |
|---|---|---|---|---|
| FOV option 70..110, sprint | 70..127 | <= 1 | 1 | 771 blocks |
| drawn bow (x0.85), water (60/70) | 59.5 / 60 | 1.225 / 1.213 | 1 | 771 |
| zoom 2 | 35 | 2.22 | 2.22 | 1713 |
| zoom 4 (default) | 17.5 | 4.55 | 4.55 | 3509 |
| zoom 10 | 7 | 11.45 | 11.45 | 8829 |

**Picture unchanged at the normal FOV**: vanilla 1.6.4's FOV option is 70..110, so with no zoom the factor is exactly 1.0 and every number the
walk, the morph and the plan see is bit-identical to before. Wider FOVs do not coarsen (the clamp), the narrow everyday FOVs (bow, water) sit in the
dead band. `MC_LOD_ZOOM=0`: factor 1 and no cone everywhere (A/B).

## Two consumers

1. **GPU walk, every frame.** `Inner::frame_select(proj)` scales the plan's focal by `factor_of_proj(proj[5])` (`proj[5] = 1 / tan(fov_y / 2)`),
   for the cull pass (GPU and CPU path) and the level-morph lanes. Switch distances and morph bands follow the zoom glide continuously. The walk
   refines a node only where all four children are ready, so a zoom shows finer land where the plan made it resident and the coarser ancestor elsewhere.
2. **CPU plan.** `select_planned` = the base selection (factor 1, unchanged) plus the **view cone**: nodes whose circumscribed circle touches the
   horizontal wedge of the frustum use the zoomed focal. The plan uses the **narrower** of the screen's and the target FOV (`ZoomState::target`) for
   both factor and cone: a zoom press plans the arrived view at once and the glide in plans nothing more; a glide out keeps the finer nodes the screen
   still wants. Factor rounded up to a quarter octave (the plan holds a bit more than the frame wants, never less); direction rounded to 2 deg, the
   half-angle `atan(tan(hh) cos(v) / cos(|pitch| + v))` (exact footprint, pi when the frustum holds the vertical) + 2 deg, rounded up to 1 deg.
   The cone is part of the plan key: a new plan per 2 deg of head turn or quarter octave of glide; a new cone also rebuilds the mesh queue.

## Streaming and budget

- Priority: cone leaves get `8 + min(distance / 256, 7)`: after the ancestors (0..5, the fallback), before every other leaf (`16 + distance`), no
  "behind" penalty; the horizon classes still apply. Seed asks: the cone first within a horizon class. Server asks: the cone leaves are listed first.
- The frame is not stalled: plans run on the `lod-plan` worker, meshes on `lod-mesh`, the hand-over keeps V2-2's per-tick count / bytes / 2.5 ms.
- **Memory**: only the cone is refined; a plan with a narrower or other cone drops the old extra leaves at once (`unwanted_pyramid`). The extra
  leaves are capped at `EXTRA_NODES` = 2048 column nodes (~6-10 k sections); over it the factor drops by half octaves until it fits. Estimates: 4x at
  80 chunks ~300-700 extra nodes; a straight-down zoom (cone = whole disc) is what the cap is for.

## Coarsening without pops

Zoom out with `zoom_easing` on: the focal falls continuously, every level switch moves inward through the morph band (the tops already sit on the
parent's), and the plan keeps the finer nodes until the screen's factor is below them (narrower-FOV rule), so a node is never dropped while drawn.
Easing off: the FOV and the focal jump in the same frame (a camera cut, nothing to pop against). Known: a fine node that *arrives* while zoomed
replaces its parent without a fade (like any load today); the V2-6 residual crossfade covers it.

## Not in this slice

- LRU residency (D1): done in V2-3 (`LodView::retained`, `docs/decisions/pending/lod-v2-3.md`): sections that leave the plan under a leaf stay on the renderer, undrawn, up to 64 MiB of quads / 12288 sections (`MC_LOD_RETAIN_MB`, 0 = off); a second zoom takes them back with no mesh job.
- The real resolution (Q1 option text says "FOV and resolution"): the reference stays 1080 rows, so the picture at the normal FOV stays the same
  on every screen. A resolution term is one multiply in `ref_focal_px` / `frame_select` but changes the normal picture: a user decision.
- Pitch-limited range (looking down at 4x only shows near ground; the cone is still the whole wedge to the range).

## Verification plan (code-only branch: nothing compiled or run yet)

1. `cargo test -p mc-lod zoom select` (rule, cone, budget, tiling at FOV 70/35/17.5/7/10), `-p mc-client a_zoom_refines the_target_is`
   (`--features vulkan`), `-p render-vk lod` (the walk tests still pass with the plan's focal), clippy.
2. Normal-FOV identity: `lod_look_shots.py shots --v2 --slice zoom-ab-off` with `MC_LOD_ZOOM=0` and `--slice zoom-ab-on`; scenes OS/DS/FS/PL must be
   pixel-identical (same seed/pose; any difference = a bug in the factor-1 path).
3. Zoomed far shot: scene ZF (FS with zoom 4, `--zoom 4`, also `--zoom 10`), on vs off: on shows level 0 to ~3500 blocks in view (debug view 1
   level colours), off the 771-block line; dE / std ratio vs the truth crop; `[lod-ttd]` time until `view_waiting` = 0 after the zoom press.
4. Glide out (`zoom_easing=on`): a 2 s frame sequence at the level line (debug view 1 off): no single-frame step at the morph band.
5. Pan while zoomed (orbit 30 deg/s): no holes at the cone edge, frame thread `prof[0]` (plan apply) under 1 ms a plan; `ViewStats.zoomed_nodes`
   <= 2048; resident sections back to the base count within a plan after the release.
