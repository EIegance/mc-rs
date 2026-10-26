# PERF-5: entity box queries by class group (2026-10-26)

- Existing since SP5/SP17: each section-list entry carries a class group (`section_class`), a query skips other
  entries without an `entity_map` lookup; player-only queries use `player_slots`. What was still walked: every
  entry of every list in the box, to test the class bit.
- Now: `EntityColumn` (entities.rs) wraps the 16 lists of a chunk column with `present[16]` (union of class bits per
  list) and `any` (union over the column), updated by `push` / `remove` (the only mutators; `Deref` to the plain
  lists for readers, no `DerefMut`). `entities_in_box_scan` and `items_in_box` skip a column / list without an entry
  of the mask. Remove recomputes the list's union by one pass (the removal already scans the list for the id).
- Exactness: skipped lists would have contributed nothing (entries filtered by the same mask); no draws, no side
  effects; the visiting order of the remaining lists is unchanged. The `is_chunk_loaded_at` check now comes after the
  `any` test; both only `continue`.
- Chose counts-free unions (bit sets) over per-class counts: same skipping, no counter underflow risk.
- Not done: "has a collision box" as a separate bit: boats and minecarts already have their own groups
  (`BOAT`, `MINECART`), and `get_collisions_as` already picks `BOAT` only for non-vehicle movers.
- Not done: cached entity boxes (go stale unless every mover updates them).
- Test: `query_tests` (explosion.rs) compares against the pre-SP5 scan for random entity sets, boxes, classes,
  adds / moves / removes; now also asserts the unions are exact and checks `items_in_box`.
- perfbench aws, 3 rounds interleaved: tnt +5.3 % mean, crowd +0.4 % (noise), busy +1.2 %; `entities_in_box_of`
  is 2.8 % self in the crowd/tnt profile after (6.8 % before per the survey).
