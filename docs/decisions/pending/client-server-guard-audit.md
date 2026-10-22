## D-pending: client/server guard audit - the client's own World ran server-only work (isRemote / isMultiplayer)

**What.** Bug class found twice on 2026-10-21 (P7-7 phantom hurt shake, ghost primed TNT): the Rust client's `World`
(`is_multiplayer = true`) reaches code vanilla runs only behind `if (!world.isMultiplayer)`. Method: every `isMultiplayer` in
`reference/` (317 lines, 151 files; scan script listing method + line) against the Rust the CLIENT reaches. The client reaches the
shared `World` through: predicted placements (`client_item_use_on`, `player_use_bucket/lily_pad/glass_bottle/boat`), the body tick
(`player_travel_input` -> `player_tick_first/rest`, `player_base_tick`), the packet block changes (`net_client::chunks`, own code),
`client_tick_*` (chunks, block entities, projectiles, mobs, items, orbs), `client_block_event`. Entities of the server's table are
ticked by bespoke `client_*` code that was already guarded (checked, no mismatch); the shared plumbing was not.

**Fixed (one regression test each, `crates/mc-core/tests/client_world_guards.rs`, all failed before):**
1. (high, any placement) `World.setBlockWithMetadata` / `setBlockMetadata` notify neighbours only `!isMultiplayer`; `World.neighborChanged` is
   `!isMultiplayer`; `WorldChunk.setBlockWithMetadataAt` runs `beforeRemoved` / `onRemoved` / `onAdded` only `!isMultiplayer` (a client keeps
   only the block-entity removal). The port's `set_block_with_metadata` ran all of it on the client: a pumpkin on a golem pattern spawned a ghost
   golem and cleared the blocks, lamps / pistons / rails / diodes / chests / hoppers switched, paired or re-shaped by themselves, sand / water /
   lava / fire scheduled ticks that never run, a block that lost its support was broken and dropped an item entity (ghost, never ticked), a
   removed log decayed leaves, a removed container "dropped" its contents. Fix: `world.rs` (flag-1 notification, onRemoved chain, onAdded
   dispatch; pumpkin), `liquid.rs` (`neighbor_changed`). NOTE: the onAdded dispatch must stay INLINE in `set_block_in_chunk`: moving it to its
   own fn added a frame per level of the worldgen recursion and overflowed the 2 MB server thread (64 tests aborted; back to inline = passes).
2. (medium) `LivingEntity.takeDamage` is false on a client: `player_take_damage` had no guard, so the client body's own tick hurt it (void, wall,
   drowning, cactus, fire: hurt state, sound events, a local `die` dropping the inventory). `mining.rs`. The rider thrown by a drowning mount
   (`LivingEntity.baseTick`, `!isMultiplayer`) too (`hazards.rs`).
3. (medium) `LivingEntity.tickPostDeath` drops the orbs `!isMultiplayer`: a dead client body added 6 ghost orbs (level 10) to its own world,
   drawn for good (`hazards.rs`).
4. (low-medium) `Pressure plate / button / tripwire / detector rail .onEntityCollision` and `EndPortalBlock.onEntityCollision` are `!isMultiplayer`;
   the port tested only `remote_mob_move`, so the client's own body (and falling blocks) pressed them: doubled click sound, a state the server
   had not sent, stale `end_portal_hit` (`entities.rs`).
5. (low) `BucketItem.place` nether fizz is the 6-argument `World.playSound`, empty in the client's `WorldRenderer`: it was audible twice
   (local + packet 62) (`tools.rs`; the pitch is still drawn).

**Checked, already guarded (no change):** client item `useOn` family (sign, bed, disc, spawn egg, fire charge, firework, lead, minecart, eye,
hoe, dye / bone meal, painting / frame, bucket drops), `PlayerEntity.tick` (hunger, item finish, sleep, menu), peaceful heal, effects
(`client_player_tick_effects`), the portal step, lava damage, piston events, beacon, chest lids, spawner, TNT (D-pending tnt-client-world-ghost),
client mobs / projectiles / items / orbs / boats / crystals (bespoke ticks), pickup (`player_collide_entities` is off for the driven body).

**Listed, not fixed:**
- (visible, maps) `FilledMapItem.tick` is `!isMultiplayer`; `player_tick_first` -> `map_item_tick` runs it on the client body, creating / updating
  `world.maps` locally (and rewriting the stack's damage). Packet 131 (map data) is not handled by the client, so a server game's map picture
  currently DEPENDS on this local computation; guarding it now would blank maps. Needs the packet first (then guard).
- A glass bottle / bucket that does not fit the full inventory drops the item in the client world (vanilla does too: `dropItem` has no guard);
  vanilla ticks that entity (it falls, stays unpicked), the Rust client never ticks `world.entities()` (a static ghost item). Rare.
- Client body exhaustion / fatigue accumulates locally (`addFatigue` is `!isMultiplayer`); `tick_remote_body` resets it every tick: harmless.
- Other direction ("client does less"): `interactWith` / `attack` prediction (animal feeding stack, crit particles, sweep sounds) is not run on
  the client - only the packet is sent. Not audited here.
- Server doing client-only work: none found. `randomDisplayTick` lives only in `crates/client`; the `isMultiplayer == true` branches (bed / chest /
  anvil `use`, wither skeleton size, slime squish, sheep grass animation, horse / boat / minecart lerp, fireworks, lightning, dragon) exist only
  in client code or are server no-ops.

**Alternatives.** Guarding each callback (`tnt_check`, `pumpkin_on_added`, ...) separately: rejected, vanilla guards the chunk / world methods
once. A `quiet` flag for the client (as `quiet_neighbors` for pistons): superseded by the real `isMultiplayer` test, kept for pistons.

**Evidence.** `client_world_guards`: 11 tests, 7 failed on the old plumbing, 4 on the old body paths; after: pass. Regression (mc-core, mc-server,
client, release, aws): 1968 passed, 1 failed (a test of mine, fixed: it aimed the bucket at nothing); before the inline fix 64 stack-overflow aborts.
Not run: a side-by-side session with the original client.
