# RAGDOLL V2 (branch ragdoll-v2): decisions taken while building (user decisions: docs/extensions/ragdoll/PLAN.md section 9)

- **Rapier pinned `rapier3d = "=0.36.1"`** (Apache-2.0; user-approved 2026-11-23), `enhanced-determinism`, in `mc-server` only. 0.36 uses
  glam (`glamx`) math, not nalgebra. Cargo.lock grows by ~330 lines (parry3d, glamx, simba, ...).
- Units in the solver: blocks and seconds, gravity 32 blocks/s^2 (vanilla 0.08 / tick^2), linear damping 0.4 (~vanilla 0.98 drag), 3 steps of
  1/60 s per tick, CCD on (a falling part moves > its thickness per step).
- The player entity while limp: x / z of the torso, y of the body's lowest point. The owner's move packets are not looked at (the player still
  ticks: fire, lava, hunger); the get-up teleports the player (packet 13) to the first free spot from there up (2 blocks at most).
- Fall damage: `World::player_check_fall(torso dy, supported)` (vanilla's own accounting, so water, boots, jump boost work); impact damage:
  `(horizontal speed lost per tick - 0.35 threshold) -> lost * 10 - 3` (the modern elytra formula), as FALL damage (1.6.4 has no flyIntoWall).
- Get-up rule constants: torso < 0.15 blocks/tick and < 0.25 rad/tick and a part within 0.08 above a block's top (or every part asleep).
- Hits / knock-back: the server player's velocity (what knock-back sets) is taken as a kick of the whole body each tick, then zeroed. Walking
  players / mobs within 1.2 blocks of the torso push the nearest part by 0.6 x their step.
- A mob corpse holds its entity at the 20th death tick (after the experience); the release sets the death tick back to 19 with the
  player-hit timer 0 (no second experience), so the next tick removes it with the puffs (server and client alike).
- Mobs other than zombie / pigman / skeleton are one box (no quadruped rig yet: "keep it small"); skeletons and zombies use the player's
  K = 0.9375 pose scale although their renderers draw at 1.0 (the limbs sit ~6 % closer: invisible at play distance).
- No cap on simultaneous ragdolls (user); sleeping bodies cost a block-box comparison and nothing else (no step skipped yet: Rapier skips
  sleeping islands itself).
- The cape stays hidden while limp (RD-1's rule); following the body is left for a later slice.
- `MCRS|Ragdoll` VERSION 2 replaces RD-2's never-shipped v1; `MCRS|Ext` flag bit 16 = `ragdoll-physics`; COMPAT 50 (main is at 49 after integ-b31). Both settings sit on a new page Mobs > Ragdolls (World Rules and Mobs were at 12 controls).
- Without the flag (older server, switch off) the key is RD-1's local collapse, unchanged.
- Pre-land review 2026-11-23 fixes: a held corpse is saved with DeathTime 19 (a reload ends it the vanilla way); the get-up climbs at most 2
  blocks and never past a block that starts above the feet (else a half-block step aside, else the feet); a non-finite solver value ends the
  body where it was last good; "supported" counts the torso and the legs only; liquid forces no longer wake a body (floating bodies sleep); a
  dead body / corpse below y -200 stops; a teleport (command, correction) ends a living body; the switch is shown in World Rules.
- Open (review, not done): a settled body still rescans its blocks every tick and checks every entity of the dimension for bumps (cheap for a
  few bodies); the server does not refuse dig / use / attack packets from a limp player (the client blocks them); the rate-limit map is only
  cleared with a body.
