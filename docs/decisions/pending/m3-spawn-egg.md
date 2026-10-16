## D-pending: spawn egg used in the air with a menu open or an item in use

**What.** `interact.rs` asserted `open_menu.is_none() && item_in_use.is_none()` after a spawn egg (383) used in the air
(packet 15, face 255) changed the stack (the egg used on water), panicking "not ported" and kicking the client. The port now
does what `ServerPlayerInteractionManager.useItem` does: the stack is stored; then, only when no item is in use,
`setMenu(playerMenu)` (the player's own menu, networkId 0, its items and the cursor) whatever menu is open. The open menu
stays open. The spawn and its ambient sound are drained before the menu packets, as vanilla sends them in that order.

**Why.** Vanilla source: `ServerPlayerInteractionManager.useItem` (reference/src/server/.../ServerPlayerInteractionManager.java
l.203): `if (!player.hasItemInUse()) ((ServerPlayerEntity)player).setMenu(player.playerMenu)`. `setMenu` is
`onMenuChanged(menu, menu.getItems())`, which sends `InventoryMenuContent(menu.networkId, items)` and the cursor. No check
of `openContainer` happens in `NetServerHandler.handlePlayerUse` (packet 15): the packet is handled with a menu open.
`SpawnEggItem.startUsing` returns the same stack object, so the size change alone makes `useItem` take the branch.

**Alternatives.** (a) Keep the assert: a scripted soak kicks the client, which is not vanilla. (b) Send the open menu's
contents instead (the path `send_menu_contents` takes): wrong id and wrong items; the client keeps the chest window stale.
(c) Send the menu snapshot before the spawn drains: the cow's sound then lands after the menu packets, which the golden
shows (packet 62 after 104 in the first attempt).

**Evidence.** Oracle `worldeggmenu` (ScenarioEggmenu, 50 ticks): plain egg with nothing open (tick 8), two eggs with the
crafting table open (18, 20), a bow drawn and the egg used in the same tick (30), the table open with a bow in use and the
last egg (40), the pig egg after closing (46). Captured on GCP, `deterministic`. Test `oracle_eggmenu`: identical every
tick (`estate`, `enbt`, both connections' packets); the cow and pig count is 4 and 1.

**Not touched.** The same `open_menu.is_none()` assert guards the other air-use items in interact.rs (throwing, glass
bottle, bucket, carrot on a stick, empty map, boat, fishing rod, armour, eye). They probably kick the same way when a menu
is open or an item is in use; not checked here. They would need the same playerMenu send. Left for a later slice.
