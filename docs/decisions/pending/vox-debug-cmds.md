# vox-debug-cmds: `/village` debug commands and the tooltip depth fix (playtest 0.7.17 items 24, 25)

Decisions (the brief left them open; each is the option closest to the spec):

1. **Permission level 2** (like `/time`); the command exists only while the villager overhaul is on (`Net::villager_overhaul`, set by
   `Server::set_villager_overhaul`); otherwise unknown to the popup and it answers that the overhaul is off. No setting of its own (a debug tool).
2. **Village choice**: the nearest village record to the player (console: to the origin); a trailing `#<id>` or village name picks another
   (`/village list` shows ids). No stateful "selected village".
3. **`siege start [auto|zombies|sapper|witch]`** reshapes only the make-up of the horde the director would send today (`debug.rs::apply_variant`, the
   points stay); the plan, entry and spawn logic are the threat code's own. `threat <wolves|siege>` covers the only two kinds the threat code has.
4. **"Start now"** sets the world clock to the threat's strike tick (siege 14000, wolves 6000) when the time of day is outside its window, and says so;
   without that the strike would wait for its hour or end at once. Refused for an unloaded village or one with a threat running.
5. **`stop`** removes the threat's mobs (no drops, no loss) and ends it as an aftermath; `reset-threats` also restarts the director's clock from today
   (`last_end_day = today`) and clears alarm / false rings; the damage ledger stays for `rebuild`.
6. **`time <days>`** moves only village clocks (director clock and record age, children's age up to the last tick of childhood, mourning and feast marks),
   not the world's time and not the repair ledger (its 16-day expiry would silently drop pending repairs). Use `/time add` for the sky.
7. **`rebuild`** runs the masons' own `vox_threat_repair_do` bottom-up (4 passes) and crumbles the siege works; cells with an entity in them stay pending.
8. Ledger / station tooltips: `draw_tooltip` now draws at depth 300 with the depth test off (vanilla's hovering text), after `Icons::flush`
   (icons are at depth 100). The setup screen has no icons or tooltips; the trade screen was fixed in vox-ui-114.
9. No `COMPAT` bump: no packet, block or item changes.
