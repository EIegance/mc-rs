## D-pending: container audit (multiplayer windows: Packet 100-108, MC|*, client prediction)

**Method.** `tools/scripts/check_containers.py` runs the real Rust client (scripted `click:slot,button,mode`: every mode 0-6, drags, double
clicks, outside clicks) in 13 windows (chest, double chest, ender chest, dispenser, dropper, hopper, furnace, brewing stand, enchanting table,
anvil, beacon, workbench, player inventory + a dedicated armour scenario) against `mc_serve` AND the ORIGINAL 1.6.4 server (`--server original`).
After each click group the client prints its own state, then asks the server for its truth (script step `resync`: a refused click makes the
server send the whole window + cursor). Checks: no refusal besides the resyncs; client prediction == server truth after every group; the
client's inventory == the server's (second session); `--compare` of the two servers' truth transcripts. Mode 2/5 clicks return nothing the server
can compare, so before `resync` a wrong prediction stayed silent. World: `tools/screens/build_world.py mp_containers`.

**Result.** Against the original server: 0 refusals, prediction == truth in every group of all 13 scenarios, transcripts (truth) identical to
`mc_serve`'s. Server side per container was already covered by oracle suites (menu, table, chest, furnace, brewing, enchant, anvil, trade,
beacon, horse, cart, creative).

| container | aspect | vanilla | ours | gap | impact |
|---|---|---|---|---|---|
| player menu | number key (mode 2) onto an armour slot with an allowed piece | `slot.inventory == playerInventory`: swap | old piece went to a free slot, armour slot emptied (server AND client) | FIXED (menu.rs `in_inv`), oracle `menuodd`, live `armor` | real, any survival player |
| all | mode 0-6 with a slot index outside the menu | `slots.get(id)` throws: server kicks "Internal server error" | silently ignored | FIXED (`slot_at` panics; unit test `menu_invalid_slots`) | hostile client only |
| all | clicks vanilla ignores (slot < 0, button 2 in mode 0/1, number key 9+, mode 7+, mode 3 in survival, drag stages out of order, drag mode 3) | nothing | same | none (oracle `menuodd`) | - |
| anvil | MC|ItemName bytes | `String.getBytes()` (cp1252 on Windows); server `new String(data)` | client sent UTF-8: an accented name came back as mojibake (integrated server too) | FIXED (`JString::to_default_charset`, test in player.rs) | visible for non-ASCII renames |
| all | Packet 100 type 11 with an unknown horse, type > 11 | nothing happens | closed the window + "Not ported" | FIXED (remote.rs) - reasoned from source, no automated test | non-vanilla servers |
| chest | Packet 100 type 0 with a size other than 27/54 | ChestMenu of size/9 rows | window closed again, "Not ported" message | LEFT | non-vanilla servers (plugins) |
| client | close of a screen with a cursor stack by other means than Esc (new OpenWindow) | `removed()` -> `menu.close` drops the cursor as a local item | nothing dropped locally | LEFT (ghost item in vanilla) | negligible |
| client | creative screen: Packet 103 for window 0 ignored while the creative tab is not Inventory | ignored | applied | LEFT | cosmetic, creative only |
| client | touchscreen option clicks | ported in vanilla | not ported (documented in container.rs) | LEFT | option unused |
| all | Packet 102/106 handling, 103/104 resync, -1 cursor window, 105 bars (furnace, brewing, enchant costs, anvil cost, beacon), 108, MC\|TrList/TrSel/Beacon/ItemName, 107, 101 | per `ServerPlayNetworkHandler` / `ClientNetworkHandler` | read line by line against reference: equal (client replies accepted=true to a refusal; server `transactions` map; Hopper has no size check; creative 107 validation) | none | - |
| GUI | "Too Expensive!", enchant level numbers, furnace/brewing bars | `AnvilScreen`, `EnchantingTableScreen` | covered by the pixel-exact scenes + unit tests | none | - |

**Not covered here (suggestions):** trader window beyond the existing `trade` scenario (clicks of every mode), horse/minecart-chest/hopper-cart
windows in the new matrix (`mp_containers` has the donkey and villager; carts were left out), enchant/anvil outcomes are random or level-gated
so only prediction-vs-truth was compared, not the enchantments chosen.
