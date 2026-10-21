## D-pending: STRUCTDAT - structure saved data (data/<Name>.dat) written and read; idcounts.dat written at id handout

**What.** `StructureFeature.saveStructure` / `loadSavedData` ported: each feature keeps `SavedFeatureData.features` ("Features" compound,
key "[x,z]" -> `StructureStart.toNbt`), dirty after a start is made or post-populated; `host::save_structures` writes the dirty ones as
`data/{Mineshaft,Village,Stronghold,Temple,Fortress}.dat` (gzip, `{data:{Features:..}}`; the Nether's fortress goes to the overworld's
`data/` because `ReadOnlyServerWorld` shares the overworld's `SavedDataStorage`); `host::load_structure_files` reads them before the
spawn area is generated and rebuilds the starts with `StructureStart::from_nbt` / `Piece::from_nbt` (every registered piece id; a
`readNbt` per class in each `structure/*.rs`). `idcounts.dat` is written by `World::saved_data_count_map` when the id is handed out
(`World.id_counts_file`), no longer in `save_maps`.

**Vanilla quirks kept.** Loaded Features are re-saved as read (entries without ChunkX/ChunkZ stay); a loaded start's map order comes from
the compound's HashMap order (bucket collisions differ from creation order); `getPotentialPositions` of strongholds is empty when no
`isFeatureChunk` ran (all starts loaded), so `findNearestPosition` then returns null instead of panicking; a loaded stronghold start
piece has no `endPortalRoom`, so its centre is its own box's (relevant once the COV3e `center_pos` fix lands: the loaded start must
use `None` for the portal room). Unknown start/piece ids (vanilla keeps a null that crashes later) and `SHRT` (never created) panic.
A world with `generate-structures` off never reads the files (the original never asks the features).

**Evidence.** `oracle_structdat` (mc-server; ScenarioStructdat, seed 3, 380 ticks): dirty flags before 4 saves, the gzip bytes of every
file identical, the starts of each feature after two reloads (original: features cleared, files re-read) in map order, both
connections' packets and entity states identical while the temple and stronghold starts are populated from the pieces read back,
`idcounts.dat` right after each map is made. `oracle_structdat_roundtrip` (mc-core): every start of struct{default,large}.golden and
worldnether.golden read back and written to the same bytes. Fortress persistence is covered by the round trip only (no Nether trip).

**Alternatives.** Lazy loading at first use (as vanilla): rejected, eager load before generation is equivalent as nothing reads the
map earlier. Writing idcounts.dat also at save: dropped (vanilla writes only in getNextCount).
