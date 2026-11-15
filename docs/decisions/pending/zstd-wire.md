# ZSTD-WIRE (zstd for chunk packets, region chunks, LOD store)

Branch work of the builder; no oracle or goldens touched (library default stays zlib, see 1).

1. **Switch**: no registry row. `MC_CHUNK_CODEC=zlib` (env, read at start-up) forces zlib everywhere; default zstd. The library default is
   zlib (`compression::zstd_store_enabled()` false) and only the binaries (`mc-client`, `mc_serve`) call `init_codec_from_env()`, so every
   test and golden keeps the vanilla bytes. A server reads the same variable into `Net::zstd_wire_on` (default on). Reason: the brief
   says a row only if needed; the env var also covers single player (same process). Add a row later if the user wants a button.
2. **Packets**: new channel `MCRS|Zstd` (no payload; the client's REGISTER is the announcement). A zstd frame is told from zlib by its
   magic (`28 B5 2F FD`, never a valid zlib header), so the client reads whatever arrives (`inflate_once` sniffs) and no packet id or
   field changed. An old client never registers (zlib); a new client on an old server gets zlib. Level 5, no memo (a registered
   player's job skips SHARED-CHUNK-PACKETS; zlib players still use it). Covers bulk 56, holder 51, far ring, band sections 240.
3. **Region**: compression type **5** = zstd level 9 (not 3 / 4: the modern game uses those for none / LZ4). `write_chunk` picks the type
   from the data (frame magic), readers accept 1, 2, 5 in one file; the oversize side file takes either. **Downgrade hazard**: an older
   build reads type 5 as "no chunk" and regenerates it, so a world saved by this build must not be opened by an older one (rule 3
   allows; `MC_CHUNK_CODEC=zlib` before saving avoids it). Old worlds load forever. `tools/scripts/check_world_export.py` (verify.py --export) runs mc_serve with `MC_CHUNK_CODEC=zlib`: the vanilla export = zlib mode (zstd region type 5 is unreadable by the original server and the script).
4. **LOD store**: flag bit 3 of the section header = zstd frame (level 3); `codec::FORMAT` stays 2 so no store is rebuilt. A store holds
   both kinds. `lod_channel::VERSION` 2 -> 3 (the sections go out as stored bytes): a v2 peer neither sends nor is sent LOD data.
5. `mc_update::COMPAT` 30 -> 31 (new channel, new region type, LOD wire version).
6. Cross build checked: `cargo build --locked -p zstd -p zstd-sys --target x86_64-pc-windows-gnullvm` (llvm-mingw clang) passes on the oracle
   VM, and `--locked` accepts the hand-added Cargo.lock entries. `world-studio` / `server-manager` write zlib (library default), still readable.
7. **Levels by measurement** (oracle VM, release, 40 real columns each, zlib 6 -> zstd): bytes per column forest 2323 -> L1 2683 / L3 2637 /
   L5 2403 / L9 2215; compress ms per column 0.56 -> 0.042 / 0.045 / 0.13 / 0.30; inflate 0.097 -> 0.021. Wire = 5 (+3 % bytes, -77 % CPU),
   disk = 9 (-5 % bytes, -48 % CPU). Level 1 would be -92 % CPU for +15 % bytes: change `ZSTD_WIRE_LEVEL` if bandwidth is no concern.
8. Chunk-send cost, 1 player at RD 32 (4225 columns, forest-like 0.56 ms/col zlib 6): compress CPU 2.4 s -> 0.55 s (L5) for the whole fill;
   per tick at 5 columns 2.8 ms -> 0.65 ms; bytes 9.8 MB -> 10.2 MB. The client inflates 4.6x faster (0.097 -> 0.021 ms/col).
