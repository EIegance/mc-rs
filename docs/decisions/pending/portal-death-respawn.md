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

## Fix (extension, default on): `portal_death_screen` ("Respawn In Portals", QoL, Gameplay / Travel, Live)
The portal step does not close the screen while the player is dead (`portal_death::portal_closes_screen`). Off = vanilla. Client only,
no packet change, no COMPAT bump.

## Decisions
- Kept the dead player's dimension change by the portal (vanilla; respawn works from there), rather than blocking it for dead players.
- `instant_travel` on/off: the death screen is cleared by the world change's `again` handling in both modes and re-opens from health 0;
  not changed. Only unit-tested at the helper level (a window run was not made).
