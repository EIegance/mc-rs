## D-pending: oak-leaves mismatch at the biome border was the capture fixture, not the mesher (GFXFIX-3)

**What.** GFXFIX-2's biome_border check showed 0.1-1.3 % of pixels differing on leaves (the port always brighter, whole faces) in forest /
swamp views. Not a mesher bug: the Rust leaf, AO, culling and tint code matches the original once both draw the same world. Two fixture
causes, both fixed in the scene tooling; no port code of the mesher changed.

1. **Light.** The saved world holds the SERVER's light. The original client draws its OWN light, which stays stale where the server relit
   after it sent the chunk (trees the population grew, leaf decay): darker under trees. `SceneShot` now writes `clientlight.nbt` (per
   chunk of chunks.txt, `sky<i>` / `blk<i>`: the 2048 bytes of each section the client chunk has); `screens.py` copies it next to the
   world and `world_load.rs` (`SceneSpec.client_light`, `apply_client_light`) lays it over the loaded chunks. Checked cell for cell: all
   56916 cells of a 51 x 31 x 36 box give the same `getLightColor` in the original and the port (light dump, 0 differences); the block ids
   differ only in leaf metadata bit 8 (the decay-check flag the server clears, no drawing effect).
2. **Stale render chunks.** After (1) 0.02-0.08 % remained, in a few faces next to a tree base that straddles a section boundary
   (y 63 / 64). The original's render chunks keep the mesh they were compiled with until something marks them dirty, and a chunk compiled
   while the light round it was still settling keeps those values; the port compiles from the final world. New scene key `rebuild=1`
   (SceneShot): after the save the original calls `WorldRenderer.reload()` and compiles everything again from its client world. The same
   scene is then 0.000 % (lbx_j 0.019 % -> 0.000 %). Not a port fault: a live Rust client has its own compile timing and is not compared pixel by pixel there.
3. **The 100 % scenes (old lbx_a / b / c)** were a broken capture: the saved world lacked the chunks of chunks.txt (441 of 441 absent in b;
   the capture had run in parallel with others and the save was cut short), so the port drew a void. Recaptured alone: 0.000 %.
   `screens.py oracle` now fails a capture when more than half of chunks.txt is not in the saved world (af_seams / af_walls miss 36 of 91
   and still pass, hence the threshold).

**Scenes (all 0.000 %, seed 1 unless noted):** `leaves_border_oak` (fancy, smooth lighting maximum), `leaves_border_fast` (opaque leaves),
`leaves_border_aomin` (minimum smooth lighting), `leaves_swamp` (swamp leaves, water, snow), `leaves_birch` (birch colour), `leaves_spruce`
(pine colour), `leaves_jungle` (seed 24, spawn at -128,252: metadata 3, biome foliage). The old lbx_* investigation scenes are removed.
Existing scenes' goldens predate `clientlight.nbt` and still pass on the saved light; a recapture adopts the client light.

**Why not alternatives.** Making the port draw stale light / stale meshes would be wrong: the stale state is an accident of capture timing
(chunk arrival order), not of the mesh algorithm. Copying the server light into the original client would change vanilla.

**Evidence.** screens.py all on the 7 scenes: `SCREENS OK 7/7`; biome_border 0.000 %. The light dump compare: 56916 cells, 0 light differences.

**Open / not ported.** Nothing in the port. A scene that needs the server's later light or stale meshes (a live game) is not comparable pixel by pixel.
