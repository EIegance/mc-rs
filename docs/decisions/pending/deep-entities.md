# deep-entities: items, orbs, TNT below y 0 (user 2026-11-07)

## Causes found
1. **Client `place_at_once` (net_client/entities.rs)**: the port of `Entity.setPositionAndRotation2` lifts an entity that a move / teleport packet left
   in a block onto the block's top, with `d3` starting at `0.0` (vanilla). Below y 0 every collision box tops out under 0, so `d3` stayed 0 and the
   entity went to `y + (0 - minY)`: **y 0.125 for an item**, 50-125 blocks up into the core band. The server's y is quantized down to 1/32, so a
   resting / landing item (and a TNT in a 1-wide shaft) overlaps its floor by a hair on almost every packet. Items were "laggy ghosts", TNT and
   items "went up and down", farm drops "shot everywhere" (each packet threw them up to 0, the client's own gravity dropped them again).
   The flight recorder (Near 0- item drop entites) shows the signature: four of the drawn items at exactly y 0.125. Fix: `d3` starts at -inf (the
   same answer for every box above 0, so vanilla heights are unchanged).
2. **Client moved items / orbs / TNT over rows it was never sent**: the server tells a player about every entity of the chunk columns in view, but
   sends the Deep sections in a vertical window (64 blocks) and, for empty air sections, never. Blocks there read as air on the client, so its copy
   fell through the missing floor; at rest the server sends only a nil move every 60 ticks, which put the item back for one tick. Fix:
   `band_rows_unsent`: an item / orb / TNT whose row and the row under it are band rows with no section of the band at either is not moved by the
   client until the sections arrive (the server's packets still place it). Core band, vanilla bounds: unchanged. Mobs were left alone (their
   interpolation pulls them back every move packet).
3. **Server entity tick re-added every entity outside rows 0..255 to its chunk section list every tick** (`chunk_y` is stored clamped to 0..15, the
   tick compared it with the unclamped row): O(list) work per entity per tick and a reshuffled list order (order of mob pushes / queries). Clamped
   compare when the world has bands; vanilla bounds keep the vanilla compare.
4. Item "block changed" test used `(int)` truncation (merge scan trigger); floors in worlds with rows below 0.

5. **No way out of water onto a ledge below 0**: `World.containsLiquid` / `containsNonAir` take one more row below a box whose `minY < 0` (a vanilla
   quirk for negative coordinates, ported). In the Deep that row is the swimmer's own water, so the "box lifted by 0.6 is free of liquid" test of
   the swim-out (`velocityY = 0.3`) never held. The y part of the quirk now applies with vanilla bounds only (x / z unchanged). Client player and
   server mobs share the code.
6. **Beacon**: `update_height_map` (a core row changed) walked the column down into the Deep over the chunk's band blob, unparsed after a load from
   disk, so it read air, ran to the bottom and stored 0 ("no opaque block"): a beacon in the Deep under a hole through the bedrock lost its sky for
   good when a block over it was removed. The band is made readable before the walk goes below 0. Checked: a beacon at y -60 with an open column
   works (active, level 1), a block anywhere above puts it out, removing it lights it again (the bedrock ceiling counts as blocks above, as in
   vanilla; a hole is needed). The client's beam is 256 up from the beacon whatever its y.

## Not reproduced / checked and fine
Tracker packets (spawn / rel move / teleport use floor, i8 deltas, negative fixed point), entity lists and queries (clamped on both sides), item
physics and push-out, hopper pick-up, water drag, mob and player-death drops, XP orbs, save / unload / load of band entities (awake and asleep),
brightness lookups, cull / occlusion at y < 0: every scene shifted by 128 blocks gives the same states (core tests `deep_entities_tests`).
Design limit, not changed: the Deep band only wakes (items / mobs tick) for a player below y 32 within 6 chunks; a dead player's drops in a band
nobody is near are parked (invisible) until somebody comes down.
Left alone: mobs' client-side gravity over unsent rows; `(int)` truncations in mob behaviour (zombie summon, bat roost, ocelot) at y < 0; arrow /
bobber `block_y -1` sentinel (an arrow in the cell (-1,-1,-1)).
