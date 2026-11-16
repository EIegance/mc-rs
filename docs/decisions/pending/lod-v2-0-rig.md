# LOD v2 slice V2-0: look rig, spots, time-to-sharp, seam checks (decisions)

- **Spots are found, not hard-coded.** The bench world is not in the repo and the PC copy is the coordinator's: `lod_look_shots.py spots` (`lod_spots.py`, a small Anvil
  reader + scorer, selftested on synthetic worlds) picks OS / DS / FS(=ZF) / PL from the saved world's blocks and biomes (scan order, no randomness) and pins them in
  `U:/mcwt/reports/lod-look/spots.json`; `shots` makes the file when it is missing. Look at the first spots.json (scores, grounds) once; delete it to search again.
- **Deterministic sky is a bench-spec feature** (`client/src/bench.rs`: `daytime`, `clear`, `zoom`, `zoom_at`; nothing happens without those keys): the client pins its
  world's day time / clears its weather each tick (`game/remote.rs`) and `zoom::held` is true while the spec holds the key. No rendering code changed. The old S/E/N/W
  scenes stay unpinned so the 0.7.13 baselines still compare.
- **Time-until-sharp** = seconds from joining (`lod_age`, 20 Hz) to the first `[lod-ttd]` line (new, once a second under `MC_LOD_LOG`) from which the plan waits for
  nothing (waiting 0, queued 0, nodes wanted) and the upload counter stays equal for 3 lines. `--ttd-cold` wipes the game folder's cache first (a cold fill).
- **Seam faults** (the cause of each is a ranked hypothesis of the plan, now written as tests): fault 2 `mc-lod/src/seam_faults.rs` (mip rule 2: one water column in a
  group's top layer turns a beach group into water) and fault 3 (a section meshed against its stored same-level neighbour has no wall down to the refined neighbour's
  lower ground: a 1-block slit) FAIL today; the controls beside them pass. Fault 1 (real mesher's fluid wall at the cover edge) needs the GPU: `#[ignore]` test in
  `client/src/lod_shots.rs` + the water-streak count of spot OS. Picture metrics added (selftested): `blue_outline` (fault 2), `level_step`, `ttd_from_log`;
  fault 3's picture metric is the existing `streak_terrain`.
- ZF presses the zoom 300 ticks (15 s) before the picture, amount `--zoom` (default 4); LOD detail does not follow the zoom yet (V2-3), so ZF shows the 4x blocks today.
