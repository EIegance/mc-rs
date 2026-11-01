# mesh-waste: why the client compiled each section 5-6 times (2026-11-01)

Measured on the PC (Vulkan, 854x480, Max FPS unlimited, vsync off, integrated server, bench path of `bench.rs`, `tools/scripts/mesh_waste_probe.py`):
400 ticks standing, then 800 ticks at 0.6 blocks/tick into ungenerated land. Picks = sections taken by `compileChunks` (`#sections`, empty ones included).
v0.6.24 meshed no fewer than main: 136k picks (RD 12) against main's 117k; the "60k" of fps-regression-0626 was not reproduced (its run was probably frame-bound).

## Where the picks went (main, RD 12, first 20 s of the flight: 57.5k picks for 18k distinct sections; counters `#mq_*` in `MC_FRAME_LOG`)
- Sections of columns that are NOT loaded: a chunk's notice marks 3x3 columns, the ones beyond the edge / just unloaded compiled to nothing (57.5k -> 34.8k picks with
  part 1 and a first settle).
- Re-marks of compiled sections: a row of chunks arrives over ~1 s (each is generated), every arrival re-dirtied its neighbours; partial chunk updates (the server's
  64-change resend: lava / water in new land) re-dirtied 3x3 columns x 16 sections (-> 29.1k with parts 2 and 4); lava flowing under ground re-marked hidden sections
  every tick (one section 277 times in 40 s).
- A section compiled before its window slot arrived, dropped by `setOrigin` (reset_recycled) and compiled again (-> 24.6k with part 5 and the longer quiet).
Not the cause: audit re-marks (0), HZ-1 revisions (no mark involved), the ring rule for first compiles (works), duplicate queue entries (none).

## Change: lean marking (fill gate on, perf layer; `MC_MESH_LEAN=0` = the old marking; `-skip,-settle,-partial,-park,-ring` switch one part off)
1. Not-loaded columns are left out of a notice; a chunk that left drops its meshes at once (`replace(key, None)`) instead of compiling them to nothing.
2. Partial chunk update (`ChunkEvent::Updated`): the sections of its mask and their 3x3x3 neighbours (+ the overlay-light sections round them), not 3x3 columns.
3. Settle: a compiled section far (> 16 blocks) away that is marked again waits: out of view 2.5 s quiet / 5 s most (a flight drops it with its column),
   in view only after a chunk left (120 ms / 400 ms); after a neighbour's arrival until the columns round it are in (<= 1.5 s). Near or in view for a block change: at once.
4. Ring rule also in the pauses between arrivals (when the radius the server sends is known).
5. Sections of columns outside the renderer's window (never drawn) are parked until the window holds them (10 s at most).
Picture: `MC_MESH_VERIFY=<tick>` compiles every section of the window again and compares with what the game has: after a standing fill and after an
out-and-back flight the stale sections are the same lava-adjacent ones as with the old marking (14 / 15), plus those still settling (<= 5 s). 3 of 410k pixels differ (run to run noise is 60).

## Decisions (change freely)
- No setting: it only changes when a section is compiled, never what it shows; same gate as the ring rule (`Chunk Fill: Fastest` turns it off too).
- Numbers 120 / 400 / 1500 / 2500 / 5000 ms are from the logs (arrival rows 1.3 s apart, bursts ~1 s), not swept.
- Open: ~half of the remaining picks are empty sections (air above the terrain); marking them compiled-empty without a pick needs the world's section list in the queue.
  The leading-edge row is still compiled twice (once at the edge, once when the next row arrives): holding it back would delay far terrain, not done.

## Part 2 (2026-11-01): air sections and the leading row
- Air: a notice (lean marking) asks the world per column for a mask of sections without a block (absent, or `non_air_block_count() == 0`: `compile_chunk` gives None for
  those whatever the neighbours hold). Such a section is not queued: it is flagged compiled+empty (`#mq_air`) and dropped from held / settle / parked. One that still has a
  mesh is marked as before (the compile gives None, the mesh goes). `MC_MESH_LEAN=-air` = off.
- Leading row, why it was compiled twice: the ring rule treats columns beyond the confirmed radius as "will not come", so the edge row was released at once, and the next
  row's arrival re-marked it (redo_nbr: a settle and a second compile). Now, while the camera moves (>= 3 blocks per second, counted for 2 s after), a held section whose
  ring reaches such a column waits for the next row, at most `EDGE_HOLD` 2.5 s since its mark. Standing camera: no hold (fill time unchanged). `-edge` = off.
  Cost: the outermost row (at the fog end) shows up to ~1.3 s later in a flight. 3 blocks / 2 s / 2.5 s are from the arrival interval (1.3 s), not swept.
- Probe (PC, Vulkan 854x480, picks standing / flying; base = lean marking before this change -> air + edge): RD 12 9.7k/42k -> 4.8k/18k, RD 16 16k/57k -> 6.3k/25k,
  RD 24 39k/69k -> 12k/21k, RD 32 40k/116k -> 17k/29k. Verify after the flight + 500 ticks standing: 4 / 1 / 3 stale sections (base / air / air+edge), noise. fps and p50 unchanged.
