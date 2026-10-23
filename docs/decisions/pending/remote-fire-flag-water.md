## D-pending: Remote mobs' burning is the synced flag on a client (water does not put it out there)

**What.** The particle leftovers note left "a remote mob on fire that enters water" open. Checked against the 1.6.4 reference, the
client's rule is simpler than the note thought:
- `Entity.isOnFire()` = `!immuneToFire && (onFireTimer > 0 || getFlag(0))`. On a client `getFlag(0)` is the synced data 0 bit 0 and only
  a data packet changes it (`setFlag(0, ...)` in `Entity.baseTick` is guarded by `!isMultiplayer`).
- The client's timer is never positive after a tick: `Entity.baseTick` zeroes it (`isMultiplayer`), `checkWaterCollisions` zeroes it
  in water, and `Entity.move` sets it to `-safeOnFireTime` when it is <= 0.
- So a remote mob that walks into water keeps its flames until the server's packet clears the flag (the server clears it at the end of
  the same tick). That is vanilla, and the port now does exactly that.

**Why the port was wrong.** A remote mob's burning was carried as the scene key `onfire`, which set the timer to 1. Water (and the move
rule) then zeroed or negated the timer, so the flames went out at once on water entry, and a data packet that arrived while the mob was
in water (a rebuild sets the timer to 1 again) showed them for one tick and dropped them on the next. The flag itself was never stored
for a path mob. Two more spots read the timer as "burning": the dragon / wither data (timer 1 or 0) and the enderman's client pre-tick.

**How.**
- `net_client/entities.rs::kv_of`: flag 0 bit 0 becomes the scene key `burning`; `scene_entities.rs` sets `fire_flag` from it (the
  `onfire` key stays for the screen scenes, whose Java side sets `onFireTimer`).
- Dragon / wither `apply_in_place`: `fire_flag` = the flag, `on_fire_timer = 0`.
- `client_mobs.rs::enderman_client_pre`: `isOnFire()` (timer or flag, not immune) instead of the timer alone.

**Alternatives.** Clearing the flag on water entry on the client: rejected, vanilla does not (`checkWaterCollisions` never touches
`getFlag`). Keeping the timer as the carrier: rejected, the tick rewrites it.

**Evidence.** `net_client::entities::tests::a_burning_remote_mob_keeps_its_flames_in_the_water_until_the_flag_drops`: spawn burning
(flag 1), three land ticks, teleport into water (4 ticks, 3+ wet), a packet with the flag still set in water, three ticks, then flag 0
(out, and stays out); the timer is <= 0 at every tick. Before the change a probe on the same sequence showed `is_on_fire=false` from the
first wet tick. `client_mob_tests::a_burning_enderman_teleports_on_the_client_with_its_trail_and_no_sound` and the oracle np7/np9 burning
tests still pass.

**Left.** Lava on a client for a non-living entity: `Entity.baseTick` sets the timer to 300 there and nothing zeroes it, so vanilla shows
flames from the timer as well as the flag. Not changed here; no test covers it.
