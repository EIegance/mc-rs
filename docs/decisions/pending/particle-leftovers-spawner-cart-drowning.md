## D-pending: Particle audit leftovers - spawner minecart client tick, remote drowning bubbles

**What.** Two rows of `particle-source-audit.md` that were "left":
1. The spawner minecart (`SpawnerMinecartEntity.tick` = `super.tick()` then `spawner.tick()`) runs `MobSpawner.tick` on a client too. With a
   player within `requiredPlayerRange` (16 by default) it makes `smoke` and `flame` at `getX() + nextFloat()` etc. (three draws of `world.random`,
   at the cart's floored position), counts the delay down and turns the display mob. The block spawner's client tick (P7-6) and the cart now share
   `World::client_spawner_step`. The cart's spawner is the `MobSpawner` defaults: no packet carries a cart's spawner state to a client.
2. `LivingEntity.baseTick` on a client for remote mobs, bats and remote players: under water the air (synced data 1) goes down a tick unless
   Respiration saves it; at -20 it is 0 and 8 `bubble`s come from the body (three float differences each, the entity's own Random). Out of the
   water (or dead) the air is 300. `takeDamage` is false on a client, so DROWN does nothing there.

**Why.** Vanilla runs both on every client that ticks the entity; the audit found them silent. The client's air is its own count: the server's
data packets overwrite it, as the data watcher does in vanilla.

**How.**
- `client_mobs.rs::client_drown_tick`, called from the mob, bat and remote-player client ticks after `Entity.baseTick`'s water check and
  `first_tick = false`, before the ambient sound. `breath_flags`: the decrement is `!waterMob && !waterBreathing && !ironGolem`, the bubbles
  `!waterMob && !waterBreathing`; a player's are both `!invulnerable && !waterBreathing`.
- A remote entity's air is `int(data, 1)` in `kv_of` under the key `breath`; `scene_entities` sets `l.breath` from it, so the rebuild after a
  data packet keeps it. (Not `air`: that key is the scene's "in the air" flag.)
- A remote player's submersion uses eyes at 1.82 (`RemoteClientPlayerEntity.getEyeHeight`), not `height * 0.85`.
- The cart: `entities.rs` tick_body, after the furnace cart and before the TNT cart (the variants are exclusive).

**Alternatives.** Calling the server's `living_base_tick_rest` on the client: rejected. It also extinguishes, and dismounts riders (which vanilla
guards with `!isMultiplayer`), changing other client behaviour. The drowning step is shaped like the server's but not shared.

**Evidence.** `net_client::entities::tests::a_spawner_minecart_smokes_and_flames_near_a_player_on_a_client` (smoke and flame per tick, the
three-draw position mirror, delay 20 -> 0, the rotation mirror, no draw out of range);
`a_remote_mob_drowns_on_its_own_count_and_blows_eight_bubbles_at_minus_twenty` (-18 -> -19 silent, -20 -> 0 with 8 bubbles within a block of the
body, a data packet sets the count); `a_remote_mob_out_of_the_water_has_its_air_back_at_300`;
`a_remote_player_drowns_on_its_own_count_and_blows_eight_bubbles_at_minus_twenty` (1.82 eyes). Bubble positions are checked as ranges only:
a client entity's Random is not the server's, and vanilla's is unseeded.

**Left.**
- The spinning display mob of a spawner cart is not drawn (`vehicle_render.rs`); its rotation state now ticks.
- A remote mob on fire that enters water: vanilla `extinguish()` runs on the client's copy too; not ported (the fire flag is the synced one).
- Respiration on a remote player reads the armour the client holds; the remote players' equipment packets were not re-audited.
