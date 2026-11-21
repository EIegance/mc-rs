# LOD-PT0718-B: playtest 0.7.18 LOD notes L-d .. L-g (branch lod-pt0718-b)

Shots (LOD vs real-chunk truth, before / after): `U:/mcwt/reports/lod-pt0718b-shots/` (rig `tools/scripts/lodpt18b_gen.py` + `lodpt18b_shots.py`; a seed-3 world with a village, found with the ignored-by-default
locator test `mc-core/tests/lodpt18b_locate_village.rs`: seed 3 has a plains village start 100 blocks from spawn, its well stands in a lake).

- **L-e well (fixed).** Reproduced: the LOD drew a fence (and every other thin block) as a FULL cube of its planks texture: the well's four corner posts were fat brown cubes, dark under the roof (the "soul sand"
  corners; the roof itself was right, no slab ring found in the shots). Cause = `lod_vox::classify` makes a fence a translucent full voxel, not a wrong id/meta. Fix (`client/lod_tables.rs`): fences (render type 11) and walls
  (32) get cut-out tile masks (a post 4/16 or 8/16 wide, a strip on the sides, a square on top/bottom): the posts read as posts at level 0 and 1. Rails between posts are not drawn (a fence line shows its posts).
  Not changed: stairs, slabs, panes, bars stay full cubes. Tile tables are built per session: no cache bump.
- **L-f shading (cheapest version).** The shader already has vanilla's AO (LK-5) and face shades; what a face lacked was vanilla's smooth LIGHT: it took the one cell in front, vanilla the 1-2-1 x 1-2-1 mean of the
  3 x 3 cells in front (mean of the four corner values; light-blocking cells and the diagonal of two blocking sides count as the front cell). `mesh.rs smooth_light`, levels 0 and 1 (`SMOOTH_LIGHT_MAX_LEVEL`), not water
  (its own brightness in vanilla). Per-quad, not per-vertex (no brick, V2-5 proper not built): a gradient is finer steps, not interpolated. CPU mirror test vs an independent corner-by-corner vanilla reference.
  Unconditional (the LOD AO follows the Smooth Lighting option, this light does not; the difference with the option off is tiny). Cells of a diagonal / absent section count as the front cell.
  Evidence is modest on the bench scenes (the LOD already matches there); the mirror test is the proof.
- **L-d tall grass (seed land).** The near LOD from real chunks already had LK-6 cards; the seedgen land (never visited) had none. `lod_seed.rs plant_grass`: the decorator's grass attempts (128 tries each, +-8/+-3, ferns in
  taiga 4/5 and jungle 1/4), hash-seeded per chunk, on grass only, cold biomes none, level-0 raw chunks only (mips drop plants). `SAMPLER_VERSION` 6 -> 7 (seed sections rebuild). No new quads far: the cards' band is the existing one.
- **L-g leaf depth (user 2026-11-21).** Recorded in `docs/extensions/lod/V2-PLAN.md` round 5. `mesh.rs leaf_layers`: level 0 = 4 real layers, 1 = 3, 2 = 2, 3+ = 1 (the plain shell). Faces between leaf voxels of one block
  that a ray through a hole can reach (<= N-1 leaves in front, open air behind, not against a solid) are drawn; the last layer carries the leaf depth behind it, the layers in front carry 0 (shader: levels 0..2 keep their
  holes, `LEAF_OPEN_SCALE` 4 blocks; the 2026-11-18 opaque far leaves now start at level 3). Decision: N counts voxel layers of the level (level 1 = 3 voxels = 6 blocks). Cost: see the numbers below.

- **Cost and the budget.** Inner canopy faces are the whole cost: no inner DOWN faces (an underside is hardly seen at LOD range; -1/6 of the extra quads). The first build hit the 32 Mi-quad solid arena cap
  in a near forest scene (view 2, 256 blocks: 28.1 M quads before, 32.7 M+ after, uploads dropped and retried, holes): `LAYER_QUADS[0]` is now 48 Mi (384 MiB worst case, dense forests on discrete GPUs only; an
  iGPU's short LOD distance does not get near it). Smoothing alone is +1.4 % quads; layers the rest.
- **NUMBERS** (RTX 4060 Ti, 1080p, RD 32, bench world, `gpu_gate` 3 rounds interleaved, medians): resident quads 12.60 M -> 16.23 M (+29 %), LOD pass 0.59 -> 0.71 ms, frame 1.23 -> 1.34 ms, terrain 0.49 -> 0.49, CPU main 0.38 -> 0.40 ms.
  The near scene (GP1, view 2): 28.1 M -> 35.0 M quads. Pairs: `lod-pt0718b-shots/` (`*-truth`, `*-before`, `*-after`; WN/WM well + hill, WT trees, GP1/GP2 grass on seed land).
- Not done / open: V2-5 shading bricks (per-vertex smooth light, interpolated); rails of fences; stairs/slabs as shaped blocks. Server-built LOD (opt-in) takes the new seed grass through SAMPLER_VERSION 7, no COMPAT bump (no format change).
