# Backports BP-3 (Creative and info): choices made

Spec: `docs/extensions/backports/PLAN.md` items 14 and 15. Code: `mc-core/src/bp_ext/pick_nbt.rs`, `mc-net/src/pick_channel.rs`,
`mc-server/src/pick_net.rs` (+ the placement hook in `interact.rs`), `client/src/modern_f3.rs`, `client/src/game/f3_modern.rs`.

## Pick block data (`bp_pick_nbt`, bit 7 of `MCRS|Ext` v2)
- **Wire**: `MCRS|Pick` is `[1][x][y][z][flags][slot]` (the plan had no `slot`): the client first picks a plain stack into a hotbar slot (creative slot
  packet), then sends the message naming that slot; the server puts `BlockEntityTag` on it and re-sends the slot. Order is guaranteed (one stream).
- **Client**: Ctrl + middle click in creative, only when the server announced the bit and the block has data (chest, trapped chest, dispenser, dropper,
  hopper, furnace, brewing stand, sign, note block, jukebox, skull, spawner, beacon, command block, comparator, enchanting table). It always makes a
  **fresh stack of 1** in the selected slot if empty, else the first empty hotbar slot, else over the selected one; an existing plain stack is not
  reused (modern does the same: the data makes it a different stack). The spawner has no `doPick` item in 1.6.4; a data pick gives it.
- **Tag**: `BlockEntityTag` = the block entity's NBT without `id`, `x`, `y`, `z` (a skull also without `Rot`; its owner is also `SkullOwner`), and lore
  "(+NBT)" under `display.Lore`. 1.6.4's client tooltip ignored `Lore`; it now shows it (dark purple italics, as 1.6.4's `getTooltip` does).
- **Limits**: data over 24,000 bytes of NBT is not attached (the item packets use a 16-bit length); reach 10 blocks; creative only; the stack in the
  slot must be the block's item. Empty containers keep an empty item list (the "(+NBT)" mark still shows).
- **Placement** (server, `interact.rs`): in creative the stack's tag is merged over the new block entity's own NBT and read back (the new `id`/position
  stay; a tag that does not read or panics leaves the block as placed). A sign with its text opens no editor. **Command blocks need an operator** (level 2);
  **spawners are not held back** (modern holds both back; the user asked for the spawner's mob and the plan names only command blocks).
- Survival players and clients without the bit get the plain pick; the client world does not apply the tag (it never sees chest contents).

## Modern F3 (`bp_modern_f3`, **Hud** page of Quality of Life, live, client only)
- The row sits on the Quality of Life > HUD page (QoL itself has 12 rows already) and has **no `needs("backports")`**: the master switch is launcher-only
  and would grey the in-game button for good. Off = the exact old `render_f3`. The screens.py scenes run with `MC_OPT_BP_MODERN_F3=off` (they compare 1.6.4's text).
- Left: version, fps (+ vsync, fast/fancy, clouds), tick rate, C/E/P counts with the render radius, chunk cache, dimension, XYZ (feet), Block, Chunk
  (`[cx cy cz in r.x.z.mca]`), Facing, Client Light, Biome, Difficulty + Day, the band rows of extended worlds, the Vulkan terrain lines.
  Left out (no 1.6.4 data on the client): server tick time, heightmaps, local difficulty value, sounds, server chunk cache.
- Right: runtime ("Rust 64bit"), memory, CPU (brand string read once on a thread; `reg query` on Windows), display + GPU (OpenGL strings / Vulkan device name),
  targeted block or fluid with its 1.6.4 key as `minecraft:<key>` and `meta: n`, targeted entity (server games).
- Shortcuts with the modern screen on: F3+G chunk borders (immediate-mode lines, both renderers), F3+H advanced tooltips (1.6.4 has it; this client did not),
  F3+A reload chunks. The F3 press that began the combo is taken back so the screen keeps its state. F3+S/T stay as they were. F3+D, F3+B, F3+P, F3+F not done.
- No screenshot: nothing was built on the PC.
