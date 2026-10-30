# craft_shift_into_grid (QoL, default on, live)

Shift-click of an inventory or hotbar stack at a crafting table moves it into the 3x3 grid first.

Decisions taken by the builder (the spec left them open):
- Order: matching grid stacks (up to max stack), then the first empty grid slot (whole remaining stack), as `moveItemStackTo(grid, 1, 10)`.
- Only what does not fit goes the vanilla way (inventory <-> hotbar). A full grid = vanilla exactly.
- Grid and result shift-clicks stay vanilla. The 2x2 player-inventory grid stays vanilla (not trivial to do without a menu change).
- Wire: window click mode 1 with button 2 (`mc_core::menu::CRAFT_SHIFT_BUTTON`). A vanilla button is 0 or 1, so a vanilla server
  never sees it: the client sends it only when its server announced the switch (`MCRS|Ext` flag bit 1, `FLAG_CRAFT_SHIFT_GRID`).
- The server has no switch of its own: every Rust server announces the bit and honours the button (the server runs the same
  `Menu::click`, so the result is server-authoritative; the client predicts with the same code). Vanilla servers and clients stay vanilla.
- Client side reads the setting `craft_shift_into_grid` live (container.rs `craft_grid_wanted`).
- COMPAT bumped 2 -> 3: the MCRS|Ext announcement now always carries bit 1 and a crafting table accepts button 2.
