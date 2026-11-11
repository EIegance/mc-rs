# CLIENT-PLAN-2 P-0 and MAP-TEX (agent a013d31eb96196155)

Decisions taken where the plan left room:

- **No registry row for MAP-TEX.** It is a T0, Vulkan-only change (user D5: yes) with the OpenGL path untouched, like the other byte-identical
  perf paths; `MC_MAP_TEX=0` turns it off for A/B runs and `MC_MAP_TEX_CHECK=1` hashes the colours at every draw and panics when they changed
  without a new stamp. If the user wants a launcher switch, it is one row (`vk_map_textures`, Graphics, Live, default on).
- **Stamp, with a hash fallback.** The packet 131 handler calls `map_render::note_update(id, data)` (a process-unique stamp plus the address of the
  colours); a map nobody stamped (a scene's, or data from another allocation) is keyed by a hash of its colours (about 2 us). `mc-core`'s `MapData`
  is untouched (its struct literal in a mc-server test would have needed the field).
- **rt_* attribution** is by marks queued at each change of the game thread's tag to another subsystem (text stays with its caller; the hand and
  everything untagged are `rt_other`; the renderer's begin / end frame commands are `rt_frame` and hold the fence / acquire / submit / present
  waits). Marks are queued only while the recorder or the frame log is on, never into a stream captured for `hud_cache`.
- **`rt_vkcmds`** counts draw commands of the immediate path, the entity batches and the terrain; the LOD, particle and post passes are not in it.
- **Measured (PC, RTX 4060 Ti, cross-built client, 854x480, RD 12, 48 maps in item frames, medians of 5 interleaved rounds, `tools/scripts/map_tex_bench.py`):**
  map wall A (`MC_MAP_TEX=0`) -> B: frame 1.832 -> 0.944 ms, main `entities` 1.181 -> 0.300 ms, render thread busy 1.615 -> 0.889 ms
  (`rt_ent` 1.004 -> 0.445), scope breaks 47 -> 0 a frame, uploads 3072 -> 5.8 KiB a frame, GPU 1059 -> 50 us. Spot without maps in view: the same
  commands (`rt_calls` 692, `rt_vkcmds` 27, `cpu_total` 0.49 / 0.50 ms); its wall time is bimodal (0.45 / 0.9 ms, the present's fence wait) on both
  sides. `MC_MAP_TEX_CHECK=1` ran clean. The two sides' screenshots differ in scattered particle specks only (same count in the spot with no maps).
- **Test runs** went to the oracle VM for a while: the gcp disk was full (other agents' targets) for about 2 hours.
- **The MC_PROFILE_RT emulation / driver split** is in `profile.txt` (`-- split`) but needs a build with a PDB (feature `perf-probe`, MSVC target): the
  cross build carries DWARF, which dbghelp cannot read. Not measured here (no cargo on the PC).
