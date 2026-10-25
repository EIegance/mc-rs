## D-pending: oak-leaves mismatch at the biome border (scene light, not the mesher)

(WIP, not final.)

## Resume state (2026-10-24 restart)
- Found: the 0.1-1.3 % leaf mismatch (lbx_f/h/g/i, rust always brighter, whole faces) is the scene fixture: the saved world holds the SERVER's light, the original client drew its own stale (darker) light under trees (36+ cells differ in lbx_j's light.txt dump; blocks equal). Not leaf colour/culling/AO (persists with ao=0 and fast graphics).
- Fix so far (uncommitted goldens in oracle/golden-overlay, gitignored): SceneShot writes `clientlight.nbt`; screens.py copies it; `SceneSpec.client_light` + `apply_client_light` in world_load.rs overlay it. After recapture: lbx_e 0.000 %, lbx_h 0.000 %, lbx_f 0.103 % (max 56) still left, lbx_g/i not recaptured.
- Next: look at lbx_f's remaining 0.1 % (`python -I <scratchpad>/crop.py lbx_f`; pixel boxes via screendiff), probably a second cause (depth ties / draw order or a light read the overlay misses); lbx_a/b/c show 100 % mismatch (camera y 80 at 484.5,404.5: check what is drawn, maybe inside a block); recapture lbx_g/i; then pick 2-3 final scenes (rename lbx_* to leaves_border_*, remove the rest), check birch/spruce/jungle, run preland, finish this file.
- Existing scenes' goldens predate clientlight.nbt (they still pass via the saved light); recapturing them adopts the client light.
- VM dirs: none created (all work local). Local build: target/ of this worktree. Background tasks: none running.
