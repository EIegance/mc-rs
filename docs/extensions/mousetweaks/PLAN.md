# MOUSETWEAKS: mouse gestures in container screens (QUEUE row MOUSETWEAKS)

User roadmap 2026-11-03 ("MouseTweaks"): inventory mouse tweaks after the MouseTweaks mod (ideas only, no code). Status: plan only.
Open decisions in section 7 (recommendation first). Status 2026-11-11: MT-1 + MT-2 built (T1, T2, T3) with the recommended answers; T4 not built; see `docs/decisions/pending/mousetweaks.md`.

## 1. What vanilla 1.6.4 already has (ported, `crates/client/src/container.rs`)

| Gesture | Vanilla 1.6.4 | Port |
|---|---|---|
| Right-drag with an item on the cursor | one item into each slot passed, applied on release (mode 5, drag mode 1) | `container_mouse_clicked` / `_dragged` / `_released`, `mc_core::menu::Menu::click` action 5 |
| Left-drag with an item on the cursor | the stack split evenly over the slots passed (mode 5, drag mode 0) | same |
| Double-click | collect every stack of the kind into the cursor (mode 6) | `container_mouse_released` |
| Shift + double-click | shift-click every stack of the kind in that inventory | same |

So "right-click drag to place one item per slot" **already exists**. The tweaks below fill the gestures vanilla ignores; none changes what a
vanilla gesture does, which is why they can default on (decision 1).

## 2. The tweaks

| # | Gesture (vanilla does nothing) | Effect | Clicks sent (vanilla packet 102 semantics) |
|---|---|---|---|
| T1 Drag to collect | Left press on a stack with an **empty** cursor (vanilla picks it up), keep the button down and move over slots | each slot of the **same kind** (id, damage, tag) whose stack fits wholly into the cursor is pulled into it | per slot: left click (the cursor merges into the slot), left click (the whole slot back onto the cursor) |
| T2 Shift-drag | Shift + left press with an empty cursor (vanilla shift-clicks that slot), keep the button down and move | every slot passed is shift-clicked too: many stacks moved in one sweep | per slot: one shift-click (mode 1) |
| T3 Wheel | The wheel over a slot, empty cursor | down: one item of the slot moves to the other part of the window; up: one item of the slot's kind comes from the other part into this slot | push: 1 shift-click if the slot holds 1, else left (pick up), right on the target (put 1), left (put the rest back); pull: left on the source, right on the slot, left on the source (or 2 clicks if the source holds 1) |
| T4 Instant right-drag (optional, decision 3) | Right-drag with an item | one item into each slot as it is entered (not at release), slots already holding the kind included | per slot: one right click (mode 0, button 1), replacing vanilla's mode-5 sequence |

Rules for all: nothing while the inventory sort runs (`player.sort.busy()`, as the vanilla paths already check); no tweak touches a
**result slot** (crafting output, furnace output, trade result, anvil output, `menu_can_remove_for_pickup_all` false): only an explicit
click crafts (decision 4); not in the creative screen (its clicks are not packet 102s; decision 5); the cursor must be empty where the
table says so; a slot is handled once per drag.

## 3. Client or server: client only, vanilla clicks (decision 2)

Every tweak is a short sequence of ordinary window clicks sent through the screen's existing `click_slot` -> `SandboxPlayer::click_open_menu`
/ `click_player_menu` (`crates/client/src/player.rs`): each click runs the ported `Menu::click` locally (the prediction), takes the
window's next transaction id and queues packet 102 with its predicted result, exactly as a human click. The server side is unchanged:
`crates/mc-server/src/menu_net.rs` `handle_menu_click` (vanilla `handleInventoryMenuClickSlot`: run the click, 106 accepted, or 106
refused + the whole window 104 + the cursor 103 when the prediction differs). The inventory sort (EXT-SORT, `inv_sort/executor.rs`) already
proves click sequences against our server and the vanilla protocol.

Why no own packet: a server-side "move k items" op would need its own rules for every menu kind (furnace fuel slots, brewing, armour,
beacon payment, anvil, trades, the enchanting slot) and its own dupe review; the click path reuses the verified, mutation-tested
`Menu::click`. Because the server is untouched there is **no server row and no single-player switch** (the SP-switch rule applies to
server-side extensions); the settings are client rows only. If a later need appears (one packet per wheel notch for very laggy links), an
`MCRS|Mtw` channel can be added then, versioned, with a COMPAT bump.

### The planner: simulate first, then send (`crates/client/src/mouse_tweaks.rs`, new)

A pure module that never touches the network:
- `plan_collect(menu_view, cursor, slot) -> Option<Vec<Click>>`, `plan_shift(…)`, `plan_push(…)`, `plan_pull(…)`, `plan_rmb(…)`.
  `menu_view` is a clone of the local `PlayerInventory` + `PlayerMenu` (both `Clone`; `mc_core::inv_sort::plan` already simulates
  clicks the same way, `crates/mc-core/src/inv_sort/plan.rs:276`).
- Each plan is **run on the clone with `Menu::click`** before anything is sent, and kept only if the end state is the intended one: the
  item totals conserved (no loss, no dupe), the cursor as intended (T1: grown by the slot's count; T3: empty), the moved count exact.
  Anything else (a menu rule refused it, a full target) -> no clicks. The simulation's menu events are discarded.
- **Push target (T3 down)**: on the clone, put a 1-item copy of the slot's stack in the slot and shift-click it; the slot whose count rose is
  the target. That is exactly where vanilla's `quickMoveItem` would send it, for every menu kind, with no table of ranges to keep in sync.
- **Pull source (T3 up)**: the other part's slots holding the kind; the last one in slot order (the chest's last slot, the hotbar's right
  end first), skipping result slots. "Parts": container slots vs player slots (`Kind::slot_inventory` / `same_inventory`); in the player's
  own inventory (window 0) the main grid (9..=35) vs the hotbar (36..=44); armour and crafting-grid slots take part in neither.
- `slots_on_segment(from, to, slot_rects) -> Vec<usize>`: the slots crossed between two mouse positions, in order, walked in steps of 4
  scaled pixels. A fast flick delivers few motion events (`main.rs` dispatches `Input::Move` -> `mouse_dragged` once per event), so without
  this the drag would skip slots.

### Screen wiring (`crates/client/src/container.rs`, the shared `Container` trait)

- `ContainerState` gets `mt: mouse_tweaks::DragState { kind: None | Collect | Shift | Rmb, visited: Vec<usize>, last: (i32, i32),
  wheel_acc: i32 }`.
- `container_mouse_clicked`: after the vanilla press, if button 0 and the press was a pickup (cursor was empty, not shift) -> `Collect`;
  shift + button 0 with an empty cursor -> `Shift`; T4 on and button 1 with an item -> `Rmb` and vanilla's `is_dragging_item` is not set
  (vanilla's right-drag is replaced only when T4 is on). The pressed slot is the first `visited`.
- `container_mouse_dragged`: when `mt.kind` is set, walk `slots_on_segment(last, now)`, plan + send per new slot, update `last`. Vanilla's
  drag code runs unchanged otherwise (the two never run together: vanilla's drag needs an item on the cursor at the press).
- `container_mouse_released`: clears `mt` (the vanilla release already does nothing after a pickup press: `cancel_next_mouse_release`).
- Wheel: in `render_container` (where `render_sort_buttons` already takes `ctx.wheel` over a sort button), when the mouse is over a slot
  and no sort button is hovered: take `ctx.wheel`, accumulate in `wheel_acc` (120 per notch; touchpad pixel deltas add up the same way),
  one push/pull per whole notch, at most 8 per frame. The stonecutter's list and the Easel keep the wheel when the mouse is over them (they
  take it earlier in `ContainerScreen::render`, `container_screens/mod.rs:518` / `e.drive`).
- Screens read `ctx.ui_mouse_down` / their own events, **never `ctx.mouse_down`** (GUI-CLICK-LEAK); add `mouse_tweaks.rs` to the source
  list of `click_gate.rs`'s `screens_read_the_button_itself_and_not_the_games_held_state` test.
- `ContainerScreen` (all block menus incl. horse, beacon, anvil, trade, stonecutter, easel, lathe) and `InventoryScreen` get it through the
  trait; `CreativeScreen` returns early (decision 5).

## 4. Settings (`crates/mc-settings/src/registry.rs`, page QualityOfLife, at Interface > "Mouse Tweaks", all Live, client only)

| key | label | kind | default (decision 1) |
|---|---|---|---|
| `mouse_tweaks` | Mouse Tweaks | toggle (the master; off = every frame vanilla's) | on |
| `mt_collect` | Drag to Collect | toggle | on |
| `mt_shift_drag` | Shift-Drag to Move | toggle | on |
| `mt_wheel` | Wheel Moves Items | choice: Off / Down Moves Out / Up Moves Out | Down Moves Out |
| `mt_rmb_instant` | Instant Right-Drag | toggle | off |

Hints (`.hint(...)`) shown only with `option_hints`, so the page reads like vanilla by default.

## 5. Slices and tests

| Slice | Content | Size |
|---|---|---|
| MT-1 | `mouse_tweaks.rs` planner (simulate-then-send, parts, segment walk), `DragState`, T1 + T2 in `container.rs`, the rows | S-M |
| MT-2 | T3 wheel (accumulator, push target by simulation, pull source, direction choice, conflicts with sort buttons / stonecutter / easel) | S |
| MT-3 | T4 instant right-drag, only if decision 3 says so | S |

Tests (feature lane: the feature's own tests, `preland.py --quick`):
- **Planner** (unit, on real `mc_core` menus: player window 0, chest 27/54, furnace, brewing stand, crafting table, horse, villager):
  each plan's simulated end state; conservation of every item over random fills (property test, fixed seeds); result slots never touched;
  a stack that does not fit wholly is not collected; push lands where a shift-click of one item lands (furnace fuel vs input, armour,
  hotbar vs main); pull takes the last source; a full target gives no clicks.
- **Screen** (`container.rs` tests with a scripted `Ctx`): a press-and-drag over three same-kind slots sends 6 clicks and leaves the
  cursor with the sum; shift-drag over a row shift-clicks each once (revisits ignored); a fast jump between two far slots visits the slots
  between; nothing while `sort.busy()`; the master off leaves the vanilla drag paths byte-identical (the clicks queued equal the vanilla
  ones); the wheel over a sort button still changes the sort order; `click_gate` source test includes `mouse_tweaks.rs`.
- **Protocol** (`crates/client/src/inv_sort/fake_server.rs` rig with 2-5 ticks of latency): bursts of T1/T2/T3 clicks get only 106
  accepted, no 104 resync; a hopper changing the chest mid-burst gives vanilla's refuse + resync and the client ends equal to the server.
- **Server** (`crates/mc-server/tests/mouse_tweaks_net.rs`, the `bp_stonecutter_net.rs` raw-packet rig): the exact click sequences of T1,
  T2 and both T3 directions on a chest window are accepted and leave the server's window as planned.

## 6. Not in scope
The MouseTweaks options for other mods' screens, wheel scrolling in the creative item tabs (vanilla scrolls the list there), touchscreen
mode, and any change to vanilla's own drag, double-click or shift-click.

## 7. Open user decisions (recommendation first)

1. **Defaults**: (a) all of T1-T3 on, T4 off (recommended: they act only on gestures vanilla ignores); (b) everything off until turned on,
   like Inventory Sorting.
2. **How**: (a) client only, vanilla clicks, no server change (recommended); (b) an own packet for the moves (atomic, fewer packets, new
   server rules per menu).
3. **Right-drag**: (a) keep vanilla's (already one item per slot, applied on release) (recommended); (b) offer T4, MouseTweaks' instant
   variant, as an option (default off).
4. **Result slots**: (a) never touched by a drag or the wheel (recommended: no accidental crafting); (b) shift-drag over the crafting
   output crafts, like a shift-click.
5. **Creative**: (a) off in the creative screen (recommended for MT-1/MT-2); (b) also in its Inventory tab later (its clicks travel as
   creative slot packets, a separate slice).
6. **Wheel direction**: (a) down moves the item out to the other part (recommended, MouseTweaks' default); (b) up moves out.
