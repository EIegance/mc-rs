# EXT-SORT: inventory and chest sorting (design, 2026-10-25)

A client extension of the Rust client. It sorts the player inventory against per-slot rules (hotbar by **tool type** with
"best" ranking), and chests by a pleasant grouping (`docs/extensions/inventory-sorting/groups.csv`) with several layouts.
It works on **vanilla 1.6.4 servers** using only the window click packets a vanilla client sends. Our Rust server can
optionally do the same sort in one step (`MCRS|Sort`). Everything is set in game: a settings page and a layout editor
screen. No file needs editing.

Status: built (section 17). Slices are in section 15, the queue rows in `docs/QUEUE.md` (EXT-SORT).

Contents: 1 principles, 2 features vs Inventory-Sorter, 3 item model and sort order, 4 best-item ranking, 5 player
layouts (templates), 6 container layouts, 7 the click planner (with proofs), 8 the executor and the vanilla protocol,
9 the Rust server path, 10 triggers and modifiers, 11 settings rows, 12 editor screens (mockups), 13 persistence, 14 tests,
15 slices, 16 decisions, 17 status.

---

## 1. Principles

1. **Nothing changes until the player uses it.** Until the sort key is pressed (or a button or option is used), the
   client sends the same packets, draws the same pixels and writes the same files as without the extension. The one
   exception is that the Rust-only `REGISTER` message names one more channel. The container buttons and middle-click
   sorting are **off** by default because they change a vanilla screen or input. The sort key's default, R, has no
   vanilla 1.6.4 binding (section 10). The data file is written the first time something is saved.
2. **Vanilla servers are the baseline.** A sort is a sequence of ordinary `InventoryMenuClickSlotPacket`s (102). Each
   one carries the client's own prediction of the click, made by the port's verified `mc_core::menu::Menu::click`
   (the same code that predicts a hand click). The server checks each prediction with its `InventoryMenuConfirmPacket`
   (106). No item is ever created, dropped or moved outside the section being sorted.
3. **The Rust server path is optional.** `MCRS|Sort` is used only when the server offers it. The result is the same
   layout either way.
4. **Configured in game, never in a cfg file.** Settings are registry rows (`mc-settings`). Layouts are edited in the
   layout editor. The data file is plain text so that it can be read and backed up, but it is never meant to be edited
   by hand.
5. **Vanilla-styled UI.** Short labels, vanilla buttons and textures. Hint text appears only with Option Hints on.
   Status lines are used only where vanilla would have one.

---

## 2. Features: what we adopt from Inventory-Sorter (meza, 1.21) and what is new

Inventory-Sorter was studied from its README, its docs site (usage guide, configuration) and its source
(`sort/README.md`, `client/sort/*`, `client/sort/plan/*`). Its client fallback plans clicks
(`ClientFallbackSortPlanBuilder`, `MergePlanningPass`, `SwapThroughCursorStep`) but sends a whole plan in one tick
without tracking confirmations (`ClientInventoryClickExecutor.tick`).

| Inventory-Sorter feature | Decision here | Why |
|---|---|---|
| Sort keybind (default P, works for the hovered inventory with `sortHighlightedItem`) | **Adopted.** Default **R**. The sort acts on the section under the mouse | R has no 1.6.4 binding and was Inventory Tweaks' sort key in the 1.6 era (players' habit); P is unused too but less known. |
| Sort button on container screens (+ separate player-inventory button) | **Adopted, off by default** (`Sort Buttons`) | It changes a vanilla screen, so the parity scenes stay vanilla until the player enables it. |
| Scroll over the button cycles the sort type | **Adopted:** cycles that section's layout (Rows / Columns / Groups / Group Columns); the button glyph shows it | Vanilla 1.6.4 does nothing with the wheel in container screens. |
| Ctrl-click hides the button for this screen | Not adopted | One global toggle is simpler; the buttons are off by default. |
| Middle-click sort (only as a key binding there) | **Adopted as an option, off** (`Middle-Click Sort`) | Middle-click is vanilla's pick-item click: creative clone (action 3) and the middle drag. Section 10 gives the exact rule. |
| Double-click an empty slot sorts | **Not adopted** | Vanilla sends two real clicks plus the double-click collect (action 6); hijacking it changes a vanilla gesture. |
| Sort types NAME / ID / MOD / CATEGORY (creative-tab order) | **Replaced** by one grouping order (`groups.csv`: 23 groups, colour wheel, tier order) plus layouts | The user asked for "far more pleasant" than creative or A-Z order. |
| Priority rules FIRST / LAST / IGNORE (expression language) | **Replaced** by per-slot rules (item / item type / category / tool type / special) and **Locked** slots (= IGNORE) | A visual slot editor is friendlier than an expression grammar. |
| `sortPlayerInventory` (a container sort also sorts the player) | **Replaced** by the hovered section and the modifiers (section 10) | Explicit per press; nothing hidden in a setting. |
| `allowPlayerInventorySorting`, server blacklist of screens | A fixed whitelist of sortable windows (section 6.1) | Client-only; 1.6.4 has a closed set of windows. |
| Server-side sorting (needs the mod on the server) | **Optional** `MCRS\|Sort` on our Rust server; the click path is the default and the fallback | Must work on vanilla servers. |
| Bundles, Trinkets | n/a | Not in 1.6.4. |
| Commands `/invsort` | Not adopted | Client extension; vanilla servers have no such command. |

**New here** (not in Inventory-Sorter):
- **Hotbar by tool type**: slot 1 = "Sword, best" rather than "diamond sword". The best item is chosen by tier,
  durability left and enchantments, with **Save Worn Tools** and **Most Worn** options (section 4).
- Per-slot rules for any inventory slot, up to 3 fallbacks per slot, **Keep Empty** and **Locked** slots.
- **Layouts (templates)**: named per player; each world or server remembers which layout it uses.
- Chest layouts: **Rows**, **Columns**, **Groups** (a group per contiguous region) and **Group Columns**, plus
  **remembered chest layouts** (Ctrl+R learns the chest as it is now; later sorts restore it).
- **Quick Stack** (Shift+R over the container: deposit what the chest already holds) and **Restock** (Shift+R over the
  inventory: top up ruled hotbar slots from the chest).
- A **confirmation-tracking executor**: pipelined clicks with a bounded number in flight, a rate limit, abort and
  re-plan on any refusal or foreign change, and a guaranteed empty cursor.
- A **click-minimal planner** whose bounds are proved (section 7). The player-inventory window uses the hotbar swap
  (action 2), which costs 1 click per transposition.

---

## 3. Item model and sort order

### 3.1 Kind
A **kind** is what vanilla merges: `(id, metadata, tag)`, equal when `id` and `metadata` are equal and
`ItemStack.matchesNbt` holds (both tags absent, or equal). Two stacks of one kind can merge up to
`min(maxStackSize(id), slot max 64)`. Damageable items carry their damage in `metadata`; they do not stack
(`maxStackSize` 1), so each one is its own stack.

### 3.2 The groups table
`docs/extensions/inventory-sorting/groups.csv` (merged, 525 rows, 23 groups; checked by
`python -I tools/scripts/check_sort_groups.py`), columns `id,meta,name,group,subgroup,order_in_group,notes`. The groups
are numbered in display order in `groups.md`, and the CSV lists them in that order. `meta` is a number, or `*` for every
meta of the id.

A generator (`tools/scripts/gen_sort_groups.py`, slice 1) writes `crates/mc-core/src/inv_sort/groups_table.rs`. It
contains the group and subgroup names in order, an icon per group and subgroup (the first row of each), and a lookup
`(id, meta) -> (group_rank, subgroup_rank, order_in_group)`. An explicit meta row wins over a `*` row. An `(id, meta)`
pair not in the table sorts **after that id's explicit rows, by meta** (a rule from groups.md). An id with no row at all
cannot happen: the check covers all 333 registered ids.

### 3.3 Sort key (total order of stacks)
```
key(stack) = ( group_rank, order_in_group, metadata,
               quality_rank,          // section 4: the better item first (only for rankable types; else 0)
               tag_bytes (empty first, then lexicographic on the written NBT bytes),
               -count,                // full stacks before the partial one
               current_slot )         // stable: equal stacks keep their relative order
```
`subgroup` does not enter the key. It names categories for rules (section 5) and the icon of the category list.

### 3.4 What "group" means for layouts
A **group region** (section 6) is one `group` of the table. The 23 groups are coarse enough that a 27-slot chest
usually holds 2 to 6 of them. That is the right scale for regions.

---

## 4. Best-item ranking (hotbar "best")

Tool types (a fixed table in `inv_sort/tools.rs`; ids are 1.6.4 ids):

| Tool type | Items (wood, stone, iron, gold, diamond) | "Best" key, compared in order (higher is better) |
|---|---|---|
| Sword | 268, 272, 267, 283, 276 | usable; damage = 4 + material damage (wood 0, gold 0, stone 1, iron 2, diamond 3) + 1.25 x Sharpness; prefer-enchantment match; Fire Aspect + Knockback + Looting levels; effective uses left |
| Pickaxe | 270, 274, 257, 285, 278 | usable; prefer match; **harvest level** (wood 0, gold 0, stone 1, iron 2, diamond 3); mining speed = material speed (wood 2, stone 4, iron 6, diamond 8, gold 12) + (e*e + 1 if Efficiency e > 0); Fortune; Unbreaking; effective uses left |
| Axe | 271, 275, 258, 286, 279 | usable; prefer match; mining speed (as above); Unbreaking; effective uses left (harvest level does not matter for an axe) |
| Shovel | 269, 273, 256, 284, 277 | same as Axe |
| Hoe | 290, 291, 292, 294, 293 | usable; effective uses left (in 1.6.4 a hoe's material only sets its durability) |
| Bow | 261 | usable; prefer match; Power; Flame + Punch + Infinity; effective uses left |
| Fishing Rod, Shears, Flint and Steel, Carrot on a Stick | 346, 359, 259, 398 | usable; Unbreaking; effective uses left |
| Food (special rule) | every food item | not "avoided"; hunger points; saturation (both read from the `ItemFood` constructors in the reference `Item.java`) |
| Building Block (special rule) | the items of the building groups 1 to 5 (natural, stone, wood, crafted, colourful) that are blocks | the kind's **total count** in the section (most first) |

- **usable** = not worn. A stack is worn when **Save Worn Tools** is on (default on) and its uses left are under 5 %
  of `maxDamage`, with a minimum of 2. Worn tools rank after every usable one, so a nearly broken diamond pickaxe is
  not put in the pickaxe slot while another pickaxe exists, and it is not used up by accident.
- **effective uses left** = `(maxDamage - metadata + 1) x (Unbreaking + 1)`. The factor is the expected value of
  vanilla's `1/(level+1)` chance to take damage.
- **prefer** (per rule, a cycle button in the editor): `Any` (default), or one enchantment that applies to the type:
  Silk Touch / Fortune / Efficiency for diggers, Looting / Fire Aspect / Smite / Bane of Arthropods / Knockback for
  swords, Infinity / Flame / Punch for bows, plus `No Silk Touch` for diggers (use a Fortune pick or a plain one but
  keep the silk one for later). A stack that has the preferred enchantment ranks above one that does not, from the
  second key on (after "usable").
- **Pick: Best / Most Worn** (per rule): Most Worn reverses only the "effective uses left" key and moves it first
  after "usable", so old tools get used up first.
- **Avoided food** ranks last among food: rotten flesh 367, spider eye 375, poisonous potato 394 and raw chicken 365
  (hunger effects), and golden apples 322 and golden carrot 396 (kept for emergencies or for brewing).
- Enchantments are read from the stack's `ench` list (`{id, lvl}`, enchantment ids 1.6.4: Sharpness 16, Smite 17,
  Bane 18, Knockback 19, Fire Aspect 20, Looting 21, Efficiency 32, Silk Touch 33, Unbreaking 34, Fortune 35, Power 48,
  Punch 49, Flame 50, Infinity 51).
- Ties after every key: the stack already in the target slot, then the lowest current slot. This keeps sorting
  stable, so no clicks are wasted on equally good items.
- The numbers (material damage, speeds, durability) are vanilla's `Item.Tier` values. The slice copies them from the
  reference `Item.java` / `ToolItem` / `SwordItem` and checks them in a unit test against `item_table.rs`
  `max_damage`.

---

## 5. Player layouts (templates)

### 5.1 Slots and rules
The player section is the main inventory (inventory 9..35, shown as rows m1..m27 top-left to bottom-right) and the
hotbar (inventory 0..8, shown as h1..h9). Armour and the 2x2 crafting grid are never touched.

Each slot has:
- up to **3 rules** (primary, fallback 1, fallback 2). A rule is one of:
  - **Item**: an exact kind `(id, meta)`, for example "Torch" or "Oak Planks";
  - **Item Type**: an id with any meta, for example "Wool (any colour)" or "Potion (any)";
  - **Category**: a `group` or a `group / subgroup` of the table, for example "food", "building: stone / cobblestone",
    "redstone / circuits". **Block categories** are the subgroups of the building, wood, colourful-blocks, redstone and
    light groups. The picker lists them first.
  - **Tool**: a tool type from section 4, with `Pick: Best | Most Worn` and `Prefer: ...`;
  - **Special**: `Food (best)`, `Building Block (most)`;
- or the slot state **Keep Empty** (receives nothing unless the inventory is full) or **Locked** (never touched: its
  stack neither moves nor is used by other rules).

### 5.2 Assignment (deterministic)
Input: the section's stacks after the planner's merge pass (section 7.2 works on the merged multiset), the rules,
`Free Hotbar Slots` (setting: `Keep` default, or `Fill`) and `Inventory` order.
1. Pool P = the stacks of all slots that are not Locked.
2. For pass p = 1, 2, 3 (primary rules, then the first fallbacks, then the second): for each rule class in the order
   **Item, Item Type, Tool, Food, Category (subgroup), Category (group), Building Block**: for each still-unassigned
   slot whose rule p has that class, in slot order h1..h9, m1..m27, assign the best matching stack of P (section 4 for
   Tool / Food / Building Block; for the other classes the largest count, then the ties of section 4) and remove it
   from P. **Distinct kinds**: among slots with an *equal* Category or Building Block rule, a later slot skips kinds an
   earlier one already took. So h4..h8 = "Building Block (most)" gives the five most common blocks, not five stacks of
   dirt. Tool rules need no such rule (two "Pickaxe, best" slots get the best and the second-best pickaxe).
3. Ruled slots left without a match stay empty (the sword slot never gets dirt), and so do Keep Empty slots.
4. Unruled hotbar slots: with **Keep**, a slot keeps its stack if that stack is still in P. If a rule took its stack,
   the slot receives the stack that the rule's slot held before (the swap a player would make), if that stack is still
   in P. Otherwise it stays empty. With **Fill**, unruled hotbar slots join the general fill after the main
   inventory.
5. The rest of P, in sort-key order, fills the free main-inventory cells with the **Inventory** layout (section 6),
   using a mask of the cells that are still free.
6. Overflow (more stacks than free cells): in order, the empty unruled hotbar slots, then the empty ruled slots (m27
   back to h1), then the Keep Empty slots. Everything always fits, because merging never increases the stack count and
   the section has as many slots as it started with.

### 5.3 Built-in presets (the editor's "Presets...")
- **Standard** (the default for a new player; empty layout): no rules. A first press of R only tidies the main
  inventory, and the hotbar stays as it is.
- **Fighter**: h1 Sword best; h2 Bow best; h3 Food best; h4 Pickaxe best; h5 Axe best; h9 Item Torch.
- **Miner**: h1 Pickaxe best (Prefer Fortune); h2 Pickaxe best (Prefer Silk Touch); h3 Shovel best; h4 Sword best;
  h8 Item Torch; h9 Food best; m27 Item Type Bucket (water) as fallback "Item Water Bucket".
- **Builder**: h1 Pickaxe best; h2 Axe best; h3 Shovel best; h4..h8 Building Block (most); h9 Food best.
- **Farmer**: h1 Hoe best; h2 Item Bone Meal (dye 351:15); h3 Item Seeds; h4 Category plants and farming; h9 Food best.

### 5.4 Which layout applies
Layouts belong to the player name (offline accounts: several names can share one PC). Each **scope**, meaning a
single-player world (`world-<folder>`) or a server (`server-<host>_<port>`), with the scope ids of
`mc_core::stats_store::world_scope` / `server_scope`, remembers the layout it uses. A new scope uses the player's last
chosen layout. The editor's second button ("Used Here") changes it for the current scope.

---

## 6. Container layouts

### 6.1 Sortable windows (whitelist)
Chest (27), large chest (54), ender chest (27), minecart chest (27), dispenser and dropper (9 = 3x3), hopper and hopper
minecart (5 = 5x1), donkey or mule chest (15 = 5x3, slots 2..16, never the saddle or armour slots). Furnace, brewing
stand, anvil, beacon, enchanting table, villager trade and crafting table are **never** sorted: their slots have rules
(fuel, ingredients, outputs). The player part of any of these windows can still be sorted.

### 6.2 The four orders
The sorted stack list (section 3.3) is laid out on a grid of W columns x H rows (9xR for chests).

- **Rows**: reading order, left to right and top to bottom; the empty slots are at the end.
- **Columns**: top to bottom, then the next column.
- **Groups** (default): each group occupies a contiguous region. The planner tries these levels in order and uses the
  first that fits in H rows:
  - L0: every group starts on a new row;
  - L1: a group starts on a new row, or continues on the current row after **one empty slot** if the whole group fits
    in what is left of that row;
  - L2: like L1, without the gap;
  - L3: Rows (no breaks).
- **Group Columns**: Groups transposed (each group starts a new column; regions run top to bottom).

Example: a 27-slot chest (9 x 3) holding, in group order, stone S (3 stacks), wood W (5), redstone R (4), tools T (2)
and food F (3). `.` is an empty slot.
```
Rows                Columns             Groups              Group Columns
S S S W W W W W R   S W W R T F . . .   S S S . W W W W W   S W W R R T F . .
R R R T T F F F .   S W W R T F . . .   R R R R . T T . .   S W W R . T F . .
. . . . . . . . .   S W R R F . . . .   F F F . . . . . .   S W . R . . F . .
```
Groups: L0 needs 5 rows (one per group) and does not fit. L1 fits: W follows S after a gap (1 + 5 <= 6 left), R does
not fit in the row's rest and starts row 2, T follows it after a gap, F starts row 3. Group Columns: L0 fits (7
columns <= 9). With more stacks the levels degrade: L2 drops the gaps, L3 is plain Rows.
The unit tests hold these diagrams as fixtures (slice 1). Termination is trivial: four levels, each a single pass over
the groups.

### 6.3 Remembered chest layouts (Ctrl+R in a chest)
Ctrl+R learns the chest as it is now: for each slot, the `(id, meta)` it holds (empty slots learn nothing). A later sort
of that chest first gives each remembered slot a stack of its kind (the largest first), then lays out the rest with the
chest order on the free cells (a masked grid, as in 5.2 step 5). Remembered slots without a matching stack stay empty
unless space is needed. Ctrl+R on a remembered chest forgets it. The HUD overlay line (vanilla's "Now playing"
line) says `Layout remembered` / `Layout forgotten`. This is an explicit action's feedback, not a hint.

The client knows which block it opened: the target of its last use packet (Packet15) when the window open (Packet100)
arrives within 20 ticks. Chests are keyed by `(scope, dimension, x, y, z)`; a large chest by the lower `(x, z)` of
its two halves; the ender chest by `(scope, "ender")` (its contents are per player). Minecart chests and donkeys
cannot be remembered (they move): Ctrl+R does nothing there.

---

## 7. The click planner

### 7.1 Model
A **section** S is an ordered list of window slot ids (the chest's 0..n-1, or the player part: main n..n+26 and hotbar
n+27..n+35; in window 0 these are 9..35 and 36..44). A **state** maps each slot to a stack or nothing, plus the cursor.
The plan is computed and **verified on a clone** of the client's `PlayerInventory` and the open `PlayerMenu`, running
`mc_core::menu::Menu::click` (the code that predicts hand clicks, verified against the original server by the
container audit). The plan is executed only if the simulated end state equals the target, the cursor is empty, and
no slot outside S changed. Otherwise it is a planner bug: log it and do nothing.

Primitives (vanilla click modes of 1.6.4 `InventoryMenu.onClickSlot`):
- **L(s)**, mode 0 button 0. Empty cursor: picks up the whole stack. Cursor on an empty slot: places the whole cursor.
  Cursor on a different kind: **swaps** (all section slots allow `size <= 64`). Cursor on the same kind: **merges**
  `min(cursor, max - slot)` into the slot.
- **X(s, h)**, mode 2 button h (0..8), a hotbar swap. For a slot whose inventory is the player's
  (`slot.inventory == playerInv`), it is a **pure swap** of the two slots, empty or not (any item is allowed in a main
  or hotbar slot). The result item vanilla returns is `null`, so the prediction always matches. **Never on container
  slots**: there a non-empty hotbar stack goes to the first empty player slot (`addItem`) instead.
- **Q(s)**, mode 1, a shift-click. Used only by Quick Stack / Restock (section 10), never by the sort.
- **G(s)**, mode 6, a double-click collect. Optional, merge pass only, under conditions (7.2).
Never used: modes 3 (creative clone), 4 (drop), 5 (drag), the -999 outside slot, the right button.

Precondition: the cursor is empty. If it is not, a **cursor pre-step** puts it down: merge it into a same-kind non-full
stack of S, or place it in the first empty slot of S. If neither is possible, the sort does nothing.

The plan has three phases.

### 7.2 Phase A: merge
For each kind K with two or more non-full stacks in S (Locked slots excluded):
```
receivers := K's non-full stacks, count descending (ties: lower slot); donors := the same stacks, count ascending
while donors has a stack d that is not the last receiver standing:
    L(d)                                    # pick up d (1 click)
    while cursor not empty and some receiver r != d has room:
        L(r)                                # merge into the fullest receiver; r full -> drop it from receivers
    if cursor not empty: L(d)               # put the remainder back where it came from
    remove d from donors and receivers (if it was put back, it stays a receiver)
```
**Termination:** every outer iteration removes one donor, so there are at most n_K iterations. Every inner click either
empties the cursor (which ends the inner loop) or fills a receiver (at most n_K times in total).
**Result:** at most one non-full stack of K is left, because the loop stops only when the non-full set has at most one
member or every other stack is full.
**Clicks:** for D donors and f receivers filled, at most `2D + f + 1`, and since D <= n_K - 1 and f <= n_K, at most
`3 n_K`. The lower bound is the number of slots whose count changes, since an L click changes one slot.

**G variant** (one kind, total <= max, n_K >= 4): `L(d); G(d); L(d)` gathers everything in 3 clicks. It is used only
when the simulation shows that G took nothing from outside S. Vanilla's collect scans the **whole window**: the player
part of a chest window, and the 2x2 crafting grid in window 0. The planner simulates both variants and keeps the
cheaper one.

### 7.3 Target
The layout (sections 5 and 6) maps every slot of S to a target stack (kind and count) or nothing. It is computed from
the merged multiset, so it has exactly the stacks phase A leaves. Locked and non-S slots are not part of the target.

### 7.4 Phase B: permutation (whole stacks, matched by kind)
1. **Fixed slots** F: s with `kind(cur[s]) == kind(target[s])` (both empty counts as fixed). They are never clicked
   in this phase.
2. **Moving slots** R = S \ F. For every s in R with a target, pick a source u in R with `kind(cur[u]) ==
   kind(target[s])`. Per kind, R holds as many sources as targets (the multisets are equal and F takes equal numbers
   from both). If the kind's partial stack is a source and the kind's partial target is in R, match them to each other.
   This choice is free and saves phase C.
3. The moves u -> s form a graph where each node has in-degree <= 1 and out-degree <= 1. Its components are:
   - **paths** `p0 -> p1 -> ... -> pL`: p0 ends empty, pL starts empty;
   - **cycles** `q0 -> q1 -> ... -> q(k-1) -> q0`: no slot is empty at the start or the end.
4. **Execution with the cursor**:
   - path: `L(p0)` picks up, `L(p1) .. L(p(L-1))` each swap, `L(pL)` places; L + 1 clicks, one per slot;
   - cycle: `L(q0)`, `L(q1) .. L(q(k-1))` swap, `L(q0)` places; k + 1 clicks.

   **Each click does what is intended.** When the cursor carries the stack bound for slot x, the stack has kind
   `kind(target[x])` and x holds `cur[x]`. Since x is not fixed, `kind(cur[x]) != kind(target[x])`, so the click swaps
   (or places, if x is empty). It never merges. That is why phase B matches by kind and phase C fixes counts.
5. **Component merging** (fewer cycles): if two components share a moving kind K (each has a target of kind K),
   exchange the sources of those two targets. A transposition joins two cycles of a permutation into one, or absorbs a
   cycle into a path. Each merge **saves one click**: `(k1+1)+(k2+1) -> k1+k2+1`, `(k+1)+(L+1) -> k+L+1`. Two paths are
   never exchanged, since that gives a path and a cycle at the same cost. Algorithm: union-find on kinds. For each kind,
   absorb every cycle containing it into a path containing it if one exists, else into one cycle. Repeat until nothing
   changes. **Termination:** the number of cycles strictly decreases with every merge.

**Cost (cursor windows):** `|R| + c`, where c is the number of cycles left after merging.

**Minimality (proof sketch).** We compare against all plans that use only L clicks, start and end with an empty cursor,
and move whole stacks.
(a) Every slot of R changes kind, and an L click changes exactly one slot, so there are at least |R| clicks.
(b) Take a remaining cycle Q. It has no empty slot at the start or the end, and after merging no other moving component
needs any of Q's kinds. If Q gets only |Q| clicks, each slot of Q is clicked once and goes straight from its start
content to its target content. Consider the first such click in time, on q. It must swap in a stack of kind
`target[q]`. That stack cannot come from a slot of Q, since none has been clicked yet. If it came from outside Q, the
multiset count of that kind inside Q only stays balanced if a stack of the same kind leaves Q for a slot outside Q.
That slot then either needs that kind, which contradicts the merging, or must be clicked a second time, which is an
extra click outside Q.
So each cycle costs one click over its size, and the total is at least `|R| + c`. The planner reaches that total. Plans
that split stacks (right clicks) only add clicks: a split stack needs at least one more click to reunite it.

### 7.5 Window 0 and the player part: hotbar swaps
Inside the player part, `X(s, h)` swaps any slot with hotbar slot h in **one** click. A component (paths count as
cycles, with their empty end as a value) that contains a hotbar slot h, written `h = a0 -> a1 -> ... -> a(k-1) -> a0`,
is done with `X(a1,h), X(a2,h), ..., X(a(k-1),h)`: **k - 1 clicks**. That is the minimum number of transpositions for
a k-cycle, and one click changes at most two slots. Components without a hotbar slot use the cursor: paths L+1 clicks,
cycles k+1. Using an outside hotbar slot as the pivot costs k+1 as well, so there is no gain.

The planner prefers merges that put hotbar slots into cycles: a cycle without a hotbar slot absorbed into a component
that has one goes from `(k1+1) + (k2-1)` to `k1+k2-1`, saving 1. Hotbar sorting nearly always moves hotbar slots, so in
practice the player inventory sorts with about one click per changed slot.

For a vanilla server X matters in three ways. It needs no cursor, so nothing can be dropped if the screen closes. The
server never refuses it: the result item is always null, so the check passes. That is also its weakness: if the
server's slots differ from the client's (an item picked up while the click was on its way), X silently does something
else and no refusal reports it. The executor therefore resynchronises with the server before every re-plan (8.3).

### 7.6 Phase C: partial stack last
After phase B every stack is in its kind's run of target slots, but the partial stack P (count r) of a kind may sit in
a slot whose target is a full stack, while the run's last slot z holds a full stack F. Then
`L(z)` (pick up F), `L(p)` (merge: p becomes full, cursor = r), `L(z)` (place r): 3 clicks per kind, rarely needed
thanks to the matching in 7.4 step 2.

### 7.7 Total bound and plan size
`clicks <= pre-step (1) + Sum_K 3 n_K (A) + |R| + c (B) + 3 k_C (C)`. For a 54-slot chest in the worst case
(all 54 slots moving, no merging), that is about 55 to 60 clicks plus the merges. The executor refuses plans over 1000
clicks; that cannot happen for 63 slots.

---

## 8. The executor and the vanilla-server protocol

### 8.1 Packets (1.6.4 ids)
| Dir | Packet | Use |
|---|---|---|
| C->S | 102 `InventoryMenuClickSlotPacket(window, slot, clickData, action, interactionId, item)` | every planned click; `item` = the client's predicted result; `interactionId` = the window's next id (`OpenContainer.counter`, `window0_counter`) |
| S->C | 106 `InventoryMenuConfirmPacket(window, id, accepted)` | one per click the server **processed** |
| C->S | 106 `(window, id, true)` | the reply to a refusal (already done by the client: `Event::Confirm` handler in `game/remote.rs`) |
| S->C | 103 `InventoryMenuSlotContentPacket(window, slot, item)`; `(-1, -1)` = the cursor | foreign changes; the resync after a refusal |
| S->C | 104 `InventoryMenuContentPacket(window, items)` | the full resync after a refusal |
| C->S | 107 `CreativeMenuSlotPacket(slot, item)` | window 0 in **creative** mode only (8.6) |
| C<->S | 250 `MCRS\|Sort` | Rust server only (section 9) |

### 8.2 What the vanilla server does (reference `ServerPlayNetworkHandler.handleInventoryMenuClickSlot` / `handleInventoryMenuConfirm`, `ServerPlayerEntity.onSlotChanged` / `onMenuChanged`, `RemoteConnection.tick`)
1. The click counts only if `packet.menuId == player.menu.networkId` **and** `menu.isSynced(player)`. Otherwise it
   is **ignored silently, with no 106**.
2. The server runs `onClickSlot` **even when it then refuses**. If `ItemStack.matches(packet.item, result)`, it sends
   106 accepted and runs `updateListeners()` with `useItemCooldown = true`, so **the clicking player gets no 103
   echoes** for its own click. Otherwise it remembers `transactions[menuId] = id`, sends 106 refused, sets the
   player **unsynced**, and sends **104 (all slots) + 103(-1,-1) (cursor)**.
3. While unsynced, every later click is dropped (rule 1) until the client answers with 106 `(menuId, sameId)`.
4. A 103 for the open window that the player receives during a sort is therefore **always foreign**: another player at
   the same chest, a hopper, or a minecart hopper.
5. The connection processes up to 1001 packets per tick (`RemoteConnection.tick`). The server disconnects with
   `disconnect.overflow` if its outgoing queue passes 2 MiB. A sort produces about 2 small packets per click, so even
   1000 clicks are far below that.
6. Clicks call `updateLastActionTime`, the same as hand clicks, which resets the idle kick timer.

### 8.3 Executor state machine (client tick, before `net_out` is flushed in `game/remote.rs`)
```
Idle --trigger--> Planning --plan ok--> Running --queue empty & in_flight empty--> Idle
                                          |  refusal (106 false)          -> Resync
                                          |  foreign 103/104 on S or cursor -> Draining
                                          |  window closed / changed / death / disconnect -> Idle (nothing to undo)
Draining: send nothing new; when in_flight is empty, send the resync click -> Resync
Resync:   send nothing; every click after the refused one is known dropped; wait for the 104 of the window and the
          cursor 103 (the server sends them right after the refusal) -> Planning (re-plan), at most 2 re-plans
give up (re-plans used up, or no 106 for 100 ticks): cursor rescue (8.5) -> Idle
```
Running, every tick: send up to `per_tick` clicks while `in_flight < window`. **Before each click**, compare the live
client state of the clicked slot(s) and the cursor with the plan's recorded pre-state for that step. If they differ,
switch to Draining. A click is sent through `SandboxPlayer::click_open_menu` / `click_player_menu`. These apply it
locally with the ported menu and push the `NetOut::Click` with the window's counter, so the prediction, the id and the
local state are the vanilla client's. On 106 accepted, pop in-flight entries up to that id (the server answers in
order).

**Resync click.** A foreign change can cross in-flight clicks: the server applied them to its own state, but the client
applied them to its local state before the 103 arrived. X clicks are never refused (7.5), so the local state may be
wrong without any refusal. Before re-planning after a foreign change, the executor makes the server send its truth: a
click on slot -1 (mode 0, button 0) with a non-null predicted item, the same trick as the client's existing
`SandboxPlayer::script_resync`. Vanilla returns `null` for `id < 0` without touching anything, the prediction
mismatches, and the server answers 106 refused + 104 + cursor 103. The client's existing reply re-syncs the server. It
costs one round trip and has no effect in the world.

**Speeds** (`Sort Speed`):
| Value | per tick | max in flight | about |
|---|---|---|---|
| Fast (default) | 16 | 32 | 54-slot chest in 1 to 4 ticks; limited by RTT x 32 |
| Normal | 4 | 8 | 80 clicks/s |
| Slow | 1 every 2 ticks | 1 (stop-and-wait) | 10 clicks/s, for anti-cheat plugins on old Bukkit servers |
A refusal on a server scope that was **not** caused by a foreign change switches that scope to Slow for the rest of
the session. This is the "auto" fallback: plugin servers that cancel fast clicks then get a slow, working sort.

### 8.4 Closing the screen during a sort
The container screen's close (Escape or the inventory key) asks the executor first. If the cursor holds a stack
(mid-chain), it sends the rest of the current chain at once (at most one component, ignoring the rate) until the cursor
is empty, drops the remaining plan, and then lets the close go out. `L` chains end on an empty or emptied slot, so this
always completes. A window closed by the server (101) ends the sort: the server already dropped its cursor, as in
vanilla.

### 8.5 Cursor rescue
On give-up with the window still open and a non-empty live cursor, the stack is placed (1 click) into the slot the
current chain emptied if that slot is still empty, else into the first empty slot of S, else merged into a same-kind
stack with room, else it stays (the player sees it on the cursor, as after any vanilla click).

### 8.6 Creative mode
In creative, window 0 is driven by the creative screen through 107 packets: no transactions, and the server sets
slots directly (`handleCreativeMenuSlot`: slot 1..44). The executor sends one 107 per changed slot of the target, with
the exact stacks (the same items, only moved). Container windows in creative use the normal click path.

---

## 9. The Rust server: same packets, plus an optional one-step path

**Same packets.** `mc-server` ports `handleInventoryMenuClickSlot` / confirm / listeners bug-for-bug (the container
audit compares it with the original), so the click path behaves identically there. The live test (14.4) runs both
servers.

**`MCRS|Sort` (optional, Rust server only).** The client lists `MCRS|Sort` in its `REGISTER` (next to `MCRS|Skin`,
`MCRS|Ench`). A server with `sort-assist` on answers `Hello`. A vanilla server ignores both, and so does a Rust server
with the setting off, so no byte reaches a vanilla client.

| Msg (byte 0) | Dir | Fields |
|---|---|---|
| 0 Hello | S->C | `version u8 = 1`, `flags u8` (bit 0: the player section may be sorted) |
| 1 Apply | C->S | `txn u16`, `window i8`, `n u8`, `slots [u8; n]` (window slot ids of S), `before u64` (FNV-1a 64 of the section: per slot id, size, meta, NBT bytes as the packet writes them; empty = a 0 byte), then n x (`src u8` index into `slots`, 255 = empty; `count u8`) |
| 2 Done | S->C | `txn u16` |
| 3 Refused | S->C | `txn u16`, `reason u8` (1 stale, 2 not allowed, 3 not conserved, 4 busy, 5 unsynced or cursor) |

Server validation, all or nothing:
1. the window is the player's open menu and is synced, and the cursor is empty;
2. every slot is in an allowed region: container slots of a whitelisted menu (6.1), or the player's main and hotbar
   slots;
3. `before` matches the server's state;
4. for every kind, the sum of counts is equal before and after, and every count is in 1..=maxStackSize;
5. at most one Apply per player per 2 ticks.

It then sets the slots (copies of the source stacks with the new counts) and runs `menu.updateListeners()`. The player
and other viewers get the normal 103s, and the server replies Done. On Refused, the client plans clicks (the vanilla
path) instead. The client applies nothing itself: the 103s arrive before Done.

Server setting: `sort-assist` (dedicated `server.properties`, Server Manager row on the Server page; the integrated
server enables it). Default **on**: it acts only on a Rust client's request and gives exactly the layout the clicks
would give (decision 16.3).

---

## 10. Triggers and modifiers

Key: `Sort Key` (registry KeyBinding, default **R** = LWJGL 19). It is checked **after** vanilla's own keys in the
container screen (Escape / inventory key closes, 1..9 hotbar swap, pick-item, drop), so a binding conflict always
leaves vanilla's function working. Controls cannot take a 17th row on a 240 px screen (16 rows already end at 240, see
`options_screens.rs`), so the binding is a row of the Inventory Sorting page.

| Where | R | Shift+R | Ctrl+R |
|---|---|---|---|
| Container screen, mouse over the container part or outside slots | sort the container (its order, or its remembered layout) | **Quick Stack**: shift-click (Q) every main-inventory stack (not hotbar, not Locked) whose kind is already in the container, then sort the container | remember / forget this chest's layout (6.3) |
| Container screen, mouse over the player part | sort the player section with the layout | **Restock**: for each ruled hotbar slot that is empty or not full, take matching stacks from the container (L clicks: pick up, place or merge, put the rest back) | (nothing) |
| Survival inventory screen | sort the player section | (nothing) | open the layout editor |
| Creative inventory, Inventory tab | sort the player section (107 path) | (nothing) | open the layout editor |
| In the world, no screen open | sort the player section (window 0) | (nothing) | (nothing) |

- **Deposit Key** (EXT-SORT-9; registry KeyBinding `key.sortdeposit`, the eighteenth in Controls, default **V** = LWJGL 47, a free key). Like
  the sort key it acts only while Inventory Sorting is on, after vanilla's keys, and only with a container open that is sortable (6.1; never
  with the player's own window). The player's slots marked **Kept** in the layout editor (`Layout::kept()`, hotbar included) and the **Locked** ones never move.
  `mc_core::inv_sort::deposit` computes the target state; the click planner turns it into clicks over one section (the container's slots
  plus the player's slots that give or take), so the executor, its re-plans and the cursor rescue are the sort's.
  - **Key alone (smart):** a stack not in a kept slot goes in when the container already holds the *exact item* (same id, and the same
    metadata unless the item is damageable) or an item of the same *group* of the groups table (the 23 groups, not the subgroups). Order: first
    the partial stacks of the container are topped up (no cell needed); then new stacks take free cells, the exact items before the group
    matches, each by the sort key. A new stack goes to the cell its kind has in the container's current preset layout (`inv_sort_chest`) if
    that cell is free, else the first free cell. The stacks already in the container keep their cells.
  - **Ctrl + key (all):** every stack not in a kept slot is deposited the same way (top up, then new cells in sort-key order), and the container is
    laid out afresh with its preset (`layout`).
  - A full container: what does not fit stays in the inventory (nothing moves when nothing fits). The cursor stack counts as one more
    non-kept stack; what is not deposited goes back to an inventory slot of its kind or an empty slot that is not kept (else no deposit).
- **Middle-Click Sort** (off). When on, the pick-item mouse button (vanilla middle) with an empty cursor sorts the
  section under the mouse. In survival this replaces the action-3 click vanilla sends, which a survival server ignores.
  In creative it does so only on an empty slot or outside slots, so cloning keeps working. With a stack on the cursor,
  the vanilla middle drag is unchanged.
- **Sort Buttons** (off). A 10x10 vanilla button at the right end of the container title row and of the "Inventory"
  title row (survival inventory: right of the main grid's top edge). The glyph draws the section's order: three
  horizontal bars (Rows), three vertical bars (Columns), a 2x2 block (Groups), two vertical blocks (Group Columns), a
  dot (remembered). Left click = R; Shift-click = Shift+R; right click = Ctrl+R; the wheel cycles that section's order
  (stored per section kind: chest or inventory). Tooltip only with Option Hints ("Sort (R)").
- A sort never starts while the executor runs. The player's own clicks on the window during Running are held until the
  sort ends or is dropped (normally a few ticks). Escape always works (8.4).

---

## 11. Settings (registry rows)

New page `PageId::InventorySorting` ("Inventory Sorting", parent Quality of Life, nav "Inventory Sorting..."). Quality
of Life goes from 9 to 10 buttons, within the 12-button limit. New controls in `mc-settings`: `Control::KeyBinding`
(the file stores the LWJGL code, mouse buttons as -100 + n like `options.txt`; drawn like Controls' buttons:
`Sort Key: R`, `> R <` while waiting; any key binds, as in vanilla Controls) and `Control::Editor(&'static str)` (a
button that opens a named custom screen; `FogCurve` stays as it is). The launcher shows KeyBinding as a key-capture
field and Editor as a greyed "Edit in game" button.

| Key | Label | Control | Default | Hint (Option Hints only) |
|---|---|---|---|---|
| `inv_sort_key` | Sort Key | KeyBinding | 19 (R) | Sorts the inventory or container under the mouse. |
| `inv_sort_chest` | Chests | Choice rows/columns/groups/group_columns = Rows/Columns/Groups/Group Columns | groups | How a sorted container is laid out. |
| `inv_sort_inventory` | Inventory | same choice | groups | How the main inventory is laid out after the slot rules. |
| `inv_sort_hotbar` | Free Hotbar | Choice keep/fill = Keep/Fill | keep | Hotbar slots without a rule keep their items, or are filled. |
| `inv_sort_worn` | Save Worn Tools | Toggle | on | Nearly broken tools go last when a slot picks the best tool. |
| `inv_sort_speed` | Sort Speed | Choice fast/normal/slow = Fast/Normal/Slow | fast | Slow sorts work on servers that limit clicks. |
| `inv_sort_buttons` | Sort Buttons | Toggle | off | Small sort buttons on container screens. |
| `inv_sort_middle` | Middle-Click Sort | Toggle | off | The middle mouse button sorts, like the sort key. |
| `inv_sort_editor` | Edit Layouts... | Editor("inv_sort") | | Set what each inventory slot should hold. |

All rows apply Live. The longest label (`Middle-Click Sort: OFF`, `Inventory: Group Columns`) must fit the 148 px limit
(the slice runs the existing label-width test). Defaults resets these rows, not the layouts. Server side:
`sort-assist` (Server page, Toggle, default on, hint "Lets Rust clients sort in one step.").

---

## 12. Editor screens (GUI scale 2 = 427 x 240 GUI px; 1 char ~ 5 px, 1 line ~ 10 px)

### 12.1 Layout editor (`inv_sort_screen.rs`, `InvSortScreen`)
```
+-------------------------------------------------------------------------------------+
|                                  Inventory Sorting                                  |  y 8   title
|          [        Layout: Miner        ]   [      Used Here: Miner       ]          |  y 22  2 x 150 px, vanilla grid
|                                                                                     |
|   .-------------------------------------.     Hotbar 2                              |  y 48  panel x 214..410
|   | [ ][ ][ ][ ][ ][ ][ ][ ][ ]         |     1  Pickaxe, best            [x]       |  rule rows 20 px, [x] 20 px btn
|   | [ ][ ][ ][ ][ ][ ][ ][ ][ ]   main  |     2  Shovel, best             [x]       |
|   | [ ][ ][ ][ ][ ][ ][ ][ ][#]         |     3  (empty: add a fallback)            |
|   |                                     |    [  Tool... ][ Item... ][Category...]   |  3 x 64 px
|   | [S][P][v][X][ ][ ][ ][t][F]  hotbar |    [ Pick: Best   ][ Prefer: Fortune  ]   |  2 x 96 px (tool rule only)
|   '-------------------------------------'    [ Keep Empty: OFF][  Locked: OFF    ]   |
|      inventory picture: the lower part of                                           |
|      gui/container/generic_54.png, 176 x 96                                         |
|                                                                                     |
|        [     Presets...     ]     [    Reset Layout    ]     [       Done      ]    |  y 214 3 x 120 px
+-------------------------------------------------------------------------------------+
```
- The picture is vanilla's inventory art (slot pitch 18, hotbar 4 px below the main rows). The selected slot gets
  vanilla's white hover overlay (`0x80FFFFFF`) plus a 1 px yellow frame. Slot visuals:
  - Item / Item Type / Tool / Special rule: the rule's icon item drawn as a **ghost** (normal item render, then a
    `0xA08B8B8B` overlay, like an empty slot's tint). Tool rules show the diamond tool of the type; Food shows bread;
    Building Block shows cobblestone; Category shows the group or subgroup icon (first row of the table).
  - a 1 px corner mark for the rule class: white = Item, light blue = Item Type, green = Category, gold = Tool or
    Special;
  - fallbacks: a tiny `2` / `3` in the stack-count position when the slot has more than one rule;
  - Keep Empty: a dark slot (`0x60000000`); Locked: a dark slot with a grey 1 px frame and the slot's current item
    shown normally (what is locked).
- Click a slot to select it. Shift-click a slot to copy the selected slot's rules into it. Right-click a slot to clear
  it. Q clears the selected rule.
- The **Layout** button cycles the player's layouts. The "..." entry opens 12.4 (New / Rename / Delete). **Used Here**
  sets the current scope's layout and is greyed outside a world ("Not in a world").
- **Reset Layout** asks `Reset Miner to an empty layout?` (vanilla `ConfirmScreen`, Yes / Cancel).
- Done saves (13) and returns to the screen that opened the editor.

### 12.2 Item picker (`Item...`)
It reuses the creative screen's search tab: the same 9x5 item grid, the text field, the scroll bar and the item list in
creative order, with the creative tab texture `gui/container/creative_inventory/tab_item_search.png`.
```
+-------------------------------------------------------------------------------------+
|                               Choose an Item                                        |
|              .-------------------------------------------.                          |
|              | [ search text............ ]               |                          |
|              | [] [] [] [] [] [] [] [] []              ||                          |
|              | [] [] [] [] [] [] [] [] []              ||  scroll bar                |
|              | [] [] [] [] [] [] [] [] []              ||                          |
|              | [] [] [] [] [] [] [] [] []              ||                          |
|              | [] [] [] [] [] [] [] [] []              ||                          |
|              '-------------------------------------------'                          |
|        [ Match: This Variant ]                              [ Cancel ]              |
+-------------------------------------------------------------------------------------+
```
`Match: This Variant / Any Variant` decides between an Item rule and an Item Type rule. Clicking an item picks it and
returns.

### 12.3 Category picker (`Category...`) and tool picker (`Tool...`)
A vanilla scrolling list (the world-select list style, 36 px rows). Each row has the group's icon and name. The
subgroups are indented under their group, block categories first. The tool picker is the same list with the 9 tool
types plus Food (best) and Building Block (most).
```
|   [cobble] building: stone                                                          |
|            [stone] stone            [brick] stone bricks        [sand] sandstone    |
|   [plank]  wood                                                                     |
|            [oak] oak    [spruce] spruce    [birch] birch    [jungle] jungle         |
|   ...                                                                               |
|                         [   Select   ]        [  Cancel  ]                          |
```

### 12.4 Layouts and presets
`Presets...` lists Standard, Fighter, Miner, Builder, Farmer (5.3). Choosing one asks
`Replace Miner with the Builder preset?` (Yes / Cancel). The layout list (from the "..." entry of the Layout button)
offers `New`, `Rename` (a vanilla text field, 20 chars), `Copy` and `Delete` (confirm). A player always has at least
one layout.

### 12.5 Settings page (the registry draws it)
```
                            Inventory Sorting
     [      Sort Key: R       ]   [     Chests: Groups      ]
     [   Inventory: Groups    ]   [    Free Hotbar: Keep     ]
     [  Save Worn Tools: ON   ]   [    Sort Speed: Fast      ]
     [  Sort Buttons: OFF     ]   [  Middle-Click Sort: OFF  ]
     [    Edit Layouts...     ]
              [   Defaults   ]  [     Done     ]
```

---

## 13. Persistence

`<game dir>/rust-sorting.txt` (format 1). It is written atomically (temporary file, then rename) when the editor's Done
is pressed, a scope's layout changes, or a chest is remembered. It is read at start and when its mtime changes (once a
second, like `rust-extensions.txt`). Unknown lines are kept. A line that does not parse is kept as a comment and
reported once on the HUD overlay line (`Sorting file: line 12 skipped`).
```
# Rust inventory sorting (format 1). Written by the game: change it in game (Options > Extensions > Quality of Life > Inventory Sorting).
player Steve
  current "Miner"
  layout "Miner"
    h1 = tool pickaxe best prefer=fortune
    h2 = tool pickaxe best prefer=silk_touch
    h3 = tool shovel best ; tool axe best
    h8 = item 50:0
    h9 = food best
    m27 = keep_empty
    m1 = locked
  layout "Builder"
    h4 = block most ; category "building: stone"
  use world-New_World = "Miner"
  use server-play.example.net_25565 = "Builder"
  chest world-New_World 0 120 64 -30 54 = 0:4:0 1:4:0 9:17:2 ...      (slot:id:meta, remembered layout)
  chest world-New_World ender = 0:264:0 ...
```
Rule words: `item <id>:<meta>`, `type <id>`, `category "<group>"` or `category "<group>/<subgroup>"`,
`tool <sword|pickaxe|axe|shovel|hoe|bow|fishing_rod|shears|flint_and_steel|carrot_on_a_stick> <best|most_worn>
[prefer=<enchantment|no_silk_touch>]`, `food best`, `block most`, plus the states `keep_empty`, `locked`. Fallbacks are
separated by ` ; `. Group names are the table's names, so a later rename of a group in `groups.csv` needs an alias
list in the generator (the slice adds an empty `ALIASES` table).

---

## 14. Tests

### 14.1 Layout and ranking (unit, `mc-core`, slice 1 and 5)
- The generated table matches `groups.csv` (a generator round trip; `check_sort_groups.py` stays the data check).
- Sort-key order over all 525 rows equals the CSV order (group order, order_in_group); unknown metas sort after their
  id; the best-tool keys order a hand-made set (worn diamond after a fresh stone pick with Save Worn Tools; gold pick
  after stone for "best"; Fortune with Prefer Fortune).
- Fixture diagrams of section 6.2 for every order and for 27 / 54 / 9 (3x3) / 5 (5x1) / 15 (5x3) grids; Group levels
  L0..L3 each reached; masked grids for remembered layouts and the player inventory.
- Assignment (5.2): table-driven cases for fallbacks, distinct kinds, Keep and Fill, Keep Empty overflow, Locked.

### 14.2 Planner (unit + property, `mc-core`, slice 2)
- **Property test**, 20 000 seeded cases (the repository's JavaRandom with a fixed seed, not proptest): random sections
  (window 0; chest 27 / 54 with the player part present; hopper; dispenser), random kinds including unstackables
  (tools with damage), NBT stacks (named, enchanted), partial and full stacks, empties, Locked slots, and a non-empty
  cursor at the start. For each case: plan, then **simulate with `mc_core::menu::Menu::click` on clones**. Assert:
  the final state equals the target; the cursor is empty; no slot outside S changed; the multiset per kind is
  conserved; `clicks <= bound(7.7)`.
- **Exactness**: on permutation-only cases (no merging), cursor windows use exactly `|R| + c` clicks and window 0 uses
  exactly `Sum(k-1 | hotbar) + Sum(L+1 | paths without) + Sum(k+1 | cycles without)`.
- **Optimality check by brute force**: for every instance with at most 6 slots and 3 kinds (enumerated), a BFS over L /
  X click sequences finds the shortest plan. Assert that the planner's plan has that length on permutation-only
  instances, and is within the 7.2 bound otherwise.
- The G variant is used only when the simulation shows nothing taken from outside S (a case with the same kind in the
  player part must not use G).

### 14.3 Executor against a simulated vanilla server (unit, `client`, slice 3)
`FakeVanillaServer`: an `mc_core::menu` server-side state, plus `isSynced`, the transactions map, the
`useItemCooldown` echo suppression, `onMenuChanged` (104 + cursor 103), drop-when-unsynced, the menuId check, and a
transport with a latency of N ticks in each direction. Scenarios:
- a clean sort at each speed and at latencies 0 / 3 / 10 ticks; the end states are equal on both sides;
- a foreign change (a "hopper" removes one item from a slot of S at tick t; also from a slot already sorted) leads to
  Draining, the resync click, a re-plan from the 104 state and a correct end state, with no item lost;
- an item pickup into window 0 that crosses in-flight X clicks (the fake server applies the pickup between them): the
  client's state is wrong until the resync and right after it, and the final layout matches on both sides;
- a forced refusal (the fake server's slot differs) leads to Resync, the dropped clicks are not counted, a re-plan, and
  the server synced at the end;
- a window closed by the server mid-sort leads to Idle; Escape mid-chain leaves the cursor empty before the close
  packet (the close is the last packet);
- no 106 for 100 ticks leads to give-up and cursor rescue;
- two re-plans used up leads to give-up; the Slow fallback is set for the scope after a non-foreign refusal;
- creative window 0 sends only 107s, one per changed slot.

### 14.4 Live: Rust server and the original 1.6.4 server (slice 4)
`tools/scripts/check_sorting.py [--server rust|original] [--latency MS] [--only ...]`, built on `check_containers.py`'s
helpers (`check_multiplayer_net`: the scripted Rust client, gives, the second session that prints the server's window
state). The original server runs from the oracle tools on 127.0.0.1 with offline accounts. A new client script step
`sort:<container|player>[:shift|ctrl]` presses the trigger. The client prints its plan target and a line per executor
state change. Scenarios: chest, large chest, ender chest, minecart chest, dispenser, hopper, player inventory (in world,
inventory screen, creative tab), a layout with tool rules (gives damaged and enchanted tools: `give` with meta, and
enchantment through `/enchant` on the original server), Quick Stack, Restock, a remembered chest, and a **hopper under
the chest** draining during the sort. Checks: no `refused` line except in the hopper scenario (where a refusal must be
followed by a re-plan); the second session's dump equals the target; the per-kind multiset equals the given items; the
server's cursor is empty. `--latency 150` uses `latency_proxy.py`. `--compare` diffs the Rust and original transcripts.
Run on the VM (`remote.py`), never on the user's PC.

### 14.5 Parity guards
- With the extension unused (default settings), `screens.py` container and inventory scenes stay 0.000 % against the
  original, and `check_containers.py` transcripts are unchanged.
- Rust-only scenes (`rustonly=1`): `xui_sort_buttons` (chest with buttons), `xui_sort_editor`, `xui_sort_items`,
  `xui_sort_categories`, `xui_ext_sorting` (the settings page).

### 14.6 Rust server path (slice 8)
`mc-server` unit tests for every Refused reason (stale hash, a foreign slot, an armour slot, a non-whitelisted menu,
a duplicated stack, an overcount, unsynced, cursor non-empty, busy). An integration test: the client with the
integrated server does the same sort by Apply and by clicks, and the end states are equal. A vanilla-like test client
(the existing `vanilla` test flag) is never sent `Hello`.

Mutation testing of slices 2, 3 and 8 follows the usual `/mutate` run on the Oracle VM.

---

## 15. Slices (Sonnet unless noted; each brief is self-contained together with the sections it names)

Order: 1 -> 2 -> 3 -> 4. Slice 5 can start after 1, in parallel with 2 and 3. 6 after 5; 7 after 3 and 5; 8 after 3.
Every slice: work in a worktree (`python -I tools/scripts/worktree.py link`, `git merge --ff-only main`); finish with
`python -I tools/scripts/preland.py` (`PRELAND OK` line in the report); one decision file
`docs/decisions/pending/ext-sort-<n>.md`; never touch vanilla code paths except where named.

### EXT-SORT-1 (M): kinds, groups table, sort key, container layouts
- **Goal**: the pure layout core in `crates/mc-core/src/inv_sort/` (`mod.rs`, `kind.rs`, `groups_table.rs`
  generated, `layout.rs`).
- **Do**: `tools/scripts/gen_sort_groups.py` (stdlib; reads `docs/extensions/inventory-sorting/groups.csv` and
  `groups.md`; writes `groups_table.rs` with a `GENERATED ... do not edit` header like `tool_table.rs`; an `ALIASES`
  table, empty). `Kind` = `(id, meta, Option<tag bytes>)` with vanilla's equality (3.1); `max_stack(kind)` from
  `item_table::ITEMS`, capped at 64. `sort_key(stack, slot)` per 3.3, with `quality_rank` returning 0 for now (slice 5
  fills it). `layout(stacks, grid: Grid { w, h, mask }, order: Order) -> Vec<Option<ItemStack>>` for Rows / Columns /
  Groups (L0..L3) / Group Columns (6.2) and masked grids. `merged_multiset(stacks)` (the merge result as counts per
  kind: full stacks plus one remainder).
- **Tests**: 14.1 (table round trip, CSV order, unknown metas, the fixture diagrams of 6.2 for every grid size, every
  Group level reached, masks).
- **Not here**: clicks, client code, ranking.
- **Done**: tests green; `gen_sort_groups.py --check` (regenerate and compare) wired into `check_sort_groups.py` or
  its own `test_*.py`.

### EXT-SORT-2 (M): the click planner with proofs-as-tests
- **Goal**: `crates/mc-core/src/inv_sort/plan.rs`: `plan(inv: &PlayerInventory, menu: &PlayerMenu, section:
  &[usize], target: &[Option<ItemStack>], opts) -> Result<Plan, PlanError>`, with `Plan { steps: Vec<Step> }` and
  `Step { slot, click_data, action, pre: (slot contents, cursor) }`.
- **Do**: the cursor pre-step; phase A (7.2) with the optional G variant chosen by simulation; phase B (7.4) with
  kind matching, the partial-to-partial preference and union-find component merging; window-0 / player-part hotbar
  swaps (7.5; X only on slots whose inventory is the player's; the slot-to-inventory mapping from `menu.rs`
  `slot_of`); phase C (7.6). Final verification by simulation with `Menu { inv, menu, creative: false, events,
  world: None }.click(..)` on clones (7.1); an error if it fails. Record each step's pre-state for the executor.
- **Tests**: 14.2 in full (20 000-case property test, exact costs, the BFS optimality check for at most 6 slots, the G
  restriction). Keep the property test under 20 s in release.
- **Done**: tests green; the decision file records the measured average clicks per changed slot for chest 27 / 54 and
  window 0.

### EXT-SORT-3 (M): executor, sort key, settings page (vanilla-server path)
- **Goal**: sorting works in game on any server through clicks.
- **Do**:
  - `crates/client/src/inv_sort/` (`executor.rs`, `trigger.rs`): the state machine of 8.3 with the speeds and the
    scope's Slow fallback, 8.4 (screen close), 8.5 (rescue), 8.6 (creative 107s through `SandboxPlayer::creative_send`).
    Hook `Event::Confirm`, `Event::Slot`, `Event::Items`, `Event::CloseWindow`, `OpenWindow` in `game/remote.rs`
    (the executor observes; the existing refusal reply stays), and drive the executor in the client tick before the
    `net_out` flush (`game/remote.rs`, where `outs` is taken). Clicks go only through `click_open_menu` /
    `click_player_menu`.
  - Targets for now: containers with their order (slice 1), the player section with an empty layout (main inventory
    by order, hotbar Keep). The sort key in `ContainerScreen::key_pressed` (`container_screens/mod.rs`, after the
    vanilla checks), `InventoryScreen`, the creative Inventory tab, and in the world (no screen). Hover decides the
    section.
  - `mc-settings`: `Control::KeyBinding`, `Control::Editor`, `PageId::InventorySorting`, the rows of section 11
    (Editor's screen comes in slice 6: until then the button is hidden with a `shown` flag). Wire them like
    `fps_overlay` (grep it: registry, `settings_model.rs`, `settings_screens.rs`, launcher `legacy.rs` / sample
    files, the client testdata). The launcher shows KeyBinding as a key field and Editor as greyed.
  - `FakeVanillaServer` + the tests of 14.3.
- **Pitfalls**: vanilla ignores clicks to a non-open window **without a 106**, so time out. After a refusal, every
  click already sent is dropped. 103s during a sort are always foreign. X (mode 2) clicks are never refused, so a
  foreign change must be followed by the resync click (8.3) before re-planning. Hold the player's own clicks during
  Running.
- **Done**: 14.3 green; settings tests (`settings_model_tests`, `settings_screens_tests`, label widths) green; parity
  scenes unchanged (`screens.py` container scenes, 14.5); a manual run note against `mc_serve`.

### EXT-SORT-4 (S): live checks against both servers
- **Goal**: `tools/scripts/check_sorting.py` per 14.4 plus the client script step `sort:<container|player>[:shift|
  ctrl]` (in the client's `--do` script parser, next to `click:`).
- **Do**: the scenarios and checks of 14.4 (chest kinds, player in three places, hopper concurrency, latency 150 ms
  through `latency_proxy.py`); `--server original` uses the oracle tools' original server on 127.0.0.1; `--compare`.
  Run on the VM. Quick Stack, Restock and remembered-chest scenarios are added in slice 7, tool rules in slice 5 (leave
  hooks).
- **Done**: both servers pass; the transcripts' compare is clean except for the documented hopper timing.

### EXT-SORT-5 (M): player layouts, best-item ranking, persistence
- **Goal**: per-slot rules and "best" for the player section; the data file.
- **Do**: `crates/mc-core/src/inv_sort/rules.rs` (the rule model of 5.1, the assignment of 5.2, the presets of
  5.3), `rank.rs` (section 4: the tool table, tier values copied from the reference `Item.java` Tier / `ToolItem` /
  `SwordItem` / `ItemFood`, enchantment reading from the `ench` tag, worn, prefer, Most Worn, avoided food,
  Building Block by total count); fill `quality_rank` in the sort key. `crates/client/src/inv_sort/store.rs`: the
  file of section 13 (atomic write, mtime reload, unknown lines kept, bad lines reported once), scopes from
  `mc_core::stats_store::world_scope` / `server_scope`, the current player name. Use the active layout for player
  sorts; add `Free Hotbar` and `Save Worn Tools` behaviour.
- **Tests**: 14.1 ranking and assignment tables; store round trip; a live scenario hook in `check_sorting.py` with
  damaged and enchanted tools.
- **Done**: tests green; R in game applies a layout written by a test file.

### EXT-SORT-6 (M): the layout editor screens
- **Goal**: 12.1 to 12.4, reachable from the settings page (`Edit Layouts...`) and Ctrl+R in the inventory screens.
- **Do**: `crates/client/src/inv_sort_screen.rs` (editor), the item picker reusing `creative.rs`'s search tab list and
  drawing (factor out what is needed without changing the creative screen's pixels: its scenes must stay 0.000 %), the
  category / tool list (vanilla scrolling list), the presets and layout-list screens, `ConfirmScreen` for
  Reset / Replace / Delete. Ghost icons and class marks as specified; Option Hints tooltips only. Show the Editor row.
- **Tests**: layout at widths 320 / 427 / 341 (like `settings_screens_tests`); a click-through test (select a slot,
  add a tool rule, a fallback, Keep Empty, save, reload); Rust-only scenes `xui_sort_editor`, `xui_sort_items`,
  `xui_sort_categories`, `xui_ext_sorting`.
- **Done**: tests and scenes; screenshots attached in the report for the user.

### EXT-SORT-7 (S-M): modifiers, buttons, middle-click, remembered chests
- **Goal**: section 10's Shift / Ctrl actions, `Sort Buttons`, `Middle-Click Sort`, 6.3.
- **Do**: Quick Stack (Q clicks, then the sort, all through the executor), Restock (L clicks from the container to
  the ruled hotbar slots), remembered chests (the use-target tracking for the block position, the `chest` lines of the
  store, the masked layout), buttons (10x10, glyphs, wheel cycles, left / shift / right click), middle-click per
  section 10. The buttons appear only with the option on, so the default container pixels are unchanged.
- **Tests**: unit tests for the Quick Stack / Restock plans on the planner's simulator; live scenarios in
  `check_sorting.py` (both servers); scene `xui_sort_buttons`; the parity scenes unchanged with the options off.

### EXT-SORT-8 (S-M): `MCRS|Sort` on the Rust server
- **Goal**: section 9: one-step sorting on the Rust server, with the click path as the fallback.
- **Do**: `crates/mc-net/src/sort_channel.rs` (message codec like `ench_channel.rs`), `crates/mc-server/src/sort_net.rs`
  (validation 1 to 5, apply, `updateListeners`, the rate limit), the `REGISTER` list entry in the client (next to
  `MCRS|Ench` in `net_client/mod.rs`), the executor's Apply path (Planning -> Apply -> wait for Done / Refused ->
  Idle, or fall back to clicks), and the `sort-assist` server setting (registry `Side::Dedicated`, Server Manager
  row; the integrated server turns it on).
- **Tests**: 14.6. A vanilla-like client (the `vanilla` test flag) gets nothing.

---

## 16. Decisions (the user accepted every recommendation, 2026-11-11)

1. **Sort key R.** The default key is R (Inventory Tweaks' key; no 1.6.4 binding). It acts only while the master toggle `inv_sort`
   (off by default, user 2026-10-25) is on, after vanilla's own keys.
2. **Middle-click sort: off by default**, available as the option `inv_sort_middle` (it is vanilla's pick-item click).
3. **`sort-assist` (server): ON by default** on Rust servers. It acts only on a Rust client's request on `MCRS|Sort`, gives the layout the
   clicks would give, and a vanilla client or server never sees a byte of it. Dedicated: `sort-assist` in `server.properties` (Server page of
   the Server Manager, restart); the integrated server always runs it. (The 2026-10-25 note that sorting is client side only is superseded:
   EXT-SORT-8 is built, the click path stays the fallback.)
4. **Group regions:** one region per `group` (the 23 groups of the table), no shared regions for food / brewing or the building groups.
5. **Save Worn Tools:** 5 % of durability and at least 2 uses, fixed (no slider).

---

## 17. Status of the slices

Slices 1 to 7 and 9 are landed (see QUEUE). Slice 8 (`MCRS|Sort`, section 9) is built: `mc_core::inv_sort::assist` (entries, hash, the
conservation check), `mc_net::sort_channel` (codec), `mc-server/src/sort_net.rs`, the client's Apply path in `inv_sort/executor.rs`
(state Applying; Refused or 40 silent ticks fall back to clicks; "not allowed" / "not conserved" switch the path off for the connection) and
the registry row `sort-assist`. The Apply names the section's slots, a hash of what the client saw and per slot the source stack and count;
`mc_net` COMPAT went to 28. The client lists the channel only while Inventory Sorting is on at login.
