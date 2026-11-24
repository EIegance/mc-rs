# lod-node-table (2026-11-24)
User decision: land only the ready-node table doubling from the shelved lod-mem-c (578365e6).
- NODE_CAP 1<<15 -> 1<<16 (32 768 nodes usable = MAX_SECTIONS, so a node per section slot always fits); lod_cull.wgsl NODE_MASK 65535; test ties the two.
- A full table is never silent: refused nodes are counted (`LodStats::nodes_refused`, no longer mixed into `dropped_uploads`) and logged at each power of two.
  No grow / retry (that was the arena part of lod-mem-c, not ported): with the table sized to the section table the cap is unreachable.
- GPU memory: ready-node buffer 384 KiB -> 768 KiB (+384 KiB device); upload staging (4 frames in flight, host-visible) 1.5 MiB -> 3 MiB (+1.5 MiB). Total +1.9 MiB.
- Measured by the lod-mem-c Fine flight: removes ~3500 refused nodes; the hole count on the low-power rig did not change (fill-limited).
- No COMPAT bump (client-side renderer only).
