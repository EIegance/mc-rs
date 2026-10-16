## D-pending: air-use items with a menu open or an item in use send the player's menu only when nothing is in use

**What.** The `open_menu.is_none()` / `item_in_use.is_none()` asserts that guarded the air-use items in `interact.rs`
(`handle_player_use`, face 255) are gone. Every such item now goes through `send_player_menu`: when the stack changed
(`useItem` took its branch) and no item is in use, it sends `setMenu(playerMenu)` (the player's own menu, networkId 0, its
items and the cursor) through the `PlayerMenuContents` event, whatever menu is open; the open menu stays open. Covered:
snowball, egg, ender pearl, splash potion, XP bottle, glass bottle, boat, buckets, carrot on a stick, empty map, armour,
fishing rod, eye of ender, and the M3 spawn egg. The food/bow/sword/milk branch calls it too (it never sends: the item is in use).

**Also fixed (mc-core, `World::get_collisions_as`).** The boat placement test (`BoatItem.startUsing`) tests the new boat's
box before the boat is added, and `BoatEntity.getCollisionAgainstShape` returns every entity's shape. The port gated the
entity collisions on `has_vehicles` (true only once a boat or minecart exists), so a boat was placed where a chicken stood.
The gate is now also open for a boat (2) or minecart (1) mover.

**Why.** Vanilla `ServerPlayerInteractionManager.useItem` (reference/src/server/.../ServerPlayerInteractionManager.java l.203):
the stack is stored, then `if (!player.hasItemInUse()) setMenu(player.playerMenu)`. `setMenu` is `onMenuChanged(menu,
menu.getItems())`: `InventoryMenuContent(menu.networkId, items)` and the cursor, with no `openContainer` check. The old port
sent the open menu's contents (`send_menu_contents`): wrong id and items. No class under `reference/src/client/net/minecraft/item/`
reads `openContainer`, `isUsingItem` or `hasItemInUse`. The item-in-use state is the slot in use (`item_in_use`).

**Alternatives.** (a) Keep the asserts: a chest open and a throw kicks the client, which vanilla does not do. (b) Send
`send_menu_contents` (the open menu): wrong id, the chest window goes stale. (c) Skip the send: the inventory window keeps the old stack.

**Evidence.** Oracle `worlditemmenu` (ScenarioItemmenu, 64 ticks, captured on GCP, `deterministic`): a chest opened at 10; 13
stacks used one per tick at 12..24 with nothing in use; a bow drawn and each stack used in the same tick at 26..39; the chest
closed at 42; a snowball with nothing open at 44; a fishing rod cast and reeled in on the ground at 46..47; a saddled pig
ridden at 52..54 and the carrot on a stick used on it at 56, 58, 60 (nothing open or in use). Test `oracle_itemmenu`:
identical every tick (both connections' packets, `estate`, `enbt`). The boat at 18 was the first divergence (the chicken).

**Mutants** (`tests/mutants/m4_itemmenu.py`, 17, `mutate -n 1` on GCP: the disk guard refused two workers): 10 killed,
7 survived. Survivors: the minecart arm of the entity gate (no minecart in the scenario); the boat send (its one placement
is blocked by the chicken, so no change); the bucket, carrot and rod sends (the golden shows no change at these ticks, not
diagnosed); the food send (dead: eating holds the item in use). The boat's entity gate is killed only while no boat exists:
a boat placed earlier masks it (tried: boat first, which lost the gate kill), so the boat sits at tick 18. Left for a later
slice: a scenario whose boat, bucket and rider steps change the stack, and a bobber that takes damage.
