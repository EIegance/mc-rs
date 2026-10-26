# WG-A4: per-world worldgen folder, stamps, biome registry, Create World preset (decisions)

- Code: `mc-worldgen-config/src/store.rs` (folder, versions, `GenStamp`), `biome_registry.rs`; `mc-core/src/worldgen_ext.rs` (glue);
  `ChunkSource::{gen_stamp, switch_config}`; `Host::{worldgen, publish_worldgen}`; `server::start_with_config`.
- Folder = plan section 5 minus `frontier/`, `blend/` (phase C). Version 0 is the world's STARTING config (the chosen preset), not always
  vanilla; later versions are numbered 0001... `active.txt` holds the stem `0001-<hash>`. Same hash = same version (add is idempotent).
- Stamp: Level tag `MCRS.Gen` = compound `{Config: String (16 hex), Engine: Int}`. Written only when the chunk has one: an
  unstamped chunk saves byte-identically to before. A missing/malformed tag loads as "no stamp" (never fails a chunk).
- Stamping rule: every chunk the overworld source GENERATES gets the active stamp (also when the active config is vanilla, so a
  worldgen world is uniformly stamped). Loaded chunks keep theirs. Nether, End and superflat are never stamped.
- Existing world without a folder + extension on: left alone (vanilla, nothing written). The folder is made only for NEW worlds
  (Create World on the client; a missing level.dat on the dedicated server). Adopting the folder for an old world is the app's job (B).
- Extension off: the folder is ignored (vanilla config, no new stamps; saved chunks keep their stamp).
- A damaged/newer folder REFUSES the world (`Host::open` Err), never silently generates vanilla.
- Preset vs level type: `vanilla` = the level type's own vanilla config (Large Biomes + vanilla stays large); any other preset is used
  as-is with its own layer stack (so rare-diamonds on a Large Biomes world is default-size biomes). Superflat: no folder.
- Population of a chunk uses the source's CURRENT config, not the stamp's (blending / per-stamp config come with phase C).
  `switch_config` rebuilds the generator, drops the terrain prefetch queue, keeps structure starts (stronghold ring positions, once
  computed, stay).
- No hot reload of `active.txt` yet: `Host::publish_worldgen` is the API the admin socket (B5) will call; tests drive it.
- Settings: `world_gen` (Gameplay, Next World, default off; integrated server key and `server.properties` key `worldgen`) and the
  dedicated `worldgen-preset` (new Server Manager page "World Gen", shown only with `worldgen=true`). New `PageId::WorldGen`
  (dedicated-only) because the Server page already holds twelve rows. Create World shows "World Gen: <preset>" in More World
  Options only with the extension on (hard-coded English like the other extension UI).
- Biome registry: vanilla ids 0..22 fixed (snake_case names), custom from 40, max 254 (255 = "not computed"). Nothing registers custom
  biomes yet; `WorldGenStore::register_biome` is ready, `custom_ids()` feeds the validator `Context`.
