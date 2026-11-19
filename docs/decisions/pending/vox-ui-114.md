# VOX-UI: the 1.14 trade screen, the Village tab, tooltips last, the workstation screen (playtest 0.7.16 items 1-4)

Branch `vox-ui-114`. Screenshots: `U:/mcwt/reports/vox-ui-shots/` (README lists each).

## Decisions taken without the user
1. **Trade rows are vanilla buttons** (`gui/widgets.png`, the 1.6.4 asset), as 1.14's `TradeOfferButton` is a button. The chosen offer is drawn
   highlighted like a hovered button (1.14 does not mark it at all; we keep the selection visible).
2. **Tabs above the panel**: Trades / Needs / Village sit as small tabs over the top edge (12 px, the selected one joins the panel). The 1.14 labels
   are back: the tab's name over the list (where 1.14 says "Trades"), "Farmer - Apprentice" centred over the XP bar, "Inventory" at (107, 72).
3. **No text line under the XP bar** (1.14 has none): the XP and the lock's needs are the bar's tooltip. Only a level at risk shows a short amber
   line there ("Level at risk: 2 days left").
4. **Needs / Village tabs live in the list's column** (5..100 x 18..158) on a sunken inset; nothing touches the payment slots, the title or the
   inventory. Numbers moved into tooltips: the bars' "30/50", the prices' size/happiness split, the mourning's days left. Need names shortened to
   fit: "Work (advanced)" -> "Advanced work", "Patrol way out" -> "Way out" (the Ledger shows the same names).
5. **Village tab store = one row of 5 slots** ("Store (5 of 9)" when there are more); the whole store is the workstation screen's. When the column
   is full the store is dropped before any text (layout test with every line present still fits it).
6. **Tooltip order**: the bug was VOX-only, not the shared path: the container drew the slot tooltip before the VOX overlay, whose list icons then
   covered it. `Kind::tooltips_after_overlay` now includes `TradeVox` (as the stonecutter); the overlay draws its own one tooltip last. The vanilla
   screens keep the original order (test `only_the_stonecutter_and_the_vox_trade_screen_...`).
7. **Workstation screen** opens only on the stations without a player function: composter, kiln, butcher block, cartography / fletching / smithing
   table, loom, grindstone, guard post. Barrel, stonecutter, enchanting table, brewing stand, cauldron keep their own use; the Ledger its Ledger.
   Sneak + right-click with an item in hand still places the block (vanilla rule).
8. **Protocol**: new channel `MCRS|Vox.Station` (client lists it) + `MCRS|Vox` kind 20 Station + `Ui` flag 16 (`STATION`, set per player only when
   it listed the channel). Older server: no flag, no message, the click places as before. Older client: never listed, block behaves as before.
   COMPAT 43 -> 44.
9. **Requirements shown per level**: level 2 = the role's basic tier, level 4 = the advanced tier (the same counts `vox_role` judges; a debug
   assert ties the rows to `vox_role`'s booleans), every level its trade-XP threshold (XP levelling only), level 5 also the village happiness.
   The villager needs (bed, food, company...) are not the station's and stay on the trade screen's Needs tab. Guard post: morale and barracks
   bed from the guard working there (way-out needs a walk: not computed on a click).
10. The station screen does not pause and has no inventory (read-only; 9 store slots = the wire's maximum).

## Open
- 1.14 shows a struck-through original price on discounted offers: not drawn (our price breakdown is the tooltip).
