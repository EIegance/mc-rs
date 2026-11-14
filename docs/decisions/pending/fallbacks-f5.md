# fallbacks F5 (world file)

- Written on every save and at world creation, not on every world open: writing at open would create the `mcrs` folder of a world that is only being looked at (and a not-yet-existing new-world directory).
- An older build re-saving a world writes its own table AND keeps the file's rows for ids it lacks (so rollback then roll forward loses no declaration); `compat` / `build` are the last writer's.
- Block stand-ins in the file must be vanilla blocks (<= 173) and ids above vanilla; item `to` may be -1 (not sent). Bad rows are skipped, not fatal.
- No `entities` map (see SPEC "F5 as built"). New dependency: `serde_json` in mc-core (already in the lock file).
- No COMPAT bump (the file is not a packet or a world-format change an older build must refuse: older builds with F1-F5 read it, older ones ignore it).
- F6 note: the rollback test can write a file with `world_file::render` for ids 241 / 2350 and open the world with `Host::open` (it calls `install`).
