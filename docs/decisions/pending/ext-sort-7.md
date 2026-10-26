## D-pending: EXT-SORT-7 - Shift (Quick Stack, Restock), Ctrl (remembered chests), Sort Buttons, Middle-Click Sort (client)

**What.** The sort key's modifiers, two off-by-default options and remembered chests, client side only, through the existing planner and executor (new
`Part::QuickStack` / `Part::Restock`, `Request::remembered`; no server code). Pure targets: `mc_core::inv_sort::{quick,remember}`; wiring: `inv_sort::{trigger,remember,buttons}`, `container.rs`.

**Final key map** (R = sort key, V = deposit key, both rebindable; all need the master toggle):

| where | R | Shift + R | Ctrl + R | V / Ctrl + V |
|---|---|---|---|---|
| over the container (or outside the slots) | sort it (remembered layout, else chest order) | Quick Stack, then sort | remember / forget this chest | smart deposit / deposit all |
| over the player's part of a container window | sort the main inventory by the layout | Restock the ruled hotbar slots | nothing | as above |
| inventory screens, no container | sort the player's part | nothing | nothing (the design's "open the editor" is not built) | nothing |

Shift+R and V never collide (different keys; the deposit reads Ctrl only). Ctrl wins when Shift and Ctrl are both held. Vanilla's keys still win over R.

**Choices.**
- **Quick Stack** = `deposit_with(All)` over main-inventory stacks whose item (id, and metadata unless damageable) the chest holds; hotbar, Kept and Locked never move; the chest is then laid out afresh. Nothing to stack: the chest is just sorted. A cursor stack refuses.
- **Restock**: ruled hotbar slots h1..h9 that are empty or not full, in order: an occupied slot is topped up with its kind, an empty one takes the best stack its first matching rule ranks (`assign::best_match`)
  and is topped up. The planner section is the touched hotbar slots and every chest cell of a touched kind (leftovers merge into one remainder); other cells never move.
- **Remembered chest**: `chest <scope> <dim> <x> <y> <z> <slots> = <slot>:<id>:<meta> ...` (ender chest: `chest <scope> ender = ...`) in the player's lines of `rust-sorting.txt` (kept in `extra`). The block is the target of the last use packet when the
  window opens within 20 ticks; a double chest is keyed by its lower (x, z); minecarts and donkeys have no block (Ctrl+R does nothing). A sort gives each remembered slot the largest stack of its kind (a damageable item at any wear), lays the rest out on the free
  cells (masked grid); a remembered slot without a stack stays empty unless the rest needs it (last ones given up first). R, Quick Stack and the deposit use it. HUD line `Layout remembered` / `Layout forgotten`; an empty chest learns nothing.
- **Sort Buttons** (off): 10 x 10 vanilla-textured, at (bg_w-18, 4) and (bg_w-18, bg_h-96) of a sortable container, (bg_w-17, 72) in the survival inventory; none on the creative screen or furnaces. Left = R, Shift+left = Shift+R, right = Ctrl+R, wheel = next order
  (`inv_sort_chest`, new `inv_sort_inventory`); a dot when remembered. Tooltip only with Option Hints.
- **Middle-Click Sort** (off): the pick-item button with an empty cursor sorts what is under the mouse instead of the action-3 click. **Creative rule:** a slot with a stack keeps vanilla's copy click; an empty slot or outside the slots sorts. In survival it always sorts.
- New rows on the Sorting page: Inventory (default groups), Sort Buttons, Middle-Click Sort.

**Alternatives.** Quick Stack by shift-clicks (mode 1): rejected (cannot honour the layout). Remembering `(id, meta, tag)`: rejected (tools differ by tag and wear).

**Evidence.** `mc-core/tests/inv_sort_modifiers.rs` (17), client `inv_sort::tests::modifiers` (15, fake vanilla server), `buttons` / `remember` unit tests, `live_tests::modifiers` (3, integrated server), scenes `xui_sort_buttons`, `_hint`, `_inv` (Rust only; new scene key `chestgui`); container scenes 0.000 % with the options off.
