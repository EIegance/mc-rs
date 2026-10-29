# BP-3: Creative and info (built 2026-10-29)

What it does now (details: `docs/decisions/pending/backports-bp3.md`):

- **Pick Block Data** (`bp_pick_nbt`, launcher, Backport Building, on): in creative, Ctrl + middle click on a chest, sign, spawner, note block, skull,
  furnace, hopper, dispenser, beacon ... gives a fresh item that carries the block's contents and settings ("(+NBT)" under its name); placing it
  gives them back. Works in single player and on our servers that have the switch on.
- **Modern Debug Screen** (`bp_modern_f3`, in the game under Options > Extensions > Quality of Life > HUD, and in the launcher, on): F3 shows the
  modern layout on grey bars. F3+G chunk borders, F3+H advanced tooltips, F3+A reload chunks work with it. Off: 1.6.4's F3.

For the user to decide:

1. Command blocks restore their command only for an operator; spawners restore their mob for any creative player (modern needs an operator for both).
2. The debug screen shows block names as `minecraft:<1.6.4 key>` (for example `minecraft:oreIron`) and the block data as `meta: n`.
3. The row is on the HUD sub-page (Quality of Life is full); the launcher's master Backports switch does not affect it.
