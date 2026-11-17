# RD80-CPU-1: client CPU at render distance 80, slice 1 (dense column state)

Source: `U:/mcwt/reports/client-rd80-cpu-audit.md` (items 1, 3, 4, 8, 10, 11-reserve). Results and A/B tables: `U:/mcwt/reports/rd80-cpu-1.md`.
Same picture, no setting: every change gives the answer the old code gave (bitmap bit = table membership, counters = "something changed" supersets).

Decisions (the audit left these open):
- The loaded bitmap is the one `ChunkLookup` already kept (512 x 512 chunks around the origin, set by insert / remove): `World::column_loaded` asks it and falls back to the
  table outside that window. No second structure (a new `LoadedCols` would have had to hook every ChunkLoaded / Unloaded path; the lookup is the single choke point).
- "Chunk-set generation" = `ChunkLookup::generation` (bumped by every insert / remove; starts from a process-wide number so two worlds never share one). A replaced
  chunk also bumps it, so signatures made of it are supersets of "the key set changed" (a cull / list rebuild a little more often than the old set hash, never less).
- The process-wide block-entity generation is the existing `NEXT_STAMP` counter of `BlockEntityMap` (every key-set change takes a stamp from it): `block_entity_generation()` only reads it.
  In single player the integrated server's maps take stamps too; any change there just sends the lists to the old walk (correct, not faster).
- The cull's dense column list is rebuilt when the chunk-set generation changes (one walk), not maintained incrementally.
- `prune_render_window` runs when the world's removed-chunk count or the renderer's window epoch changed, or after 30 skipped looks (30 s). A compile that finishes for a column
  that has just gone is thus pruned within 30 s at worst (it was 1 s).
- Cover mask: skipped only without the full detail ring (the ring changes the mask every tick); the key is (meshed generation, window, player column).
- Visible-mirror log: window^2 / 4 columns, at least 1024.
- Chunk-table reserve (`reserve_chunk_table`, commit 8a73a68a9): SHELVED (reverted, helpers removed). The fill's worst main-thread frames did not measurably change (worst 28-43 ms
  with and without it; frames over 20 ms fewer in the quiet single-player rounds, not with a dedicated server), and it cannot be told apart from the other items in the A/B.
- Not done (left in the audit): `extent` incrementally in `fill_gate::scan` (the bit-test scan is cheap; measure first), boxing `Chunk` (M-L, mc-core).

Measurement path: `stress.py` scenarios `far80` / `farfly80` / `farfast80` (PC GPU, needs `rd_extreme_bench.py gen --view 80`); `rd80_vm.py` + `rd80_report.py`
(Linux VM, main-thread spans as thread CPU time, `flight_repro.sh` with `PF_WORLD` / `PF_PROPS` / `PF_SPEC`).
