# deep-audit-2: second read-only sweep of the y < 0 / y >= 256 class (2026-11-10)

Scope: mc-core (world/, chunk, light, pending ticks, schematic), mc-server (tracker, chunk_map, interact, commands, proto2_net), mc-net
(packets_gen / packets wire widths, proto2), client (net_client, light overlay, entity light, block renderer guards). Read-only, no cargo.
Starting point: `deep-audit.md`, `deep-bugs.md`, `deep-entities.md`, `deep-block-lag.md` and the commits behind them.
The Deep's void dust and fog particles are untouched (wanted).

## Suspected bugs, ranked

1. **Light-level overlay is empty in the Deep and above y 254** (EXT-LIGHTOV). Confidence: HIGH.
   - `crates/client/src/light_overlay.rs:268-269`: `lo = (center.1 - VERTICAL).max(1)`, `hi = (center.1 + VERTICAL).min(254)`, so at camera
     y <= -16 `lo > hi` and `scan` returns nothing; at y -15..15 only rows >= 1 get marks; in a tall world nothing above 254.
   - `light_overlay.rs:249-250` (`column`): `c.sections[(y >> 4) as usize]` reads the core sections only. Widening the bounds alone would
     index with a huge usize for y < 0 and panic.
   - Repro: deep & tall world, overlay on, stand in a dark Deep cave at y -40: no marks (at y 64 the same cave shape shows red marks).
   - Fix: bound the scan with the chunk's / world's rows (`lo = (cy - VERTICAL).max(min_y + 1)`, `hi = (cy + VERTICAL).min(max_y - 2)`),
     and read cells in `column` through `c.section_at(y)` (band-aware, `None` = air / unparsed band). The light closure already handles band rows
     (`Game::light_color` clamps to `c.bounds()` and uses `section_at`). Add a test with a band section under y 0.

2. **Other players never see a player sleeping in a bed in the Deep (or above y 255).** Confidence: HIGH (code), MEDIUM (how it looks).
   - `crates/mc-server/src/tracker.rs:959-966` (`EntityEvent::Sleep`): the vanilla `PlayerSleep` goes to the trackers only for core rows;
     for a band row only the sleeper gets `UseBedV2` (`proto2_net.rs:474-482`). Watchers keep the sleeper standing at the bed, no lying pose,
     no bed offset; the wake-up (animation 2) then looks like nothing happened.
   - Repro: two v2 clients, bed at y -20, A sleeps at night: B sees A upright on the bed.
   - Fix: for a band row send `UseBedV2` to every tracking player that negotiated v2 (`v2_to`), as `send_block_update` does; v1 watchers get
     nothing (as now). Check the client's `UseBedV2` handler applies it to another player's entity, not only to the local player.
   - Note, vanilla-identical (leave): `PlayerSleep.y` is a SIGNED byte on the wire (`mc-net/src/packets_gen.rs:2119/2127`, 1.6.4's
     `Packet17` `readByte`), so a bed at y 128..255 decodes as y - 256 on the watchers. Parity behaviour; only worth a v2 route if the user wants.

3. **Studio schematic capture cannot take blocks below y 0 or above y 255.** Confidence: HIGH, severity LOW (Studio only).
   - `crates/mc-core/src/schematic.rs:284`: `y0 = min.max(0)`, `y1 = max.min(255)`; a box fully in the Deep fails with "the box is outside the
     world's height", a box crossing y 0 is silently cut. Caller: `crates/world-studio/src/structures_ui.rs:691`.
   - Repro: Studio, Structures, capture a box -40..-30 in a deep world.
   - Fix: clamp to `world.min_y() ..= world.max_y() - 1` (the capture reads through `World::get_block`, band-aware); the schematic stores
     relative rows, so nothing else changes.

4. **World-event sound origins one row high in the Deep** (`(int) posY` truncation toward zero). Confidence: HIGH, severity LOW
   (already "left" in deep-audit.md; listed for completeness). `world/mobs.rs:1864` (bat takeoff 1015), `world/nether_mobs.rs:96/229/233`
   (ghast 1007-1009), `world/wither.rs:287/379/417`, `world/zombies.rs:117/146`, `world/dragon.rs:573`, `world/the_end.rs:159`.
   Fix if wanted: `self.path_trunc(e.y)` (floor only when the world has a Deep; vanilla bounds byte-identical).

5. **Leashed creature's home row one high in the Deep.** `crates/mc-core/src/world/leash.rs:399` `hy as i32` (vanilla
   `setHomeArea((int) posY, ...)`). Severity: negligible (5-block home radius, distance test). Fix if touched: `path_trunc`.

## Checked and fine (this sweep)
- Wire widths: every y in the packets is int / short / double / float except BlockChange (53), Dig (14), Place (15), WorldEvent (61),
  PlayerSleep (17), MultiBlockChange (52): all have v2 routes (`BlockChangeV2`, `DigV2`, `PlaceV2`, `EffectV2`, `UseBedV2`, band changes in
  `chunk_map.rs:83`). Explosion (60) offsets: encoder and decoder both truncate the centre (`packets.rs:1235/1256`), consistent.
- World accessors: `get_block` / `get_block_metadata` / `set_block_with_metadata` / `set_block_band` (callbacks, height, light) /
  `get_actual_light` / `get_light_outside` / `is_area_loaded_box` / `find_light` fast path (only `(1..255)` rows in a banded world).
- Pending ticks: band ticks saved as `dormant_ticks` / live band ticks (`storage.rs:773` filters only the core list); `local_key` packs y as
  u32 (unique). Path memo, `node_hash` (`ai.rs:200`) replaced by exact cells in banded worlds; `valid_node_raw` walks to `bounds.min_y`.
- Enderman teleport (`old_ai.rs:736`), portal search floor, fireball load test, spreadplayers, build limit (`interact.rs:524`), void kill,
  border light check (core only; the band engine owns band light), cave ambience, `get_surface_height` (worldgen only).
- Client: dig / place v2 (`net_client/mod.rs:1925-1941`), entity brightness (`entity_par.rs:173`), `light_color`, band block entities.
