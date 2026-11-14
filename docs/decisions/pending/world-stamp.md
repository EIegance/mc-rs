# WORLD-STAMP: warn when a world comes from a newer build (user 2026-11-13, "warn only")

- level.dat `Data` gets `mcrsBuild` (VERSION file, e.g. 0.7.11) and `mcrsBuildCommit` on every save, when the setting is on. Older builds of
  ours and vanilla read by key and ignore them. Worlds without the tags (every world before this build) never prompt.
- Setting `world_newer_warning` (registry, World Rules page, default ON, NextWorld) = server key `world-newer-warning` (SP switch and dedicated).
  Off: no stamp written (the file is the vanilla bytes: the oracle tests build their `HostConfig` with it off) and no question/warning. Decision:
  one switch for both stamping and warning, so "off = vanilla" holds; turning it off for a while leaves worlds unstamped (an older stamp stays
  in the file only until the next save, which drops it).
- Dedicated key `refuse-newer-world` (default false, Server page): the server stops at the start instead of logging. Needs the warning on.
- Single-player: Select World asks (Open / Back) before starting a world a newer build saved; double click and Play go through it. The
  text names the version and says "Back it up first": there is no Backup button in the game's world list, only the Server Manager's, so the hint is generic.
- "Newer" = the stamped VERSION compares greater than this build's VERSION as MAJOR.MINOR.PATCH numbers (`mc_update::build_stamp`). The commit is
  informational: its baked value is read when `mc-update`'s build script runs (not re-run per commit), `MC_COMMIT` overrides it.
- COMPAT not bumped: the tags change nothing a client needs to update for.
- Only `host::write_world` stamps (the running world's saves). Worlds written by Studio / launcher tools are not stamped.
