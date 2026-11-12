# bp_hopper_bowl (DROPS-PUSHED-OUT), 2026-11-11

Setting: `bp_hopper_bowl` (Backports > Building, default ON, server key `bp-hopper-bowl`, so the single-player switch is the same row).
Server-only: no flag bit, no packet, no COMPAT bump.

Decisions
- No new collision boxes. 1.6.4's `hopper_collisions` already is the bowl (floor 0..0.625, 1/8 rim walls up to 1.0); the modern floor is 0.6875,
  a 1/16 difference. What made it a "full cube" is only the bounds `addCollisions` leaves behind (`collision_shape` -> `is_full_cube`). So the
  client's player/mob collision is untouched and client and server cannot disagree; nothing is sent to clients.
- With the switch on (server world only): `is_full_cube(hopper)` is false, so (1) the item's own cell being a hopper no longer counts as "inside a
  solid block" and (2) a hopper next to the item counts as an open side. Items and XP orbs share `push_away_from`, so both are fixed.
- Extra, beyond modern: an item whose centre lies over the hopper's cavity (0.125..0.875 in x and z of a hopper cell) may only be pushed UP.
  A 1.6.4 drop is centred at the mob's feet, i.e. half its box inside the bowl floor, which modern avoids by spawning above the feet; without
  this rule such a drop could still be shoved through a rim wall towards an open chest or air side.
- Hopper pull: with the switch on a hopper also takes the first item meeting its bowl box (x+0.125..0.875, y+0.625..1.0, z+0.125..0.875) when
  nothing is in the block above (vanilla only looks at y+1..y+2, so an item resting in the bowl was only taken after a bounce). Not for hopper minecarts.
- Random draws unchanged (one nextFloat per push). Off = old code path; multiplayer (client mirror) worlds always vanilla.
- Cauldron / brewing stand / end portal frame have the same "full cube by leftover bounds" quirk; not touched.
