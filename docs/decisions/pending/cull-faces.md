## D-pending: CULL-FACES, hidden block faces left out of the mesh (client; default on; live)

**What.** `crates/client/src/face_cull.rs` + `BlockRenderer::face_hidden` (block_renderer.rs; the 12 face tests of `tesselate_block`'s two paths). Setting
`cull_faces` (Video > Performance > Culling "Cull Hidden Faces", default on, Live: sections are meshed again on a toggle, `face_cull::generation`).
`MC_GFX_CULL_FACES`; gates `tools/scripts/cull_faces_diff.py` (scenes A/B, or `--n N` random cameras = `MC_GFX_DIFF=cull_faces:N:seed`).

**Rule.** A quad on the wall of its cell (box bound 0 / 1) looks into the neighbour; terrain is drawn with back faces culled, so it is seen only from inside the
neighbour; with an opaque cube there it is left out. Removes what vanilla still draws: slab undersides / hanging slab tops, wall-post / anvil / hopper caps,
repeater and comparator sides (stairs, trapdoors, plates: vanilla's box rule culls those already). Setting row is on the Low-End page (Optimisations is full). Proof in tests: the culled mesh is a part of the full one and
rays from the air meet the same first surface (`face_cull_tests`).

**Dropped (picture gate: any pixel change drops the removal).** Faces against another partial block (stairs / slabs / fence rails that meet: 1 px in
stairfix_wall, 16 % of random village cameras). Fences, gates, doors (2-3 % of random village cameras show 1-2 hairline pixels; cause unknown, they are thin).
Cells on a section's wall (hairlines between sections' differently translated quads plug-hole theory; kept out as a precaution, not proved needed).
MoreCulling audit: leaves inner faces (fancy: they show), glass-glass / ice-ice / same-colour stained glass (vanilla culls already; two colours blend:
not identical), panes / bars (quads mid-cell, nothing flush), item frame / painting / sign backs, beacon beam, spawner (entities / block entities: not the
mesher), snow / farmland / carpet / full cubes (vanilla's rule already removes them).

**Known edge.** A camera INSIDE an opaque block, or within the 0.05 near plane of a surface it sees through (one random camera 0.019 above the ground in
slabfix_floor showed a hole), can see these quads from behind. Normal play (also third person, whose camera is clipped to open space) never does.
