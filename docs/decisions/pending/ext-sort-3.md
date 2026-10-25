## D-pending: EXT-SORT-3 - the sorting executor, the sort key and the settings rows (client)

**What.** `crates/client/src/inv_sort/`: `executor.rs` (`Sorter`, the state machine of design 8.3), `trigger.rs` (sections, targets,
hover, creative shortcut), `fake_server.rs` + `tests.rs` (the simulated vanilla server and 21 executor tests), `live_tests.rs` (two
tests against the Rust integrated server). `SandboxPlayer` owns the `Sorter` (`sort`) and forwards what the connection reports
(`slot_content`, `net_items`, `net_confirm`, `net_window_closed`, `replaced_by_window`); `game/remote.rs` calls `sort_tick()` right
before the `net_out` flush. Clicks go only through `click_open_menu` / `click_player_menu`.

**User decisions applied.** Client side only (no `MCRS|Sort`). The whole extension is OFF by default: `inv_sort` ("Inventory Sorting",
Quality of Life) must be on; while off the key does nothing, the Controls row is not listed (the screen is the sixteen rows it was), the
executor is never ticked (`sort_tick` returns at once), nothing is read from the store on the tick path. R is the key (`key.sort`, the
seventeenth binding, rebindable in Controls; vanilla's pick, drop, number keys and F3 + key win over it). Middle-click: not built.

**Choices.**
- Rows: `inv_sort` (QoL, off), and on a new page Quality of Life > Sorting (`PageId::InventorySorting`): `inv_sort_chest`
  (Rows / Columns / Groups / Group Columns, default **Groups**, the design's default) and `inv_sort_speed` (Fast / Normal / Slow, default
  Fast), (no `needs`: the registry requires a needed toggle on the same page; they act only while the master is on). Read through the store (like `option_hints`), no typed `ExtOptions` view.
- Controls with the seventeenth key: pitch 21 instead of 24 (nine rows of two from `height / 6 - 12` end at 237 px of 240); only while on.
- Only with a container or the inventory screen open (brief); the creative screen only on its Inventory tab. Hover: over the container's
  slots the container (if sortable), over the player's slots the player part, outside the slots the container or else the player part.
- Player part until EXT-SORT-5: the 27 main slots, hotbar left alone, laid out like a 9 x 3 chest with the chest order.
  **Hook:** `trigger::player_target` (and `player_section`); `Request.section` already takes any section (rows of nine, hotbar in
  it gives hotbar swaps).
- The player's own clicks and click keys are ignored while a sort runs or is asked for (design: "held"); Escape / the inventory key
  still work and first finish the current chain (`SandboxPlayer::sort_before_close`, called in `container_key_pressed`).
- A foreign 103 / 104 with clicks in flight drains and sends the resync click (`script_resync`); with nothing in flight the client
  already has the server's state and re-plans at once. A refusal is its own resync (104 + cursor 103 follow). Re-plans: 2, then give
  up with the cursor rescue (8.5). 100 ticks without an answer: give up. A refusal with no foreign change switches the connection
  to Slow; a refused mode 6 turns the collect off for the connection (`PlanOpts.use_collect`).
- Creative window 0: no clicks; the target is set locally and one 107 per changed slot goes out (`creative_tracked` kept in step).

**Evidence.** `inv_sort::tests` (simulated server: every speed x latency 0/3/10 x chest 27/54 x 4 orders identical on both sides with
no refusal; foreign changes at 28 tick/case combinations; X-click crossing a pickup; refusal -> Slow; plans used up; server close;
Escape mid-chain; no-answer give-up with rescue; creative 107s; speed bounds), `inv_sort::live_tests` (integrated server: a chest
sorted at three orders/speeds and the player's window 0, server contents == layout).

**Open.** Not built here (other slices): modifiers (Shift/Ctrl+R), buttons, middle click, remembered chests, the layout editor,
Deposit (EXT-SORT-9). The live check against the original server is EXT-SORT-4.
