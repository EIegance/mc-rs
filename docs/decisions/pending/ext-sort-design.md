## D-pending: EXT-SORT - client inventory / chest sorting by window clicks, tool-type hotbar rules, groups.csv order (design)

**What.** Design `docs/extensions/inventory-sorting-design.md` with slices EXT-SORT-1..8. A client extension: the sort is
planned on a clone with the port's own `mc_core::menu::Menu::click` and sent as ordinary 102 window clicks. The executor
pipelines the clicks, bounds how many are in flight (Fast 16/tick and 32 in flight, Normal 4/8, Slow stop-and-wait), and
aborts and re-plans on a refusal (106 false) or on any 103/104 for the window. During a sort such a packet is always
foreign, because vanilla suppresses echoes to the clicker (`useItemCooldown`). Before a re-plan it forces a 104
resync with a no-op click on slot -1 (X clicks are never refused, so this is the only way to get the server's
truth). The cursor ends empty: a screen close finishes the current chain first. `MCRS|Sort` is an optional one-step path on the Rust server (`sort-assist`).

**Choices.**
- The default sort key is R (no 1.6.4 binding; Inventory Tweaks' key). It is a registry KeyBinding row on the new
  Inventory Sorting page, because Controls has no room for a 17th row at 240 px. Middle-click sorting and sort buttons
  are off (they change vanilla input or pixels). Double-click sorting is not adopted (it is a vanilla gesture).
- Hotbar rules are by tool type with a "best" ranking: harvest level / speed / damage, enchantments, effective
  durability; Save Worn Tools (< 5 %, min 2); Prefer <enchantment>; Most Worn. There are up to 3 fallbacks per slot,
  plus Keep Empty and Locked.
- Chest orders: Rows, Columns, Groups (regions per `groups.csv` group, levels L0..L3), Group Columns, and remembered
  per-chest layouts (Ctrl+R). Shift+R does Quick Stack (over the container) and Restock (over the inventory).
- Planner: merge pass, then a whole-stack permutation matched **by kind** (so a cursor click always swaps or places,
  never merges), with union-find merging of cycles, then a partial-stack fix-up. Cost `|R| + cycles`, which is minimal
  among left-click plans (sketch in the design, BFS check in the tests). In the player part, hotbar swaps (mode 2) do a
  k-cycle with k-1 clicks; mode 2 is never used on container slots, where vanilla does `addItem` instead of a swap.
- The layouts file is `rust-sorting.txt` (per player name, a layout per world/server scope, remembered chests),
  separate from `rust-extensions.txt`.

**Data fix (same branch).** groups.csv review (coordinator): fireworks 401/402 are crafted (`FireworksRecipe`) and moved
to misc. The dragon egg drops when it falls onto a torch (`DragonEggBlock.tryFall`) and moved to decoration. Moved to
creative only: the spawner (block entity, so `hasSilkTouchDrops` is false), sponge (no 1.6.4 source), infested blocks
(silk touch gives plain stone), and mob heads other than the wither skull (only `SkeletonEntity` drops a skull).
`check_sort_groups.py`: SORT GROUPS OK.

**Alternatives.** Inventory-Sorter's model, rejected: send the whole plan in one tick without tracking 106, and A-Z or
creative-tab order. Server-required sorting, rejected: it must work on vanilla servers. Plans using right-click splits,
rejected: they never beat whole-stack moves for these targets.

**Open (user).** R or unbound; middle-click default; `sort-assist` default on; region granularity; worn threshold.

## User decisions (2026-10-25)

- Default sort key: **R** (rebindable in Controls).
- Middle-click sorting: **off** by default.
- **Sorting is client side only** (user correction, 2026-10-25): no server-assisted one-step sort, no MCRS| sort message. Every server, ours included, gets the click method. Slice EXT-SORT-8 (one-step server sort) is DROPPED.
- Small chests: **merge groups when space is tight**.
- Worn-tool threshold: coordinator default 5 % (at least 2 uses) kept.
- **The whole sorting extension is OFF by default** (user, 2026-10-25: "any sorting is off by default"): a master toggle "Inventory Sorting" (QoL page), default off. While off, the R key, buttons, middle-click and every sort action do nothing and vanilla is untouched. When the player turns it on, the defaults above apply (R as the sort key, middle-click still off). No server-side sorting at all.
- **Deposit bind (user, 2026-10-25):** a second key, "Deposit" (default unbound until sorting is on; suggest a free key in the design), works with a chest open.
  - In the inventory editor GUI the player marks slots as **kept**: never deposited, e.g. hotbar tools, food, a totem slot.
  - **Key alone = smart deposit:** every non-kept item whose exact item OR its group (groups.csv) is already in the chest moves into the chest, merging into matching stacks first, then into the chest region for that group.
  - **Ctrl + key = deposit all:** every non-kept item goes into the chest, placed sorted with the chest's current preset as best it can.
  - Client side only, through the same click planner, and off while sorting is off. It adds one slice: EXT-SORT-9 (deposit), after EXT-SORT-3 and -5.
