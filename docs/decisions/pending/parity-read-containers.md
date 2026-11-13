# Parity reading audit: containers and their windows (2026-11-11, read-only)

Scope: the Rust menus and container block entities (`crates/mc-core/src/menu.rs`, `crafting.rs`, `anvil.rs`, `enchant.rs`,
`world/{hoppers,brewing,beacon,chests,anvil,redstone(furnace)}.rs`, `crates/mc-server/src/menu_net.rs`) against
`reference/src/server` (`InventoryMenu.onClickSlot` and every `*Menu.quickMoveItem`, the slot classes, `CraftingManager` and the
special recipes, `FurnaceBlockEntity`, `SmeltingManager`, `BrewingStandBlockEntity`, `AnvilMenu`, `EnchantingTableMenu`,
`BeaconBlockEntity`, `HopperBlockEntity`, `DropperBlock` / `DispenserBlock`, `ChestBlock.getInventory` / `canBePlaced`,
`ServerPlayNetworkHandler` click / button / creative / `MC|Beacon` / `MC|ItemName` / `MC|TrSel`). Every extension off. No cargo, no
oracle run: each item needs a probe before any fix (parity lane, `docs/ref/PARITY.md`). Dupes are out of scope: see
`docs/decisions/pending/dupe-audit.md` (commit 0675d4652); its items are not repeated here.

## Coverage found (oracle suites)
- Well covered: shift-clicks of most menus (`b4qmenu`, `itemmenu`, `menuodd`, `containers`, `chestnorm`, `chestmulti`),
  brewing (`brewing`: shift-clicks only, mode 1 button 0), anvil (`anvil`, `anvil2`, `anvilhelm`), enchanting (`enchant`),
  beacon (`beacon`), horses (`horseinv`, `horsemenu`), trades (`trade`, `trade2`, `tradegone`), carts (`cartmenu`, `cartchest`,
  `carthop`), hoppers into furnaces (`furnhop`), dispensers (`dispense`, `dispensers2`), specials (`craftspecial`).
- Thin or none: modes 0 (right-click half), 4 (Q drop) and 6 (double-click) on a brewing stand slot; carrot on a stick crafted
  from a fishing rod with a tag; anvil names made of non-ASCII spaces.

## Suspected mismatches - crash paths first

| # | Rust | Java | What differs | How a player notices | Confidence | Suggested probe |
|---|------|------|--------------|----------------------|------------|-----------------|
| C1 | `menu.rs:1449` (`assert!(c.size == n)` in the horse quick-move) | `HorseMenu.quickMoveItem` | Rust panics ("not ported") when the horse's inventory size (17) differs from the menu's container slots (2: chest flag cleared, see dupe-audit #2); Java just moves with `inventory.getSize()` bounds. | "Internal server error" kick on a shift-click in a donkey / mule menu whose animal died with a chest in the same tick | low (reach unclear) | `horsegone` variant: donkey with chest killed while its menu is open, shift-click sent the same tick |
| C2 | `horse_inv.rs:117` (`panic!("no horse")`), `trade.rs:303` (`take_villager`) | `HorseMenu` / `TraderMenu` keep their inventory / trader objects | A click (or `MC|TrSel`) that reaches a horse menu after the horse left `entity_map`, or a trade event for a villager whose ghost was evicted (`GHOST_LIMIT`), panics in Rust; Java works on the orphaned object (`TraderMenu.isValid` is only `trader.getCustomer() == player`, true for a dead villager). | Kick in a race; with a dead villager the trade window also closes in Rust once its ghost is evicted, vanilla keeps trading | low | `tradegone` variant: villager killed during a trade, many mobs killed after (evict the ghost), then click the result |
| M1 | `menu.rs:1000-1060` (`remove`: generic split for brewing slots) | `BrewingStandBlockEntity.removeItem(slot, amount)`: returns and nulls the WHOLE stack whatever the amount (`hoppers.rs:330` already does this) | Mode 0 button 1 on a stand slot: vanilla takes the whole stack, Rust half. Mode 4 button 0 (Q): vanilla drops the whole stack, Rust one item. Mode 6 double-click: vanilla takes `n` into the cursor and the rest of the slot's stack vanishes (`removeItem` emptied the slot), Rust leaves the rest. Hopper-stacked bottles (up to 64 in a potion slot) show it too. | Right-click on 10 nether wart in the stand gives 10 (vanilla) vs 5; Q drops all 10 vs 1; double-click deletes items in vanilla only | high | `brewing` variant: wart x10 in slot 3; clicks (3, 1, 0), (3, 0, 4), cursor 60 wart + (H, 0, 6); record slots, cursor, item entities |
| M2 | `crafting.rs:485-488` (a Shaped hit returns `ItemStack::new` with no tag) | `ShapedRecipe.getResult` with `setCopyNbt()` (only the carrot on a stick, `CraftingManager:112`) | Vanilla copies the tag of the LAST grid stack that has one (slot order) onto the result: the rod's `ench`, `display.Name`, `RepairCost` (or a renamed carrot's). Rust drops it (the generated `recipe_table.rs` has no copy flag). | An enchanted or renamed fishing rod makes a plain carrot on a stick in Rust | high | `craftspecial` variant: grid rod (Unbreaking III, Name "x", RepairCost 3) + carrot, also a renamed carrot alone with a plain rod; record result slot tag |
| M3 | `anvil.rs:195-197` (`is_blank`), `anvil.rs:432` (`rename_result`) | `StringUtils.isBlank` (`Character.isWhitespace`) in `AnvilMenu.updateResult` / `setItemName` | Rust `char::is_whitespace` counts U+00A0, U+2007, U+202F and U+0085 as blank; Java does not (they pass `stripInvalidChars`). A name of only those: vanilla renames (cost 7 or size*5), Rust removes the custom name or does nothing. | A name typed as a non-breaking space is refused / clears the name in Rust only | medium (code), impact tiny | `anvil` variant: `MC|ItemName` " " on a named and an unnamed sword; record property 0 and slot 2 tag |
| M4 | `menu.rs:1617-1618` (`CRAFT_SHIFT_BUTTON` honoured on every server) | `onClickSlot` with action 1, clickData 2: no branch matches, returns null | The `craft_shift_into_grid` button is not behind a server switch: a client that sends mode 1 button 2 gets a (grid-first) shift-click in any menu where vanilla does nothing. Only a modified client sends it. | Not in normal play | medium (code), policy rather than parity | none needed; gate it on the setting if rule 3 applies |
| M5 | `menu.rs:1556-1559` (the size check and `on_item_removed` after every quick-move but the hopper's) | `ChestMenu` / `HorseMenu.quickMoveItem` have neither | Rust adds one `markDirty` (chest comparators, horse `onInventoryChanged`); both are idempotent (no output change, no second sound), and `moveItem` true always changes the size. | Not visible | low | none |

## Read and found equal
- Crash behaviour shared with Java (both end in an "Internal server error" kick, `handler.rs:21` / `crash.rs:141`): slot ids out of
  range in modes 0-6 and drag stage 1 (`menu.rs:1606 slot_at` = `slots.get(id)`; mode 2 / 3 / 6 with `-999` likewise), an enchanting
  button id outside 0..2 (`enchantingCosts[id]`), a firework dye with damage > 15 (`DyeItem.COLORS`), a leather colour that is
  not an int, a chest block entity of another class; `MC|Beacon` with < 8 bytes or no data and `MC|ItemName` > 30 units are
  ignored as in Java; creative slot packet validation (slot 1..44, id < 32000 and registered, damage >= 0, size 1..64, throw cooldown).
- Stack sizes: negative merge counts when a slot holds more than its max (cursor grows, slot shrinks), size-0 cursors cleared,
  `split` with the tag copied, `isStackable` (damaged items), `moveItem` merge-then-empty passes and `canMerge` (custom data).
- `onClickSlot`: drag stages / modes / `canClickDragInto` / per-slot caps (HashSet order cannot show: one Random draw at most),
  mode 0 / 1 branches incl. the not-allowed merge from a result, mode 1 recursion while the item id stays, mode 2 swaps
  (`slot.inventory == player.inventory`, armour slots, `getEmptySlot` + `addItem`, the enchant / anvil caps eating items),
  mode 3 creative clone, mode 4 drop, mode 6 two passes with `canRemoveForPickupAll` (only the crafting result excluded; furnace,
  trade and anvil results collectable), the returned stack and the confirm / resync path, `updateLastActionTime`.
- Every `quickMoveItem`: player (armour first), crafting table, chest / ender chest / carts, dispenser, hopper, furnace (smeltable
  by id, fuel), brewing (ingredient into an empty slot, potions), beacon (single payment), anvil, trader, horse, enchanting
  (one item, tagged singles whole, two `onContentsChanged`).
- Result slots: crafting (`removeAmount`, stat then `onCreated` then achievements, one of each grid item, bucket remainders,
  map zoom damage written to the cursor / dropped stack but not to a moved copy), furnace (XP rounding with `Math.random`,
  orbs at y + 0.5, iron / fish achievements), trade (payments in place, `trade` then two `updateOffer`), anvil (levels,
  inputs, 12 % wear with the player's Random, 1021 / 1020 events, creative skips the roll).
- Crafting: tool repair (2 items, size 1, `isDamageable` without subtypes, +5 %), shaped (offsets, mirrored first, 32767),
  shapeless (row order, first fitting ingredient), recipe order (generated from the golden), armour dye (float casts),
  fireworks (all three branches, detached `Explosion` compound), map cloning (count + 1, name), map upscale (scale < 4).
- Furnace tick, `canCook`, `finishCooking`, fuel table (slab before wood material, wooden tools, sapling, lava remainder), smelting
  results by id and XP by result id (coal 0.1 after the charcoal overwrite). No furnace XP storage exists in 1.6.4 (XP is paid at take time).
- Brewing tick (`canBrew` reference-equality emulation, `brew`, metadata bits), slot rules (potion slots max 1, no `setItem` cap).
- Enchanting: `isEnchantable` (books size 1, no `ench`), seed draw before the costs, button check order, book pick.
- Anvil `updateResult`: repair by material (tier table, hoes none), combine (+12 %), enchant merge loop and its LinkedHashMap
  order, `canEnchant` overrides (axes, shears, thorns, unbreaking), rename cost, 39 cap, 40 refusal, `RepairCost` - 9 + 2.
- Beacon: `updateLevels`, `spreadEffects` (max y 256, amplifier rule), `setPrimary/SecondaryEffect` (any tier for the secondary),
  payment slot (`removeItem` without the tag, no cap via number keys, hoppers merge up to 64).
- Hoppers / droppers / dispensers: push-then-pull, cooldown 8 and double `markDirty` on a hopper target, sided slots (furnace
  2,1 / 0 / 1; brewing 3 / 0,1,2), `canPullItem` bucket rule, minecart pick with `world.random`, item entity pick-up, dropper
  push of `copy().split(1)` or default drop with events 1000 / 2000, `pickNonEmptySlot` reservoir draw, `insertItem`.
- Chests: `getInventory` (solid block above, ocelots, neighbour order, nested double inventories), `canBePlaced` (count and
  `isDoubleChest`), window name / `hasCustomName` from the halves.

Not re-read here (covered by `parity-read-redstone.md` or their own suites): the individual dispense behaviours, `FilledMapItem.onCreated`
internals, `EnchantmentHelper` entry generation, `PotionHelper`.
