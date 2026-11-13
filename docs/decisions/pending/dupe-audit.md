# Dupe / item-loss audit (2026-11-11, read-only, origin/main f8556f718 + branches ae232694 MouseTweaks, a4231174 hopper bowl)

Scope: server authority of every container click path (`mc-server/src/menu_net.rs`, `mc-core/src/menu.rs`) and the client-side
click planners (EXT-SORT, MouseTweaks). No cargo run: every finding is from reading code; each fix needs a test that reproduces it first.
Shape of the bug class: the server copies a container's slots into `menu.grid` for each click and writes them back after
(`with_menu_of`, menu_net.rs:67-170). When the container is gone, the read (`if let Some`) is skipped, so the menu keeps its
last copy, and the write is skipped too.

## Ranked findings

1. **HIGH: a block container that is broken while someone has it open keeps its items in the menu (port divergence)**
   - Code: menu_net.rs:108-129 (furnace, brewing stand, dispenser/dropper, hopper: the slots are read only when the block entity
     is found) and refresh_container menu_net.rs:472-486 (same). The write-back does nothing (hoppers.rs:167-173,
     chests.rs:322-330). The break scatters a *clone* of the slots and removes the block entity (block_entities.rs:230-246).
   - Scenario: a viewer's click lands between the break (another player's dig, a creeper or TNT that ticks after the viewer,
     or a modified client's own dig) and the viewer's next tick check (lib.rs:1180 -> menu_net.rs:1207-1230).
   - Effect: the contents are both on the ground and in the clicker's inventory. Furnace or hopper contents are duplicated.
   - Vanilla: `breakBlock` drains the *shared* stacks to size 0 (`stackSize -= n`), so the open menu sees empty ghosts. The
     minecart port does this already (vehicles.rs:1057). This is a parity bug, not vanilla behaviour.
   - Fix (parity lane): when the lookup returns None, set the menu's grid to the drained state (every Some to size 0, as vanilla)
     in `with_menu_of` and `refresh_container`. A probe would be: break a furnace with 64 coal, then click the same tick.
   - Confidence: high.
2. **MEDIUM-HIGH: a horse or donkey killed while its inventory is open (divergence)**
   - Code: horse_inv.rs:138-149 drops clones and leaves `inventory` filled. `horse_inventory` (horse_inv.rs:129) still serves it
     until the viewer's check (menu_net.rs:1237-1243, `health > 0`).
   - Scenario: the killing blow and a click from the viewer in the same network phase.
   - Effect: saddle, armour and up to 15 chest stacks are duplicated.
   - Vanilla: `dropItem(stack)` hands the *same* ItemStack to the ItemEntity. A later pickup zeroes the copy taken through the
     menu, so items are mostly conserved.
   - Fix: take/zero the slots as they drop (the effect is equal to vanilla's), or treat a dead horse as no inventory together
     with fix 1.
   - Confidence: medium.
3. **MEDIUM: a chest or hopper minecart sent through a portal while open (inherited from vanilla)**
   - Code: dimension.rs:347-356 sends a clone with the items. The old cart is only flagged removed and keeps its items.
     `cart_inventory` (vehicles.rs:1370-1374) does not check `removed`, so clicks still read and write the old cart until the
     viewer's check (menu_net.rs:1245-1251).
   - Effect: whole cart duplicated. Vanilla 1.6.4 has the same dupe (`dropContentsWhenDead = false`).
   - Fix: an extension switch (a server "dupe guards" row plus its SP switch; the user decides the default). `cart_inventory`
     returns None for removed carts, plus fix 1's drain.
   - Confidence: medium (removal timing against the network phase not traced).
4. **LOW (latent): a panic inside a container click skips the write-back**
   - Code: `with_player` reinserts the player with its inventory changed in place (handler.rs:17-29). The container's store
     runs after `f` (menu_net.rs:136-168) and is skipped. The kick saves the player first (crash.rs:141 -> lib.rs:1052).
   - Effect: the items moved before the panic exist twice. No container-backed panic site found today: crafting.rs:301 and
     anvil.rs:117-221 work on menu-owned grids, which stay consistent.
   - Fix: run the stores in a drop guard, or snapshot and restore the inventory on unwind.
   - Confidence: low.
5. **LOW (loss): a new menu opened over an open stonecutter, easel or disc lathe**
   - Code: the old menu is replaced without `close()` (menu_net.rs:1158, easel_net.rs:36, disc_net.rs:212), so their input and
     output stacks vanish.
   - Needs a block-use packet while a screen is open (a modified client). Vanilla loses a crafting grid the same way, but these
     menus are new.
   - Fix: `menu_close_effects` before replacing a menu of these kinds.
   - Confidence: high, impact low.
6. **LOW (loss, same as vanilla): double-click collect (mode 6) over an anvil or trade result**
   - Code: `remove()` hands the whole result (menu.rs:1018-1020, 1037-1043) but the cursor is credited with `n` only
     (menu.rs:1877-1879). The rest disappears and the inputs are consumed.
   - Same as vanilla `InventoryCraftResult.decrStackSize`. Fix only behind the dupe-guard switch.
7. **LOW (creative only): creative sort**
   - Code: it sends one 107 per slot from the client's view (inv_sort/executor.rs:345-353). A stack the server just added but
     the client has not seen yet is overwritten. Named or enchanted items are lost.
   - Fix: skip slots whose last server copy differs from the plan's pre-state.

## Checked, no dupe found
- EXT-SORT and MouseTweaks (branch ae232694 has no server code): client-only planners that send ordinary 102 clicks. The
  server is the authority; 106 refusal -> 104/103 resync is vanilla. The sort's give-up puts the cursor down or leaves it,
  and close drops it.
- Stonecutter: the result refuses items (menu.rs:1073), an input change resets it (menu.rs:510, 810), shift-click takes it only
  whole (`cutter_room_for`), double-click skips it (menu.rs:1873), one input per take.
- ENCH anvil re-quotes at take (`anvil_ext_result_valid` menu.rs:652). The ENCH table checks everything before it charges
  (menu.rs:950-996). The lapis slot is dropped on close.
- Creative 107 checks game mode 1 (menu_net.rs:302); item frames guard `removed` (hanging.rs:91); death drops `take()` (mining.rs:2383).
- Respawn with keepInventory: the cursor is dropped before the clone (respawn.rs:61, 118). Logout: the player is saved first
  (the cursor is not saved), then the cursor and grids drop (lib.rs:1052-1076).
- Item merge guards `removed` (items.rs:476). The hopper bowl (a4231174) only adds a second pickup box on the same path.
  Hoppers across chunk borders load the chunk (world.rs:1728), and a reload reads the IO queue first (storage.rs:12).
- Pistons cannot move block entities, and an observer acts only when it lands. Jukebox automation take/insert is symmetric
  (jukebox_auto.rs:66). A destroyed cart is drained (vehicles.rs:1057). A missing chest half reads as empty (chests.rs:279).
  A dimension change runs the menu check straight after the move (handler.rs:131-141).
- Easel and lathe writes go into the open menu's grid after a window-id check. Close returns their slots (menu.rs:1919-1935).
