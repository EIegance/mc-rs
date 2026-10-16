## D-pending: P9 torch burn-out sound and smoke; P8 eye of ender trail

**What.**
- P9: `RedstoneTorchBlock.tick` on a burn-out (eighth toggle in 60 ticks) calls `world.playSound(x+0.5F, y+0.5F, z+0.5F,
  "random.fizz", 0.5F, 2.6F + (r - r) * 0.8F)`. The server sent nothing: `redstone.rs` drew the two floats and did not emit
  the sound. Now it emits `EntityEvent::Sound` (the SoundEvent packet to the players in range, volume 0.5 is inside 16).
- P9 smoke: `world.addParticle("smoke", ...)` on a server world reaches `ServerWorldEventListener.addParticle`, which is
  empty. So vanilla sends NO smoke for a burn-out (no particle packet, no world event). The port already drew the five
  triples of `nextDouble` from the tick's Random (`world.random`) and keeps that; nothing is sent. Not a client
  `randomDisplayTick`: that one (`reddust` for a lit torch) already exists in the client.
- P8: `EnderEyeEntity.tick` with `isMultiplayer` (`client_ticks.rs`, `ender_eye_client_tick`) was already ported: one
  `portal` particle a tick at `(x - vx*0.25 + r*0.6 - 0.3, y - vy*0.25 - 0.5, z - vz*0.25 + r*0.6 - 0.3)` with the eye's
  velocity, or four `bubble`s in water. A new client unit test (`an_eye_of_ender_trails_a_portal_particle_behind_it`)
  proves it for a moving eye. The playtest "no trail" was NOT reproduced in the unit path; see open questions.

**Why.** Vanilla is the oracle; the golden for P9 is `worldtorchburn` (80 ticks, a torch toggled 8 times by flags-3 block
sets, `ScenarioTorchburn`), captured on GCP, deterministic. The sound packet is compared per tick by `compare`.

**Alternatives.** Sending a smoke packet for the burn-out: no, vanilla sends none (the golden has none). Drawing the
client trail from the server's position packets instead of the client tick: rejected, the port already ticks the eye
on the client like vanilla.

**Evidence.**
- `oracle_torchburn`: `torchburn: N block sets in 80 ticks identical` (GCP, release).
- `an_eye_of_ender_trails_a_portal_particle_behind_it` passes (GCP, release).
- The vanilla portal branch is one `addParticle`, not four (the brief said four; the four are the water bubbles).

**Open questions.**
- P8 playtest: the eye's trail is present in the unit path. Candidates not checked: the integrated server's packet order
  for the eye's first velocity (the server only sends a velocity packet once it changes by more than 0.02, as vanilla),
  and the particle camera distance (`settings.camera` is the player's position, not the eye's).
- A burn-out reached by a torch whose support changes to an opaque non-redstone block is not oracle-covered.
