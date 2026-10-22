## D-pending: container audit leftovers (cursor on screen close, creative packet 103, carts and trader in the matrix, chest sizes)

**What.** The "left" rows of `container-audit.md`, fixed from `reference/` (the client side has no oracle jar; the server side of every window is
compared with the original server by `tools/scripts/check_containers.py`).

1. *Cursor stack when a screen closes.* `InventoryMenuScreen.removed()` -> `menu.close(player)` -> `player.dropItem(cursor)`. On a client
   `LocalClientPlayerEntity.spawnItem` is EMPTY, so there is no ghost entity: the call builds the item (Random draws), counts the local
   "items dropped" statistic and clears the cursor. `closeMenu()` (Escape / inventory key) clears the cursor first, so only a screen closed
   another way (portal `openScreen(null)`, a new window from the server) counts it. Port: `SandboxPlayer.close_requested` (set by `net_close`),
   `close_menu` / `close_open_menu` count one drop for a cursor `closeMenu` did not clear; the survival inventory's `PlayerMenu.close` also counts
   each crafting-grid stack (no `isMultiplayer` guard there; the container menus have one: no grid drop on a client). A window over an open
   menu screen (`handleOpenInventoryMenu`) runs the old screen's `removed()` first (`replaced_by_window`, `menu_screen`, `skip_removed`;
   `open_container_screen` now replaces the screen instead of stacking a second one). The server keeps its cursor and resends it
   (`SetSlot -1`), as before.
2. *The earlier "ghost item" commit 22c163cd was wrong.* It ticked the client's own `dropItem` items (bucket / bottle / milk that do not fit);
   `LocalClientPlayerEntity.spawnItem` is empty, so `World::player_drop_item` adds nothing on a client world (`is_multiplayer`) and
   `client_tick_own_items` is gone. Test flipped (`a_bucket_that_does_not_fit_leaves_no_item_in_the_clients_world`, milk likewise).
3. *Creative.* Packet 103 for window 0 outside the hotbar is ignored while the creative screen is on an item tab
   (`handleInventoryMenuSlotContent` `var3`): `SandboxPlayer::slot_content`, `creative::tab_hides_player_menu`. The creative screen's own
   `player.dropItem` calls now count the statistic (they pushed to `drops` only). The 107 sends were already equal to
   `addItemToCreativeMenu` / `dropItemFromCreativeMenu`.
4. *Matrix.* `mp_containers` gets a chest minecart and a hopper minecart (Pos is the centre: 0.35 above the floor, else the cart sinks and
   the ground hides it from the crosshair); scenarios `cartchest`, `carthopper`, `trader` (every click mode, both offers, `MC|TrSel`).
5. *Chest windows of any size.* `ChestInventory.size`; the client opens a `size / 9` row window for any `OpenWindow` type 0 (was 27 / 54 only).

**Alternatives.** Keeping the cursor drop silent (rejected: vanilla counts it); a per-screen kind flag in `Game` (rejected: the screens set
`menu_screen` themselves, as they already attach the creative listener).

**Evidence.** `player::tests::{a_screen_closed_without_close_menu_counts_the_cursor_drop, a_window_over_a_menu_screen_closes_the_old_one_once,
creative_item_tabs_ignore_window_zero_slots_outside_the_hotbar}`, `container_screens::tests::slot_counts_match_mc_core` (9 / 36 / 45 slot
chests), `check_containers.py` on `mc_serve` and `--server original`: see the report. Not compared with the original client (no side-by-side).
