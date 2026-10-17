## D-pending: Q13 squid jitter - a data packet rebuilt the squid and forgot the previous tick's pose

**What.** Squids out of the water (and squids touching blocks) jittered and "spun wildly" in a server game. `SquidRenderer.getBob` /
`applyRotation` draw `lastTentacleRotation`, `lastBodyPitch`, `lastBodyRoll` towards the current values by the partial tick. The port did
not keep the `last*` values on the entity: the renderer remembered them itself (a thread-local table keyed by network id, filled at the
first frame of each tick). `Entities::merge` answers **every** data packet with `rebuild` (the entity is made again from a scene line and
the animation state copied over), and `scene_entities::pin` ends a squid with `set_last_squid(id, [ltentacle, lbodypitch, lbodyroll])` -
keys a rebuild's line does not have, so they defaulted to **0**. For the frames of that one tick the squid was drawn between 0 and its pose:
upright to tilted, and the roll (which `SquidEntity.mobTick` adds ~4.7 degrees to every tick it swims, never wrapped: hundreds to thousands
of degrees) sweeping from 0 to its value within 50 ms, then snapping back at the next tick.

Why it shows on land and at blocks: out of the water `WaterMobEntity.baseTick` runs the air down (data 1 changes every tick, the tracker
sends the data every 3rd tick), and a squid whose thin `isInWater` box touches a block flips wet / dry, so the air (300 / 299) changes too.
Each packet = one rebuilt tick = one glitch frame run. In open water nothing is sent and nothing glitches (why only "land / touching").

**Fix.** The previous values are the entity's, as in vanilla: `SquidState.last_body_pitch / last_body_roll / last_tentacle_movement /
last_tentacle_rotation`, copied from the current ones at the top of `SquidEntity.mobTick` (shared by the server tick and the client's
`squid_client_tick`); `entity_render::squid_view` interpolates them; the scene harness pins them (`ltentacle`, `lbodypitch`, `lbodyroll`
as before); the thread-local table (`SQUIDS`, `squid_last`, `set_last_squid`) is gone. A rebuild copies `SquidState` whole, so nothing is lost.

**Evidence.**
- Before the fix `a_data_packet_leaves_a_squids_drawn_pose_alone` failed: tick 1 "drawn [0, 0, 0], between [0.0033, -6.34, 0] and [0.0133,
  -12.05, 0]". After: identical at partials 0 / .25 / .5 / 1, water and dry, a data packet every third tick for 90 ticks.
- End to end against the real integrated server (`a_squid_on_land_and_at_the_walls_of_a_pond_is_drawn_smoothly`): a squid dropped on land
  (>= 20 data packets in 90 ticks) and one swimming in a pond along its walls and floor, 160 ticks: the drawn pose is the previous tick's
  pose at partial 0 and the current at 1, every tick.
- squidflow / squidriver / squidocean / `oracle_ticks::squids` still identical (the server tick only gained four copies); scenes
  `ents_hurt`, `ents_partial`, `ents_wolves` (squids with `l*` pins) 0.000 %.

**Looked at and left (vanilla by the code, no oracle for a client).** At a wall the client's `Entity.move` zeroes the velocity component
it collides with (`Entity.move`, 561-569, as the server), and the squid's body yaw then eases towards `atan2(vx, vz)` of the changed
velocity until the next velocity packet: a faster turn at walls. The 3-step lerp of a position packet plus the client's own velocity move
makes the position wobble by ~0.1 block at a wall. Both are in the original's client; the port runs the same code.

**Open (not changed, not in the brief).**
1. `Entities::add_mob` drops the add-mob packet's velocity (`handleAddMob`: `velocity = packet.velocity / 8000.0F`) and sets `bodyYaw = yaw`
   (vanilla leaves `bodyYaw` 0 and the first ticks turn it); the yaw is `yaw * 360 / 256` in integer division (vanilla float).
2. The creeper fuse has the same render-side table (`creeper_fuses`, `set_last_fuse`, pinned from `lfuse`): a creeper's data packet
   (state, powered) rebuilds it the same way - worth the same fix (`lastFuse` on the entity).
