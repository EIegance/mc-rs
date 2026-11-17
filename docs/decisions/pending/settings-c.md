# settings-c (settings audit C + update audit slice A), decisions made without asking

User answers implemented as given (2026-11-16): join a newer server at once with a chat line, "Always update automatically" downloads in the
background and installs at the next start, Shift-Click to Grid is the player's own client setting, Illumination / Smooth Mob Movement follow the
server on servers, single player is capped like a dedicated server (Server View default 20, far ring + LOD past it, `max-lod-render-distance` 80).

Open choices I made (closest to the spec):
1. **In-game Update/Cancel screens are gone** (`PromptScreen`, `DownloadScreen` deleted; the server list no longer says "Update required"). The only
   in-game action is the chat line and, with `update_auto`, the background download (`server_update::spawn_background`). `update_auto` stays a file-only
   row (the Gameplay page is full) and the launcher's Play check keeps its own checkbox; there is no in-game switch for it any more.
2. **Install at the next game start = the launcher applies the staged bundle at its next start** (`update_cli`, `pending_at`): the game does not start
   the launcher itself. A folder the player cannot write (Program Files) gets no download, only "update from the launcher" (update finding 8).
3. **Smooth Mob Movement on a server:** the client always lists `MCRS|Prec`; its `Entities::smooth` (the wall-snap body rule) turns on with the
   first exact-position payload, so it follows what the server actually sends. No new `MCRS|Ext` bit, no COMPAT bump.
4. **Illumination on a server:** the cones follow `illum::active()` (the server's announcement; in single player the world's switch) only.
5. **Shift-Click to Grid:** the registry row is now a Live client row without a server key; the single-player server always serves the button.
   The dedicated server still reads a hand-written `craft-shift-into-grid=false` (not in the Server Manager any more).
6. **Single-player view = min(Server View, Render Distance)** (3..80), live for both (pipe request each frame, `ChunkMap` resize like 1.8's
   `setPlayerViewRadius`, all dimensions at their next tick). With Far Chunks off there is no ring: past the view only Distant Terrain draws.
   Server View default 10 -> 20; a dedicated server keeps 10 (`SERVER_DIFFERENCES`). The GL renderer now also uses min(view, its preset's chunks).
7. `cleanup_old` restores the highest-numbered `X.exe.oldN` when `X.exe` is missing; the in-game updater's failure starts the client again with
   `--update-failed "<reason>"` (no `--connect`); the client shows it on a "The update failed" screen over the title.

Not done (outside this slice): swap journal, launcher close guard (update slice B), settings-audit packages A and B items.
