## D-pending: SRV-MOB-MOVE - mob movement, lossless (landed on branch, no setting)

**What.** Behaviour byte-identical (same positions, velocities, RNG draws, collision lists, tick by tick; no setting). Profiled (`remote.py perf --callgraph`, oracle VM,
300 mobs crammed in the farm cell: `animal_tick_inner` 49 % of the tick, of it `move_collide` 13.6 %, `push_away_fused` 12.5 %, FleeZombie scan 4.6 %, `mob_can_see` 3.3 %).
Cuts:
1. `block_collisions_into` (was `block_collisions_list`): the air cells of a column are skipped by `Section::first_block_in_column` (no chunk / bounds test per cell); after
   a block that is not air the column is looked up afresh (the helpers may load a chunk, which populates this one), as before. The plain full blocks (`DEFAULT_COLLISION`:
   stone, dirt, planks ..) skip `collision_box`'s table of arms (`default_collision_box`; a test checks every id of the set against `collision_box`).
2. `move_collide` / `can_move` reuse one box list (`World::collide_buf`) instead of allocating per call (`get_collisions_into`).
3. `vil_goal_can_start` FleeZombie: `entities_in_box_of_by` filters by kind during the box scan (was: the whole list of mobs in the box built, then walked again with a second
   `entity_map` lookup each); same ids, same order (an id not in the map is dropped, as the old filter dropped it).
4. `push_away_fused`: the `PathMob` entry (the common one) is tested and pushed without the generic `base()` / `is_pushable()` matches.
5. `mob_visibility` lists are cleared in place (not removed, so the Vec is not freed and re-made every mob tick) and the map uses the position hasher; the ray trace asks
   `block::is_stairs` (bit set) instead of comparing the class string.

**Not done, and why.** Pathfinding (`find_path` 17 % of the open-field phase: `blocking_type_raw`, `BlockMemo::slot`) is already memoised (SP12 / SRV-FARM) and a different slice.
The entity working copy and swap (6 - 7 %) stay as SRV-FARM-TICK found. The pen's crowd push (n^2 visits, 11.7 % at 300) is only cut by the SPX push cap (default off).
`vil_goal_can_start` still walks every mob of the box once per creeper (a per-kind count of the world would drop it, but needs upkeep on every spawn / removal / conversion).

**Probe.** New phase `field` (`--mobs N`, default 120: cow / zombie / pig / skeleton / sheep / creeper / chicken / spider spread over 56 x 56 blocks of open ground, night, the
player stands still at full health so the monsters chase).

**Gate.** `perf_probe --digest` (packet stream, World.random, LCG) of `farm` and `field` at 50 / 120 / 300 mobs and of `forest`, 2200 ticks each, identical before / after.
Tests: `perf6_collision_tests` (plain scan as the reference), `default_collision_tests`, `the_column_scan_finds_the_first_block`, `push_fused_tests` (now with removed mobs and
the filtered scan).
