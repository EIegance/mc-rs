## D-pending: CULL-FACES, hidden block faces left out of the mesh (client; default on; live)

**What.** `crates/client/src/face_cull.rs` + `BlockRenderer::face_hidden` (block_renderer.rs; the 12 face tests of `tesselate_block`'s two paths and the
6 faces of `tesselate_door`). Setting `cull_faces` (Video > Performance > Culling "Cull Hidden Faces", default on, Live: every section is meshed again on
a toggle, `face_cull::generation`). `MC_GFX_CULL_FACES` / `MC_OPT_CULL_FACES`, `MC_GFX_DIFF=cull_faces:N:seed`.

**Rule (provably invisible).** A quad that lies on the wall of its cell (box bound 0 / 1) looks into the neighbour. Terrain is drawn with back faces culled, so it
is visible only from inside the neighbour. It is left out when the neighbour holds solid matter in front of its whole rectangle: an opaque cube
(`solid_render`), a single slab's half, a vanilla stair's BASE slab, or (same fence id only) the two rails that run to it. Removed: slab undersides on
the ground / tops of hanging slabs, fence/wall/anvil/hopper caps against floor or ceiling, repeater/comparator sides between blocks, door edges and foot,
fence rail ends (against blocks and against each other), stair/slab sides that meet.

**Kept (audit of MoreCulling's list, ideas only).** Leaves inner faces (fancy, they show). Glass-glass, ice-ice, same-colour stained glass: vanilla already
culls them; two different colours draw both and blend: not identical. Stair upper step vs next stair: its shape depends on cells two blocks away and a
block change dirties only +-1, so a stale section could show a hole: only the base slab is used. Panes/bars: their quads are in the middle of the cell,
nothing is flush. Item-frame / painting / sign backs, beacon beam, spawner: entities or block entities, not the mesher (occlusion lane). Snow layers,
farmland, carpets, full cubes: vanilla's own rule already removes the flush faces.

**Known edge.** A camera INSIDE an opaque block (noclip / spectator) could have seen those quads from behind; with the option on it does not. Normal play
(and third person, whose camera is clipped to open space) never does.
