# deep-bugs: DEEP-PATHING and DEEP-MCA-REGEN (user, first Deep expedition on 0.6.33, 2026-11-06)

## DEEP-PATHING - cause and fix
* Cause: Java's `(int) y` truncates toward zero. The navigation (`getPathableYPos`, `moveTo`, the trim path) used it, so a mob standing at
  y -50.0 read its own row as `(int)(-50.0 + 0.5)` = -49, one above every node of its path (`find_path` floors, so the start node is -50).
  `nav_update_path` then found `node.y != own y` at node 0, never advanced `path.current`, the mob stood still and the stuck check dropped the
  path 100 ticks later. Every ground mob (zombie, skeleton, creeper, ...) was hit. Spiders probably still came at the player because they leap (`LeapAtTarget`) and
  climb (not verified in the code).
* Fix: `World::path_trunc` (ai.rs): floor when the world's rows reach below 0 (`bounds.min_y < 0`), the vanilla truncation otherwise. Vanilla bounds
  are byte-identical (the same `as i32`). Also used by `EscapeSunlight` (mobs.rs, one line).
* Checked, not a cause: the search window / `BlockMemo` (`min_y..max_y`, WG-D3), `exact` node identity, `leave_dense`, ChunkCache reads, section
  reads, `ray_trace` / sight checks, entity lists (the section index is clamped to 0..15 on both the add and the query side, so mobs below 0 are found).
* SRV-FARM path memo: it is only used when `rows == (0, 256)` (find_path) and never stores a search that read a row outside 0..256
  (`note_reads`), so it falls back correctly. Side effect: in a Deep world (rows -128..512) the memo is OFF for every mob, surface included.
  DEEP-HUNT wants the memo: the memo needs section indices over the whole row range (`path_memo.rs` has `0..256` / `sy as usize` in four places).
* Bug is on main (the code is unchanged since 0.6.33; the memo and ENT-COLLIDE came after and add nothing below 0).

## DEEP-MCA-REGEN - NOT REPRODUCED on the server side
* `crates/mc-server/tests/deep_regen.rs` deletes chunks from the region files the way MCA Selector does (zeroed header entries; a whole region
  file removed) in four worlds (born deep and tall; upgraded to deep and tall; upgraded + a content pack with its own Deep, chunks from before and
  after the pack; with the perf layer too) and reopens: the regenerated chunks have the same Deep blocks and vertical biome cells as before the
  deletion, the neighbours are unchanged, and a second restart keeps them. So `load_chunk` -> generate -> `adopt_bounds` -> `band_make_ready`
  gives a regenerated chunk the Deep like a new one; there is no per-chunk or per-region Deep marker outside the chunk.
* Still open (needs the user's world or a log): (1) the game was running while the tool deleted the chunks (the in-memory region cache keeps
  the old chunks); (2) the symptom is client side (the v2 window sends the Deep only near the player: `wanted` in proto2_net.rs); (3) a world
  setup the tests do not have (server.properties `worldgen-height`, a Beta region, ...). Ask for `worldgen/versions`, the log of a restart
  and whether the server was stopped.
