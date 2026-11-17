# fix-feature-builder (audit worldgen-new-code-audit 2026-11-17, package B)

- Cave verdicts always from the scratch generator (no custom features, no chunk blending), also for the chunk being made (#3). The
  live-chunk path is gone. The probe takes the live generator's `top`.
- Caches are LRU and bigger (#4 #5): built grids 1024 (was 96, cleared wholesale), density grounds 256 shared across verdicts (was a new
  memo per candidate), scratch chunks 32 keyed by (cx, cz, height) (was a FIFO of 8). No validation bound on count x cluster.
- Materials (#6): `material_problem` refuses fluids (except surface/sea floor with replace = ground), fire, portals, tile-entity blocks,
  attached blocks, anvil/dragon egg. Sand and gravel stay allowed (the presets use gravel): `settle` turns one hanging over air, a fluid or
  fire into sandstone/cobblestone after each pass. Plants stay allowed (bushes, meadow patches) although they pop off when floating.
- Leaves in a mix get the no-decay bit (#7). Studio sample stats cached by the feature's JSON (#21).
