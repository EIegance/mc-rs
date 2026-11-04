# LOD L1 - decisions (2026-11-03, branch worktree-agent-a5719c610e1d2835f)

Slice L1 of `docs/extensions/lod/PLAN.md`: `crates/mc-lod` (data model, codec, mips, store, worker pool) plus the client settings rows.
No wire change, no COMPAT bump (L5 takes the next free value; VOICE V2 has 11, CUSTOM-ART may take 12).

1. **Codec is deflate (flate2/zlib), not zstd.** The plan allows the fallback; zstd-sys would add a C build to every machine that builds the
   client and a new crate download, with no consumer yet. The header's flags byte keeps bits 3-4 for a codec id, so zstd is a drop-in later.
2. **Palette entries are u32 voxels** (the plan said u16 entries for a u32 voxel). Index width 0..15 bits. A uniform section is 17 bytes.
3. **Store = append-only log per region + in-memory index built by a header scan**, not a fixed header index: no rewrite on a single
   section change, a torn tail is cut at open, compaction when a file is over half dead. LRU unit = a whole region file (rebuildable cache).
   Region = 512 x 512 blocks; a section of level > 4 belongs to the region of its minimum corner.
4. **Mip rule details the plan left open:** plants count as air at every level >= 1; water wins a group when a water voxel is in its top layer
   and no opaque voxel is (shore tiles stay land); ties go to the upper layer, then the lower index. Light = max sky / max block of the group
   (air voxels carry light); biome = most frequent. An absent child is all air with light 0 (the mesher treats an absent section as full sky).
5. **All-air sections are never stored** (a put of one removes the key); the pyramid update removes a parent that came out empty.
6. **Key packing:** x, z 24 bits, y 9 bits (-256..255 sections), level 3 bits (0..7: 256 chunks needs L6), dimension 4 bits.
7. **Block classes come from a `ClassTable` (4096 entries) the voxelizer fills from the block registry in L2**; mc-lod stays free of mc-core.
8. **Settings (client only):** `lod` (Vulkan, on), `lod_distance` 16..256 step 8 (80), `lod_quality`, `lod_fade`, `lod_fog`, `smooth_skies` (on, needs
   `lod`, user 2026-11-03 answer 9), `lod_cache_mb`. New hub page Distant Terrain (Video is full at 12); UI category "Distant Terrain" on Graphics, the cache on
   Performance > Chunk Loading. Read through `client/src/lod_cfg.rs` (store words, like the orbit camera). NOT added yet: `smooth_skies_void/_clear`
   (L11), `lod_distant_players` (L10), and the server rows `lod-seed-*`, `lod-*-kbps`, `lod-store-mb`, `lod-distant-players` (L5/L6; the seed-generation
   ones are obsolete after answer 4: clients generate seed LODs). `max-lod-render-distance` stays 0..80, default 0; its range grows to 256 with L5.
9. Nothing in the client reads the settings yet (dead-code allowed in `lod_cfg.rs`): the rows are visible but inert until L2/L3.
