# integ-lod (2026-11-16): lod-seam + lod-skirts + lod-ramp + lod-plants + lod-v2-2

Merged in that order onto origin/main d004fd392. One LOD format (`codec::FORMAT` 5, lod channel 6, COMPAT 39 from lod-seam): old caches rebuild.

1. **Solid quad layout of a section** (lod-skirts and lod-plants both claimed the end of the solid part): `[faces 0..5 sorted][plant cards (faces 6, 7)][skirts by side -Z +Z -X +X]`.
   Table words: 14 = where the cards start (= where the faces end), 15 = skirt counts (8 bits a side). Run mask bits (cull.rs `face_runs`, lod_cull.wgsl `runs_of`, `binof` high half):
   0..5 faces, 6 cards (`CARD_MASK` 64), 7..10 skirt sides (skirts moved from 6..9). `CMDS_PER_SECTION` 6 (eleven parts, at most six runs). Both mirrors (Rust `face_runs`, WGSL) changed together; test `the_plant_cards_sit_between_the_faces_and_the_skirts`.
2. **Grass-top plant blend vs shared water formula** (lod.wgsl): `clip_tint` returns vec4 (lod-plants); the tint goes to `tint_rgb` (lod-ramp's water pass reads it); the plant-cover mix of slice 5 is applied on the tinted colour and `tint_rgb` is then 1 so nothing is tinted twice. Crossed squares keep `shade` 1.0 in the solid pass; the water pass is unchanged.
3. The cover-mask key block of lod-seam and lod-ramp was merged twice (duplicate definitions): one copy dropped.
4. `lod_seam_aa` (localized AA of lod-v2-1) is on none of the five branches ("Not taken" in lod-skirts), so there is no such switch to A/B.
5. Part 2 (PC look check) was NOT run: the agent shell cannot see `vendor-private/1.6.4` (the game fails with "client.jar: path not found"; java and reference/ are invisible too, so it is the sandbox, not the repo). Clients are built for the A/B: D:/mc-offload/scratch/lodint/{a,b}/mc-client.exe; env: D:/mc-offload/scratch/lodint/env.sh (bench world dir, look out dir); `gen` still has to be run once.
