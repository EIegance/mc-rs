# WG-B6: World Studio "Fly through" - decisions

New `world-studio/src/flythrough.rs`; toolbar button, "Keep world" box and a status text in `main.rs`.

1. **Throw-away world** = `<temp>/flythrough-<pid>-<nanos>/{world,files,stats}`. `world/` gets `worldgen/` (via
   `WorldGenStore::create`: the draft is version 1, active) and a `level.dat` (`NewLevel::to_bytes`: seed of the map, creative,
   the base's generator, spawn = picked block column, y 64). A `level.dat` makes `mc_serve` take its "existing world" path, which
   opens the `worldgen/` folder and puts the player at the spawn (surface found by the server, +-5 blocks of random offset: spawn
   protection 0). `files/server.properties` switches `worldgen=true`, `gamemode=1`, `force-gamemode`, loopback + free port,
   `spawn-monsters=false`, `allow-flight`. The user's own server/launcher files are never touched.
2. **Spawn point** = the map's picked spot, else the map's centre. Seed = the map's seed (the opened world's seed for a world).
3. **Programs** are found next to the studio exe, then in a `target/release` above the exe / the working dir / the source tree
   (`MC_STUDIO_SERVE`, `MC_STUDIO_CLIENT` override); `client.jar` as the atlas does (`vendor-private/1.6.4`). A missing one is one
   message naming what to build; nothing starts.
4. **Client** is started as the launcher starts it: `--user` (focus), the launcher profile's name (`run/launcher.json` `username`,
   else "Player"), game folder `run/client-rust` with its `rust-extensions.txt` when they exist, `--stats-dir` inside the temp world
   (a fly-through never writes the profile's statistics). The player is made an operator on the throw-away server (`--op NAME`).
5. **Ending**: client exit code 0 = normal; a non-zero client exit or a dying server is a red status with the last output lines.
   The server gets `stop` (saves, 20 s), then is killed; the folder is deleted (retries: Windows holds files a moment) unless
   "Keep world" - then the status shows the path. Closing the studio stops everything (`Session::drop`).
6. **Test hook**: `MC_STUDIO_FLY_SHOT=<png>` starts a background fly-through (client without `--user`, `MC_NO_FOCUS=1`,
   `--screenshot`), then closes the studio; for the screenshot check and bgproc.

Left: stale `flythrough-*` folders after a studio crash are not swept; the Server Manager / launcher do not offer the button; a
fly-through does not follow later edits (start it again).
