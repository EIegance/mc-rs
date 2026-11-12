# State-reset audit (dimension change, death, reconnect, world switch, integrated shutdown) - 2026-11-11

Read-only code audit (no cargo, no oracle). Process-wide statics and `Game`/`Remote` fields were checked against the six transitions.
Paths are under `crates/`. Ranked by what the player would notice.

## Findings

1. **Voice session outlives the connection** - confidence high (code path), medium (whether audio reaches the old relay).
   `client/src/voice/net.rs:121` `reset()` is called only from `Remote::start` (`client/src/net_client/mod.rs:483`). `leave_world`
   (`client/src/main.rs:1415`) and `Action::QuitWorld` (`main.rs:1340-1358`) never call it, so `has_session()` stays true and
   `voice/mod.rs:276-277` (`want = enabled && (mic_test || has_session())`) keeps the engine and the microphone open on the title screen,
   with the link to the old server's relay (`voice/engine.rs:286-293`). Seen: OS "mic in use" icon after Save and Quit / disconnect; in
   voice-activation mode frames keep going to the old relay until the next join. Fix: `crate::voice::net::reset()` in `leave_world` and in
   `QuitWorld` (better: one shared teardown fn for both paths, they already duplicate stats/inv_sort/chat resets).

2. **Dimension change does not stop records or moving sounds** (parity) - confidence high.
   Vanilla `ClientNetworkHandler.handlePlayerRespawn` -> `Minecraft.setWorld(world)` runs `soundEngine.playRecord(null)` and
   `soundEngine.stop()` (moving/looped sounds). Rust `sound::world_changed()` (`client/src/sound.rs:1359`) is only called at join/leave
   (`main.rs:1342,1407,1416,1526`), not in the `Event::Respawn` world switch (`client/src/game/remote.rs:2326-2347`). JUKEBOX-MULTI's chunk
   check (`game/audio.rs:150`) keys records by position only, so a Nether/End chunk at the same column keeps an overworld jukebox playing.
   Seen: music disc (and minecart rolling loops) continue after a portal trip. Fix: call `sound::world_changed()` in the `!same` branch.
   Parity lane (oracle not needed for "record stops", but keep it vanilla-exact: same-dimension respawn must NOT stop it).

3. **Shared skins (`MCRS|Skin`) never cleared** - confidence high.
   `ctx.remote_skins` (`client/src/main.rs:319`, `skins.rs:133-155`) is process-lifetime; nothing clears `by_name`. Offline names are not
   unique across servers: on server B a player named like someone on server A wears A's skin; after 256 names (`MAX_REMOTE_SKINS`) every
   new shared skin is refused until restart ("skin never shows"). Fix: clear `remote_skins` (and drop its `remote/skin/*` textures) in
   `join_remote` / `leave_world`.

4. **Particles survive a dimension change** (parity) - confidence high, low impact.
   Vanilla `ParticleManager.setWorld` clears all four layers on every `setWorld`. `Game.particles` is not touched in the respawn branch
   (`game/remote.rs:2326-2347`; only `w.client_particles` is new with the world). Seen: portal/lava/rain particles of the old dimension keep
   drawing at their coordinates for their lifetime. Fix: clear the manager's layers in the `!same` branch.

5. **Illumination switch leaks from single player into a network join** - confidence high, medium-low impact.
   `mc_core::illum::set_active` is set only by `client/src/integrated_start.rs:88` (and `mc_serve`). `Remote::new`
   (`net_client/mod.rs:468-473`) resets backports and custom art but not illum. Seen: creative tabs offer Illumination books
   (`client/src/backport.rs:290`) on a server that lacks it (or hide them on one that has it, if the last SP world had it off). Fix:
   `illum::set_active(false)` in `Remote::new`; ideally announce it in `MCRS|Ext` like the backports.

6. **Backport load flags leak into a network join** - confidence high, low impact.
   `Remote::new` resets `set_process_flags` but not `bp_ext::blocks::set_keep_on_load` / `set_stamped_on_load`
   (`mc-core/src/bp_ext/blocks.rs:364-381`; set by `mc-server/src/host.rs:390-393` and `net_client/mod.rs:845`). After an SP world with
   backports, a vanilla server's chunk packets keep id 200 (1.6.4 erases it). Fix: reset both to off/empty in `Remote::new`.

7. **Band biome definitions survive a new connection** - confidence high, low impact.
   `mc-core/src/client_bands.rs:39` `clear()` has no production caller; `net_client/mod.rs:964` only sets. The server sends an empty list
   only to a client it sent defs to earlier (`mc-server/src/biome_net.rs:77-84`), so a new world/server without bands keeps the previous
   world's table: a non-vanilla biome id reads the old world's biome (F3 name, tints) instead of plains. Fix: `client_bands::clear()` in
   `Remote::start`.

8. **Content-pack variant registry survives a new connection** - confidence medium, low impact.
   `client/src/content_entities.rs:49` is set only when a server's offer completes (`net_client/mod.rs:928,942`). A server with no packs
   (or whose download fails) leaves the previous server's variants/PNGs in memory and in effect. Fix: `set_packs(&[])` in `Remote::start`.

9. **Client relight overlay kept after leaving** - memory only. `client_light.rs:462` resets on the next `client_world`, and is a no-op
   while the option is off; the last world's overlay stays allocated on the title screen. Optional: reset on leave.

## Checked and fine
- Chunk packets decoded for the old dimension's sky/bounds are re-applied (`net_client/chunks.rs:234-236`); world switch in packet order.
- Modern trapdoors / backports re-applied to the new world (`game/remote.rs:2333`); scoreboard carried as vanilla (`Remote.scoreboard`).
- Custom Art (paintings, discs, My Art) reset per connection (`net_client/mod.rs:514-516`); voice relay thread joined on drop
  (`mc-voice/src/relay.rs:243`); server band defs re-sent on dimension change (`biome_net.rs:82-84`).
- LOD client dropped on dimension change (`game/remote.rs:1396`), `LodDraw::drop` clears ring + GPU (`lod_draw.rs:348`).
- TAAU history cuts on dimension/teleport (`client/src/taau.rs:229`, `render-vk/src/emu/taau.rs:168`).
- Block-entity render caches (tables, spawners) prune to present positions each tick (`block_entity_render.rs:1101,1281`).
- Deep carve memo keyed by seed+bounds+config (`mc-core/src/deep_gen.rs:100-150`): no cross-world reuse.

## Suggested slice
One builder slice: a shared `App::teardown_world()` used by `leave_world`/`QuitWorld` (items 1, 3, 9) and a `Remote::start` reset block
(items 5-8); items 2 and 4 go to the parity lane as one small porter fix with a client test across a Nether trip.
