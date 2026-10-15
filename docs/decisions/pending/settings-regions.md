## D-pending: server.properties and level.dat as vanilla; region storage that cannot lose a region (review 3.2, 3.3)

**What.** (A) `mc_serve` reads server.properties as `DedicatedServer.init()` does: `mc_server::properties` is
`java.util.Properties` + `ServerProperties` (Latin-1 `load`, a missing key written back with its default and saved, `store`
in JDK 8 `Hashtable` bucket order), `mc_server::settings` the reads in vanilla order. `level-seed`: empty or 0 -> `new
Random().nextLong()` (seedUniquifier ^ nanoTime), a `Long.parseLong` number, else `String.hashCode()`; `--seed` still wins.
Now honoured: server-ip, spawn-animals, difficulty (and the hardcore rule), generate-structures, gamemode (every start, as
`loadWorld` does), level-type (default / largeBiomes / default_1_1), generator-settings, level-name, white-list (persisted by
`whitelist on|off`), op-permission-level, plus the ones already read. Refused at start with the line to change (exit 1):
spawn-npcs=false, texture-pack, force-gamemode=true, player-idle-timeout!=0, enable-query/rcon, allow-nether=false,
enable-command-block, max-build-height!=256, hardcore=true for a new world, level-type=FLAT, gamemode=-1; a level.dat whose
`version` is not 19133 (vanilla converts such a world). online-mode=true only warns (offline accounts, rule 4); a missing
online-mode is written as false, a missing level-name as `world-rs` (this server's gitignored folder; vanilla: true / `world`).
level.dat: a re-save writes what `WorldData.writeNbt` writes - `LastPlayed` = now, `SizeOnDisk` kept (the original never sets it),
`generatorOptions` kept, `LevelName` = the name the server was given, `version` 19133 - through `level.dat_new`.
**Review 3.2 was wrong about `Player`:** a dedicated server saves with `getSingleplayerData() == null`, so vanilla writes no
`Player` compound and keeps no unknown tag; the original is the oracle (`check_leveldat_export.py`).
"default" read with `generatorVersion` 0 is the 1.1 generator (`default_1_1`); `generator_type` ignored the version before.
(B) `RegionStorage`: a read error other than NotFound panics with the file name (was: empty region, overwritten at the next
flush); a file written through `<file>.tmp` + fsync + rename (same bytes); `new RegionFile` throwing (damaged sector table) =
no chunks, saves into it dropped and printed, file untouched (`loadChunkFromStorage` catches it in the original); at 256
open files all are written (if changed) and dropped (`RegionIo.getRegionFile`); `entity_add_log` keeps the newest 65536.

**Why.** A friend's `level-seed=glacier` gave seed 3; `whitelist on` was lost at restart; a vanilla world's level.dat got
`LastPlayed = 0`; a sharing violation or a crash during `fs::write` lost regions; the maps never shrank.

**Alternatives.** Read the 11 properties by hand (what was there): no file completion, no order. Keep `Player` (the review's
claim): refuted by the original. Silently ignoring unported properties: against the "panic, never approximate" rule.
Evicting without writing: loses changes (a test found the first draft dropping a dirty mark).

**Evidence.** `tools/java/PropOrder.java` under zulu8 gave the `Hashtable` order and the stored text (unit tests copy them);
`check_properties_export.py`: six server.properties (seeds empty/0/number/word/too big, clamps, bad numbers, LargeBiomes) on the
original and on mc_serve -> same seed, level.dat fields, property values and line order, and `whitelist on/off` in the file;
`check_leveldat_export.py`: patched level.dat (SizeOnDisk, generatorOptions, generatorVersion 0, name, Player, unknown tag)
re-saved by both -> identical tags; `check_world_export.py` passes (its "Stopping the server: saving" assert was stale: the
console says "Stopping the server"). Unit tests: properties 7, settings 6, level resave 3, region_safety 6, add log 1.
Not done: `setidletimeout` does not persist `player-idle-timeout` (unenforced); `check_unported_entities.py` has the same stale assert.
