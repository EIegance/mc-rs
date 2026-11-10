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
8. **Default of `lod-server-cache`**: see the measurements below.

## Measurements
(filled in by the report)
