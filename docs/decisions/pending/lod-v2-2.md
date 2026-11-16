# lod-v2-2: fast refine + T7 horizon field (decisions the spec did not settle)

- **No settings row.** Lossless ordering and budgets (V2-PLAN: dev knobs `MC_LOD_*`, no row). `MC_LOD_V22=0` gives the pre-slice behaviour (2 mesh workers,
  6 uploads / 1 MiB a tick, 1 s dirty replans, seed asks 256 in the old order, no horizon): the A side of every measurement and a way back.
  `MC_LOD_MESH_THREADS=n` overrides the mesh worker count.
- **`seen` flags of `lod_cull.wgsl` are NOT used.** Read 330-350: `seen[i] = 1` is set for `forced` sections (box crosses the near plane or covers over
  `occ.y` of the screen: never tested), by phase 2 and by the retest raster, it is kept on every frame the section is outside the frustum and cleared only
  on a retest frame. It means "was visible some time". The "passed the Hi-Z test this frame" bit + pack pass + read-back (HARDENED fix 2) needs a shader
  and render-vk change that cannot be checked on a VM: left for the GPU slices. Cost of the omission: arches / cave mouths / floating land the heightfield
  calls hidden are deferred until nothing in view waits (never culled).
- **Ordering only, the plan is untouched.** Hidden fine nodes (levels 0-2; levels >= 3 are the pinned base and never deferred) get mesh-queue priority
  `+ 2^40`, `Near` `+ 2^20`, behind the eye (> 100 deg, > 96 blocks) `+ 2^12`; the seed source queue is sorted `(class, coarse first, behind, nearest)`
  and lists up to 3000 asks (was 256 in plan order, so a hidden coarse node could be asked before a visible fine one). Nothing leaves the plan, so no
  eviction and no new hole: the "wanted level = max(by_error, 3)" clamp of the draft is not applied (it would evict refined land that turns hidden).
- **Field from seed heights only** (`Sampler::heights(4, ..)`, 1 call per 512-block tile, on the `lod-horizon` worker, lazily, nearest first). `lo` =
  min(3x3 samples) - 8 (water: the sea floor does not matter, a top <= sea+1 counts as ground), border cells another -8; `hi` = max(3x3) + 40 (trees to come).
  Observed sections do not refine it yet (API `HeightField::set_cell` exists): a player-built tower above the seed's `hi` can be classified hidden until the
  GPU correction exists. Server-fed caches and worlds without a seed: no field, everything `Seen`.
- **Soundness fixes to the draft sketch** (property test, tolerance 0, in `mc-lod/src/horizon/tests.rs`): the node's own distance uses the 8-block eye hull
  (`d0 - 8` / `d1 + 8`); the horizon prefix is the rings whose centre is nearer than the node's nearest point (`ceil((d0 - 8) / 16)`); exact corner-angle span
  (+-1 sector); erosion 2 cells (3 beyond 2400 blocks, the sector width there needs it). The test also asserts the strong form (margin >= 0 for every
  block-exact visible point).
- **Yield is modest**: about 2 % of random fine nodes on rolling test terrain are `Hidden` (4.7 % of the truly blocked single cells): the 5-cell erosion, the
  8-block hull and `hi` of the whole node are the price of tolerance 0. The real share on seed terrain is in the bench numbers of the report.
- **Underground**: sweep with the eye lifted to `lo + 10` of its cell when the eye is under `lo`; mesh pool and seed source drop to 1 worker.
- Upload hand-over: 32 meshes / 3 MiB / 2.5 ms per tick (was 6 / 1 MiB); the GPU side stages 4 MiB per frame slot, so it is not the limit.

## Update after the coordinator's review (frame thread, T7 yield)
- **T7 is OFF by default** (`MC_LOD_HORIZON=1` turns it on; code, tests and benches stay). Measured hidden share of the fine plan, eyes 3.6 over the ground at the
  hilliest of 80 places: vanilla 0.0 %, more-mountains 0.0 %, grand-range 1.0 % (seed 1) / 0.0 % (seed 2) as built (0.2-2.1 % without the -8 / +40 margins).
  On the fill bench it hid 0 nodes and cost +31 ms frame thread and 1.6 s of a worker for nothing. Ordering by distance, coarse level and in-front-of-eye stays.
- **Frame thread**: per section the cost is unchanged (A 28 us, B 25 us a resident section); the per-tick average is higher only because 3.6x more sections
  arrive per tick. Cuts made: no queue rebuild on a plan that only lists new data (the queue is rebuilt when the camera moved 8 blocks), seed ordering every 8
  ticks over at most 1500 asks, dirty replans every 0.5 s. Profile fields in `ViewStats.prof`.
