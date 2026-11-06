# C7 - toroidal render window and decoder-made chunk prep (toroidal_window, chunk_prep_thread)

- Settings (Performance, default on, lossless): `toroidal_window` (Live, `MC_TOROIDAL_WINDOW`) and `chunk_prep_thread` (Next world,
  `MC_CHUNK_PREP_THREAD`). Off = the vanilla-order code path of before (full scan of the window / the first light made on the main thread).
- Part 1. The window's slots were already indexed by chunk coordinates modulo the window size; what cost time was the scan of every slot in
  `sort_chunks` (67 600 at RD 32) plus the work of the slots that really move. Now `WorldRenderer::torus` keeps the origin of each x column and
  z row of the last sort and `sort_chunks_torus` visits only the slots of the columns / rows whose origin changed, in the scan's order (x, z, y),
  so `recycled`, the walk epoch and the later distance sort (`sort_by_distance`, async worker) are identical. `sort_chunks_scan` is the old
  full scan (the off path, the fallback when the axes do not fit, and the tests' reference). Recorder: stage `sort`, count `#sort_moved`.
- Part 2. The bulk-chunk build (inflate, split, `Chunk::empty` + `update_chunk`, height map, section counts) was already on the `chunk-decode`
  thread (`chunk_decode.rs`, earlier slice). What was left that is a pure function of the chunk bytes is the client relight's first light of a
  column (`LightChunk::new`: heights and sky seed, ~65 k nibble writes under a roof); it is made on the decoder thread when the overlay
  (`client_relight`, default off) is on, and `insert_column_lit` hands it to `chunk_loaded_with`. The neighbour flow, the block-entity forget,
  the notices and the insert stay on the main thread in the same order. With `client_relight` off (the default) nothing changes in the apply.
  Recorder: stage `chunk_ap` (= `net_apply_chunk`), count `#chunk_prelit`.
- Decision: no separate "unload on the decoder thread" (dropping a `Chunk` is ~100 small frees, not worth a channel).
- Open: the main-thread work left per arriving chunk with default settings is `insert_chunk` (0.06 ms) + the mesh notification; both need the world.
