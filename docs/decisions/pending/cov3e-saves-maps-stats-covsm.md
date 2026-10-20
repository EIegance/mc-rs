## D-pending: COV3e - saves, maps and stats coverage (cov3e, statsfile, structtemple); two divergences fixed

**What.** Three new oracle probes, all with a differential test; two vanilla divergences found by them and fixed.
- `cov3e` (`ScenarioCov3e`, 440 ticks, view distance 3): an operator in creative flight holds a scale 0 map and teleports 100 to 300 blocks
  off its centre on one axis and on both (every clamp of `SavedMapData.addDecoration`'s far marker, type 6), 400 blocks east (beyond 320
  pixels: the marker is removed) and back. `SavedDataStorage.save()` at four moments: the test compares the dirty flags before and after and
  the bytes of `data/map_N.dat` (gunzipped) and `idcounts.dat` with what the port's `host::save_maps` (now `pub`) writes. Then the nearest
  stronghold is asked twice (`strong`, `strong2`, and every start of the feature with its pieces: `sstart`, `spiece`) and an eye of ender is
  thrown twice from inside the chunk of a stronghold start. `4179 packets in 440 ticks identical`.
- `statsfile` (`StatsfileProbe`, client jar, reflection on `PlayerStats`): 211 file texts through `PlayerStats.deserialize` (escapes, number
  forms, keys, duplicate fields, entry order, mistyped members, unknown statistics, comments, white space ...) and 9 `serialize` calls.
- `structtemple` (`StructtempleProbe`, no world): 40 desert pyramids, jungle temples and witch huts each from a seeded Random, with every
  combination of their "placed" flags and a height read back (`StructurePiece.toNbt`); no other suite holds a desert pyramid.

**Fixed (vanilla-exact).**
1. `StructureFeature.findNearestPosition` takes `piece.getCenterPos()` of the first piece; `StrongholdPieces.Start` overrides it with its
   `endPortalRoom`'s centre. The port used the start piece's own bounds: an eye of ender thrown where a stronghold start already exists flew
   at the stairs 30 blocks from the portal room. (`Piece::center_pos`, `StrongholdPiece::portal_center`.) Evidence: `strong` (807,42,464) vs
   the port's (836,45,436) before the fix, the same start and pieces.
2. `PlayerStats.deserialize` read the file with a lax JSON reader. argo's `JdomParser` (read from the bytecode of `argo-2.25_fixed.jar`) differs:
   the document must start with `{` / `[` at once (no leading white space; anything else is an empty map), numbers follow a strict grammar
   (`03`, `-`, `1e`, `1.e3` are syntax errors; a `.` after a number reads as an exponent), `\u` takes four characters through
   `Integer.parseInt(s, 16)` (a sign and other scripts' digits accepted), `Integer.parseInt` accepts digits of other scripts, a repeated field
   keeps the last value, and `getFields().entrySet().iterator().next()` is the first entry of a `new HashMap(hashMap)` copy, not the first in
   the file. New `mc-core/src/stats_json.rs`; 211 cases identical (`oracle_statsfile`).

**Unreachable (left uncovered).** `PlayerStats.tickUnsent` (`stats.rs`): its only caller `StatsSyncer.tick` reads the field `unsentStats`, which
nothing in the game ever assigns (always null). The port loads the unsent file in the constructor, as vanilla does.

**Open (not done).**
- The original writes `data/Mineshaft.dat`, `Stronghold.dat`, `Temple.dat`, `Village.dat` (`SavedFeatureData`: every start as created, saved
  by `StructureFeature.saveStructure` at creation and after population) and reads them back (`loadSavedData`); the port keeps starts in
  memory only and regenerates them. The `dnames` records of `worldcov3e.golden` show the files. The desert pyramid's `hasPlacedChest*`
  lines of `TemplePiece::to_nbt` are covered by `structtemple`, but no game path writes them yet.
- `SavedDataStorage.getNextCount` writes `idcounts.dat` at once when a map id is handed out; the port writes it with the maps at the next
  save (`host::save_maps`). The files agree at every save; only a crash between the two differs.

**Alternatives.** Covering `find_nearest_position` with a unit test of the new accessor only (no probe): rejected, the divergence needed the
original's answer. A larger stats table with random texts: the 211 hand-made cases already hit every branch of the reader.
