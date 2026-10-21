## D-pending: P7-6 mob spawner display mob and client tick

**What.** The Rust client now ports the client side of `MobSpawner` (block 52):
- `World::client_spawner_tick` (called from `client_tick_list`, i.e. once per game tick for every spawner block entity in `be_list`): with a player within `requiredPlayerRange` (`getNearestPlayer`, positions from the new `World.client_players`, set by `remote.rs` next to `client_tick_chunks`) it draws three `random.nextFloat()` (`getX() + nextFloat()` is a float sum), queues `smoke` and `flame` `ClientParticle`s at that point, counts `delay` down to 0 and does `rotation = (rotation + 1000.0F / (delay + 200.0F)) % 360`, `lastRotation = rotation` first.
- Block event 1 (`MobSpawner.doEvent`, client only) sets `delay = minSpawnDelay` (block 52 added to `client_block_event`).
- `read_spawner_nbt` now resets `spawnPotentials` / `nextEntry` to null when the tag lacks them (as `readNbt` does) and bumps `MobSpawner.display_serial` (`displayEntity = null` on a client).
- Rendering: the display entity (`getDisplayEntity`: `createSilently(type, null)` + `prepareEntityForSpawning`, SpawnData merged via write/read NBT) is made once per `display_serial` in `block_entity_render::make_spawner_displays` (before the frame's block-entity loop, a scratch `World` when the scene has none); `render_spawner` reads `rotation` / `lastRotation` from the block entity. Before this the render map was never filled (the old sandbox called it), so no mob and no particles showed.
- `entity_render`: a Blaze / Magma Cube only sets full-bright lightmap coordinates in `render(entity, tickDelta)`, not in the six-argument `render` a spawner uses (`EntityRenderDispatcher.render` line 232 vs 244): the spawner keeps the block's light.
- `world_load::attach_block_entities` (scene loader) reads `MobSpawner` tags.

**Server side checked, unchanged.** `data.rs::block_entity_packet` sends packet 132 type 1 (`writeNbt` minus `SpawnPotentials`); the client's `apply_update` stores it.

**Evidence.** Unit tests `a_spawner_near_a_player_smokes_burns_and_turns_on_a_client`, `a_spawner_event_restarts_the_delay_and_a_packet_resets_the_display_mob` (net_client/block_entity_tests.rs). Scene `spawner_mobs` (world `spawners`, 16 mobs incl. blaze, magma cube, ghast, enderman; range 0 so rotation 0, no particles): `SCREENS OK` 0.000 % against the original client.

**Open.** A second row with Chicken / SnowMan / VillagerGolem in the last cage differed from the original (a dark red patch drawn by both, different extent; looks like GL colour state leaking from an earlier draw), not chased. Rotation with a player near is covered by the unit test only (no pinned-rotation scene). The shadow of a display mob (vanilla sets the world and the position to the camera-relative offsets) is still not drawn. Types without a display (carts, giants, dragon ...) draw nothing and print once.
