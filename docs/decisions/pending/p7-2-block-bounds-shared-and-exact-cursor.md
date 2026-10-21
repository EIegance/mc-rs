## D-pending: P7-2 open part - shared block bounds, the integrated server's exact cursor, the fence's client `use`, the pick as `World.rayTrace`, sneak step-up

**What was wrong (found by probing the original, not by reading).** The "fence / slab / stair refused where the original places" (seed 34, `FUZZ_SHAPED=1`)
was not the renderer's bounds. SceneShot `simbounds=1` (`UseLog`: an interaction manager that logs every block use with the stair / slab / fence bounds,
`pre=` / `ct=` / `swatch=` on the SIM line) showed the bounds at every click equal already. The real causes, each fixed:
1. `LocalConnection` hands the server the `PlayerUsePacket` OBJECT: an integrated game's cursor is exact, the wire rounds `(int)(f * 16.0F)`. The
   port's pipe carried bytes: stair "upside down" / slab "top" at hit y 0.5..0.5625 came out the other way. `Packet::exact_cursor`, the pipe carries
   the floats beside the bytes (`MemoryPipe::push_exact_use`), `Player::exact_use` is taken in handler id 15 when it quantizes to the bytes. Sockets round.
2. `FenceBlock.use` is `world.isMultiplayer ? true : attachLead`: the client takes a click on a fence (no `onPlace`, no prediction, packet sent). `block_has_use`.
3. The client's pick was its own voxel walk with table boxes (a fence post without arms, a ray starting inside a block skipped): a server game's pick
   is now `World::ray_trace` (`pick_ray`, `getLook(1.0F)` in floats with table sines, cursor `(float)hit - cell`); the walk stays for scenes / unported shapes.
4. `Entity.move` step-up: `(flag || ySize < 0.05F)` - a sneaking player on the ground steps up whatever its ySize (the port had only the ySize test); a sneaking
   player did not climb a half slab after a jump (seeds 55, 108).

**The quirk, ported.** The `Block` objects are one set per JVM: `World.block_bounds` is a shared handle (`BlockBounds`); an integrated game's client world and
server worlds hold the pipe's one (`MC_SEPARATE_BLOCK_BOUNDS=1` separates them for a diagnosis), the nether / end worlds share the overworld's. Writers now as
in vanilla: `pick(1.0F)` at the start of every tick and in every frame (`pick_trace`), `RenderChunk.compile` where a section's mesh is replaced
(`World::render_section_bounds`: stairs end on the step / inner shape, fences and slabs on `updateShape`), the collision queries (existing). Server side:
`canPlace` -> `getCollisionShape` reads the same map (the server world is the same `World`), so the server path has the dependency and now shares it.

**Evidence.** `check_p7_2_fuzz.py` (`--stable` recaptures a differing seed: when the ORIGINAL differs from itself - the integrated server thread against the
client's - it is no port difference): `FUZZ_SHAPED=1` seeds 1-30: 30/30 tick for tick; 31-132 (30 seeds with fences / slabs / stairs): 25 identical, 67 / 75 race in
the original, 40 / 68 / 107 are a server-placed block landing in the player's box a phase apart (40 raced in one capture and not in another); cubes 1-30: only
fz18, which races in the original. Tests: mc-core `block_bounds_render`, mc-net `use_cursor`.

**Not ported.** The hand / hotbar item renders and the block outline (`resetShape` / `updateShape` every frame, GUI drawn; the fuzz hides it); walls, panes, chests and
the other classes `tesselateInWorld` touches; the frame count between ticks is the machine's, so a leftover seen at the next click can differ from the original's
as it does between two original runs. Server-to-client packets are built from rounded fields already; other client-to-server rounded fields: none found.
