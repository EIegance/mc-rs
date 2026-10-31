# Boats and fishing, playtest 2026-10-31: choices made

Branch worktree-agent-a34790698148d467a. Nothing was run in a game window (no local build); the look is unseen.

## Boats (`bp_boats`)
- **Seat**: 1.6.4's formula was already exact in `World::vehicle_rider_position` (boat place + 0.4 along `(cos yaw, sin yaw)`, height `-0.3 + (eye height - 0.5)`).
  What "far forward" was: the re-seat after the boat's move (c98c1197) drew the rider a full 0.4 ahead of the hull's centre at every speed. 1.6.4 draws the rider
  one tick behind the boat (seated before the boat moves), so it stands `0.4 - v` ahead: 0.4 at rest, about the centre at the modern top speed (0.4). I removed
  the re-seat, so it is 1.6.4's look at rest and at speed, first and third person. Open: the older complaint that made the re-seat (body out of the hull's back
  in third person) may come back; if so the fix is a smaller constant lag, not the full re-seat.
- **Float height**: measured 1.6.4's resting depth in still water (mean over 100 ticks): the box bottom at the surface (0.003 under). Modern's balance was 0.39
  under. `bp_ext::boats::REST_DEPTH = 0.03`: `float()` reads the surface that much higher than modern's formula so the balance lands there. Movement is unchanged.
- **Sound**: 1.6.4 boats play only the water-entry splash (`Entity.handleWaterMovement`) and the fizz of `Entity.move` in lava; nothing while sailing and no step
  sounds. The modern tick keeps both (server `boat_base_tick` runs first); a test checks the splash against a 1.6.4 boat and silence while sailing. No sound added.

## Fishing (`bp_fishing`)
- **Bobber**: drawn lifted by `FLOAT_LIFT` 0.15 while it floats (the 0.5 sprite was centred on the surface, half of it under the water). Render only; the hook's place is unchanged.
- **Bite**: new `ModernHook.bite_age` (ticks of a bite, counted on both sides); `render_lift` dips the sprite 0.5 in 2 ticks (fully under), then a small shiver. The line ends at the sprite.
- **Wake**: the fish starts `0.15` blocks per tick of `timeUntilHooked` out (modern 0.1: 2 to 8 blocks, often too short; now 3 to 12), a wake drop every 0.4 blocks
  from the fish to the bobber each tick (no extra Random draws), the drops are 1.8x larger and live twice as long (client `kinds::wake`).
  Open: the client still culls particles beyond 16 blocks; a viewer far from the bobber sees less.
