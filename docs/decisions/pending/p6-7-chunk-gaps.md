## D-pending: render window after a respawn / teleport - the port's slots now start over like vanilla's (slice P6-7)

**Report** (user, playtest 6): after dying and flying up, distant already-meshed chunks were drawn while nearer ones were not yet refreshed.

**Method.** `tools/perf/GapProbe.java` (the original client, a `Minecraft` subclass like Q19's `PerfBench`) and the Rust client's
`MC_MESH_ORDER_LOG` write one `D` row per frame: three bitmaps of the 25 x 25 columns round the camera (has a mesh / chunk loaded / flagged
visible). `tools/scripts/chunk_gap_probe.py run vanilla|rust` plays the same chat-command scenario in a copy of the Q19 world (die at the
spawn; die 245-400 blocks from the spawn; `/tp` 200 blocks; flying up 70 blocks 15 ticks after the respawn), `table` / `report` print per
time after the event, over the columns in the frustum: fresh (loaded + meshed), ghosts (a mesh, the chunk is gone), holes (loaded, no mesh), gap
(holes nearer than the farthest mesh) and ASCII maps. Normal difficulty (see the Peaceful bug below).

**Findings.** The fill itself (gate, order, speed) already matched vanilla: respawn at the spawn, far respawn, `/tp`, with or without the fly-up:
gap and holes equal within noise, the port filled sooner (all holes gone 7.0 s after the join/teleport against 9+ s). Two real differences:
1. `cullChunks` walks every slot of the window; the port walked only the sections of **loaded** chunks. The render chunks of an unloaded
   chunk (the ghosts a respawn / teleport leaves) kept the flag they had, so 147 stale-visible ghost columns stayed "visible" in the sorter and
   the draw; vanilla's flags go false within 250 ms (178 ghosts, 0 visible). Now `MeshQueue::columns_without` adds those columns to the cull.
2. `sortChunks` -> `RenderChunk.setOrigin` -> `reset()` + `markDirty()`: a recycled slot is blank (no lists, not compiled, not visible) until its
   section is compiled again. The port gave the slot whatever section it still had cached for the new position. Now (live worlds only,
   `WorldRenderer::set_reset_recycled`) the slot is blank, the section's flags start over and a loaded chunk's section is marked dirty
   (`MeshQueue::recycle_section`). A viewed scene keeps the old behaviour (its sections are all compiled up front).

**Result** (far respawn + fly-up, 25 x 25 map, columns in the frustum, ghosts at +0 ms; gap = holes nearer than the farthest mesh):
vanilla 172 ghosts (0 visible after 250 ms), gap 0 / 6 / 17 / 15 / 19 / 12 / 6 at +1..7 s; port before: 147 ghosts stay visible 9 s, gap
10 / 32 / 31 / 45 / 29 / 17 / 6; port after: ghosts 147 -> 0 visible at 250 ms (as vanilla), gap 4 / 4 / 8 / 7 / 12 / 6 / 2. Fill time
unchanged (join: holes gone at 7 s before and after; vanilla 9+ s). I could not reproduce a gap ring that vanilla does not also show; these
two were the differences found.

**Not vanilla (found on the way, not fixed, outside the slice).** `world/players.rs:276` heals a player inline on Peaceful
(`difficulty == 0`, every 20 ticks) without `LivingEntity.heal`'s `health > 0` check, so a dead player on Peaceful is alive again
(health 1) and never respawns; vanilla's player dies and the death screen comes.

**Evidence.** `screens.py all` default 238/238 and perf layer (see report) at 0.000 %; client tests 574 passed (GCP), new:
`a_recycled_slot_starts_over_like_set_origin`, `the_columns_of_gone_chunks_keep_their_flags_for_the_cull`, `a_recycled_slot_is_blank_in_a_live_world`;
clippy OK (GCP). **NOT_PORTED rows:** none.
