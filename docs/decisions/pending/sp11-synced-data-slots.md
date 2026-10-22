## D-pending: SP11 SyncedData direct slots (landed, +2.5..2.9 %)

**What.** `SyncedData` (`crates/mc-net/src/packets.rs`) keeps its entries in a `Vec<SyncedEntry>` held in the iteration order of Java's
`HashMap<Integer, Entry>`, with a `[u8; 32]` id -> position table. The `JavaHashMap<(), i32>` stays only as the order oracle: it is
consulted (and the vector re-sorted) in `register` / `add` of a NEW id, which happens once per entity at spawn. `update`, `set_silent`,
`mark_dirty`, `value`, `has` are an array index; `collect_dirty` / `get_all` / `serialize` walk the vector (no `key_list()` Vec, no
per-entry clone in `serialize`). `add` on an existing id replaces in place (as `HashMap.put`). Ids outside 0..31 in `add` panic
("not ported"; no caller uses one); `register` above 31 stays the IllegalArgumentException error. `tracker_tick` takes the
entity once for the fire / sneak history and the boat / minecart `synced_touched` (was three `get_mut`s) and once for base / pitch / head.

**Why.** Re-measured first (lesson of SP14): call-graph profile of 878b0cd7 on aws, inclusive `SyncedData::update` 1.9 % busy / 2.9 % tnt
(+ `set_silent`, `key_list` 0.2-0.5 %); the re-profile's 7.8 / 8.6 was the pre-SP10 mix. Borderline at the 2 % bar, but the change is
small and exact.

**Evidence.** `crates/mc-net/tests/synced_data_slots.rs`: 400 rounds x 120 random register / add / update / set_silent / mark_dirty /
collect_dirty / get_all / serialize ops, ids 0..39, against a copy of the old map implementation: equal values, order, bytes, panics.
Regression `-p mc-server -p mc-core -p mc-net`: 1028 passed, 0 failed (all goldens unchanged); clippy OK (default + perf layer).
A/B on aws (interleaved, perf_probe release + perf-layer, 878b0cd7 vs this): busy +2.5 % (10 rounds), tnt +2.6 % (10), crowd +2.9 %
(10; a first 6-round run read -2.1 / +4.9 / -1.5: noise on a shared VM, hence the 10-round repeat). Gain matches the profile share.

**Alternatives.** Dropping the oracle map for a hand-written Integer-key iteration order (rejected: the oracle already encodes the
resize / collision behaviour; it is not on the hot path). A full tracker lookup cache (`tracked_mut(nid)` is ~20 map lookups per
entity tick): not done, would be the next small SP11 follow-up.
