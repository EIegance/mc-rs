## D-pending: P8-6b / P8-8 - the held item's own `useOn` / `startUsing` on the client's world; no swing or hand bump for a right click on air

**What.** `ClientPlayerInteractionManager.useBlock` (l. 242-263) runs `item.useOn(..)` on the client world after sending the click, for EVERY item;
P8-6 did it for block items only. `right_click_block` now calls `World::client_item_use_on` (mc-core `mining.rs`) for every item: the server's
item functions with `world.isMultiplayer` guards at the places vanilla has them (all no-ops on the server, `is_multiplayer` false).
Client result per item (vanilla line = the `isMultiplayer` test):
- placed here at once: doors, seeds / crops / nether wart, redstone, repeater, comparator, cake, reeds, string, flower pot, cauldron, brewing stand
  (`PlaceableItem` counts the player's own box: `canPlace(.., null, ..)`), skull (`SkullBlock.trySpawn` has `!isMultiplayer`), cocoa beans, flint and
  steel (fire + the item wears, nothing guarded), bone meal on nothing / a taken cell is false.
- answered true, nothing else: sign (after `canBePlaced`), bed, spawn egg, fire charge, lead on a fence, music disc into an empty jukebox, eye of
  ender into an empty frame, minecart on a rail (stack one less), painting / item frame (`canSurvive` incl. other hanging entities; stack one less),
  bone meal on sapling / mushroom / stem / crop / cocoa / grass (no item used), hoe (its sound only). Firework: false.
- `ITEMS_USED` is NOT counted locally: `LocalClientPlayerEntity.incrementStat` ignores non-`local` stats (the server's packet 200 does it).
- `startUsing` (`useItem`, answers true => `onItemUsed` hand drop): bucket pickup / pour (`bucket_place` makes the largesmoke particles itself),
  lily pad, boat (stack one less, no entity), glass bottle, armour (put on), snowball / egg / ender pearl / xp bottle / splash potion (one less
  outside creative; a pearl does nothing in creative), empty map (true, the map itself comes with the server's slots). Every other item hands
  the same stack back: no bump.
**P8-8.** Aiming at air `handleMouseClick` only runs `useItem` and the hand drops only when it returned true; it never swings. The port dropped
the hand for every non-food item (`in_air_use_drops_hand(bump, food)`); `air_use` / `client_start_using` now give the vanilla answer per item.
**Also.** The click's body angles are the camera's (a door faces where the mouse looks). A stack worn in place by the client (flint and steel)
does not re-equip the hand (`HandState::adopt_in_place`).
Item.random for the client world (`client_world`). Hand / arm fields added to both traces (`handh`, `swing`).

**Evidence.** `tools/scripts/check_p8_6b_useon.py` (79 cases, `tools/screens/useon_cases.py`, original client vs port, each on its own integrated
server): body tick for tick; block / stack fields as the same SEQUENCE of states, the first change of a client-predicted case at the very tick,
later (server) changes at most 2 ticks later (the Rust server answers a tick after the Java one); hand fields tick for tick (the click tick's
line aside). Result: see the commit message. Unit tests: mc-core `tests/client_use_on.rs` (14), client `game::remote` (`place_precheck`, P8-8).
**Found, not fixed (server stays as it was).** The Rust SERVER places a `PlaceableItem` (cake, repeater, comparator, flower pot, cauldron, brewing
stand) into the cell the placing player stands in; vanilla refuses (`canPlace(.., null, ..)` counts the player; `with_player` takes it out of the
map). Cases `repeater`, `comparator`, `cake`, `flowerpot`, `cauldron`, `brewingstand` carry `known=`. `flint` (a body standing in fire) differs by
2.5e-5 in vy every tenth tick (`flint`, `firecharge`: the fire the server lights in the player's cell), `known=`. A string is placed
unpressed and pressed by the server's block change only (`onEntityCollision` is `!isMultiplayer`): `string` matches with a 2-tick later answer.
**Open.** Empty map locally (new filled map), carrot on a stick, fishing rod retrieve damage, a full inventory with a bucket / bottle (vanilla drops
an entity into the client world), Alternatives: predicting only block items (P8-6): the doors / signs / seeds
the user placed rapidly still waited for the server.
