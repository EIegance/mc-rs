# studio-fly-rd: fly-through view distance and client game folder (2026-11-18)

World Studio, `crates/world-studio/src/flythrough.rs` + the Generate menu in `main.rs`.

- `server.properties` of the throw-away world now has `view-distance=N` (the server default 10 capped the client's render distance).
- Control "Fly-through view distance" in the Generate menu (drag value, 3..=80 chunks, the server's own clamp: `MAX_VIEW_DISTANCE` 80 in
  mc-server settings; below 3 `ChunkMap` refuses). Saved in the studio's state file (`studio-fly-view-distance`).
- Default (nothing saved): 16, or the client's saved `render_distance` (game folder's `rust-extensions.txt`) when larger, limited to 80.
- Far ring NOT used: `max-lod-render-distance` only sends chunks a save already holds; a throw-away world holds none, so values above the
  real chunk cap are not needed (the cap is 80 = the slider's end). Real chunks are generated out to N, so 64+ is slow / memory heavy (tooltip says so).
- Client game folder: the launcher's Rust client folder when it exists (`<install>/data/client-rust` in an installed suite, else
  `<project>/run/client-rust`), else a persistent `<APPDATA>/mc-world-studio/flythrough-client`, else `<temp>/mc-world-studio-flythrough-client`.
  Never a folder of the throw-away world, so options (render distance, keys, video) persist. `--stats-dir` stays the throw-away `stats`.
  The old code only checked `run/client-rust`, so an installed suite (`data/`) always fell back to the world's folder.
- New dependency: world-studio -> mc-update (only `suite::installed_data_dir` / `INSTALL_INFO`).
- No COMPAT bump (no packet, id or world-format change).
