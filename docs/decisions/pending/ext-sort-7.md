## D-pending: EXT-SORT-7 - Shift (Quick Stack, Restock), Ctrl (remembered chests), Sort Buttons, Middle-Click Sort (client)

**What.** The sort key's modifiers, two off-by-default options and the remembered chests, all client side, all through the existing planner and
executor (new `Part::QuickStack` / `Part::Restock`, `Request::remembered`; no new click logic, no server code). `mc_core::inv_sort::{quick,remember}` (pure)
compute targets; `inv_sort::{trigger,remember,buttons}` and `container.rs` (client) wire keys, buttons and the middle click.

**Final key map** (the sort key R and the deposit key V, both rebindable; everything needs the master toggle `Inventory Sorting`):

| where | R | Shift + R | Ctrl + R | V / Ctrl + V |
|---|---|---|---|---|
| over the container (or outside the slots) of a sortable container | sort it (its remembered layout, else the chest order) | Quick Stack, then sort | remember / forget this chest | smart deposit / deposit all |
| over the player's part of a container window | sort the main inventory by the layout | Restock the ruled hotbar slots from the container | nothing | as above |
| survival / creative inventory, no container | sort the player's part | nothing | nothing (the design's "open the layout editor" is not built) | nothing |

Shift + R and V never collide: different keys, and the deposit reads Ctrl only. Ctrl wins when Shift and Ctrl are both held. Vanilla's keys still win over R (pick,
drop, 1..9, F3 + key).

**Choices.**
- **Quick Stack** = `deposit_with(All)` over the main-inventory stacks whose item (same id and, unless damageable, same metadata) the chest holds; the hotbar, Kept and
  Locked slots never move; the chest is then laid out afresh (remembered layout, else `inv_sort_chest`). Nothing to stack: the chest is just sorted. A stack on the cursor refuses.
- **Restock**: h1..h9 with a rule that are empty or not full, in order. An occupied slot is topped up with its own kind; an empty one takes the best stack the first
  matching rule ranks highest (`assign::best_match`, the slot ranking of a layout, equal Category / Block rules take distinct kinds) and is topped up from the chest's other
  stacks of that kind. The planner section is only the touched hotbar slots and every chest cell of a touched kind (their leftovers merge into one remainder), so other chest
  cells never move.
- **Remembered chest**: Ctrl+R writes `chest <scope> <dim> <x> <y> <z> <slots> = <slot>:<id>:<meta> ...` (ender chest: `chest <scope> ender = ...`) into the player's lines of
  `rust-sorting.txt` (design 13; kept in `extra`, so older builds keep them). The block is the target of the last use packet when the window opens within 20 ticks
  (`Remote::last_use`, `Event::OpenWindow::at`); a double chest is keyed by its lower (x, z) (the other half is looked up in the client world); minecarts and donkeys have no block, so
  Ctrl+R does nothing there. A sort first gives each remembered slot the largest stack of its kind (a damageable item at any damage), then lays the rest out on the free cells (masked
  grid); a remembered slot without a stack stays empty unless the rest needs it (the last ones are given up first). R, Quick Stack and the deposit's layout use it. HUD line:
  `Layout remembered` / `Layout forgotten`. An empty chest learns nothing.
- **Sort Buttons** (`inv_sort_buttons`, off): 10 x 10 vanilla-textured buttons at (bg_w - 18, 4) and (bg_w - 18, bg_h - 96) of a sortable container, (bg_w - 17, 72) in the survival
  inventory; none on the creative screen or on furnaces and tables. Left = R, Shift+left = Shift+R, right (or Ctrl+left) = Ctrl+R, the wheel cycles the order of that section
  (`inv_sort_chest` / the new `inv_sort_inventory`); glyphs: bars, columns, a 2 x 2 block, two blocks, a dot for a remembered chest. Tooltip only with Option Hints (`Sort (R)`).
- **Middle-Click Sort** (`inv_sort_middle`, off): the pick-item button with an empty cursor sorts what is under the mouse, in place of the action-3 click. **Creative rule:** a slot
  that holds a stack keeps vanilla's copy-stack click; an empty slot or a spot outside the slots sorts, so pick-block cloning is never lost. In survival the server ignores that click,
  so it always sorts when there is something to sort.
- New registry rows on the Sorting page: Inventory (`inv_sort_inventory`, default groups: the player's part now follows it, the chest keeps `inv_sort_chest`), Sort Buttons, Middle-Click Sort.

**Alternatives.** Quick Stack by real shift-clicks (mode 1): rejected, the server's quick-move cannot honour the layout and a re-plan would need its own bookkeeping. Remembering by
`(id, meta, tag)`: rejected, enchanted tools differ by tag and wear. Opening the layout editor on Ctrl+R in the inventory: left out (the Edit Layouts row opens it).

**Evidence.** `mc-core/tests/inv_sort_modifiers.rs` (17: fixtures, file round trip, planner replay of 400 chests / 1500 windows), client `inv_sort::tests::modifiers` (14, fake vanilla
server: Quick Stack and Restock at 3 speeds x 2 latencies, remembered sort, Ctrl+R flow with the file, key map, middle click), `inv_sort::buttons` and `inv_sort::remember` unit tests,
`inv_sort::live_tests::modifiers` (3, Rust integrated server: Ctrl+R then a later sort, Quick Stack, Restock; server contents compared), scenes `xui_sort_buttons`, `xui_sort_buttons_hint`,
`xui_sort_buttons_inv` (Rust only; new scene key `chestgui`), existing container scenes (`ench_gui_15`, `inv_creative_tab`, `inv_items_atlas`, `inv_effects`) 0.000 % with the options off.
