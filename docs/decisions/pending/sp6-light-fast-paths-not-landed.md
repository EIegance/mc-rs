## D-pending: SP6 light fast paths measured, not landed (the probe's `edit` phase is)

**What.** SP6 (SERVER_PERF.md) asked for fast paths in the vanilla light engine: `update_light`'s BFS reading a cell and its
six neighbours from one chunk lookup, and a flat opacity / emission table (Phosphor's `BlockStateLightInfo`) instead of the
`INDEX` + `BLOCKS` double lookup. Implemented in 0247bc58 (`World::update_light_run::<FAST>`, `block::light_info`, test
`crates/mc-core/tests/light_fast_paths.rs`: fast vs accessor-only engine on random chunks, light data + dirty log equal after
every call; the table equals `opacity` / `light` for ids 0..4095; it passed on aws, release). Byte-identical by that test.
NOT merged: no measured gain.

**Why not.** SP10 had already put `find_light_in` (one lookup for the interior cell) and the slot cache in front of every
read, so what is left of the light engine is small. aws, release + perf-layer, interleaved A (2977049f) / B (0247bc58),
`remote.py perf`:
- crowd / busy / tnt / edit (after them), 5 rounds: B over A by round medians +0.1 % / -1.1 % / -2.3 % / -3.7 % (noise: the
  rounds of one side range 20.0 to 21.5 ms in crowd).
- `edit` alone (8 block changes a tick, 400 ticks, no mobs; 8 rounds): 2.465 -> 2.415 ms mean (+2.0 %), p95 +0.7 %.
- profile of `edit` alone: update_light + find_light_in + get_light are ~12 % of a 2.2 ms tick; in crowd / busy / tnt the
  light functions are about 2 % of the samples in total. Even a free light engine would not reach the 4-6 % of the
  SERVER_PERF estimate (written before SP10).

**Alternatives.** Merging the code anyway (equal results, +0..2 % in the best case, 120 added lines and a second
`update_light` instantiation): rejected under "land only with a measured gain". A bigger step (a section-pointer BFS that
also writes the nibbles directly, skipping `set_light`'s lookup and bookkeeping) would add risk in `set_light`'s section
creation for at most the remaining ~12 % of an edit-only tick.

**Kept.** `perf_probe` phase `edit` (`remote.py perf --phases edit`): 8 dig / stone / glass / glowstone changes a tick
around the spawn, 400 ticks, the edits inside the measured tick. Alone it is a light stress; after `busy` or `tnt` it is
dominated by the entities (33 ms a tick). Evidence: `U:/mcwt/reports/coord-sp6-*.txt`. SERVER_PERF row SP6 can be marked
"measured, below noise after SP10".
