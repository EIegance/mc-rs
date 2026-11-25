# ragdoll-audit-2 (should-fix S1-S8 of the 2026-11-24 audit)

- S1: `World::ragdoll_limp` (server fills it each tick, empty = vanilla): a limp player takes no in-wall damage (the standing box at the body's lowest point is not its body).
- S2: `phys::stand_spot` returns `Option`; no spot -> the get-up uses `Ragdoll::safe` (the collapse point, refreshed every 10 ticks while supported and a standing player fits). The handler setback is untouched (vanilla).
- S3: `Net::ragdoll_saved`: `save_player` (quit, autosave, stop) writes a limp player at `safe`, fall distance 0, no motion. The entity is not moved.
- S4/S5: the player's velocity is zeroed after the player's own tick and after each body tick (unless a hit marked it); a hit kicks only when its velocity is over 0.1 b/tick (a tick of gravity is 0.08), so fire / lava / fall damage no longer kicks.
- S6: `kick` / `bump` reset the horizontal-speed baseline (a push is no slam); no impact while a part is in a liquid.
- S7: Collapse is refused while the player owes a teleport confirmation (`!teleported`). Tests that collapse after a login or a get-up confirm first.
- S8: `World::ragdoll_walkers_in_box` (section lists) replaces the scan of all entities; spectators no longer push a body (area queries skip them, as elsewhere).
- Skipped: none contradicts the user's decisions.
- Open: the fail-without-fix proof (sabotage run) was not finished (PC restart).
