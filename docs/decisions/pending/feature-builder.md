# feature-builder: decisions the spec did not settle (alpha, 2026-11-16)

- **Module placement.** Shape engine in `mc-core/src/custom_feature.rs` (pure, no generator), generator glue in
  `mc-core/src/overworld/custom_features.rs` (needs private generator fields), config in `mc-worldgen-config/src/custom_features.rs`.
- **Surface class before the carvers, cave class after.** Surface / sea floor / floating copies are written in `generate_base` (so the Studio
  map, the 3D view and the LOD seed show them); a cave can cut them afterwards. Cave floor / ceiling copies are written after the carvers
  and read their cave from the carved centre chunk (live chunk snapshot, or a scratch generator of the same config without custom features).
- **Sizes are full extents, strict inequality.** A size n at an integer centre gives n voxels for odd n and n - 1 for even n. Odd sizes are
  exact; random real sizes average out.
- **Slope and water are judged on the 4-block density grid**, like the rock formations; the footprint is the built copy's own x/z extent.
- **`sea_floor` implies `water: only`; `floating` over water hangs above the sea surface.**
- **`replace` has three levels** (soft / ground / anything); "plants" = the raw-pass-safe plant ids (population has not run yet).
- **`foot`** (extend the lowest block of a column down over air/water) is an addition so copies are rooted on uneven ground; default 2.
- **Block picker** is a combo of 30 common blocks plus a free id field (no full block name table in the Studio).
- **No `mc_update::COMPAT` bump:** no block/item id, packet or world format change; an additive config field (`FORMAT_VERSION` stays 1).
- **Preview.** Only a one-line sample size in the UI; `grow_samples` is the hook for the 3D preview follow-up.
- **Adding the first feature** needs the `studio-toplist` fix of `model.rs set()` (a list the document leaves out is created by the first edit),
  the same as the first rock formation does.
