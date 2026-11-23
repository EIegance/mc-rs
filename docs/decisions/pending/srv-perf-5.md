# srv-perf-5: server tick in a big village, small identical-behaviour wins (no setting)

Base = origin/main 64569b136. Bench `town_bench_one_town_of_200` (`TOWN_BENCH=day,dusk,night,alarm TOWN_GUARDS=1`), oracle VM (PMU), mean tick-thread user-space
instructions per tick. Villager cell hashes identical in every phase (day 77c69b41.., dusk b01a523d.., night e4426e8b.., alarm 65579589..).

| scenario | base | after | change |
|---|---|---|---|
| day | 3,519,915 | 3,459,329 | -1.7 % |
| dusk | 2,942,334 | 2,885,819 | -1.9 % |
| night (guards) | 3,051,137 | 3,002,694 | -1.6 % |
| siege (alarm) | 5,391,568 | 5,339,402 | -1.0 % |

Survey (`remote.py perf --vm oracle`, 2 rounds, instructions deterministic): crowd 118.5861 -> 118.5111 Minsn/tick (-0.06 %), busy 60.0617 -> 59.8734 (-0.31 %). Nothing needs more instructions.

Profile of the base is flat (no function above 5.6 %): `push_away_fused` 2-5.6 %, `clone_light` 3.7-5 %, `block_collisions_into` / `move_collide` / `move_tail_collide` ~11 %,
`animal_server_tick_ai` 4 %, path memo (alarm) `blocking_type_raw` + `BlockMemo::slot` 11 %, `vox_cell_pass` + position set (the gate enclosure flood fill) up to 9 % in one night phase.

Changes (all pure):
1. `vox_cell_pass`: the answer per block id from a 256-entry table (the fence gate still reads its metadata); ids >= 256 and unregistered ids go the old way.
2. `LivingBase::clone_light`: the 2 x 5 equipment slots are copied with `clone_stack_slots` (empty vs empty untouched, stack vs stack field by field).
3. `vox_ensure_goal`: the "has the VOX goal" scan runs from the back, where the goal is appended.
4. `goal_can_use`: a goal without a control bit returns at once.

Tried and dropped: a per-start-cell memo of `vox_inside_gated_fence` validated by `Chunk::rev` (correct, test written): a villager rarely asks twice from the same cell
(night +0.1 %, alarm +0.06 %, day -0.45 %), so it stays out. A cheaper flood fill (one column read per neighbour, a flat set) is the next step for that 9 %.

Left: `clone_light` (~800 instructions per mob; field-by-field over about 300 fields; a bulk copy needs the plain-data fields grouped in one struct), `push_away_fused`
(walks every entry of the 3x3 section lists: needs a position in the section entry), collision and the path memo.
