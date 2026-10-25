## D-pending: SOD-19 - region-level frustum shortcut for the render chunks' flags (`region_cull`, default on)

What: `WorldRenderer.cullChunks` tests every render chunk that is not empty and either not visible or in this frame's 1/16 against the
frustum (`Frustum::is_visible`, six planes, `f64` sums). `MeshQueue::cull_classified` keeps that exactly (the same sections, the same
`cullStep` stagger, the same state) but asks a classifier first: the box of a group of sections is tested against the planes once
(`Frustum::classify`: per plane the smallest and the largest corner sum from the signs of the normal). A group `Inside` sets `visible = true`
for the sections `cull` would test, `Outside` sets `false`, and only a `Straddle` group runs the per-section `is_visible`. Groups: a region
of 8 x 8 columns x 16 sections (a small direct-mapped table for the frame), then one column, then 4 sections of a column, then the section.
Option `region_cull` (Performance page, live, default on, env `MC_GFX_REGION_CULL`); `region_cull.rs` holds the classifier and the tests.

Why identical: a group's box is the union of its sections' `bounds` (taken from the extreme sections: `f32` rounding is monotonic), so each
section's corners lie inside it and the plane sum is linear: if the group's largest sum is below 0 (`Outside`) every section's is too, if the
smallest is above 0 on every plane (`Inside`) every section has a corner in front of every plane. `f64` rounding (about 1e-12 on sums of a few
thousand) is covered by a margin of 1e-6 on both sides; a sum that is NaN fails both comparisons and falls back to the per-section test.

Alternatives: a plain per-column test only (less cache, no hierarchy) - the hierarchy costs one table lookup per column. Skipping the
1/16 re-test of visible sections is not allowed (the state evolves exactly as vanilla's).

Evidence: `region_cull::tests` - 400 random cameras (also 3e7 blocks from the origin and on chunk edges) x windows to view 32: every
`Inside` / `Outside` group agrees with the per-section test on every section it covers; a boundary sweep with the planes through section
corners; NaN planes; and the whole flag array of two `MeshQueue`s (`cull` vs `cull_classified`) equal for 120 frames over a moving camera at
views 4/8/16 with empty sections. Live: `MC_REGION_CULL_CHECK=1` tests every group decision against the per-section test and panics on a
difference. Bench: `tools/scripts/region_cull_bench.py` (see the report numbers).

Bench numbers (2026-10-24, `region_cull_bench.py --rounds 3 --wait 15`, perf-layer + Vulkan release, eye at the bench world, MC_NO_FOCUS=1;
**user game running** on the same PC plus other agents' clients, so absolute values are noisy; A/B interleaved, order alternating per round).
`cull` span of the main thread, ms, median of 3 [min-max], off -> on:
- surface view 8: 0.039 [0.038-0.039] -> 0.033 [0.032-0.033]; view 16: 0.119 [0.117-0.121] -> 0.086 [0.084-0.086]; view 32: 0.726 [0.703-0.738] -> 0.323 [0.319-0.336].
- cave view 8: 0.001 -> 0.001 (nothing to cull); view 16: 0.163 [0.139-0.183] -> 0.093 [0.080-0.095]; view 32: 0.761 [0.747-0.778] -> 0.358 [0.353-0.388].
The ranges of off and on never overlap at views 16/32. Frame wall and main-thread CPU follow the cull saving at view 32 on the surface (cpu 3.47 -> 3.01 ms);
at the smaller views the saving (0.006-0.07 ms) is within the frame noise of the shared PC.
