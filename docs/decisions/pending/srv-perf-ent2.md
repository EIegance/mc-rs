# srv-perf-ent2: the per-entity per-tick swap / copy of the server tick (behaviour identical, no setting)

Base = srv-perf-ent f492e90ef. Tick-thread user-space instructions per tick on the oracle VM (perf_event_open), medians of 3 runs
(`town_bench_one_town_of_200`; farm / survival: see below). Every villager cell hash of the town bench is identical to the base
(4377d0e1 / 87bfa20a); 133 soak / crowd / mob tests pass (crowdsoak 1-3, soak, mpsoak, edgesoak, savesoak, bordersoak, portalsoak, dmd_*crowdsoak ...).

| scenario | instr/tick base f492e90ef | new | change | Mcycles/tick base | new | change |
|---|---|---|---|---|---|---|
| town 1x200 day | 3,731,256 | 3,505,865 | -6.0 % | 1.487 | 1.398 | -6.0 % |
| town night | 3,055,764 | 2,808,655 | -8.1 % | 1.195 | 1.115 | -6.7 % |
| town alarm (20 zombies) | 3,677,744 | 3,408,762 | -7.3 % | 1.427 | 1.337 | -6.3 % |
| srv-farm (420 mobs + 20 hoppers) Minsn | 24.749 | 26.220 | +5.9 % | 11.765 | 11.637 | -1.1 % (wall 3.261 -> 3.218 ms) |
| survival fly Minsn | 58.955 | 58.758 | -0.3 % | 23.283 | 23.087 | -0.8 % |
| survival crowd | 109.417 | 108.638 | -0.7 % | 51.396 | 50.593 | -1.6 % |
| survival busy (2460 entities) | 78.686 | 76.662 | -2.6 % | 44.011 | 44.406 | +0.9 % |
| survival tnt | 107.508 | 105.247 | -2.1 % | 58.891 | 59.570 | +1.2 % |

Town: instructions 3 runs each (identical within 0.02 %); cycles 5 interleaved A/B runs of the same test binaries (`TOWN_CYCLES=1` makes the bench count CPU cycles instead of instructions), A spread 0.4-2.0 %; villager hashes identical. Farm / survival: 5 interleaved A/B rounds on the oracle VM, medians. Spread of the BASE's cycles
over the three 5-round series I ran: farm 11.71-11.85 (+-0.6 %), crowd 51.2-51.5 (+-0.3 %), busy 44.0-45.0 (+-1.1 %), tnt 57.95-58.89 (+-0.8 %): every cycle change in the
survival rows is inside it (the first 2-round series' "busy +3.8 %" was noise: the 5-round series gave -1.0 % and +0.9 %).
The one real regression of the box was the farm: with the mob behind `Box<PathMob>` a read through the entity map is two dependent loads, and `push_away_fused`
(one lookup per neighbour in the lists) went from 23.5 % to 26.4 % of the samples: cycles +3.0 % (11.711 -> 12.058, wall +2.7 %, every round slower, instructions -2.2 %).
Fix (change 3): the lookups run 4 entries ahead of the visits (ring of 8) and prefetch the mob's box: the slot misses overlap. It costs instructions (+5.9 % in the farm, ~20 per
neighbour visit, about 100k visits per tick) but the farm is now -1.1 % in cycles and wall time. Variants measured on the farm (instr / Mcycles): plain box 24.20 / 12.06;
batches of 16 + 4 prefetches 25.54 / 11.93; ring + 1 prefetch (kept) 26.22 / 11.64; ring without prefetch 25.83 / 11.75.

Changes (all pure: same answers, same RNG draws, same order; what other entities read of an entity during its tick is still the pre-tick state):
1. `Entity::PathMob(Box<PathMob>)` (was inline, 3712 B, as `Player` already is boxed). The tick's working copy used to be swapped with the map's entity
   (`mem::swap` of 3.7 KB, ~7 % of a 200-villager tick); a mob swap is now two pointers. Every `Entity` move (spawn, remove, transfer, unload) is smaller too.
   The working-copy semantics are untouched: the map keeps the old state (heavy `Held` fields handed over as before), the tick runs on the copy.
   188 files changed, nearly all `Entity::PathMob(m)` constructors (`Box::new`) and tests.
2. The mob AI context (`AnimalCtx`) takes `tame`, `vil` (villager state: trade offers, name) and `dmd` out of the working copy and puts them back,
   instead of cloning them in and overwriting them out (`dmd` is a 432 B Option moved only when set).
3. `push_away_fused` (the crowd push scan): table lookups 4 entries ahead of the visits, with a prefetch of the mob's box (see above). Same visit order, same pushes,
   same RNG draws (an `unsafe` raw slot pointer between the lookup and the visit; nothing inserts into or removes from the map in between).

What is left (town day profile, after): `PathMob::clone_light` 4.3 % (~150 scalar `clone_from`s of `LivingBase` / `EntityBase`), the equipment slice clone 1.5 %,
`exchange_heavy` 0.8 %; `mc_jvm::soft_math::div_small` shows 4.9 % in a profiled run but is the one-time 65536-entry `MathHelper` sin table (startup, not per tick).
Not done: a bulk memcpy of the scalar fields (unsafe, needs every owning field taken out first), and "copy only what others read" (the readers of an entity
mid-tick are unknown: 2300 `entity_map` sites; the `Held` hollow-read panic is the only detector and its coverage is the soaks).

## Why the `unsafe` slot pointer in `push_away_fused` is sound, and why it stays
`push_lookup` returns the entity table's slot of a list entry as a raw `*mut Entity`; the scan keeps up to 4 such pointers (a ring of 8) and visits an entry 4 lookups later.
- The table cannot reallocate or move in between: the code that runs between a lookup and its visit is more lookups (`HashMap::get_mut` only probes), the visits (`push_apart`
  writes velocities in place through the slot, `is_monster_kind` is pure, the pusher's own Random is a field of the working copy) and nothing else. No insert / remove / reserve /
  rehash is reachable from there (the table is only `&mut` inside the `push_lookup` call itself).
- No aliasing: no reference into the table is live across iterations (lookups return the raw pointer, not a borrow), each visit creates its one `&mut` and ends with it; the pusher's
  own entry is never looked up (`id != e.id`, and the working copy is not the map's). A repeated id in a list would revisit the same slot, one `&mut` at a time.
- Checks: in checked builds (`debug-assertions`) every visit asserts that the table's length and capacity are those of the start of the scan and that `get(&id)` is the same slot. Tests:
  the 12 existing random-crowd equivalence tests (fused vs plain path, bit for bit, incl. attack targets and Random draws) and `the_lookahead_gives_the_plain_answer_for_every_list_length`
  (lists of 2..45 entries: the ring's start, wrap-around and end) run in release and checked; a dangling or stale slot reads garbage / trips the assertion there.
- Safe alternative tried (commit 0a8d44925, not kept): a safe index lookahead = the entry 4 ahead is looked up with `get` + prefetch, the visit looks it up again with `get_mut`. Same
  prefetch, but two probes per entry: farm 31.00 Minsn (+25 %) and 13.45 Mcycles (+14 % vs base 11.76), far worse than the raw-pointer ring (26.22 Minsn, 11.64 Mcycles), so the `unsafe` stays.
  (`_mm_prefetch` is also in an `unsafe` block: it reads no memory.)
