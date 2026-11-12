# MouseTweaks: decisions taken while the user was away (2026-11-11)

Plan: `docs/extensions/mousetweaks/PLAN.md`. Every open decision of its section 7 took the plan's recommendation.

1. **Defaults**: `mouse_tweaks`, `mt_collect`, `mt_shift_drag` on; `mt_wheel` = Down Moves Out. They act only on gestures vanilla ignores, so off = vanilla is the master switch.
2. **How**: client only, ordinary window clicks (packet 102), planned and verified on a cloned menu with `Menu::click` before anything is sent. No server row, no single-player switch, no COMPAT bump (no new packet, item or format).
3. **Right-drag**: vanilla's kept (3a). T4 "Instant Right-Drag" was not built and has no row; it can be a small slice later if wanted.
4. **Result slots**: never touched (crafting, furnace, trade, anvil, stonecutter, lathe, easel outputs): no plan starts on, targets or clicks one, and a drag cannot start on one.
5. **Creative screen**: off (`mt_allowed` false there; its clicks are not packet 102s).
6. **Wheel direction**: down moves out (6a); the row's choice (Off / Down Moves Out / Up Moves Out) flips it.

Choices the plan did not settle:
- **Settings page**: the four rows are on the Sorting page (`InventorySorting`) with the in-game category "Mouse Tweaks" under Interface, because the Quality of Life page is full (12 controls and navs). They do not depend on Inventory Sorting being on.
- **Window 0**: the two parts are the main grid and the hotbar; armour and the 2x2 grid take part in neither. A push whose shift-click would go to the armour slot (an armour piece in the main grid) gives no clicks.
- **Stonecutter**: its screen takes every wheel event for its list before the slots see them, so the wheel tweak does not act there.
- **Shift-drag** needs Shift still held at each motion event; releasing it pauses the drag (pressing again does not resume).
- A pull takes from the last slot of the other part that holds the kind; a push goes where a shift-click of one item goes (found by simulation), and only if that is in the other part.
- Not built from the plan's test list: the `fake_server` latency rig and the raw-packet server test. The screen tests instead replay every queued packet 102 on a copy of the window as the server does and assert each predicted result and the final window equal (same `Menu::click` the server runs).
