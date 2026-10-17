## D-pending: client use of an eye of ender and other non-block items on a block (M2)

**What.** On the remote client's right click on a block (`remote.rs` `right_click_block`, after `click_block`), the in-air use
(`useItem`: packet 15 with -1,-1,-1,255, then the throw / start-using) follows only when `useBlock` returned false. `useBlock`
returns true when the block's `use` took the click, or when the held item's client `useOn` returned true (`client_item_use_on`).
A refused `onPlace` (P6b) still returns false. Before, every non-refused click on a non-`BlockItem` sent the in-air use too.

**Ported client `useOn` results (multiplayer world, `world.isMultiplayer` is true on the remote client):**
- `EnderEyeItem` (381): true into an empty end portal frame (block 120, `metadata & 4 == 0`); false into a frame with an eye, any
  other block, or a chunk not loaded. `canUseItemOn` always holds for an eye: `Item.canUseOnBlockInAdventureMode` is true and
  `EnderEyeItem` does not override it, so adventure mode is no exception.
- `BedItem` (355), `FireChargeItem` (385), `SpawnEggItem` (383): `if (world.isMultiplayer) return true;` is their first statement.
- `MusicDiscItem` (2256-2267): an empty jukebox (block 84, metadata 0) is true; anything else false.
- `FireworksItem` (401): multiplayer returns false, so the in-air use follows (unchanged).

**Not ported (open).** Items whose client `useOn` returns true after world checks, so the in-air use is wrongly sent now:
hoes 290-294 (tilling), crops and seeds 295, 361, 362, 372, 391, 392, 338 (planting), flint and steel 259, bone meal (dye 15),
redstone 331 (repeater, comparator), doors 324 / 330, sign 323, skull 397, lead 420 (fence render type 11, then true),
minecarts 328 (rails), paintings 321 and item frames 389 (`DecorationItem`: entity placement checks), slabs and snow layers.
Also open: a `BlockItem` (id < 256) is taken as used whenever its click was sent (the P6b approximation); vanilla
`BlockItem.useOn` can return false (`canPlace` fails), and then `useItem` follows too.

**Why.** `ClientPlayerInteractionManager.useBlock` returns the client `item.useOn(...)` result after sending the packet;
`Minecraft.handleMouseClick` runs `useItem` only when `useBlock` returned false and the held item is not null. The swing
(`player.swingArm()`) follows `useBlock` true; the hand bump (`onItemUsed`) follows `useItem` true.

**Alternatives.** Port every client `useOn` now: too large for one slice (the list above). Leave the in-air use as before:
an eye thrown into an empty frame is visible on the client for a second, which is the reported bug.

**Evidence.** GCP, `python -I tools/scripts/remote.py test --vm gcp -- --profile release -p client -k place_precheck`:
`16 passed, 0 failed`. The new tests: an eye into an empty frame (one packet 15 with the frame's coordinates, no in-air use);
an eye into a filled frame, onto stone, or into an unloaded chunk (block click, then the in-air use); a bed, a fire charge, a
spawn egg (one packet); a disc on an empty and a playing jukebox; a stone (a `BlockItem`) taken by its click; a sword sent and
in-air; a block click whose `use` took it (no in-air use); nothing held (no in-air use).

**Mutants** (`tests/mutants/m2_client_use_on.py`, 11 production-line mutants, `remote.py mutate -n 4 --vm gcp --test client/place_precheck
-- --testpar "-p client -k place_precheck"`): 11 KILLED. `-n 8` was refused on the VM for disk (needs 120 GB, 96.5 GB free).
