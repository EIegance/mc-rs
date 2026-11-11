# modern-trapdoors: floor/ceiling trapdoors hinge on the wrong side (diagnosis, 2026-11-10)

## Cause
`crates/mc-core/src/world/mining.rs:1105-1114` `modern_trapdoor_meta` maps the player's look direction to the hinge
side of the player instead of the far side. Its doc comment (1102-1104) states the same wrong intent ("hinge toward the
player"), and so do the test file header `crates/mc-server/tests/modern_trapdoors.rs:2`, tests at :87-92 and :101,
`crates/mc-core/tests/client_block_use.rs:150` (expects meta 0 for yaw 180) and `world.rs:760`.
Only one code path: the server (`mining.rs:1927-1929`) and the client prediction (`client_item_use_on`) share this fn, so
one fix covers both. Wall clicks (`face >= 2`, `placement_metadata` 96 arm, mining.rs:1181) are untouched.

## Layouts
- 1.6.4 meta bits 0-1 = hinge side of the closed plate (confirmed by `hit_chip_tests.rs:67-70`, open boxes): 0 = +z, 1 = -z, 2 = +x, 3 = -x. Bit 8 = top half, bit 4 = open.
- Modern `getStateForPlacement`: on top/bottom faces `facing = horizontalDirection.opposite()`: the open door faces the player,
  so the hinge is on the side AWAY from the player (the way the player looks). Half: face 1 (top) = bottom half, face 0 = top half.
- `look = floor(yaw*4/360 + 0.5) & 3`: 0 = looks +z, 1 = -x, 2 = -z, 3 = +x.

## Correct mapping (current code gives 1, 2, 0, 3: every row is wrong, it is the inverse)
| look (yaw) | hinge side | meta (floor / ceiling) |
|---|---|---|
| 0 (0)   +z | z+1 | 0 / 8 |
| 1 (90)  -x | x-1 | 3 / 11 |
| 2 (180) -z | z-1 | 1 / 9 |
| 3 (270) +x | x+1 | 2 / 10 |

Fix: `match look { 0 => 0, 1 => 3, 2 => 1, _ => 2 }` and correct the doc comments to "hinge on the far side".

## Test sketch (extend `mc-server/tests/modern_trapdoors.rs`, update existing expectations)
- Floor: loop `(yaw, meta) in [(0,0),(90,3),(180,1),(270,2)]`, `click(10,69,10, face 1)`, assert `(96, meta)` at (10,70,10).
  (The test currently asserts the old values `(0,1),(90,2),(180,0),(270,3)`: flip them.)
- Ceiling: same yaws, stone at (10,73,10), `click(face 0)`, assert `(96, meta | 8)` at (10,72,10): 8, 11, 9, 10.
- Wall: unchanged tests (`a_side_click_keeps_...`, meta 2 / 2|8); add all four side faces 2..5 -> 0..3 for modern on and off.
- Client: `client_block_use.rs:150` yaw 180 floor expects 1, not 0.
- Optionally assert the open plate box for floor yaw 0 (meta 4) is at z 0.8125..1: hinge on the far side.
