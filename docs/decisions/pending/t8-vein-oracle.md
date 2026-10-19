## D-pending: ore-vein oracle probe (T8)

**What.** `VeinProbe` (oracle mode `veins`, suite `worldveins`, golden 139 KB, sha256 2ba2038a...) runs the original
`VeinFeature` (WorldGenMinable) 960 times on the real ServerWorld, in two fabricated volumes the probe fills itself:
4x4 chunks of stone next to the spawn chunk (coal, iron, gold, redstone, diamond, lapis, dirt, gravel, monster egg)
and 4x4 chunks of netherrack (quartz, size 13, the Nether's target). Centres are chunk-edge or interior, y at the
bottom (0..3), at the top (124..127) or anywhere. Per vein: the box x-2..x+17, z-2..z+17, y-14..y+14 is checked
pristine, the vein runs, and the record holds the box hash after (id and meta per cell, box order), the changed-cell
count, the Random's nextLong afterwards; every 16th vein also lists its changed cells. The changed cells are then put
back. `oracle_veins` (mc-core) fills the same volumes from the record and compares each vein.

**Why.** oracle_features had one vein per kind on a live spawn area; its per-vein effect was too weak to tell the
bounds, step and metadata mutants apart (SP8: 17 of 20 survived).

**Alternatives.** (a) Hash of the whole area after each vein: rejected, the spawn area is not fabricated and the
Rust side needs the real terrain. (b) A separate Java harness without the server: rejected, WorldGenMinable needs a
World. (c) Cell lists for every vein: about 10x the golden size for the same information; the box hash covers every
cell and the lists for every 16th vein give the first difference.

**Evidence.** GCP and Oracle captures are byte-identical (sha256 above). `oracle_veins`: 1 passed (release). Mutants
(tests/mutants/t8.py, 32 entries, 7 of them SP8's verbatim): 24 KILLED, 8 SURVIVED. The 8 survivors are equivalent:
- `if dxy < 1.0` -> `<= 1.0` and `if dx2 < 1.0` -> `<= 1.0`: at equality dxy = dx2 + dy*dy >= 1, so the inner test
  `dxy + dz*dz < 1.0` already fails.
- `max_y` `h / 2.0` -> `h / 2.1`: the cell it drops (floor(cy+h/2)) has centre dy > 1 for every h.
- `min_x`/`max_x`/`max_z` `w / 2.0` -> `w / 2.5`: the dropped cell's centre lies outside the ellipsoid whenever
  w <= 5 (w = s*r + 1 < 5 for size <= 32, every vein size used).
- `min_y` `h / 2.0` -> `h / 1.9`: a larger box only adds cells the exact test rejects.
- `dxy + dz*dz < 1.0` -> `<= 1.0`: differs only on exact double equality; no vein of the 960 hits it.

**Not done.** SP8's 13 other entries target the dropped SP8 perf rewrite (feature.rs on branch
worktree-agent-a9761d7b012ea1ec3, commit 7ef2c750), which is not on main; they match nothing here.
