# ST-3 content foundation: decisions made without asking (2026-10-28)

1. **A pack's world gen part switches custom world gen on for its world** (like the World Generation setting), also for a new world made with
   the setting off. An existing world without a `worldgen/` folder is not converted: the pack is stored and offered, its world gen waits
   (the log / Studio say so; "Enable custom world gen" or the upgrade does it, the next start takes the pack over).
2. **Several packs with a world gen part: the last active one wins** (whole config, not a merge). The lock remembers which pack (sha256) the
   `worldgen/` folder took over (`applied_worldgen`), so a start applies it once and never undoes a config published by hand afterwards.
3. **Ids per kind** (`entity`, `structure`, `loot`), from 1, never reused; keyed `pack_id:name`. The pack id is the manifest `id`, made from the
   name when absent. Two packs with the same id in one world: the second is skipped with a warning. A newer pack with an id the world has
   replaces that file in place (same position, same ids).
4. **Content sync** is chunked (packet 250 holds 32 767 bytes): Offer / Need / Chunk / Ready, 2 chunks per player tick (about 1.2 MB/s), a
   whole set over 32 MiB is not offered at all. The client keeps packs in `<game dir>/cache/content/<sha256>.mcsp`, re-checking the hash on use.
   The client only stores and validates them in ST-3 (`NetClient::content_packs`); the later slices read the data from there.
5. **Live publish rides the existing World Studio admin socket** (`content_info`, `content_publish` (base64 in the JSON line, about 12 MiB at
   most), `content_remove`), so it exists only for a server with the worldgen folder (the admin socket's own rule). Everything live in
   ST-3 (world gen) applies at once; `pending_restart` in `lock.json` marks packs with entity / texture sections for the later slices.
6. **Edit World's Content packs button** needs the world closed (the same `session.lock` rule as the other Edit World tools). The Server
   Manager changes the folder of a stopped server (a running server reads it at its start); its library is `packs/` next to the manager.
7. `content_packs` is a `HostConfig` field (false in the tests' literal configs); the dedicated server reads `content-packs` (absent = true),
   the single-player server the client setting.
8. Not done (later slices / open): a Studio preview of a pack's picture; per-pack "needs" is checked but the Studio has no field for it;
   the Pack page lists packs of the opened world but does not edit a pack's contents (nothing to edit until ST-4..6); Vulkan/GL screens
   share the one `ContentPacksScreen` (no renderer code).
