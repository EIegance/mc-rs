# lod-world-id: the server's world identity stamp keys the client-built LOD cache

Finding (6) of `U:/mcwt/reports/lod-keep-review.md`: a server world reset with the same seed and config kept showing the old builds.

- **Stamp**: `mcrs-world-id.txt` in the server's world folder (16 hex digits, random, made on the first `MCRS|Gen` send for a world that has none, so
  worlds from before get one too; a deleted or reset folder gets another). Not in `level.dat` (a level.dat rewrite on every save, and the single-player and
  server paths both have the folder; a file is the same pattern as `lod/uid.txt`).
- **Wire**: appended to the `MCRS|Gen` whole message (the `SeedInfo` wire form) as `WID1` + u64, after the deflated config. No new channel or packet kind:
  an older client's zlib read stops at the stream end and ignores the trailer; a client reading an older server's message finds no marker and gets `None`.
  COMPAT 43 -> 44 (changed payload; renumbered at integ-b22, main was already 43). No version kick.
- **Key**: `SeedInfo::world64()` (the `client-built-<key>` folder name and the "another world" reopen check) folds the id in when present; with none it is
  byte-identical to before. `lineage64` and the section `stamp` do not use it (config identity stays the config's).
- **Single player**: `SeedInfo::from_save` reads the file when present, so the single-player info carries the same stamp. Its LOD cache lives inside the
  save folder, so a reset world already starts with no cache; the stamp has no effect on its key.
- **Old caches**: a server that starts sending a stamp makes the first join create a new `client-built-<key>` folder (the unstamped one is not reused:
  it may hold the old world); the old one is pruned by the launcher's 30-day age prune.
- A world with no folder (tests, in-memory) sends no stamp.
