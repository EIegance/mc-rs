# hz3-hz4 (Horizon ideas: mimalloc, no zlib on the memory pipe)

## HZ-3 mimalloc
- Cargo feature `mimalloc` on `client` and `mc-server`, pinned `mimalloc =0.1.43` (libmimalloc-sys 0.1.39, builds with `cc`). `perf-layer` implies it
  (shipped build, `package_personal.py` also names it); the global allocator sits only in the bins (`mc-client`, `mc_serve`) and the perf probe example, so
  library tests run on the system allocator and `memstat` / `alloc-count` builds keep their counting allocators.
- Address audit (mc-core, mc-server, mc-jvm, mc-net): no identity hash comes from an address (scoreboard / `JavaHashMap` use a xorshift state); the only
  pointer-as-integer is `overworld/extra_carvers.rs` `foreign_masks` (a lookup key in a Vec, no iteration order). No `{:p}`, no pointer ordering.
- Tick-thread instructions, Oracle VM (PMU), survey scene, 3 rounds interleaved, main vs this branch (both perf-layer): fly -7.4 %, crowd -2.8 %,
  busy -1.3 %, tnt -0.9 % (Linux glibc malloc is already decent; the 13-17 % in PERF.md was measured on the Windows heap, expect more there).
- NOT measured: client frame CPU at render distance 12-32 on the PC (two full release builds on the user's CPU; left for the build gate).
- Left out: handing freed pages back after idling (mimalloc purges by itself).

## HZ-4 uncompressed chunk data on the memory connection
- Registry `local_chunks_raw` (Performance > Chunk Loading, cost tag SavesTime, default on, NextWorld; env `MC_LOCAL_CHUNKS_RAW`). Label "Raw Local Chunks"
  (the button fits 148 px). Not tied to the performance layer.
- Only the bulk packet 0x38 (the fill) for a player whose connection is the memory pipe. Format: data = `[0x00][raw bytes]`; the decoder
  (`mc_net::packets::inflate_into`, both chunk packets) takes a leading 0 as stored (a zlib header's low nibble is 8, never 0). Sockets (LAN guests, dedicated
  server) always get zlib. The single-chunk packet 0x33 (section updates, unloads) still deflates: small, and shared between receivers.
- No `COMPAT` bump: the marker only ever travels the in-process pipe; the network format is unchanged.
- CPU of a fill (Azure, real terrain, 61 KB raw / 3.4 KB zlib per column): view 12 = 592 ms deflate (workers) + 84 ms inflate (client) -> 2.8 + 2.3 ms;
  view 24 = 2275 + 324 ms -> 10.9 + 9.0 ms. Cost: the pipe holds 18x more bytes while the client lags (view 12: 38 MB if nothing is read; HZ-2 Auto
  bounds the backlog).
- Measure with `MC_HZ4_BENCH=1 MC_HZ4_VIEW=12` (`integrated::tests::hz4_fill_cost_bench`, writes `$TMP/hz4-bench.txt`).

## Tooling
- `tools/scripts/remote.py sync`: the git bundle revisions go through stdin (the VM had 794 refs; the command line exceeded Windows' limit).
