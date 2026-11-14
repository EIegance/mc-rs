## D-pending: SP3-BLAST - blast rays through a per-blast cell table (lossless core, no setting)

**Survey** (oracle, main 976710c3, `remote.py perf --callgraph`, one round; Minsn per tick, mean): fly 202, farm 125, crowd 147, field 60, convoy 35,
tnt 28 (p95 169), forest 27, busy 15 (dormant mobs made it cheap). Top costs after srv1-3:
1. Path search `blocking_type_raw` 20 % self in fly / farm / field (25-36 % with `valid_node`): memoised four times already (SP12, PATH-PERF, SRV-FARM,
   SRV-MOB-MOVE); what is left is the box scan's `get_block` per cell. A column read saves one chunk-slot lookup per 1x2x1 cell: estimated < 2 %, not built.
2. `tick_server` self 7-13 % (forest, field, convoy) plus `fill_ticking_set` `insert_absent` 2-4 %: SP3-TICKSET (Opus design, tree-bin order proof), not built.
3. Explosions: `explode_full_body` 21.6 % self + `ray_trace_mutating` 11 % + the set's `JavaHashMap::insert` 5.7 % of the tnt phase, and a tick with a
   chain of blasts is the p95 spike (170 Minsn vs a 9 median). Built here.
Not in any probe scene before: hoppers / chests / furnaces (SP3-BE; another agent has it); a `base` phase for it was added to `perf_probe` (12 hopper
lines, 48 chests, 40 furnaces, 20 comparators in the air).

**Change.** `explosion_rays_fast`: the 1352 rays read each cell they cross once (a dense table of side 2R+1 around the blast, R from the power: block, cost,
rail cover, "in set") and `insert_absent` each position once, at the step that first reaches it with strength left. Same sequence of first insertions as the
scan (a repeated insert of a key in the set changes nothing: no resize, no reorder; `insert_absent` = `insert` for an absent key), same f32 order, same
`World.random` draws (1352 `next_float`, in the same order), chunks touched in the same first-visit order. Powers outside (0, 10] and NaN take the old scan
(`explosion_rays_scan`, the previous loop verbatim), which is also the test's reference. A cell outside the table (not reachable: R covers the longest ray)
is asked directly.

**Gate.** `blast_ray_tests` (random worlds with stone, water, rails, chests, bedrock; `cart_blast` on / off, charged skull, powers 0.1..10: sets in iteration
order and the `World.random` state equal the scan); `perf_probe --digest` equal for tnt, busy, crowd on A and B in 3 rounds.
**Numbers** (oracle, 3 rounds interleaved, tick-thread user instructions, mean per tick): tnt 29.98 -> 27.22 Minsn (+9.2 %), busy / crowd identical (no blasts).
Cycles +43 % on tnt are VM load (A ipc 1.44, B 2.32); not quoted.
**Left.** `block_density` (14.8 % of tnt: the DDA per sample point, vec3-pool counts must stay), a creeper-only scene.
