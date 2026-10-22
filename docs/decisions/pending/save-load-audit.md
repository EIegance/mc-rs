## D-pending: save/load round-trip audit (hard rule 3) - a differential NBT fuzz of every saved structure; every gap found fixed or listed

**What.** `ScenarioNbtfuzz` (suite `worldnbtfuzz`, `oracle/java/server-src/oracle/`) gives the original ~6000 inputs per capture: for every
entity key (56), block entity id (19), item stacks, a fresh `ServerPlayerEntity`, `WorldData`, `SavedScoreboardData`, `SavedMapData`,
`SavedVillageData` and chunks (`AnvilChunkStorage.loadChunk` + `writeChunkToNbt`) the NBT the object writes, plus every tag its reader reads
that a default write omits (`tools/scripts/nbtfuzz_table.py` reads them out of the decompiled `readCustomNbt` / `readNbt` chain), plus
modifiers on attributes, then perturbed (leaf values from a pool around the original, tags removed; `SALT` picks another draw). The original reads
each input and writes it again (`rt <cat> <key> i:<variant> x:<in> ok|null|crash x:<out>`, `rtcrash` says why it threw); the port reads the same
bytes and must write the same bytes (`mc-core/tests/oracle_nbtfuzz.rs`; the entity Randoms are reset per input like `resetEntityRandoms`).
Since the output is byte-identical to what the original writes from the same file, the original loads the port's save exactly as its own.
Second test: the chunks through the world (`RegionStorage` -> `World::load_chunk` -> `saved_chunk_root`: entities made, `Riding` chains, ticks).
Static side: `tools/scripts/nbt_audit.py` (tags per class from the decompiled source), `nbtfuzz_coverage.py` (writer tags no output held).
**Evidence.** `nbtfuzz: 6041 inputs compared (6041 identical), 59 the original crashed on` and `32 inputs (32 identical)` for salts 0, 1 and 2.
Inputs the original throws on (a modifier with no name or operation 3, a villager offer of an item that does not exist, a map whose colour array
is short) are not compared. Tile entities, item stacks, chunks, villages, level.dat, scoreboard, maps: no gap at all (the earlier covsm, bentnbt,
structdat tests had covered the vanilla-written shapes).

| class | tag | vanilla | ours (before) | impact |
|---|---|---|---|---|
| Player (PlayerEntity.read/writeCustomNbt) | Attributes[generic.attackDamage] Base + Modifiers | restored to the attribute | read into a mob's `LivingBase`, dropped: Strength / Weakness keep running after a relog with no attack change, next save loses the modifier | **vanilla-reachable, fixed** (`player_save_attributes`) |
| Player | playerGameType, abilities | `GameMode.byId` (-1..2, else survival) then `apply(abilities)` | raw int, abilities as read | login path re-applied it; fixed in `read_player` |
| WorldChunk.addEntity | Entities[] with a Pos outside the chunk | stays in the loading chunk ("Wrong location!") | moved to the chunk of its position | edge case (stale entity at save), fixed (`add_loaded_entity_in`) |
| LivingEntity | Attributes[generic.maxHealth].Base | raw double (the clamp is on the computed value) | f32 of the clamped value unless a modifier was there | editors only (vanilla bases are exact in f32), fixed (`max_health_base`) |
| LivingEntity | Attributes[name] unknown for the entity (attackDamage on a pig) | ignored | created and written | fixed |
| LivingEntity | Attributes[..] twice / Base equal to current (-0.0) | modifiers added on top, `setBase` no-op | replaced / set | fixed |
| LivingEntity | AbsorptionAmount < 0, HealF/Health (-0.0, > max), `(short)ceil(health)` | `setAbsorption` clamps at 0; `MathHelper.clamp`; d2i then narrow | no clamp; `clamp` on -0.0; saturating short | fixed (`java_short`, `attribute_value`) |
| Slime / LavaSlime | Size, Health, maxHealth Base | `(byte)size` in the watcher, base `size*size` int | int size, f32 health | fixed |
| Enderman carried, carriedData; Ocelot CatType; EntityHorse Type; Sheep Color | `(byte)` / `& 15` in the watcher | raw int | editors only, fixed |
| EntityHorse | horse.jumpStrength Modifiers; SaddleItem / ArmorItem / Items stack size | kept; `SimpleInventory.setItem` cuts to 64 | dropped; not cut | fixed (jump modifiers are saved and used by the jump, not sent in packet 44) |
| Arrow | `player` (1.5 saves) | pickup = player ? 1 : 0 when `pickup` is missing | ignored | **real old-save case**, fixed |
| Villager | Offers: `buyB` of an unknown item, Offers with no Recipes | no second payment; no offers | panic | fixed (a primary / result of an unknown item still panics: the original crashes at the next save) |
| MobSpawner / MinecartSpawner | SpawnPotentials[].Properties | always written (empty compound if absent) | omitted when absent | fixed |
| every non-living entity | Air; Rotation pitch of Item, FallingSand, PrimedTnt, XPOrb, EnderCrystal, Painting, ItemFrame | kept, sent in the synced data | fixed 300 / 0 | editors only, fixed (`EntityBase::air`, `pitch`; tracker sends Air) |
| Bat | BatFlags bits 1-7 | kept | bit 0 | editors only, fixed |
| ThrownPotion | Potion.id | the stack's item | always 373 | editors only, fixed |
| Scoreboard | PlayerScores[] order of one owner's objectives | `HashMap<ScoreboardObjective,..>`: identity-hash order, differs run to run | n/a | compared sorted, not a gap |

**Left (no fix), for NOT_PORTED.** `Giant` (id 53): read as unknown, kept verbatim, never simulated (no survival source). `LeashKnot`: the
original never saves one (`writeNbtIfNotMount` false). Entity ids the port does not know are kept verbatim (D144; the original drops them with
"Skipping Entity with id"), as are damaged entity tags (the original crashes). `level.dat` with `version != 19133` (Alpha / McRegion conversion)
is refused. `idcounts.dat` keeps only `map` (vanilla has no other key). The dedicated host writes no `session.lock`. Not fuzzed: a sleeping
player (`Sleeping` true needs a bed; `sleepquit` covers it), a player's `Riding` chain and a mob's `Leash` resolved after the load (scenarios
`ridelogin`, `b4qleash`), the item stacks' tags as the game reads them (enchant, fireworks, book: gameplay suites), client files (`servers.dat`,
`options.txt`). Vanilla has no `LightPopulated` / `V` chunk tag in 1.6.4 (chunk tags: xPos zPos LastUpdate HeightMap TerrainPopulated
InhabitedTime Sections Biomes Entities TileEntities TileTicks - all identical).

**Alternatives.** Hand-written round-trip tests per class (rejected: the 56 entity readers each have byte-cast and default quirks only the original
shows). A whole-world save by the original reloaded in a second JVM (rejected for now: the per-record and per-chunk comparison covers the same
code with far more states; the region container is byte-identical by D18).
