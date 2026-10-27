# WG-B5: admin socket + World Studio live mode - decisions

Code: protocol + blocking client `mc-worldgen-config/src/admin.rs`; server `mc-server/src/worldgen_admin.rs` (started by `mc_serve` and
`IntegratedServer::open`); app `world-studio/src/live.rs` + `main.rs`; Server Manager "World Studio" button (`launch::studio_command`).

1. **No new setting.** The socket exists exactly when the `worldgen` extension is on AND the world has a `worldgen/` folder (the host's
   `worldgen` is Some). Extension off: no socket, no file, no thread (test). Also in the integrated server (single-player), as asked "if feasible".
2. **Where admin.json is.** Dedicated: `<server folder>/worldgen/admin.json` (beside server.properties, as the plan says; the app takes the server
   folder, the folder `worldgen`, or the file). Integrated: `<world>/worldgen/admin.json`. New port + token at every start; removed on stop
   (only if it is still ours). Windows: `icacls /inheritance:r /grant:r <user>:(R,W,D)` best effort; unix 0600.
3. **Protocol** (module doc of `admin.rs`): JSON lines, `binary` member announces raw bytes after a response. hello carries token + the
   client's protocol list; the server picks the highest common one, else `protocol_mismatch` (with `server_versions`). Wrong token / no hello /
   more than 4 clients: refused and closed. Codes: bad_token, bad_hello, protocol_mismatch, too_many_clients, invalid_config, no_such_version,
   too_large, no_worldgen, bad_request, unknown_command.
4. **publish does not activate** (it stores an immutable version; identical config = the same version, `created:false`); `activate` is separate.
   The app offers Publish, Publish and activate, per-version Activate, and Undo = activate `previous` (the version active before; else the newest
   below the active one; in-memory, so after a server restart it falls back to the lower-number rule).
5. **Thread hand-off.** The world is !Send: connection threads parse/authenticate and queue jobs; the host thread runs them in
   `AdminServer::poll` (once per tick, 8 jobs max, before the pause check in single-player). `activate` therefore takes effect for the very next chunk.
6. **chunks(area)**: chunk coordinates, at most 256 per request, chunks that exist nowhere are left out. A loaded chunk is sent as a save would
   write it (`saved_chunk_root`, source "memory"), else read from the region storage ("disk"). Payload = gzip NBT root per chunk, in list order.
   Not for the app's previews yet (C5 uses it).
7. **events** is a poll (`events{since}` -> `last` + list): connect, publish, activate, `chunks` (loaded counts per stamp, sampled every 20
   ticks when they changed), error. 512 kept. No server push.
8. `world_info.bounds` is the fixed 0..255 until phase D. Version names come from the stored configs (cached).
9. **App.** Worker thread owns the client (UI never blocks); polls events + world_info every 2 s. Connecting replaces the document with the
   active version (confirm-if-dirty is NOT asked at connect from the command line; the button path asks). A document the server stores as a version
   counts as saved. Disconnect keeps the document. Env hooks: `MC_STUDIO_SERVER`, `MC_STUDIO_LIVE=publish|activate`, `--server <path>`.
10. Server Manager: the "World Studio" button sits under the World Gen preset row (shown with `worldgen=true`), enabled while the server runs;
    it needs `mc-world-studio.exe` next to the manager (or in target/release). Packaging scripts do not ship it yet: not done here.

Left: packaging `mc-world-studio.exe` with the manager; the chunk frames in the preview (WG-C5); push events instead of polling.
