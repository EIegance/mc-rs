## D-pending: Chunk saves off the tick thread - vanilla's save queue and File IO Thread (servers)

**What.** `RegionStorage` (crates/mc-core/src/world/storage.rs) has a second, *queued* mode, used by `Host` (dedicated and
integrated servers: `RegionStorage::new_server`; `MC_REGION_IO=sync` turns it off, `MC_REGION_IO=async` makes plain `new`
queued too, for test runs). `AnvilChunkStorage` as in vanilla: `write` encodes the chunk NBT on the tick thread (same
point, same bytes) and queues it (`chunkSaveQueue` + `queuedChunks`: a chunk queued twice keeps its queue place and gets
the newer data). One "File IO Thread" takes the oldest, zlib-compresses it, puts it into the in-memory region file and
drops it from the queue unless it was queued again meanwhile. `read` / `has_chunk` look into the queue first
(`loadChunk`). The region files in memory sit behind a mutex (vanilla's `RegionFile` is `synchronized`); the disk write
of a region (temp file + rename, `region_safety` unchanged) copies the region's bytes under the lock and writes without it.
`World::save_all_chunks` (save-all, stop, first save, tests) = queue everything + `flush` (= `waitUntilFinished` +
`RegionIo.flush`); the new `World::autosave_chunks` (the 900-tick save) queues everything and only *asks* the thread to
write the changed region files once the queue is empty (`flush_async`). `Host::autosave` / `Host::save`.
Inline mode (the default of `new`) is the old code path unchanged.

**Why.** PT1 soak: the 900-tick autosave held the tick thread 0.7-3 s (zlib of every loaded chunk + `fsync`ed writes of
every changed region file), growing with the explored area. Now the tick thread only builds + encodes the NBT.

**Choices.**
- The queue holds the NBT *tree* (built on the tick thread: the state capture); the thread encodes it (`NbtIo.write`),
  compresses it and drops it, as vanilla does. A pending read encodes + decodes the tree, which is what a disk read
  gives, so a read is the same whether the thread was faster or slower (the goldens' harness drains the thread between
  ticks, D161). A first version encoded on the tick thread: only 3.7 s -> 2.4 s, because tree build 1.35 s, encode
  0.5 s, tree drop 0.4 s and zlib 2.3 s (2401 chunks) were all on it.
- A chunk stays in the queue until it is in the region file (vanilla removes it first and the read then waits on
  `RegionFile`'s monitor), so there is no window where neither has it.
- A panic of the IO thread (unreadable region file, a chunk the region cannot take) is stored and re-raised on the tick
  thread at its next write / read / flush: the server stops with the reason, as inline mode does.
- Dropping the storage ends the thread and drops what is still queued (an inline storage's memory is dropped as well).
- Layer: the performance layer's write-behind compression is not used in queued mode (the thread compresses); its
  read-ahead is, validated by a per-region write count (a read-ahead is used only if no write reached the region since).
- Lock order core -> disk; a region leaves memory only while holding the disk lock (a reopen reads the finished file).
- `RegionFile`'s clock is `Box<dyn FnMut() -> i32 + Send>` now.

**Parity note.** Saved bytes equal the inline ones when no chunk is queued twice before the thread takes it
(`the_queued_files_are_the_inline_ones`); coalesced saves leave a different sector layout (same chunk data), exactly as
vanilla's timing-dependent queue does.

**Measured** (`crates/mc-server/examples/autosave_bench.rs`, 2401 loaded chunks, AWS VM under load from other jobs; ms
the calling thread is held by one autosave): no layer: inline 3500-4400, queued 800-1500 (the thread needs 2300-2500
more); perf layer: inline 1200-2750, queued 600-1200. What is left is the NBT tree build (state capture, ~0.6-1.3 s).

**Evidence.** storage unit tests (7 new in `queued_io`: pending read, newer data keeps the place, inline = queued files,
flush errors, thread failure, 256-region eviction, async flush), the full mc-core + mc-server suites with
`MC_REGION_IO=async` and the default, `autosave_bench` before/after (see the report).
