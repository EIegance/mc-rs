# BP-DUST (`bp_dust_dots`, Backports > Building, default on)

Right-click a redstone dust with nothing beside it: dot <-> cross, as in modern Minecraft 1.16+.

## What 1.6.4 does (checked in `RenderBlocks.renderBlockRedstoneWire` / `RedstoneWireBlock.getSignal`)
A lone dust is **drawn as a dot** (only the middle 6x6 of the cross texture; every missing side trims 5 px) but **powers all four sides** (the
`!n && !e && !w && !s` branch of `getSignal`). So "vanilla = cross" is half true: it has the dot's look and the cross's power.

## Decisions
- With the switch on, a lone dust is a **dot** (modern): looks as in 1.6.4, powers only the block under it (direction 1). Right-click makes it
  a **cross**: all four arms drawn (the whole cross texture), powers the four sides as 1.6.4's lone dust does. So existing lone dust that fed a
  side block stops doing so while the switch is on until it is clicked (modern behaviour; the switch off restores 1.6.4 exactly).
- Only the cross is stored (`Chunk::dust_cross`, saved as `MCRS.Cross` int array, absent when empty; a cell without a dust is dropped on save).
  Not stored in metadata (that is the power). The chunk stamp/world stamp is not needed: no new block id.
- A mark goes when its dust goes (`onRemoved`); a connected dust ignores the click and draws/powers as connected; the mark is kept, so it is a
  cross again when the neighbour goes (modern turns it back to a dot; kept simpler here).
- Click order as in modern: the held item gets its turn first; only if it placed nothing (or the hand is empty) and the player is not sneaking
  with an item does the dust take the click (`interact.rs`).
- Wire: `MCRS|Dust` v1 `[1][x i32][y i32][z i32][cross u8]`, sent on a change to players with the chunk and one per cross cell after each chunk
  packet. `mc_update::COMPAT` 5 -> 6. Flag bit 20 in `MCRS|Ext` v2 (the client mirrors the switch for the mesher).
- Dot/cross only matters for dust with no connection; the connection test is 1.6.4's own (`wire_sides`, extracted from `getSignal` unchanged).
