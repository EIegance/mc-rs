## D-pending: P24 particles of the server game's client (sprint chips, the body going, shorn mooshroom, every note, snowballs, splash)

What: the six playtest items, each followed to the vanilla code path (reference/src/client/net/minecraft/...).

1. Snowball / egg puffs: already vanilla. `ThrownEntity.tick` runs on the client (`isMultiplayer` only skips the entity search and the
   removal); `SnowballEntity` / `EggEntity.onCollision` add 8 `snowballpoof` at the entity's place (the egg too: not `iconcrack_344`).
   Ported in `mc-core/src/world/client_ticks.rs::thrown_client_tick` (D214). Test: `a_thrown_snowball_and_egg_burst_into_eight_puffs_...`.
   Vanilla consequence kept: a snowball that hits a MOB shows nothing (the client never searches for entities, the server's remove
   packet arrives instead), and one removed by the server's packet before the client's own tick reaches the block shows nothing.
2. Sprint chips: fixed. `Entity.baseTick` adds `tilecrack_<id>_<meta>` (x, z by two `nextFloat` of the entity's Random, y = box floor +
   0.1, velocity (-vx*4, 1.5, -vz*4)) when `isSprinting() && !isInWater()` over a block. New `World::sprint_particle` (client_mobs.rs):
   the own body (`player_base_tick`: it only drew the floats before; shown when `isMultiplayer` or the sandbox's `log_client_particles`),
   other players (new `client_player_base_tick`, which also runs their water check - `inWater` is what the particle reads) and mobs
   (`client_mob_tick_inner`). The sprint flag of other players was never read: `scene_entities::pin` now sets `sprinting` for players and mobs.
3. Death smoke: fixed. `LivingEntity.doEvent(3)` is the sound only; the 20 `explode` puffs are `tickPostDeath` (20th tick, with
   `remove()`). `entity_status` no longer makes them; `client_ticks::death_puffs` does (own Random, draw order gaussian x3 then float x3),
   called by the world's `tickPostDeath` (shown only in a world the game displays) and by the remote entities' tick, which now also
   removes the body on the 20th tick (a dragon's `tickPostDeath` is its own and is not ported on the client).
4. Splash potion spread: no difference found. `doWorldEvent(2002)`, `Particle(...velocity)`, `SpellParticle`, `multiplyVelocity` and the
   motion are the vanilla formulas (test `a_splash_potion_throws_...` writes the loop out again and the farthest spell flies > 2.5
   blocks). Open: the spread has to be compared against a recording of the original.
5. Notes: fixed. `NoteBlock.doEvent` adds the note for all five instruments; the client made only type 0 (harp) - a note block over stone
   (bass drum), wood or sand made nothing. Sandbox: `drain_events`; server game: `net_client::other_instrument_note` (packet 54).
   OPEN for remote.rs: its `block == 25 && kind == 0` branch can become `block == 25` with `other_instrument_note` deleted.
   Also seen: vanilla plays the note sound on the client from `doEvent` AND the server's packet 62 sends it (remote.rs says the sound is
   packet 62's alone; not touched).
6. Mooshroom shears: the particle belongs to the client that shears. `MooshroomEntity.interactMob` runs in `player.interact(target)`
   on the clicking client (`interactEntity` sends the packet and then interacts locally): `remove()` and `largeexplode` at y + height/2;
   the server's `addParticle` is empty, so nobody else sees it. `Entities::client_interact` (from `Interaction::interact_entity`, the
   held stack = window 0 slot 36 + hotbar slot) does that; the puff shows on the next tick (the original: the same tick).

Alternatives: a status-based puff for 3 (rejected: it is the wrong tick); putting the note in remote.rs (not mine this slice).
Evidence: client unit tests on the GCP VM (110 passed in the filtered run), mutants `tests/mutants/p24_particles.py`.
