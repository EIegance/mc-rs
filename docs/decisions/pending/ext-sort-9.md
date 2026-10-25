## D-pending: EXT-SORT-9 - the Deposit bind (client)

**What.** A second sorting key, `Deposit` (`key.sortdeposit`, the eighteenth binding, **V** by default), listed in Controls and acting only while
Inventory Sorting is on and a sortable container (design 6.1) is open. The player's slots marked Kept in the layout editor never move.
Key alone = smart deposit (the exact item or the group is already in the container); Ctrl + key = deposit all non-kept items, the container
laid out with its preset. `mc_core::inv_sort::deposit` (new, pure) computes a target state for the container and the inventory slots that
give or take; the existing planner finds the clicks and the executor sends them (`Part::Deposit(mode)`, `Request.kept`, `trigger::press_deposit`,
`container.rs::deposit_key_pressed`). Nothing server side, nothing new in the executor: re-plans and the cursor rescue are the sort's.

**Choices.**
- Match: "exact item" = same id and, unless the item is damageable, the same metadata (`Rule::Item::matches`, so a pickaxe of another wear is the
  same item); "group" = the table's group (23), not the subgroup. Items the table does not know match by item only.
- Order of events: top up the container's partial stacks (free), then new stacks while a cell is free: exact items before group matches, each by the
  sort key (whole stacks, a kind's remainder last). A full container therefore takes what tops up and the first new stacks in sorted order; the rest
  stays in the inventory. The planner's target is the merged multiset, so a kind has at most one partial stack in the whole section.
- Smart does not re-sort: the container's stacks keep their cells (the biggest target on the biggest current stack of a kind), new stacks go to the
  cell the container's preset layout of the final contents gives their kind (same count first) if it is free, else the first free cell. All re-lays
  the whole container with `layout` (it merges the container's own partials, as every sort does).
- Cursor: one more non-kept stack; what is not deposited goes to a slot of its kind, else an empty non-kept slot, else one the deposit emptied. If the
  planner could not put the cursor down first (no empty slot, no room in its kind) there is no deposit.
- The key reads the kept marks from `rust-sorting.txt` at the press (`store::kept_slots`: the player's active layout in this scope, Kept
  and Locked slots; a Locked slot is never moved by any sorting action), so nothing is read on the tick path. No layout stored = nothing kept. The window must be a sortable container: furnaces, tables and the player's own window do nothing.
- Default key V: not a vanilla binding, not W A S D, not R (sort), C (zoom) or F9. Unbound would also have been fine; V avoids a dead feature.
  If the Deposit and Sort keys are equal, Sort wins.

**Alternatives.** Re-sorting the container for the smart mode as well (more clicks, and surprises a player who arranged the chest by hand): rejected.
Depositing partial stacks of an item when only a group member matches: no, matching is per kind. Shift-click (mode 1) deposits: rejected, the
server's quick-move goes to the first free slot and cannot honour the preset; the planner's L clicks can.

**Evidence.** `mc-core/tests/inv_sort_deposit.rs` (13: smart item / group, merge first, region cell, kept, nothing to do, all-mode layout equals the
preset at four orders, full chests, exact before group, damageable, cursor, a double chest, 1500 random windows x 2 modes replayed with `Menu::click`),
client `inv_sort::tests` (fake vanilla server: both modes x three speeds x latency 0/3 x chests 27/54 identical on both sides, a foreign change
during a deposit, key wanted off/on, the key binding, kept slots from the file, containers that take a deposit), `inv_sort::live_tests` (Rust
integrated server: smart and all, kept slot, full chest; server chest and inventory compared).
