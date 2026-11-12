# Parity reading audit: entity movement and physics (2026-11-11, read-only)

Scope: `crates/mc-core/src/world/` (entities.rs, mobs.rs travel/push, players.rs, items.rs, orbs.rs, vehicles.rs, boats.rs,
explosion.rs TNT, hoppers.rs pickup) and `crates/mc-server/src/handler.rs` (`handlePlayerMove`), every extension off, against
`reference/src/server` (and `reference/src/client` for client-only paths). No cargo, no oracle run: every item needs a probe
before any fix (parity lane, `docs/ref/PARITY.md`).

Existing coverage that already pins most of this: `boatride`, `boatsurf*`, `boatfall*`, `boatpush`, `boatfuzz`, `carts*`,
`railfuzz*`, `cartdet*`, `carttnt*`, `carthop`, `walk`, `flatwalk`, `railwalk`, `throw*`, `xpbottle`, `anvil*`, `tntcrater`,
`np8push`, `crowdsoak*`, `hazfuzz`.

## Suspected mismatches (ranked)

| # | Rust | Java | What differs | How a player notices | Conf. | Probe |
|---|------|------|--------------|----------------------|-------|-------|
| 1 | `entities.rs:1827` (`collision_box` 111) reached from `block_collisions_into` (`entities.rs:1608`, no mover passed); boat moves `boats.rs:208`, client `boats.rs:469` | `LilyPadBlock.addCollisions`: `if (entity == null \|\| !(entity instanceof BoatEntity)) super.addCollisions(...)` | A boat collides with lily pads in Rust. Vanilla boats pass through them and `BoatEntity.tick` breaks them (corner test at +-0.4). In Rust the boat (half width 0.75) stops at the pad's edge, its corners never reach the pad's cell, and at speed > 0.2 `collidingHorizontally` wrecks it (3 planks, 2 sticks). | Rowing into a swamp: the boat stops dead at the first lily pad or breaks; vanilla mows the pads down. `boatride`/`boatsurf2` miss it: their boats fall onto the pad and break it in the air before contact. | high (code) | `boatlily`: still-water channel 1 deep x 14 long, lily pads at +3 and +6; (a) boat with velocity (0.3, 0, 0), (b) boat ridden by a player holding forward, (c) a pad diagonal to the path; per tick: boat pos/velocity, removed, the pad blocks, item entities. |
| 2 | `items.rs:294` (`apply_liquid_drag`, used by every `checkWaterCollisions`; player via `hazards.rs:244` and `players.rs`/client `client_player.rs:32`) | `World.applyLiquidDrag`: the push is applied only `if (var11.length() > 0.0 && entity.hasLiquidCollision())`; `PlayerEntity.hasLiquidCollision()` = `!abilities.flying` | A flying (creative) player is pushed by flowing water in Rust. | A creative flier hovering in a river or waterfall drifts with the current (Rust client body); vanilla stays put. Server side only the player's velocity differs (the moved-too-quickly `min` term). | high (code) | `flywater`: creative player, `abilities.flying` true, standing still inside a flowing-water column and a sideways flow; estate: player velocity per tick (server). Client side: a body test in the client harness. |
| 3 | `mobs.rs:1467` (`living_travel_inner`, ground/air branch: always `velocity_y -= 0.08`) | `LivingEntity.moveRelative`: `if (world.isMultiplayer && (!world.isChunkLoaded((int)x, 0, (int)z) \|\| !world.getChunk((int)x, (int)z).loaded)) velocityY = y > 0 ? -0.1 : 0.0; else velocityY -= 0.08` | The client's own body in a chunk that has not arrived (the client cache answers an `EmptyChunk`, `loaded` false) keeps full gravity in Rust; vanilla sinks at a constant -0.1 (x 0.98). Not found anywhere in `client/src/game` either. | After a join, teleport or fast flight into terrain the server has not sent yet, the Rust player free-falls (then is set back by the server or lands far down); vanilla drifts down slowly until the chunk arrives. | medium (client path not fully traced) | Client harness: connect, hold back the map chunk packets for 40 ticks, log the body's y and velocity per tick; compare with the 1.6.4 client under the same delay. |
| 4 | `entities.rs:1081-1086` (anvil `falling_block_fall` after `move_entity_ex`), `vehicles.rs:539-548` (TNT cart fall explosion, rider fall), `boats.rs:81-85` (rider fall) | `Entity.move` calls `checkFallDamage` -> `takeFallDamage` before `checkBlockCollisions` and the fire step | `takeFallDamage` runs after the block collisions in Rust (the entities.rs comment says "before" but the call is after `move_entity_ex`, which already ran `move_tail`). | Anvil dropped on a mob standing on a pressure plate / tripwire: plate click and redstone updates come before the hurt in Rust (packet and block-update order). TNT minecart falling >= 3 onto a plate: Rust presses the plate, then explodes; vanilla explodes first. | medium (code), low impact | `fallorder`: (a) anvil 6 blocks over a zombie on a stone plate wired to a lamp, (b) TNT minecart dropped 5 blocks onto a wooden plate off-rail, (c) a ridden boat dropped 4 blocks onto a plate; record per-tick event order (sounds, block changes, hurt). |
| 5 | `vehicles.rs:1286` (`minecart_push_living`: any non-player, non-golem living pusher boards) | `MinecartEntity.push` -> `entity.startRiding(this)`; `WitherEntity.startRiding` is `this.vehicle = null` (no ride, the cart's rider untouched) | A wither pushing a moving empty rideable cart becomes its rider in Rust (if the wither runs `push_away_colliding`; not traced). | Rare: a wither "riding" a minecart. | low | Summon a wither beside a rail with an empty cart given 0.3 velocity toward it; record vehicle/rider fields. |
| 6 | `boats.rs:698` (BoatItem: entity-at-the-eyes test grows every box by 0.1) | `BoatItem.startUsing`: `var30.getPickRadius()`; `ProjectileEntity.getPickRadius()` = 1.0 | A fireball / wither skull within 1 block of the eyes blocks boat placement in vanilla only. | Practically never. | low | Optional: a stationary fireball near the player's eyes while using a boat. |
| 7 | `handler.rs:213-235` (riding branch: `vehicle_rider_position` only) | `vehicle.updateRiderPositon()`; `HorseBaseEntity.updateRiderPositon` also sets the rider's `bodyYaw` while rearing | The server player's body yaw is not copied from a rearing horse in the packet path (`player_ride_tick` does it). | Probably invisible (body yaw of a server player is not sent). | low | Only if a horse probe already exists: rear a ridden horse, compare the player's bodyYaw in estate. |
| 8 | `handler.rs:401` (floating kick: `allow_flight \|\| abilities.allow_flying \|\| creative_mode \|\| contains_non_air`) | `server.isFlightEnabled() \|\| interactionManager.isCreative() \|\| containsNonAir(box)` | Rust also exempts `allowFlying`. Equal in vanilla play (the game mode sets `allowFlying`), differs only for a survival player whose abilities say `mayfly` (NBT edit, or an extension that grants flight). | Not in regular play. | low | None needed unless an extension grants survival flight. |

## Read and found equal
- `Entity.move`: cobweb (`dy *= 0.05F`), the sneaking edge loops (players only via `portal_player`; a sneaking ocelot falls), y-x-z
  clipping against one collision list, the `immovable` branches (dead in vanilla), the step-up (including `var15 != var35`, the
  `ySize < 0.05F` test, the squared-distance choice), position from the box, collision flags, `checkFallDamage` before the velocity
  zeroing, walk distance and step sounds (render types 11/32/21 below air, snow on top, no sound for liquids, swim sound draws,
  redstone ore `onSteppedOn`; stairs' delegation irrelevant), `checkBlockCollisions` (0.001 inset, loaded test, x-y-z order),
  `isInWaterOrRain` after the block collisions, fire contact and the fizz. Minecarts run `checkBlockCollisions` twice per tick, as
  vanilla (`vehicles.rs:828`).
- `Box` arithmetic (`intersectX/Y/Z`, `expanded`, `grown`, `contract`, `intersects`), `World.getCollisions` (column order, from y-1,
  loaded columns, then entity boxes: boats for everyone, minecart against pushables, boat against everything), the special block
  shapes spot-checked (hopper bowl and walls, soul sand, cactus and cake float arithmetic, snow layers, carpet, fence gates, ladders,
  slabs).
- `onEntityCollision` set: plates, wooden button, cactus, cobweb (a flying player ignores it: `PlayerEntity.onCobwebCollision`),
  detector rail, end portal, nether portal (no rider/vehicle), soul sand, TNT (arrows only), tripwire.
- `LivingEntity.moveRelative`: water / lava / ground branches, slipperiness (`0.16277136F / f^3`), ladder and vine clamps, sneaking
  on a ladder, the `canMove` hop out of liquids, `updateVelocity` float arithmetic, walk animation.
- `handlePlayerMove`: teleport acceptance, the riding branch, sleeping, stance and position limits, moved too quickly (owner
  exemption), fatigue 0.2 on a jump, the always-true vertical zeroing of "moved wrongly", the 0.0625 set-back with the free-before /
  free-after boxes, the 80-tick floating kick, `handleFall`; `setPlayerInput` only while riding.
- Items: tick order, pickup delay, gravity 0.04, `pushAwayFrom` into `noClip` (down side computed, never chosen), lava bounce draws,
  merge every 25 ticks or on a cell change (`(int)` casts), merge rules (NBT, subtypes, smaller into larger, max delay, min age),
  friction, -0.5 bounce, 6000-tick despawn, player pickup (achievements, pop pitch, `sendPickup` before removal), hopper and hopper
  cart pickup (cart: its box grown 0.25, not a transfer), `applyLiquidDrag` / `getFlow` incl. the falling-liquid -6.
- XP orbs: gravity 0.03, lava, `pushAwayFrom` without `noClip`, target re-acquire window `renderTicks - 20 + networkId % 100`, server
  player eye height 1.62 (feet `y`), -0.9 bounce, pickup cooldown 2, NBT-loaded orbs 0.25 wide.
- Falling blocks: first-tick removal, landing (`canPlace` incl. anvil over decorations, `canFallThrough`), moving-block skip, drop
  rules and the 100 / 600 tick limits. Primed TNT: tick, fuse, no base tick (no water push).
- Minecarts: tick order (damage timers, void with the chest drop draws, portal), `moveOnRail` (slopes, powered/unpowered, rider
  input, 0.4 clamp, snap, slope speed change, cell exit), `snapPositionToRail`, `applySlowdown` (furnace, chest/hopper by contents),
  rail table, `flipped` yaw, cart-cart push (float `Vec3d.normalize`, furnace cases), living push and mob boarding, activator rail.
- Boats: buoyancy slices, `containsLiquid`, splash draws, speed boost, crash drops, yaw clamp, boat pushes, snow and lily clearing,
  base tick fire/lava, BoatItem placement, client lerp.
- `Entity.push` / `pushAwayFromEntities`: direction, `absMax`, 0.05, both velocities, rider/vehicle exclusion, iron golem target draw
  (not for carts), bats.
- Riding: minecart and boat -0.3 mount height, player ride height `eyeHeight - 0.5F` (server player -0.5), skeleton -0.5, horse
  rearing offset, `rideTick` angle easing, dismount search.
- Extension leaks: none found on the off path. Boats backport (`boats.rs:137`, `:386`, lerp `bp_modern`), leads, crowd push cap and
  dormant mobs (`push_ctx` None when `MobPerf::OFF`), Ctrl sprint (`ext_options.ctrl_sprint`), wither rose, more stats, explosion
  drops are all gated. No wall-snap or hopper-bowl extension code exists in these paths.
