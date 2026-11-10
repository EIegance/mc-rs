# LOD-SERVER-CACHE (LOD plan L5, first slice), decisions (2026-11-10)

Server: `<world>/lod/` store built from the region files on reader threads (`mc_core::lod_ingest`, `FarReader`: never a World chunk, never generated), refreshed
when chunks are saved; `MCRS|Lod` v1 (`mc_net::lod_channel`) sends sections to clients that said Hello. Client: sections go into `lodcache/<host>_<port>/<world uid>/`;
a server that does not answer the Hello within 4 s gets a client-built cache (chunks the client holds, wiped at start). `mc_update::COMPAT` 25 -> 26.

1. **Unit = column node** (level, x, z: the vertical stack), not single section keys: the client does not know which y rows exist. It asks with the column version
   (`mc_lod::column::column_version`, hash of (y, section version)), gets `Same` or the sections plus a `ColumnEnd` that lists the rows (the client prunes the rest).
2. **Surface only**: a section whose six neighbours have a fully opaque layer towards it is not sent (`is_buried`); the column version covers what is sent. A change
   announces the node and its 8 neighbours (`Dirty`), batched every 2 s; the client asks again.
3. **Server answers only after the region is imported** (or the import is idle, or 60 s): a half-imported region would send partial sections and then all again.
4. **Client gating**: with a server filling the cache a node counts as ready only after its answer landed and a plan made after it listed its sections
   (`LodView::set_gated`); an unanswered empty node would otherwise hide its coarser ancestor (the GPU walk draws a ready empty node).
5. **Limits** (constants, not properties): 50 KB and 16 sections a tick per player, 24 reads in flight, 96 nodes in flight on the client, the far ring's tick `Brake`
   scales the budget, stops sends at level 6 and pauses the import at level 3. One property: `lod-server-cache` (dedicated only, Restart; needs
   `max-lod-render-distance` > 0 which is also the distance cap). No single-player switch: single player imports its own save directly (same data, no network).
6. **Store**: `<world>/lod/version.txt` (format + codec); another one empties it. 4 GB budget. Refresh looks at region files (size + mtime, 600 ticks); chunks whose
   save time moved are voxelized again. A region found current from the previous run is not re-read; its first later change re-reads the whole region once.
7. **Fallback cache** `lodcache/<host>_<port>/client-built` is wiped at each start (it is built from one session's chunks; another world on that address must not inherit it).
8. **Default of `lod-server-cache` = off** (registry row `false`): the store is 1.3x the size of the region files (L0 is kept whole, see below) and a 40-chunk window is
   about 30 MB on the wire; the owner turns it on (it also needs `max-lod-render-distance` > 0, default 0).
9. **Not done**: seed LOD for unexplored land (L6), distant players (L10), the plan's "L0 never stored" (the store keeps L0: voxelizing on demand would cost 4 chunk reads a
   column node), thinning the section bytes (light / biome fragment the palette: surface sections average 4.5 KB), a per-player kbps property.

## Measurements
PC (RTX 4060 Ti, cross-built release client + `mc_serve` on 127.0.0.1), `tools/scripts/lod_server_probe.py`: an explored 16-region world (8.7k chunks, 33 MB),
view-distance 10, `max-lod-render-distance` 40, LOD distance 40, a 66 s flight (18 hops of 3 chunks at y 200, 600 ticks fill first), fresh client cache each run.
Counters are wall time of the worker jobs (CPU bound), the process total is too noisy to separate (208-215 s of CPU in 66 s for every mode).

| RD | LOD source | ingest worker time (live+mips / remote) | mesh worker time | LOD sections drawn | frame thread LOD tick |
|---|---|---|---|---|---|
| 16 | client builds from chunk packets | 5.7 + 2.9 = 8.6 s | 4.2 s | 216-314 | 113 us |
| 16 | server sends (put as sent) | 0.62 s (was 5.7 s decoding and encoding again) | 9.5 s | 588 | 209 us |
| 32 | client builds from chunk packets | 10.1 + 7.0 = 17.1 s | 5.2 s | 17 | 156 us |
| 32 | server sends | 0.48 s | 9.2 s | 57 | 166 us |

- The client-built LOD on a server only sees the chunks it was sent, so it draws almost nothing past the render distance (17 sections at RD 32); the server-built one covers 40 chunks.
  The server-built LOD meshes more because it has more to draw. Same data (one voxelizer, one mesher); only buried sections are left out.
- Picture (`m-*.png` in the scratch dir): RD 16 + server LOD 40 differs from RD 32 without LOD in 8.8 % of the pixels (animals, clouds, leaves; the RD 32 run against the
  RD 32 + LOD run differs 7.2 %, the noise), RD 16 without LOD from RD 32: 29.4 %.
- Server: import of 8.7k chunks 16 s + mips 4 s of worker time (about 2.3 ms a chunk, once; a restart finds the regions current); tick thread 25-28 ms in all over the run
  (0.02 ms a tick); mean tick 1.6 ms with the client against 1.2 ms without; the store is 43.8 MB for 33 MB of region files (the plan wanted 3-6 %: it keeps L0 whole).
- Bandwidth: 28-36 MB of section bytes per player for the run (4.5 KB a section, 600 `Dirty` re-sends because the pyramid of a region lands after its L0; first fill alone is less).
- A weak 4-core laptop (about 2x slower per core than this PC): the client-built ingest would be 17-34 s of worker time a minute of flying at RD 32 (0.3-0.5 of a core),
  the server-built 1-2 s.
