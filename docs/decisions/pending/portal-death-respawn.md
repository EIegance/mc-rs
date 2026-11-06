# Respawn after dying in a portal (bug 2026-11-05, 0.6.32)

User: "if you die while in a nether portal you can't respawn".

## Finding: vanilla 1.6.4 has the same bug (client side)
`InputClientPlayerEntity.mobTick` (portal step): while `inPortal` it calls `minecraft.openScreen(null)` every tick.
`Minecraft.openScreen(null)` with `player.getHealth() <= 0` opens a NEW `DeathScreen`. The screen's buttons come on after 20
ticks of its own counter, so in a portal the death screen is closed and re-made every tick and Respawn never becomes active.
Our client ported this exactly (`walk.portal_close_screen` -> `close_screen` -> `ResumeGame`, then the `is_dead` check opens a fresh
`DeathScreen`).

## Server: not the cause (vanilla behaviour kept)
`crates/mc-server/src/portal_death_tests.rs` (6 scenarios, 9 asserts): die in a nether portal (overworld side, Nether side) and at the
first touch of an end portal, respawn at once (5 ticks) or after the portal's 80 tick timer (the dead player then changes dimension as
vanilla's `baseTick` does and is placed in limbo there), request 205/1: the player is alive in the overworld, the client was sent the
respawn packet, and after a world change the server sends health 0 again (the client's death screen returns). All pass with
`fix_traveller_position` off (it only concerns the watchers' spawn packet; not on this path). No server change.

## Fix (extension, default on): `portal_death_screen` ("Respawn In Portals", QoL > HUD page, Live)
A dead body's portal step is skipped (`portal_death::portal_step_applies`; `in_portal` cleared before the walk tick): no screen is
closed (the death screen stays, buttons on after 20 ticks), the trigger sound does not repeat and `portalTime` falls 0.05 a tick, so the
purple overlay fades. Draw order was already vanilla's (`render_hud`, then the open screen over it), so the overlay is under the screen.
Off = vanilla. Client only, no packet change, no COMPAT bump. Page: the QoL page is full (12), so the row sits on HUD with bed_chat_history.

## Decisions
- Kept the dead player's dimension change by the portal (vanilla; respawn works from there), rather than blocking it for dead players.
- `instant_travel` on/off: not changed; the unit tests cover the step, not a window run.
