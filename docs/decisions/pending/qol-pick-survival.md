## D-pending: Survival Pick Block (QOL-PICK, not vanilla)

**What.** `survival_pick_block` (Quality of Life page, default ON, live). In survival and adventure the middle click on a block
whose item is in the main inventory (slots 9-35) and in no hotbar slot brings that stack to the hotbar with ONE window click:
`InventoryMenuClickSlot` on window 0, mode 2 (action 2), `clickData` = the hotbar index, the main slot as `slot`. The
selection then moves to that hotbar slot. Client side only, so it works on vanilla servers. Creative keeps vanilla's pick.

**Slot choice** (`pick_block.rs`, `Pick::survival_bring`):
- a hotbar slot already holds the item: nothing here, the vanilla selection does it (kept);
- target hotbar slot: the selected slot if it is empty; else the first empty hotbar slot; else the selected slot (the swap
  puts the selected stack where the picked stack was);
- source: a stack with the same damage first; then for a tool the most durable left (`max_damage - metadata`), else the largest.

**Why.** Modern Minecraft's pick block takes an item from the inventory. The user asked for it (2026-10-25) and it is on by
default, with a switch on the QoL page to return to the vanilla pick.

**Alternatives considered.**
- Swap with the selected slot always: rejected, it throws away a non-empty selection when an empty slot exists.
- Two clicks (move to the empty slot, then select): rejected, the brief asks for one click; one swap does both.
- A launcher flag: not needed, the registry row is the switch (`item_model_fix` has no flag either).

**Evidence.** Unit tests in `pick_block.rs` cover every branch above (hotbar left alone, empty selected, first empty hotbar,
full hotbar swap, largest, same damage, other colour, tool durability). Live (`live_middle_click_on_stone_brings_it_to_the_selected_hotbar_slot`):
the client's pick is encoded as the packets the client sends and fed to an `mc_server::Server` (survival, stone in slot 20,
held slot 4): stone ends in slot 4 and selected. `live_toggle_off_is_vanilla_and_the_stone_stays`: with the switch off the
stone stays in slot 20. Caveat: the live test drives the in-process `Server` (the integrated server's game logic) with the
packets, not the TCP/memory pipe of `IntegratedServer`.

**Not vanilla.** The switch is off = exact 1.6.4 survival pick. Nothing vanilla-visible is changed on the server.
