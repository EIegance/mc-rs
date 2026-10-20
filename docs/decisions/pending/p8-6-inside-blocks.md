## D-pending: P8-6 - the client places a block on its own world at once; inside-block push checked against the original client

**What.** Playtest 2026-10-20: pillar-jumping and placing blocks around the player made the Rust client get stuck in the new blocks and
stutter. Compared tick for tick with the ORIGINAL client (`tools/scripts/check_p8_6_inside.py`, 16 cases, both clients on their own
integrated server, same world, same scripted keys / angles / use button). Findings, with the vanilla lines:

1. **Missing: the client's own `useOn`.** `ClientPlayerInteractionManager.useBlock` (l. 242-263) sends the click and then runs
   `item.useOn(player, world, ...)` on the client world: `BlockItem.useOn` (l. 34-96) places the block and takes one from the stack at
   once (creative: `setDamage` / `size` restored), `Minecraft.handleMouseClick` (l. 1016-1024) empties the slot and drops the hand
   (`onBlockUsed`) when the count changed or in creative. The Rust client only sent the click and waited for the server's packet 53, so
   with a server answer 3+ ticks late the pillar-jumper fell INTO the cell (its feet below the new block's top when the block arrived), `Entity.move` lets a box that overlaps a block pass through it, it landed inside, and `pushAwayFrom` (y = feet + 0.5) pushed it
   sideways at 0.1 every tick: the stutter. Fixed: `right_click_block` runs `World::block_item_use_on_among` (the server's
   `block_item_use_on` with the entities that are not in the client world's table: `canPlace(..., entity = player)` ignores the player,
   slab merge / snow layer count it) for the placeable block items (< 256), puts the used stack back in the slot, and `took` is now the
   real `useOn` result (a refused `useOn` goes on to `useItem`, as `handleMouseClick`). Other items' client `useOn` (doors, signs, seeds,
   buckets, redstone, minecarts ...) are still only sent (open).
2. **Phase of `pushAwayFrom`.** The four calls (l. 158-161: corners in the order -x+z, -x-z, +x-z, +x+z at `minY + 0.5`, no `noClip`
   condition) sit in `onLivingUpdate`, after the base tick; the port ran them before it. Moved into the body's tick after `player_base_tick`
   (`World::player_travel_input_as(.., push)`; the server-side walk oracle path keeps no push). Only observable in flowing water inside a
   solid block (the push replaces the current's velocity). The push, `isSolid` (`Block.isSolid` = solid blocking cube and not a signal
   source) and the nearest-free-side choice were already identical.
3. **The server does not check the placer's box (verified):** `BlockItem.useOn` passes `player` to `canPlace`, so `isUnobstructed`
   ignores it; the client's `BlockItem.onPlace` (l. 98-129) passes `null` and refuses a cell the own box touches (nothing is sent). That
   client check was already ported (`client_block_item_on_place`) and matches (`selfplace`).
4. Not a bug: standing inside a stone block, glass, a bottom slab, a 1x1 hole, a sneak edge: identical bodies (`stone_*`, `head_only`,
   `glass`, `slab`, `hole`, `sneak_edge`). Vanilla also pushes out of stone and stays in a slab / glass.

**Evidence.** `check_p8_6_inside.py`: every case 0 body differences (x, y, z, minY, ground, vx, vy, vz, yaw, pitch) and 0 block-column /
held-stack differences over 2 runs; before the fix `pillar10` had 68 and `around` 10 column / stack differences (the block arrived ticks
late). Unit tests `pillar_jumping_does_not_depend_on_how_late_the_server_answers` (lag 0/1/3/6 identical) and
`without_the_local_block_a_late_server_...` (the old behaviour is pushed sideways).

**Alternatives.** Making the server answer faster: no (vanilla predicts). Predicting only the sound / count: no, the body depends on the
block. **Harness notes.** Clicks: the original clicks at the start of tick k+1, the port between ticks (`act` carries the next tick's use
flag); the movement packets are equal when the bodies are, so bodies are compared instead; the grass-to-dirt random tick under a block is
ignored in the column. `SceneShot.java` got `simlook` / `simuse` / `cmds` / `tpfeet`, `build_world.py` the `inblock` worlds.
