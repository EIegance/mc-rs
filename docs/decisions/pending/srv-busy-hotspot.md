## D-pending: SRV-BUSY-HOTSPOT - isAreaLoaded from a loaded-chunk bitmap, lossless (landed on branch, no setting)

**Profile** (`remote.py perf --vm oracle --scene survey-busy --callgraph`, main 4ff17cf7, shares of the tick thread, time samples; busy = 2460 entities):
find_path 21 % incl. (`valid_node` 13, `blocking_type` 10; memoised twice already, SP12 / SRV-FARM) | `animal_tick` 46 incl. | `tick_server` 17 (self 5.7, spawn / ticking set rebuild
~4.5: ChunkSeen bitmap already) | `entity_map_tick` 11 (self 2.9, `SyncedData::update` 2.3, `current_into` 2.2) | `entities_in_box_of` 6.6 (class masks already) |
`entity_working_copy` 6.1 (SRV-FARM-TICK: no-land) | **`ChunkLookup::area_loaded` 3.8 + its `fill` misses (2.4 of the 3.1 `fill`)** | `apply_liquid_drag` 3.7 | libc (memcpy) 7.5.
fly / crowd: `VeinFeature::place_from` 13-16 % self (SP8: nothing left), `populate_chunk` 33-45 %. farm / field / forest: `block_collisions_into` 5.5, `push_away_fused` 2-6, `blocking_type_raw` + `BlockMemo::slot` 4-10, `area_loaded` 1.5-2.2.
Nothing worked on yet reached 3 % except the area check (SP14, proposed 2026-10-21, never done).

**Cause.** Every entity tick asks `is_area_loaded_box(x +- 32)` = its own 5 x 5 chunk range. The 512-entry memo (valid for one `generation`, bumped by every chunk insert / remove, hash `cx0*31 ^ ...`)
misses once per entity chunk per generation, and each miss is 25 hash probes (+ slot refills).
**Cut.** `ChunkLookup` keeps a bitmap of the chunks in the map (512 x 512 window around the origin, 32 KB, allocated at the first insert, kept by `insert` / `remove`). On a memo miss a range of
<= 64 chunks in z inside the window is answered by masked word reads per x column; all set = loaded, a clear bit with an empty assumed set = not loaded; the rest (outside the window, assumed
chunks) is scanned as before. The memo stays in front (a first try with the bitmap in front cost +3 % instructions in `fly`: memo hits are cheaper than the column loop).
Decision: no setting, no behaviour change; the answer is the scan's.

**Gate.** `loaded_bitmap_equals_the_scan` (window edges +-256, word borders 63 / 64, widths 1-70, removals, assumed chunks), `area_memo_equals_the_scan`; debug builds assert every miss against the scan.
`perf_probe --digest` (packets, World.random, chunk blocks, LCG) identical for fly 600, crowd, busy 2200, tnt, farm 2200, field 2200, forest 2200 on A and B in all 3 rounds.

**Numbers** (oracle, 3 rounds interleaved, A = 4ff17cf7, B = this branch; user-space tick-thread instructions, mean per tick):
| phase | Minsn A | B | insn gain | cycles gain | mean ms gain |
|---|---|---|---|---|---|
| busy (2718 ent.) | 73.05 | 71.05 | +2.74 % | +6.3 % | +6.3 % |
| tnt | 88.45 | 86.18 | +2.56 % | +4.6 % | +4.7 % |
| farm (1704) | 36.90 | 35.86 | +2.83 % | +2.5 % | +2.6 % |
| field | 22.25 | 21.79 | +2.10 % | +1.1 % | +1.1 % |
| forest | 20.84 | 20.55 | +1.41 % | +1.3 % | +1.3 % |
| crowd / fly (chunk loading) | | | -0.2 / -0.7 % | +3.6 / +1.1 % | +3.5 / +0.9 % |
Under the 3 % bar in instructions (2.7 %), above it in cycles / time (the saved probes were cache misses); landed on that reading, drop it if the user wants instructions only.

**Test run.** preland --quick (oracle; gcp was out of disk): 5377 + 193 tests passed, 0 failed. The flake gate (3 runs of the new test) died in the linker (bus error, VM disk full from other jobs); the new test is seeded and deterministic and passed on gcp (checked + release) and in the 5377.
