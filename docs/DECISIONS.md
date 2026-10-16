# Decisions

Non-obvious decisions, newest last. Each entry: what, why, alternatives considered.

---

## D1. Deobfuscation toolchain: Ornithe data + our own scripted pipeline (not RetroMCP, not Ornithe Loom)
**Date:** 2026-10-09

**What.** `tools/scripts/setup_reference.py` builds the reference from Mojang's own downloads using:
Ornithe **feather** gen2 names (`1.6.4+build.2`, Tiny v2), Ornithe **raven** (exceptions), **sparrow**
(generic signatures) and **nests** (inner classes), FabricMC **tiny-remapper**, and **Vineflower** to decompile.

**Why.**
- RetroMCP-Java (v1.2, the brief's assumption) **does not support 1.6.4**; its newest release version is 1.5.2.
- Ornithe's data is clean-room and permissively licensed, and is the same lineage the mod loader work will study.
- Ornithe's Gradle/Loom dev environment launches the game through a Fabric-style loader that injects code.
  We use only the mapping/metadata data so the reference runs *nothing but* game code.

**Alternatives.** Legacy Fabric yarn (1.6.4 builds marked unstable); original MCP 8.11 (Python 2, archived,
restrictive license); writing a RetroMCP version entry (still needs mappings from one of the above).
The RetroMCP jars in `tools/` are currently unused.

## D2. Use Mojang's current server.jar (2014-04-01 repack) as the server oracle
**What.** Mojang serves a 1.6.4 server rebuilt on 2014-04-01 (`050f93c1…`). The original 2013-09-19 server
(`0deb0861…`) is only on community archives.
**Why.** Verified: all **classes are byte-identical**. Only 3 text resources differ, by line endings (CRLF vs
LF): `achievement/map.txt`, `assets/minecraft/lang/en_US.lang`, `font.txt`.
**Alternative.** Fetch the 2013 jar from Omniarchive; only worth it if a test ever depends on those files' bytes.

## D3. Toolchains: Zulu 8 for the game, Java 17+ for build tools
**What.** Game compile/run always uses the project-local `tools/jdk/zulu8` (Azul Zulu 8.0.504, portable zip,
SHA-256 verified). Build tools that require newer Java (Vineflower 1.12, Ornithe tools, signature-changer) run
on `java` from PATH (Zulu 25 here) or `MCR_TOOL_JAVA`.
**Why.** CLAUDE.md: Java 8 for anything matching the original runtime; newer JDKs are fine for tooling.
The user had installed Zulu 25 system-wide; Zulu 8 is kept project-local so the system Java is untouched.

## D4. Restore stripped metadata before decompiling (exceptions, signatures, nests)
**What.** raven + sparrow are applied to the *official* jar (attributes only), then remap, then nests are applied
to the *named* jar (nests file translated official→named by our script). Condor (generated LocalVariableTables)
was tried and **rejected**: it raised compile errors from 183 to 707 because its LVT types are too loose.
**Data fixes.** sparrow `1.6.4+build.1` references three classes by stale feather names
(`world/saved/SavedData`, `entity/XpOrbEntity`, `client/resource/metadata/TextureResourceMetadata`);
`SIGS_FIXUPS` rewrites them to official names (`all`, `oa`, `bkw`) and the script fails if any other unknown
Minecraft class appears.

## D5. Widen package-private/protected to public in the named jar (never private)
**What.** `tools/bytecode-tools/src/AccessWidener.java` makes package-private and protected classes, fields
and methods public. Private members and `<clinit>` are untouched.
**Why — this is a fidelity requirement, not a convenience.** In the obfuscated jars nearly every class is in the
default package, so package-private members are shared and **package-private methods override each other**.
Remapping spreads classes across packages, which would silently break those overrides (wrong method runs) and
cause `IllegalAccessError`s. Widening restores the original linkage exactly. Private stays private because
widening it could create overrides that never existed. Also fixes ProGuard's JVM-legal-but-not-Java-legal
weakened overrides (e.g. original `MinecraftServer.tick()` is public, `IntegratedServer`'s override protected).
**Verified.** `verify` stage: named jar vs pre-widening jar with `--ignore-access` → all methods identical.

## D6. Recompile with `-source/-target 1.7` on JDK 8 (originals are Java 6 bytecode)
**Why.** Vineflower emits diamond operators (Java 7 syntax). `-source 1.8` was avoided because Java 8's
generic inference can resolve overloads differently. Vineflower pattern matching and switch expressions are
disabled for the same reason.

## D7. Hand fixes are stored as patches in gitignored `vendor-private/patches/`
**What.** Decompiled sources need small fixes to compile (75 client / 56 server patches). They are one
unified diff per file, regenerated with `setup_reference.py diffpatches` and re-applied by `decompile`.
**Why gitignored.** Patches contain fragments of decompiled Mojang code (CLAUDE.md rule 3). Consequence: a fresh
clone cannot rebuild the reference without these files. **Open question for the human:** may patches be
committed to this private repo, or should they be stored elsewhere (e.g. a private archive)?
**Fix rules used.** Only type-level changes (casts to a collection's own static type with generics added,
`String` instead of inferred `Serializable`, `final` on captured parameters, explicit array casts, missing
`throws` on methods whose callers catch IOException). Each was checked against the original bytecode where
semantics could differ; e.g. `ResourceMetadataSerializers` needed a `(Type)` cast because the decompiled call
would otherwise bind to a **different `Gson.fromJson` overload**.

## D8. Known unavoidable deviation: server `LocalConnection` gains a constructor
The server jar's `LocalConnection` has no constructor at all (ProGuard stripped it; only the integrated server
creates one). Java source cannot express a constructor-less class, so the recompiled class gets a default
constructor and its two final fields get `= null`. Dead code on the dedicated server.

## D9. Fidelity is judged by bytecode comparison now, oracle tests later
`setup_reference.py verify` compares, method by method:
1. remap round-trip (named → official) vs Mojang's jars: must be **100% identical** (it is);
2. widened vs unwidened named jar ignoring access: must be identical (it is);
3. recompiled classes vs named jar: reports identical / flow-only / ops diffs.
"Flow-only" ignores local loads/stores and jumps, so it **cannot** detect swapped variables or wrong branch
targets — only oracle tests (Phase 1) establish behavior for those methods.
**Correction (adversarial review, same session):** the "ops" comparison is a *sorted multiset*, so it also hides
reordered calls (e.g. two `Random.nextInt` calls swapped — would change world gen), swapped operands of
non-commutative operators and comparisons, swapped call arguments, `IFLT`/`IFLE` off-by-ones, and `IINC` on the
wrong variable. Treat every non-identical method as **unverified** until an oracle test covers it.

## D10. Decompiler narrowing bug class: `byte`/`short` locals → `int` unless the original narrows
**Found by the oracle.** The recompiled client logged `GL ERROR 1281` every frame; the original and named clients
logged none. Bisecting recompiled classes into the named jar (12 trials) isolated `WorldRenderer.reload()`:
Vineflower typed the render-chunk display-list offset as `byte`, so `var2 += 3` wrapped after ~42 chunks and
produced invalid display-list IDs. JVM locals have no byte/short type; javac only emits `I2B`/`I2S` when the
*source* declares a narrow local, so the decompiler's guess changes behavior.
**Fix.** All `byte`/`short` locals were widened to `int`; javac errors identified locals that must stay narrow
(stored to `byte[]`, passed to byte parameters); a per-method solver compiled single files to pick, per variable,
the narrow/int choice whose `I2B/I2S/I2C` counts equal the original (e.g. `LargeOakTreeFeature` really uses byte
loop counters). Decompiler-inserted casts such as anvil `(byte)(... ? 7 : size * 5)` (wraps for size ≥ 26 →
wrong repair cost) were removed. Affected areas included structure generation (jungle temple, witch hut,
desert pyramid, fortress, stronghold), silverfish AI, anvil cost, GUI rendering.
**Remaining, accepted:** `(byte)(flag ? 1 : 0)` gets an extra `I2B` under javac 8 (values 0/1 — no behavior change).

## D11. Widening must not change boxing — compare sets of differing methods, not totals
Widening a real `byte` local to `int` turned `syncedData.update(16, var)` from `Byte.valueOf` into
`Integer.valueOf`; the server crashed with `ClassCastException` when a spider ticked. The bytecode report had
shown it, but only the totals were compared (fixes outnumbered the new breakage). Rule from now on: after any
bulk source transformation, diff the *set* of `OPS` methods before/after (`reference/verify/*-ops-*.txt`) and
treat every newly appearing method as a regression until explained.

## D12. Adversarial review findings (session 1) and how they were handled
1. **Missing bridges → cave spiders rendered as normal spiders.** Vineflower `--remove-bridge` dropped three
   delegating overrides in `CaveSpiderRenderer`; javac did not regenerate them, and `verify` ignored synthetic
   methods. Fixed by overriding the `SpiderEntity` forms (javac generates the erased bridges); the class gains one
   extra method `applyScale(SpiderEntity,F)` (same dispatch result). `BytecodeDiff` now fails on any missing/extra
   *instance* synthetic method (bridges); static `access$NNN` accessors stay exempt. Result: 0/0 both sides.
2. **Shadowed captures → anvil damage would hit the wrong block.** In `AnvilMenu`'s anonymous result slot, the
   constructor parameters `x`/`y` were shadowed by the slot's inherited screen-position fields, so the decompiled
   code would damage/destroy the block at (134, 47, z). Detected because the anonymous constructor captured fewer
   values than the original; fixed by renaming the parameters (`anvilX/Y/Z`), now capturing exactly like the
   original. **Rule:** an anonymous-class constructor descriptor that differs from the original is a red flag.
3. **Anonymous renumbering hid nested classes** (`Bootstrap$5$1`); pairing now renames whole nested prefixes.
4. **`verify` could never fail on the recompiled build and was opt-in.** It is now a default stage and gates
   against an accepted baseline in gitignored `vendor-private/verify-baseline/` (OPS/MISSING/EXTRA/FIELDS lines).
   `acceptverify` records a new baseline. The session-1 baseline (396 client / 196 server findings) means
   *known, not yet triaged* — not approved.
5. **Ornithe nests data misattributes two classes** (`Sounds$1$1`, `RealmsServerList$ServerComparator`): their real
   outer instance differs from the nesting, so recompiled constructors take a different outer type. Same objects
   are reached; accepted. Worth reporting upstream.
6. Reviewer's extra checks (scratch tools, not yet in `verify`): override/no-override/static-clash relations
   identical between official and named jars (client 6,466 / server 4,663); every field/method reference resolves
   to the corresponding member (client 126,411 / server 204,668). Widening affects no reflection target.
7. Accepted for now: javac inlines constants the original read at runtime (`PotionHelper` strings,
   `Long2ObjectHashMap.loadFactor`) — class-init timing may differ; default constructors re-added to static-only
   classes ProGuard stripped (like D8). The runtime is JDK 8: its HashMap iteration order is part of "the oracle"
   as we run it; the 2013 game shipped against Java 6/7 runtimes.

## D13. Gate R: the engine is ported to Rust — oracle-first, slice by slice
**Date:** 2026-10-09. **Decided by:** the human ("rewrite the source code into ... Rust with 1-1 fidelity").
**Conditions (from PROJECT_BRIEF §4, kept):** no big-bang rewrite. Each subsystem is ported from the decompiled
reference and is "done" only when a differential test against golden data from the original bytecode passes.
**Oracle.** `oracle/java` probes run against the *named* jar (Mojang's bytecode, deobfuscated names, proven
instruction-identical to the original by `verify`). `tools/scripts/oracle.py` captures every suite twice and
fails unless the output is byte-identical (determinism). Golden files are gitignored (derived from game code).
**Crates.** `mc-jvm` = Java runtime semantics (Random, StrictMath, float remainder); `mc-core` = ported game logic;
`mc-golden` = test-only golden reader; `launcher` = the .exe. Dev profile has overflow checks ON so an
accidental non-wrapping `+` is caught in tests; ported code uses explicit `wrapping_*`.
**Port order.**
1. Foundations — **done**: `java.util.Random`, `StrictMath.log` (fdlibm), `MathHelper` + sine table, `ImprovedNoise`,
   `PerlinNoise`.
2. NBT + Anvil/region IO (byte-identical round trips against files written by the original).
3. World generation: biome layers → terrain shape/surface → carvers → structures → population/decoration
   (golden = chunk block/metadata arrays per seed and position).
4. World simulation: blocks/fluids/redstone/scheduled ticks, lighting, entities and AI, server tick loop.
5. Protocol 78 codec and server networking → **first playable Rust target: a dedicated server the stock 1.6.4
   client joins** (golden = packet transcripts and saved worlds). Launcher gains the "Rust port" build then.
6. Client: input, GUI, renderer (GL-equivalent first; Vulkan later), sound.
**Alternatives rejected.** Port everything then test (unverifiable); generate Rust from bytecode mechanically
(would carry javac/JVM artifacts, still needs the same oracle).

## D14. Launcher: Rust + eframe/egui, single .exe
**What.** `crates/launcher` → `target/release/mc-launcher.exe` (~8 MB, no runtime needed). Offline username,
build selection (Original / Named / Recompiled; Rust when playable), Play, local server start/stop with live
logs, settings in `run/launcher.json`. Servers always get `online-mode=false` (CLAUDE.md rule 5).
**Why.** Same language as the port, one small native binary, no installer. Tauri/.NET were the brief's other
suggestions; both add a second toolchain for no benefit here.
**Note.** eframe 0.36 replaced `App::update(ctx)` with `App::ui(ui)` and `TopBottomPanel` with `Panel`.

## D15. Java ↔ Rust numeric semantics (verified by the foundation slice)
- `(int)`/`(long)` casts of floats: saturating, NaN → 0 — same as Rust `as`.
- Integer arithmetic wraps in Java: use `wrapping_*` (also `/` and `%`: `i32::MIN / -1 == i32::MIN`).
- Mixed comparisons promote the int: Java `x < i` (float x) is Rust `x < i as f32`.
- Float/double `%`: same value as Rust `%`, but NaN bits differ. Java returns NaN operands *quieted*, and the
  default NaN for invalid ops (`±inf % x`) carries the dividend's sign; Rust can flip it. Use
  `mc_jvm::java_frem/java_drem`. Found by the oracle on `MathHelper.wrapDegrees(±inf)`.
- `StrictMath` = fdlibm; port the C (done: `log`, with JVM/x86 NaN bits: NaN in → quieted NaN out, negative
  in → `0xfff8000000000000`). `Math.*` is *not* StrictMath on JDK 8: `Math.sin/atan2/pow` are JIT intrinsics,
  so never reuse `strict_math` for them without an oracle suite (the game calls `Math.atan2` 63×, `Math.pow` 10×).
- The sine table uses the platform's `f64::sin`; it matches the original on this machine and is pinned by a
  hash test (`math_helper::tests::sine_table_is_pinned`) so another platform fails loudly instead of drifting.
- Rust never fuses multiply-add or reassociates finite float math; release and debug builds give identical
  results (verified: the full oracle suite passes in both). **Correction (review):** the *sign of a NaN* is
  not preserved: LLVM may rewrite negations/selects so that NaN results differ in sign (see D16).

## D16. Accepted deviation: NaN *sign* in noise results with infinite/NaN inputs
`ImprovedNoise.add` fed `±inf`/NaN coordinates produces NaN in both Java and Rust, but the NaN's sign bit can
differ (17 of 700 adversarial cases; never a non-NaN difference). Vanilla world generation only passes finite
coordinates, so this is unreachable in the game. The noise differential test treats NaN == NaN for exactly this
reason; every non-NaN value must still match bit for bit. Revisit if a code path that can reach it appears.
Source: adversarial review of the foundation slice, which also found and fixed `strict_math::log` NaN bits for
negative inputs and led to new golden cases (huge/inf coordinates, y-cell cache aliasing at y scale ≥ 256,
noise scale 0, reused buffers, extreme Perlin coordinates) and a `strictlog` suite.

## D17. `java.util.HashMap` iteration order is ported exactly, including red-black tree bins
`NbtCompound` writes children in `HashMap.values()` order, so byte-identical saves need Java 8's bucket layout.
`mc_jvm::JavaHashMap` reproduces it for String keys: `String.hashCode` + spreading, 16-start power-of-two tables,
resize at 0.75 load, order-preserving lo/hi splits, replace-in-place on duplicate keys, `clear()` keeping capacity,
and JDK 8 `TreeNode` bins (treeify at chain length 9 when capacity >= 64, otherwise resize; root moved to the front,
new nodes linked after their tree parent, red-black rebalancing, removal with successor swap, untreeify when too
small, split re-treeify/untreeify at 6). Verified: 490 put/remove sequences (76 ending with tree bins, incl. splits)
and a 200-seed x 4000-op fuzz (`hmfuzz`, ops regenerated from java.util.Random with the bit-exact JavaRandom;
751,448 op states with tree bins) - identical iteration order throughout.
Why tree bins matter: a creative-mode client can send item NBT with crafted keys; the server writes it back.

## D18. NBT, compression and region files are byte-identical to the original (one guarded deviation)
- NBT read/write including Java's exact exception on malformed input (639 round trips, 22 error cases, 600 copies).
- Compression uses statically linked C zlib: the JVM's gzip/zlib output is reproduced byte for byte (166 streams;
  pure-Rust backends matched only ~1/3). So no "semantically equal" allowance is needed for saved files.
- RegionFile reproduces the original's bugs (padding at the file pointer, sector over-allocation, silent drop of
  256+ sector chunks, unchecked slot index, partial reads); 13 scripted sessions incl. corrupt files: identical files.
- Reading is **lazy, like the game** (review finding): the game parses NBT straight from
  `DataInputStream(BufferedInputStream(InflaterInputStream | GZIPInputStream(...)))`, so damage after the bytes it
  needs (bad checksum, cut trailer) is never noticed - but only when that damage sits in a later 512-byte input
  fill. `mc_jvm::io` and `mc_core::compression` port those JDK 8 streams from their bytecode (javap-verified:
  `available()` = reachEOF ? 0 : 1, BufferedInputStream's 8192-byte bypass, readTrailer's `available()>0 || n>26`
  rule, single-byte reads in readInt). Verified: 572 damaged chunk/level.dat streams (`streamread`) give the same
  result as the game, 251 of them loading.
- `OutOfMemoryError` model: array lengths `Integer.MAX_VALUE` and `MAX_VALUE - 1` always throw ("Requested array
  size exceeds VM limit", verified); larger-than-heap arrays are judged against an assumed 1 GiB heap (the
  launcher's default -Xmx); in Java this depends on the actual heap. A list of END tags with a count above 2^24
  fails with `OutOfMemory` immediately (Java would allocate objects until its heap runs out). This matters because
  the game catches `Exception`s (falls back / regenerates) but crashes on `Error`s.
- Not yet modelled: Java tags carry their own name and can be shared between compounds (writing uses
  `element.getName()`, mutations are shared). Rust copies on put. Irrelevant for reading files; revisit when
  porting code that shares tags (e.g. ItemStack NBT).
- Region save times use an injected clock; the oracle masks them (wall-clock dependent in the original).

## D19. Launcher world import never touches the source
The original's `RegionFile` constructor can rewrite a file (padding bug), so the launcher inspects copies in
memory (`MemFile`) and imports by writing new files, verified by re-reading. The report states what 1.6.4
actually does (`mc_core::level` ports `WorldData` and `AlphaWorldStorage.loadData`):
- level.dat unusable (any Exception, incl. a wrongly typed field -> CrashException) -> level.dat_old; both unusable
  -> the game creates a NEW world in that folder (error); an Error (OutOfMemoryError) -> crash (error);
  missing `Data` -> loads with defaults (warning).
- Chunks: unreadable, or missing `Level`/`Sections` -> regenerated, and the new terrain overwrites them on save
  (warning); stored at the wrong position -> logged "relocating" but kept (vanilla bug: it fixes the root compound,
  not `Level`).
- Region files 1.6.4 would corrupt (length not a multiple of 4096) or crash on (4096..8191 bytes); old McRegion
  worlds (converted on first load); format version. Player data import writes `players/<username>.dat`.

## D20. Import security (adversarial review finding: zip-slip)
A crafted zip could write outside the import folder (drive-absolute names, backslash traversal on Windows). Now
every relative path is validated in both the zip reader and the importer (no `\`, `:`, NUL, absolute paths,
`.`/`..`/empty components, trailing dot/space, Windows device names), the final path must stay inside the new
folder, names differing only in case are refused, links/junctions in source folders are refused (no loops), a
failed import removes its (always new) folder, and folder names are ASCII (server.properties is ISO-8859-1).
Regression tests cover each attack the reviewer demonstrated.

## D21. Shadowed fields: a decompile bug class the bytecode check had accepted (found by the human)
**Report:** the recompiled client crashed rendering the Ender Dragon (NPE in `EnderDragonRenderer.renderModel`);
original and named builds were fine. **Cause:** 55 subclass fields carry the same deobfuscated name as a superclass
field (they had different obfuscated names). In decompiled source `this.model` then binds to the subclass field,
e.g. `EnderDragonModel model = (EnderDragonModel)this.model` reads itself (null) instead of the superclass's
`model`. The ops diff had shown it, but as a "different field owner" which I had classed as benign and accepted.
**Fix:** `super.model` in 7 methods (EnderDragon, IronGolem, SnowGolem, Villager, Witch renderers) — chosen per
access from the original bytecode. **New check:** BytecodeDiff now resolves every field access to its declaring
class (JVM rules) and reports per-method differences as `FIELDREF` (gated; not hidden by older baselines).
After the fix: no access resolves to a different field. The remaining 75 client / 9 server FIELDREF entries were
classified: inner classes reading an outer field directly where the original used a synthetic accessor (same
field), and anonymous classes paired with a different sibling by the report tool. Also fixed while there: javac
inlined `PotionHelper`'s string constants and `Long2ObjectHashMap.loadFactor` (the original reads them at run time;
`Item.<clinit>` therefore initialized PotionHelper at a different moment) — now blank finals assigned in
initializer blocks, so the reads match the original.
**Lesson:** a "benign" category must be proven benign by a check, not by argument.

## D22. Biome layers: separate identical instances instead of shared layer objects
`Layer.init` shares objects: one `AddMushroomIslandLayer` feeds both the river and the biome branch, and the
Voronoi layer wraps the same `OceanRiverMixerLayer` that is returned as the generation layer (so
`setLocalWorldSeed` runs twice on it). Rust builds each branch as its own tree (`Box`, no `Rc<RefCell>`).
**Why this is safe:** a layer's only mutable state is `chunkSeed`, which every `getArea` resets with
`setChunkSeed` before each `nextInt`, and re-seeding with the same world seed is idempotent. So a shared
object and two identical copies give identical results. `IntCache` (arrays reused with stale contents) is
not modelled either: every cell a layer reads was written first in the same call (the reviewer checked every
layer's read/write windows for 1-wide and odd sizes and both coordinate parities). `layers` calls
`IntCache.next()` after every query, so the golden data was produced with stale arrays in use. The reviewer
also checked empirically that reusing one layer object for all queries, and querying sub-windows, gives
identical results.
**Accepted deviation (threading):** `IntCache` is global static state. In singleplayer the client thread can
reach `BiomeSource.getBiomes` (`World.getBiome` for unloaded chunks), and its `IntCache.next()` can hand the
integrated server thread's in-use arrays to both threads. That causes timing-dependent biome corruption in
vanilla. It is not reproducible deterministically; the Rust port is immune.
Coordinate math uses Java int wrapping (`wrapping_add`/`wrapping_sub`), so debug builds don't panic near
+-2^31 (unreachable in vanilla, but the API takes any int). The layer RNG state is a field separate from
the layer kind, so a caught panic cannot leave a layer half-swapped.
**Alternative:** `Rc<RefCell<Layer>>` sharing, rejected as noise with no behavioural effect.

## D23. Overworld terrain: oracle with a constructor-less World; carvers read the chunk's own biomes
**Oracle.** `OverworldChunkGenerator` needs a `World` only for `getSeed()`, `getBiomeSource()` and `getBiome(x, z)`.
`TerrainProbe` allocates a `ServerWorld` with `Unsafe.allocateInstance`, so no constructor runs (no storage, no
threads). It then sets only `data.seed`, a dimension whose `biomeSource` is a real `BiomeSource`, a chunk source
with no loaded chunks, and an empty listener list (`populateHeightMap` notifies listeners). `Block` must be
initialized before `Item`, as in the game; starting from `Item` breaks the static-init cycle. The probe replays
`getChunk` in stages (terrain, surface, caves, ravines) and hashes each stage. It also generates every chunk
with the real `getChunk` and fails if any block or biome differs, so the replay is proven equal to the game's
own method.
**Carvers' `world.getBiome`.** During generation the chunk being generated is never loaded, so
`World.getBiome` always falls through to `BiomeSource.getBiome` (through `BiomeCache`). That gives the same
ids as the chunk's own `getBiomes(chunk origin, 16, 16)` array, which Rust uses directly.
**Structures** (`place(..., blocks)`) only record structure starts and never write into the block array, so
they are not part of raw generation. With structures enabled, though, `getChunk` has side effects outside the
block array (review finding). `TempleStructure`/`VillageStructure.isFeatureChunk` reseed `World.random`
through `world.setRandomSeed` and draw from it, and structure starts and saved data are recorded. The
structures slice must model this, because it changes later `World.random` draws.
**BiomeCache** is not ported: it memoizes values that are independent of the window (D22), and its
wall-clock expiry never changes a value.

## D24. Block registry as a generated table; chunk NBT modelled with raw entities
**Block table.** `Block.<clinit>` builds 163 blocks from about 110 classes with chained setters. The
per-block *data* the game reads from static arrays and fields (opacity, light, translucency,
`USES_NEIGHBOR_LIGHT`, strength, blast resistance, shape, material, sounds, ...) is captured from the original
(`blocks` suite) and turned into `crates/mc-core/src/block_table.rs` by `tools/scripts/gen_block_table.py`. Floats
are stored as raw bits. `tests/oracle_blocks.rs` parses the golden file on its own and checks every field plus all
4,096 static-array slots, so a stale or hand-edited table fails. Block *behaviour* (ticks, placement,
neighbour updates) is ported per class when a slice needs it. Alternative rejected: hand-porting 163
constructor chains, which is error-prone for pure data.
**Chunks.** `chunk.rs` ports sections, `populateHeightMap` and Anvil chunk NBT. Arrays read from files keep
their stored length, because the original only fails when an access goes out of bounds. Loading errors
(`ArrayIndexOutOfBounds`, `CrashException`) are returned as values; the game catches them and regenerates the
chunk. Vanilla behaviours kept: `validateBlockCounters` erases unregistered block ids (data loss for modded
ids), relocation writes `xPos`/`zPos` to the root and reloads with the wrong position, `getScheduledTicks`
uses an asymmetric margin `[x*16-2, x*16+16)`, and no `TileTicks` tag is written when there are no ticks.
Stored ticks are returned in read order *as they are read*. When loading fails part-way, the ticks before the
failure have already reached the world and stay scheduled, although the chunk is regenerated (verified).
`loadScheduledTick` gives block-0 ticks time 0, not delay + world time (verified).
**Not yet modelled:** entities and block entities. The original instantiates them on load (and can throw on bad
entity NBT), drops unknown ids, takes entity ids from a global counter (twice on relocation), and re-serializes
them in its own order. Until entities are ported, `load_nbt` refuses chunks that have any
(`ChunkError::EntitiesNotPorted`) rather than writing back something vanilla would not (review finding).
Also from review: two table values change at run time and are documented on the fields. `LEAVES.isSolidRender()`
follows the client's graphics setting, and redstone wire's `isSignalSource()` is a mutable field.

## D25. Whole-world oracle: the original dedicated server, init only
`oracle.py worlddefault worldlarge` runs the named server jar in-process (`oracle/java/server-src/ServerProbe`),
one JVM per world in a fresh directory. Its `server.properties` sets `online-mode=false`, `server-ip=127.0.0.1`,
an ephemeral port, and no snooper, query or rcon, so it never touches online authentication. The probe calls
`Stats.init()` (first statement of `MinecraftServer.main`; static-init order matters), then `init()`. That
creates the world, finds the spawn point, and generates and populates the 625-chunk spawn area exactly as a
first start does. It then calls `shutdown()` (save + flush). The tick loop is never entered, so the output is
generation + population only. Every saved chunk's NBT is recorded, plus level.dat without `LastPlayed`.
Entities are masked entirely: population picks mob species with `World.random`, which is unseeded, so they are
nondeterministic in the original too. Everything else is deterministic, which the double capture checks.
Findings so far: the border ring of the spawn area stays unpopulated (population needs loaded neighbours), and
the spawn-point search can leave extra chunks loaded and saved (628 in the large-biomes world).
This is the acceptance oracle for the world core, lighting, population and structures.

## D26. World core + light engine; oracle by scripting the live ServerWorld
`mc_core::world` ports `World` block access, `setBlockWithMetadata` (with `WorldChunk.setBlockWithMetadataAt` and
`updateHeightMap`) and the light engine (`checkLight`, `findLight`, `updateLight`), statement by statement.
Kept: the shared 32,768-entry queue with packed relative coordinates and its capacity checks, the Manhattan
`< 17` cut-off, `getLight` clamping y while `setLight` ignores out-of-range y, `setLightAt` creating a section
and then re-running `populateHeightMap` for the whole chunk, and `updateHeightMap` reading the height with
`& 0xFF`.
**Oracle.** `LightProbe` runs on the real `ServerWorld` right after spawn generation (server harness, D25).
It picks a site whose 7x7 chunks have no block entities and records those chunks. It then applies 859
`setBlockWithMetadata(..., 2)` edits: 400 random ones and a deterministic phase with a 15x15 roof, glowstone
under it, the roof removed, and blocks at y 255. After every edit it records a hash of the height maps,
blocks, metadata, block light and sky light of the surrounding 5x5 chunks, and at the end the 5x5 chunks'
NBT. The edits use only blocks whose placement and removal callbacks are no-ops, on positions holding air
or such blocks.
**Guarded, not silently wrong:** block callbacks, block entities and neighbour updates (flag 1) panic until
block behaviour is ported. So does access to an unloaded chunk: the server's `ServerChunkCache.forceLoad` is
always true, so any such access loads or generates the chunk, and that becomes the chunk-provider slice. The
tick-time `lightGaps` re-check is not ported; it is also not part of these tests, since nothing ticks.
**Review follow-up:** a third phase edits at the edge of the loaded spawn area, where chunks beyond are
unloaded in the original. Area-loaded checks there skip light updates, and a mutation of the `updateLight`
radius is now caught. Still untested: queue overflow (largest queue seen: 13,531 of 32,768), worlds without
sky light, and sections created below the height map (`created == false`, a cave spanning a whole section).
State not yet tracked or checked: `lowestHeight` (not saved; Rust loads 0), `precipitationHeight`,
`recheckGap`, `dirty`. These matter once `lightGaps` and weather are ported.

## D27. Scheduled ticks and population features, verified feature by feature
`World` now holds the server's pending-tick set: `ServerWorld.scheduleTick` / `loadScheduledTick`,
`ScheduledTick.compareTo` (time, then the sign of `priority - other.priority`, then a creation id taken even
for ticks that are not added) and the `contains` dedup (`new.equals(existing)`: same position and
`Block.areEqual`, where lit/unlit redstone torches, repeaters and comparators are one block).
`FallingBlock.onAdded` (sand, gravel) is the first ported block callback. Other blocks stay behind an explicit
list of classes verified to have no-op callbacks; anything else panics.
**Feature oracle.** `FeatureProbe` (suite `worldfeatures`) places real features with seeded `Random`s on the live
`ServerWorld` after spawn generation, at a site with surface water and no block entities. After each placement
it records the area hash (blocks, metadata, light, heights) and the area's pending ticks in TreeSet order.
After review, the world time is non-zero and 150 direct `scheduleTick` calls cover priorities, duplicates and
the paired blocks. Population is ported and verified feature by feature like this, then accepted as a whole
against the whole-world oracle (D25). Vanilla bug noted for the decorator: its gravel-patch loop places
`sandPatch`.
**Plants (same suite).** Flowers, mushrooms, tall grass, dead bushes, sugar cane, cactus, pumpkins and lily
pads, with their blocks' `canSurvive` / `canBePlaced` (`block_logic.rs`), `getActualLight`, `hasSolidTop` and
`setBlockMetadata`. `LeavesBlock.onRemoved` is ported: sugar cane and cactus check only `canSurvive` above their
base, so in vanilla they overwrite leaves or snow layers. The probe picks positions meeting each plant's
prerequisite, including dark cave floors for mushrooms, and removes leaves next to unflagged leaves. Each of
these was shown necessary by mutation. Known unexercised branches: the plants' `hasSkyAccess` alternative
(light < 8 at or above the height map), mycelium, the nether `noSky` branch, `hasSolidTop`'s non-cube cases,
and golem creation (guarded by panics).

## D28. The server's tick HashSet: exact membership in vanilla (a named-jar artifact, corrected)
A first capture showed the server scheduling a duplicate sand tick at a position that already had one. The
explanation:
- **Collisions:** `ScheduledTick.hashCode()` collides heavily, so JDK 8 tree bins form.
- **Named jar:** there, `ScheduledTick` is `Comparable<ScheduledTick>`, and JDK 8's `TreeNode.find` steers by
  `compareTo`, which disagrees with `equals`. Lookups can therefore miss an equal tick.
- **Not vanilla:** the review found this is an artifact of the deobfuscated jar. Its generic `Signature`
  attributes were restored by the setup pipeline, while the original class `acm` implements the raw
  `Comparable`. So `HashMap.comparableClassFor` returns null and tree-bin lookups search the whole bin, which
  is exact.

Verified on the original jar (D30): 80 re-schedules at the positions of 40 hash-colliding ticks add nothing.
Nothing iterates `scheduledTicks`, so its layout is unobservable, and the port keeps an exact
position -> blocks set (`Block.areEqual` per position). `mc_jvm::JavaHashMap` stays generic (`JavaKey`, JDK 8
`find` / `putTreeVal` with their shortcuts), ready for keys that are `Comparable<Self>` in the original. It
matches the existing String-key oracle tests.

## D29. `java.lang.Math.sin/cos` are JIT intrinsics; the port uses fdlibm (`StrictMath`)
`LargeOakTreeFeature` uses `Math.sin/cos/pow/sqrt`. Measured on the oracle JVM (suite `javamath`):
- **pow:** `Math.pow(x, 2.0) == x * x` always.
- **sin/cos:** within 1 ulp of `StrictMath`, but they differ on ~0.1% of inputs, and *which* inputs depends on
  whether the code is interpreted or JIT-compiled. Two runs of the same program disagree, so the original is
  not deterministic here either.

`mc_jvm::strict_trig` ports fdlibm 5.3 `sin`/`cos` (kernels, `__ieee754_rem_pio2`, `__kernel_rem_pio2`),
bit-identical to `StrictMath` on 80,032 values including huge arguments, infinity and NaN. Accepted
deviation: the game only uses `floor(len * sin(a) + origin + 0.5)`. A 1-ulp difference changes a block only
when that value is within ~1e-15 of an integer, which is negligible and not reproducible in the original.

## D30. The oracle runs Mojang's ORIGINAL jars
The named jars differ from the originals in more than names: restored generic `Signature` attributes,
`InnerClasses`/`EnclosingMethod` (nests), `Exceptions` attributes, and access widened to public. All of these
are visible to reflection: `HashMap.comparableClassFor` (D28), `getSimpleName`, `getConstructor`, and so on.
`oracle.py` now:
1. compiles the probes against the named jars;
2. remaps the compiled probe classes named -> official with tiny-remapper, using
   `reference/jars/feather-nested.tiny`, which is generated from feather plus the nests with inner classes in
   their `Outer$Inner` form, and checked to cover every named class;
3. runs them with Mojang's untouched `client.jar` / `server.jar`.
Strings are not remapped. Reflective lookups and names written to golden files go through `oracle.Names`
(runtime mappings from `-Doracle.mappings`). Probes call members the original keeps non-public (e.g.
`RegionFile.writeChunkData`, `World.isChunkLoadedAt`, `DedicatedServer.init`) by reflection.
Result: all 25 suites recaptured. Every suite except the tick-dependent `worldfeatures` is byte-identical to
its named-jar capture, and the duplicate tick (D28) does not occur.

## D31. Big oak: persistent per-biome feature state (vanilla bug kept); giant tree; huge mushroom
`LargeOakTreeFeature` keeps its working state in instance fields, and vanilla never resets them. Each `Biome` object
owns one instance (`Biome.largeTree`, created in the constructor), and biomes are static singletons
(`Biome.BIOMES`), so an instance lives as long as the JVM:
- `height` is rolled (`5 + nextInt(maxTrunkHeight)`) only while it is 0. After the first big oak of a biome, every
  later big oak of that biome has the same height, and `canPlace` lowers it for good when the trunk line is blocked
  at >= 6 blocks (blocked lower: the placement is refused and the height kept).
- `prepare(1.0, 1.0, 1.0)` (called by the decorator before every tree) sets `foliageClusterHeight` to 5, never back.
- Per instance, the height can only go down after it is first set.
- There is one instance per `Biome` *object*: Jungle and JungleHills, Forest and ForestHills etc. each have their
  own. `JungleBiome.pickTree` also returns `this.largeTree`.
- Consequence: big oaks depend on the order chunks were populated since the JVM started, including other worlds
  in the same session (integrated server; a dedicated server starts fresh). The whole-world oracle is reproducible
  because each capture is a fresh JVM, with every instance's height at 0; the Rust driver must reproduce the
  populate order from a fresh start.
- Not yet relevant, record when cascading generation is ported: a placement that touches an unloaded chunk
  force-loads it, and population of a neighbour could re-enter the shared instance mid-placement (or throw the
  decorator's "Already decorating!!"). The Rust world panics on unloaded chunks, which stays the safe stance.

**Port.** `tree::LargeOakTreeFeature` is a mutable struct with the same fields; callers keep one per biome for the
life of the generator (the population driver will own them, indexed by biome id). The internal `Random` is
reseeded from `random.nextLong()` on every call, so only that one `nextLong` touches the caller's `Random`.
`Math.sin/cos` use fdlibm (D29); `Math.pow(x, 2.0)` is `x * x`. The bytecode was checked for every promotion
point (e.g. `from + i + 0.5` adds as int first; `shape * shape` is a float multiply widened to double;
`getTreeShape` compares with `(double)(float)height * 0.3`). `trunkWidth` is always 1 in vanilla; the width-2
path is ported but dead. Big oaks have no height-limit check: blocks above y 255 are silently not placed.

`GiantTreeFeature` calls `placeLeavesRing(world, x, z, y + h, ...)` against an `(x, y, z, ...)` signature; the
swap is consistent inside, ported literally. Its clearance check accepts saplings. `HugeMushroomFeature` (the
decorator's `new HugeMushroomFeature()`: random variant, no neighbour updates) keeps the dead condition
`y >= y + h - 1`. The bonemeal constructor (`HugeMushroomFeature(variant)`) notifies neighbours and is not
ported. Saplings use `LargeOakTreeFeature(true)`, `GiantTreeFeature(true, ...)` and `HugeMushroomFeature(0/1)`, all
with neighbour updates (flag 3); the Rust types are the worldgen (flag 2) forms only.

**Oracle.** `FeatureProbe.treesPartB` (suite `worldfeatures`): 216 placements on the live original server. Three
shared big-oak instances stand for three biomes and get `prepare(1, 1, 1)` before each placement; fresh instances
without `prepare` cover the sapling settings. After each big oak the instance's `height` is recorded (read by
reflection: it is package-private in the original). Spots are prepared or left as found, with obstacles in the
trunk line, saplings/leaves in the giant tree's clearance, grass/dirt/mycelium soil, and 16 placements at
y 240..255. **Review follow-up:** every `featop` now also records the feature's `Random.nextLong()` after
`place`, so the number of values each feature draws is verified (for all features, including part A and the
plants: in the decorator the same `Random` continues to the next feature). `treeBoundaries` adds 48 boundary
cases: big-oak trunk obstacle at exactly y+5 (refused, height kept) / y+6 (height lowered to 6), giant-tree stone
at (x+2, y) / (x+2, y+1) (base radius 1 vs 2), huge-mushroom stone at (x+2, y+3) / (x+2, y+4) (radius switch).
Each closed gap is confirmed by a mutant that the earlier data missed. Guard lists: saplings, mycelium, huge-mushroom blocks and cocoa (removal) have no-op callbacks
(checked with superclasses).

## D32. Lakes: `LakeFeature`, `canFreeze`, `getBiome`, still-liquid `onAdded`
`feature::LakeFeature` is ported statement by statement (double arithmetic order checked in the bytecode). New
`World` pieces: `getBiome` from the loaded chunk's biome bytes (PLAINS for unregistered ids), `canFreeze`
(temperature <= 0.15, block light < 10, still/flowing water with metadata 0, optional non-water neighbour),
`getPrecipitationHeight` (lazy per-column cache, ready for the snow/ice pass) and `LiquidBlock.onAdded` for still
water and lava.
**Vanilla behaviour kept:**
- The box starts at (x - 8, y - 4, z - 8) after `y` sinks through air at the box's *corner* column, down to 5.
- Only cells next to the shape are checked; liquid inside the shape's upper half is simply replaced by air.
- **The freezing pass is nearly dead code:** it tests layer 4, but the lake puts liquid in layers 0-3 only and
  clears its layers 4+. Only unrelated water at layer 4, not next to the shape, can freeze.
- Lava lakes get a stone rim, above layer 4 only on `nextInt(2) != 0`; the rim replaces any solid block,
  including bedrock (allowed in the guard list: plain `Block`).
Lava placed next to water hardens via `setBlock` (flag 3, neighbour updates) and fizzes with the unseeded
`World.random`: ported with D33 (a lava lake overlapping water, e.g. the water lake of the same `populate`). The `BiomeSource` fallbacks of
`getBiome` (unloaded chunk, biome byte 255) panic until the source is wired into `World`.
**Oracle** (`worldfeatures`, `FeatureProbe.lakes` / `preparedLakes`): 114 lakes at first (the commit message
said 108), 120 after the review follow-up (D33). 80 at decorator-style heights
or the surface (mostly refused at this beach site, which still checks the Random use of refusals), 30 on prepared
boxes (stone / dirt / air layers, still water at the four corners of layer 4) under painted biome bytes (`featbiome`:
plains, ice plains, taiga, mushroom island, extreme hills at 0.2 just above the freezing limit), and 4 at the
sink limit (corner column air down to y 4). They produce ice, mycelium and grass regrowth and lava rims; the
blocks, light and Random state after each are identical. Mutations of the freezing layer, rim condition,
mycelium choice, sky-light test, border rule, sink limit, temperature limit and block-light limit are caught.

## D33. Neighbour updates, immediate ticks, flowing liquids; liquid falls and pockets
`World::world::liquid` ports `World.updateNeighbors` -> `Block.neighborChanged` (flag 1 of `setBlockWithMetadata`
and `setBlockMetadata`; the flag-1 guard is gone), `ServerWorld.scheduleTick` with `doTicksImmediately`, and the
liquids: `LiquidBlock` (`onAdded`, `neighborChanged`, `checkBlockCollisions`: lava next to water becomes obsidian /
cobblestone), `LiquidSourceBlock.neighborChanged` (back to flowing + tick) and `FlowingLiquidBlock` (`onAdded`,
`tick`, `getSpread`, `getDistanceToGap`, `spreadTo`), plus `FallingBlock.neighborChanged` / `tick` (`tryFall`)
and `PlantBlock.neighborChanged`. `feature::{LiquidFallFeature, LiquidPocketFeature}` place the liquid and tick it
directly with `doTicksImmediately` set, so the whole flow happens inside `place`.
**Vanilla behaviour kept (each shown necessary by a mutant the test catches, the source-below rule and tryFall at
y 0 after the review follow-up):**
- `setBlockWithMetadata` with flag 1 passes the **old** block id to the neighbours (unobservable so far: no ported
  `neighborChanged` reads it).
- `Block.acceptsImmediateTicks()` is **true by default** (only fire opts out), so in immediate mode a falling
  block's tick also runs at once.
- `FlowingLiquidBlock.spread` / `distanceToGap` / `adjacentSources` are fields of the static block objects
  (`World::liquid_*`, per water / lava). `tick` reads `spread` after each `spreadTo`, and a nested immediate tick
  of the same liquid overwrites it: a flow that chose two sides can skip the second.
- The liquid placed by the feature first schedules a normal tick (its `onAdded` runs before
  `doTicksImmediately` is set), which stays in the tick list.
- Settled flows become the still block (id + 1) keeping their depth metadata.
- Water becomes a source with 2 adjacent sources over a solid block or a water source.
**`World.random` is not modelled:** immediate ticks receive it, and `fizz` / `dropItems` draw from it. None of
these draws changes a block (flowing lava's `nextInt(4)` only scales the next tick's delay, which immediate mode
ignores); the double capture confirms the blocks are deterministic. (Review: all `dropItems` overrides only spawn
items; the feature's own Random is never drawn by liquids, since the directly ticked block has metadata 0.) A lava tick with `World.random` outside
immediate mode panics.
**Entities:** `dropItems` (item entities) is skipped; `FallingBlock.tryFall` without `fallImmediately` spawns a
falling-block entity, recorded in `World::spawned_falling_blocks` (the block stays until the entity's first tick).
`World::fall_immediately` is the static `FallingBlock.fallImmediately` that `populateChunk` sets.
**Still guarded (panic):** `neighborChanged` of blocks other than the 86 verified no-op ids (generated from the
block classes' superclass chains), liquids, falling blocks and the ported plants; ticks of other blocks;
`updateNeighborComparators`.
**Oracle** (`worldfeatures`): 80 liquid falls (30 natural springs found in the area's caves; 40 prepared rooms with
sand, gravel, tall grass on dirt, water and lava sources, floor holes, paired sources, water floors under lava,
hanging sand with `fallImmediately`, walls that break the spring rule; 10 at decorator heights) and 12 netherrack
pockets (both `avoidAir`). Blocks, light, ticks and the feature Random's state after each are identical. (The
commit message's block counts were from an earlier capture; the current numbers are printed by the test.)
**Review follow-up:** still water under the gap between paired sources (the "source below" half of infinite
water), shafts to sand at y 0 (`tryFall` removes it without re-placing), and the harness now records every other
chunk the server has loaded (`featloaded`): the Rust world treats them as loaded but uncaptured
(`World::assume_loaded`), so loaded-area checks agree with the original and reading one panics. Still open:
`isLiquidBlocking`'s special ids (needs the sugar cane / ladder / sign / door `neighborChanged` ports), the nether
(`yeetsWater`, `noSky` lava rate: no nether world in the oracle yet; `World` has no dimension constructor, so
`has_sky_light` and `yeets_water` must be set together), the immediate-tick area check (the probe's activity stays
well inside the loaded area). Lake review follow-up in the same suite: lava-lake
floors of still / flowing lava, an upper water layer, water inside a lava shape (hardening), flowing / metadata-1
corner water (`canFreeze`), biome id 40 (PLAINS fallback). Unexercised: the immediate-tick 17x17x17 loaded-area
margin (needs the edge of the loaded area), `canFreeze(.., true)` (random ticks only).

## D34. Block entities (chest, mob spawner), dungeons, items and loot
- **Items as data:** `item_table.rs` is generated from the new `items` suite (`ItemProbe`: all 333 `Item.BY_ID`
  entries' stack / damage limits, `Enchantment.ALL` with level ranges, `DungeonFeature.LOOT_ENTRIES`), like the
  block table (D24).
- **Loot:** `item.rs` ports `ItemStack` (NBT), `WeightedPicker.pick`, `LootEntry.addLoot` (random slots, overwriting
  what is there) and `EnchantedBookItem.createLoot` (random enchantment and level, `StoredEnchantments`). Verified
  in isolation on 400 chests filled exactly as the dungeon does: NBT byte for byte, plus the Random's state.
- **Block entities** (`block_entity.rs`): chest (27 slots, max 64) and mob spawner (defaults; `Minecart` ->
  `MinecartRideable` on write), with `writeNbt` in vanilla's key order. `Chunk::block_entities` is the chunk's
  `HashMap<BlockPos, BlockEntity>` (JDK 8 order via `JavaHashMap`, `BlockPos.hashCode`); chunk saving writes
  `TileEntities` in that order. `World::get_block_entity` creates a missing one like `getBlockEntityAt`.
- **Block behaviour:** `ChestBlock.onAdded` / `updateState` (facing from neighbouring chests and solid blocks, set
  with `setBlockMetadata(..., 3)`; the block entity is created there, inside `onAdded`, as in vanilla), the chest's
  `neighborChanged`, `ChestBlockEntity.setItem` + `markDirty`, `updateNeighborComparators` (comparators panic),
  `ChestBlock.onRemoved` (item drops are entities: not modelled) and `BlockWithBlockEntity.onRemoved`.
- **`DungeonFeature`**: statement by statement; the clearing uses `removeBlock` (flag 3).
**Oracle** (`worldfeatures`): 150 natural attempts and 60 on prepared boxes with 0..6 corridors (48 dungeons,
overlapping ones included, which removes spawners and mossy cobblestone), then 40 chests next to existing chests
(double chests). After each, every block entity of the 7x7 area is compared as NBT bytes (`featbes`): 83 at the end.
Mutations of the opening limit, mossy chance, clearing order, chest rule, chest `break`, spawner types, chest facing,
double-chest orientation, block-entity removal and slot overwriting are caught.
**Review follow-up:** chest loot dropped by a removed chest (item entities: 38 chests in the oracle) is recorded in
`World::dropped_items` and its totals per (item, damage) are compared (positions and splits come from the block's
unseeded Random in vanilla); the block-entity dump is no longer sorted, so the chunk maps' JDK 8 order (the save
order of `TileEntities`) is compared too (a `BlockPos.hashCode` mutant is caught); removal calls `getBlockEntity`
before `removeBlockEntityAt` as vanilla does (it can create, and resize the map).
**Not yet:** chunk loading with block entities (`load_nbt` still refuses them), block-entity ticking and the world's
block-entity lists (`World.blockEntities`, `pendingBlockEntities`, deferral while ticking block entities), the
chunk's `loaded` flag (`removeBlockEntityAt` acts only on loaded chunks; population keeps that invariant),
comparators, other block entities.

## D35. The snow and ice pass of `populateChunk`
`populate::snow_and_ice` is the loop at the end of `OverworldChunkGenerator.populateChunk`: for the 16x16 columns
from (chunkX * 16 + 8, chunkZ * 16 + 8) - straddling four chunks - ice at `getPrecipitationHeight - 1` where
`canFreeze` (no neighbour requirement), then a snow layer at the precipitation height where `canSnowFall`.
`World::can_snow_fall` and `SnowLayerBlock.canBePlaced` (and its `neighborChanged`) are ported. Vanilla details
that make some checks redundant (equivalent mutants, documented rather than tested): ice is not solid-render, so
`canSnowFall`'s `below != ICE` never decides; snow layers do not block movement, so the precipitation height is at
an existing snow layer and stacking never happens in this pass; leaves pass either way while their
`isSolidRender()` is true (the server never changes the leaves' culling).
**Oracle** (`worldfeatures`, `FeatureProbe.snowAndIce`): the same loop on the live server world, 24 passes over the
chunks around the site under painted biomes (ice plains, taiga, extreme hills at 0.2 - first, on unsnowed chunks -,
plains), with prepared glowstone, leaves, snow stacks, ice and chests at the surface: 50 ice and 1,268 snow layers,
identical. The real call inside `populateChunk` is verified by the whole-world test.

## D36. Population driver, chunk source and the server start-up; whole-world acceptance
- **`populate::populate_chunk`** ports `OverworldChunkGenerator.populateChunk`: seed mixing, water lakes (not in
  deserts), lava lakes, 8 dungeons, the biome's decorate, the snow/ice pass, with `FallingBlock.fallImmediately`.
  The decorator (`FeatureDecorator.decorate`, vanilla order incl. the gravel-patch bug and the lily pad's x, z, y
  draw order), `pickTree` / `pickPlant` / `decorate` per biome class, `DesertWellFeature`, `VineFeature`, emerald
  ore and monster-egg veins. Biome classes and decorator settings are generated from the new `decorators` suite.
- **One shared Random:** the generator's `Random` (now `Rc<JavaRandom>` with `Cell` state) is reseeded by terrain
  generation, so a chunk generated in the middle of a population (cascading generation) disturbs that population,
  as in vanilla.
- **Per-biome state:** each biome's big oak (D31) lives in `ChunkSource.big_oaks`; re-entering a biome's
  decorator panics with vanilla's "Already decorating!!".
- **Chunk source:** `World::chunk_at` generates missing chunks (the server's `forceLoad`), `load_chunk` +
  `WorldChunk.populate` (its two duplicated checks are harmless: the chunk they leave out is the current one),
  `getBiome` falls back to the biome source. Reads that load chunks in vanilla take `&mut World`.
- **Start-up** (`server::start`): `initSpawnPoint` (`findBiome` + grass search, every probe loads chunks) and
  `prepareWorlds` (25x25 chunks, x outer).
- **`NaturalSpawner.populateChunk` is skipped:** it only adds entities; its species come from the unseeded
  `World.random`, so even its use of the population Random varies between runs in vanilla, and nothing after it
  draws from that Random, which is reseeded for every chunk.
- **Structures are not ported:** the acceptance worlds use `generate-structures=false`; with structures on,
  `load_chunk` panics.
**Acceptance:** four worlds captured from the original server without structures (`worldnostruct` seed 42,
`worldnostructlarge`, `worldseed9`, `worldseed4`; seeds 9 and 4 found with `examples/worldgen_scan.rs` for
desert / extreme hills / jungle / mushroom islands / oceans and an 802-chunk spawn search): **all 2,680 saved
chunks are byte-identical** (NBT incl. blocks, light, height maps, biomes, block entities, pending ticks; entities
masked). Mutants caught: the gravel-patch bug, per-biome big oaks, lily pad draw order, the populate biome
position, desert lakes, the extra-tree draw, forest birch chance, snow-pass order, emerald count, populate
neighbour rule. Not exercised by these worlds: cascading generation (none in 260 scanned seeds, none in the
original's saved chunk sets), falling blocks during population (`fallImmediately`), desert wells.

## D37. The Rust client begins: window, main loop, title screen (preview for human testing)
- **Crates:** `render-gl` (the original-style backend: GL 2.1 *compatibility* bindings generated with
  `gl_generator`, so the fixed-function calls 1.6.4 makes through LWJGL's `GL11` - matrices, `glBegin`, blend /
  alpha state - can be issued as-is; `Tesselator`; `Project.gluPerspective`; `TextureUtil`-style upload) and
  `client` (`mc-client.exe`: winit + glutin window, `Minecraft.runGameLoop` order, `TickTimer`, input queued and
  handled at tick rate like `Screen.handleInputs`, LWJGL's bottom-left mouse origin, `Window` GUI scale).
- **Resources** are read at run time from the user's own `client.jar` (`--jar`); nothing of Mojang's is in the repo.
- **Ported screens:** `TitleScreen` (splash with an unseeded Random and the date overrides, the never-shown splash
  skipped by its hash, the "Minceraft" logo at `ticks < 1e-4`, the 64-pass panorama and 8 blur passes into a
  256x256 texture, buttons, version and copyright), `GuiElement` helpers, `ButtonWidget`, `LanguageButton`,
  `TextRenderer` (widths measured from ascii.png, `font.txt` order, unicode pages, formatting codes, shadows).
- **Deliberately not ported:** the Realms button stays hidden (vanilla shows it only after a network check against
  Mojang's servers, which the remake must not contact); sounds; the screens behind the buttons (they log "not
  ported yet"). Date overrides use UTC (no time-zone database), so they can differ from vanilla near midnight.
- **Launcher:** the "Rust port" build starts `mc-client.exe` (next to the launcher, or `target/release`).
- **Not yet verified:** there is no differential test for rendering yet. Planned: screenshot diffs against the
  original client at fixed window sizes (`mc-client --screenshot <png> --frames N` exists for that), with the
  unseeded parts (splash, panorama time) pinned.

## D38. Structures, part 1: the framework, mineshafts, rails, torches, signals
- **Framework** (`structure`): `StructureBox`, `StructurePiece` helpers (orientation transforms, fills, the
  hemisphere, `bordersOnLiquids`, `setBlockWithThreshold` by the positional meaning of its scrambled parameters),
  `StructureStart` (`findBounds`, `moveBelowSeaLevel`, post-processing that drops failed pieces), start/piece NBT as
  `StructureManager` writes it, and `StructureFeature`: the carver scan in `getChunk` (17x17 start chunks, own
  Random) and the start map, a JDK 8 `HashMap<Long, StructureStart>` (`Long` key added to `JavaHashMap`) whose
  iteration order is the post-processing order during population.
- **Start checks** for all four overworld types: mineshaft, village / temple (`World.setRandomSeed` grid; the world's
  Random is otherwise unseeded and not modelled - a stand-in takes the reseed), stronghold (3 positions on a ring,
  `findBiome`, fdlibm trig, JDK 8 `Math.round`). Village, stronghold and temple starts panic when created until
  their pieces are ported.
- **Mineshafts** (`structure::mineshaft`): every piece type. Vanilla behaviour kept: a room's entrance boxes are not
  moved by `moveBelowSeaLevel` (the holes are cut at the old height); corridor chests are chest minecarts (entities,
  recorded in `World::spawned_chest_minecarts`) whose loot is still drawn from the Random.
- **Blocks they need:** torches (`TorchBlock.onAdded` / `neighborChanged`, `World.isSolidBlockingCube` which loads
  chunks), rails (`AbstractRailBlock` + `RailNode`, `RailBlock.updateState`; vanilla's `canConnectTo` returns true
  for fewer than two connections either way), and the signal queries (`getSignal`, `getDirectSignal`,
  `hasNeighborSignal`): blocks that are not signal sources give 0; signal sources panic until redstone is ported.
**Oracles.** (1) Layout (`structdefault`, `structlarge`, `StructureProbe`): fresh features over 81x81 chunks around
spawn on the original server, every start's NBT in map order - 69 mineshafts identical (one has 159 pieces); the
first village / stronghold / temple start chunk of each world identical. The probe gives each fresh feature its
own empty `SavedFeatureData`: otherwise it loads the starts the server already made and post-processed. (2) Post-
processing (`worldfeatures`, 18 mineshafts created and post-processed into prepared terrain with water / lava
pockets and air under rooms, 6 with an overlapping second start). (3) **Whole worlds with structures:**
`worlddefault` (625 chunks) and `worldlarge` (628) are byte-identical; only mineshafts reach their spawn areas.
Mutants caught: rail threshold, room floor rule, unmoved entrances, the liquid check, minecart loot draws, spider
spawner flag, plank floors, hemisphere limit. Not exercised: overlapping starts during world generation, rail curve
tie-breaks, powered rails.

## D39. Client menus, world creation and the free-camera world preview
- **What:** the Rust client (`mc-client`) now has the whole main menu: Singleplayer (`SelectWorldScreen` with the
  save list, `CreateWorldScreen` + "More World Options", `EditWorldScreen` rename, delete via `ConfirmScreen`,
  Re-Create), Multiplayer (`MultiplayerScreen` with servers.dat, `AddServerScreen` add/edit, `DirectConnectScreen`),
  Options (`OptionsScreen`, Video, Controls with key rebinding, Language, Multiplayer/chat settings, Snooper) with
  options.txt read and written in vanilla's key order and format, and the in-game `GameMenuScreen`. Widgets:
  `OptionSliderWidget`, `TextFieldWidget` (cursor, selection, scrolling), `ListWidget` (drag, wheel, double click,
  scrollbar). Vanilla's single `currentScreen` + parent references are modelled as a screen stack: `Back` =
  `openScreen(parent)` (the parent is initialised again, as vanilla does), `Close` = `openScreen(null)` (the title
  screen without a world, the game with one), confirm results go to the parent's `confirmResult` and the parent is
  re-initialised.
- **Creating a world** runs the ported, oracle-verified server start-up (`server::start_with`: spawn search + 625
  chunk spawn area) on a background thread and saves a vanilla save: level.dat (`NewLevel`, byte-identical to the
  original's minus `LastPlayed`, test `new_level_dat_matches_oracle`), session.lock, and `region/r.X.Z.mca`.
  Villages and desert/jungle temples are not ported yet: when the start-up meets one it panics; the client catches
  that, generates the world again without structures, writes `MapFeatures: 0` so the save tells the truth, and
  shows a note. Superflat and the bonus chest are not ported (creation refuses / notes it).
- **Check:** a world created by the client (seed 42) was opened by Mojang's original 1.6.4 server, which loaded
  it without regenerating (start in 0.6 s) and saved it again; all 625 re-saved chunks equal ours in xPos/zPos,
  HeightMap, TerrainPopulated, Biomes, Sections (blocks, data, block + sky light), TileEntities and TileTicks.
  (One-off check with a scratch script, not yet an automated test; the region files' sector layout may differ.)
- **The world view is a preview, not a port:** a free-flying camera (no player entity, no world ticking) over the
  loaded chunks, with a simplified renderer (`render_world.rs`): cubes and partial cubes, crossed plants, rails,
  lily pads, liquids; flat lighting from the stored light values with vanilla's face shading; biome grass / foliage
  / water colours; an atlas stitched from `textures/blocks` (first animation frame); fog by render distance and a
  flat sky colour. It is not `WorldRenderer` / `BlockRenderer` and is not verified - it exists so the progress can
  be seen. Existing saves open read-only around the player (`Chunk::load_nbt_view_only`: entities and block
  entities dropped; never written back).
- **Not ported (open a "not ported" note or show a placeholder):** sounds, clipboard, server pinging and LAN
  discovery, connecting to servers, resource packs, superflat customisation, achievements, statistics, Open to LAN,
  Realms, snooper data. Languages other than en_US list from pack.mcmeta but only en_US ships in client.jar.
  `TextRenderer.split` in the snooper screen is approximated by word wrapping. Dates in the world list use the
  current Windows time-zone offset (`GetTimeZoneInformation`), not the offset at the save's date.
- **Review (subagent) fixed:** Re-Create's generator for saves without `generatorName` (stays DEFAULT) and its
  superflat options; wheel events drained every tick; options.txt read / written in windows-1252 like
  `FileReader` / `FileWriter`; the language highlight falls back to en_US; U+007F is a valid chat char; mouse buttons
  4 and 5 reach key binding; key repeat only on the screens that enable it.
- **Accepted deviations (tracked):** changing the GUI scale in Video Settings re-initialises vanilla's button list
  inside `mouseClicked`'s loop, so the same click can also hit a later button of the new layout - not reproduced
  (the port re-initialises after the click). World-list dates use today's UTC offset, not the one at that date.
- **Alternatives:** waiting with the client until entities and the tick loop exist (rejected: the user asked to see
  progress now); rendering through a mod-style debug viewer (rejected: the menus should be the real ones).

## D40. Structures, part 2: temples, and the redstone components they place
- **Temples** (`structure::temple`): `TempleStructure.Start` (biome at the chunk's (8, 8): jungle temple, witch hut,
  else desert pyramid) and the three `TemplePieces`. Vanilla behaviour kept: the pyramid stays at y 64; the jungle
  temple and witch hut take their height from the columns of the first chunk box they are post-processed in
  (`updateHPos`); loot (enchanted book, amount) is drawn even when the chest is outside the box; the tripwire is placed
  with metadata 4 and `TripwireBlock.onAdded` overwrites it. Witches are entities (recorded, not ported).
- **Redstone, unpowered placement** (`world::redstone`): signal values of wire, lever, buttons, pressure plates,
  repeaters, tripwire hooks and the redstone block; `RedstoneWireBlock` (`onAdded` / `onRemoved` / `neighborChanged`,
  `updatePower` with the block object's `HashSet<BlockPos>` kept in the world so its table outlives `clear()`),
  tripwire + hooks (`updateState`, which schedules the hook's tick), `PistonBaseBlock.checkExtended` (a blocked piston
  does nothing; movement - block events - panics), repeaters (`DiodeBlock`: neighbours in front, `isLocked`, tick
  priorities), levers, pressure plates, flower pots, dispensers (`DispenserBlockEntity` "Trap", facing from the
  solid-render neighbours, `onRemoved` like the chest), TNT (ignition panics). Blocks broken by `neighborChanged` record
  their (fixed) drops in `World::dropped_items`.
- **Oracle:** `worldfeatures` gained 60 temples post-processed on the original server (20 per kind, some witch huts
  over water): blocks, light, pending ticks, block entities (dispensers and chests byte for byte), dropped items and
  the post-processing Random after each - identical. New whole-world suites with structures: `worldseed2` (witch
  hut), `worldseed53` (jungle temple), `worldseed38` (desert pyramid), found with `tests/find_temple_seed.rs`: 625
  saved chunks each, identical. Temple layouts in `structlarge` (3 starts) identical.
- **Not exercised by the oracles** (ported from the source, reviewed): powered paths (wire with power, powered
  repeaters / levers / buttons / plates / hooks), weighted plates. Villages still panic.

## D41. Structures, part 3: villages - every overworld structure is ported
- **Villages** (`structure::village`): `VillageStructure.Start` (piece weights, the weighted pick with `previous`,
  lamp-post fallback, the 112-block limit, the biome-radius checks, roads branching with their parent's depth) and all
  eleven `VillagePieces` with the desert substitutions exactly where vanilla applies them. Vanilla behaviour kept: the
  well is made with a null start (never desert: desert villages have a cobblestone well); small houses skip the
  minimum-height check; buildings take their height from the first chunk box they are processed in; a village is
  valid only with more than two non-road pieces (`StructureStart.valid`, written as "Valid"). Villagers are entities
  (recorded in `World::spawned_villagers`, not ported).
- **Blocks:** doors (`DoorItem.place` with its hinge rule and neighbour updates, `DoorBlock.neighborChanged` /
  `updateOpenState`), ladders, farmland (to dirt under a solid block), crops (farmland only), furnaces (facing like
  dispensers, `FurnaceBlockEntity`), oak stairs; drops of broken doors, ladders and crops recorded (their extra
  `World.random` draws are not modelled).
- **Oracle:** village layouts in `structlarge` (3 starts, validity included) identical; whole worlds with villages at
  spawn `worldseed3`, `worldseed60` (plains), `worldseed36`, `worldseed138` (desert): 625-626 saved chunks each,
  byte-identical (52 door blocks, 336 farmland, 210 wheat, 30 ladders, 4 furnaces among them). Found with
  `tests/find_temple_seed.rs::find_village_seeds` (300 seeds generated with structures, none failed).
- **Reviewer:** no divergence; notes: drop-related `World.random` draws, size / min-spawn-y hard-coded for non-flat
  worlds (flat worlds are not ported).

## D42. The server tick loop without players, and World.random
- **What:** `World::tick_server` = `ServerWorld.tick()` with no players: weather (`tickWeather`), ambient darkness
  (`calculateAmbientDarkness`, `getTimeOfDay` with fdlibm cos for `Math.cos`, D29), time and time of day,
  `doScheduledTicks` (1000 per tick, the area check, `Block.areEqual`, reschedule with delay 0), the village siege's
  midnight draw. Without players the spawner, random ticks, lightning, snow/ice, chunk unloading, villages and the
  portal forcer do nothing. Entities are not ticked (vanilla ticks them separately; an empty server still ticks them
  for 1200 ticks - not modelled).
- **`World.random` is modelled** (`World::random`, moved from the chunk source's stand-in): weather, block ticks (lava
  delay, still lava's fire search), `fizz` (two `nextFloat`), and `Block.dropItems` / `dropItem` (`world::drops`: per
  block drop count / item / damage draws, three floats per item; blocks without a rule panic). Every break that drops
  (torches, rails, snow, vines, plants, redstone, doors, ladders, blocks washed away by water) goes through it. The
  tripwire hook's "detached" click sound draws it too.
- **Why the oracle seeds it:** after generation `World.random` depends on entity spawning at population (species picks,
  sheep colours: entities are not ported), so the tick probe sets it to a known seed (20131019) before ticking; the
  generation-time state is a separate, later task.
- **Oracle:** `ServerProbe` ticks mode: `worldticks` (seed 42, 400 ticks: 284k falling-block ticks drain, water and lava
  flow), `worldticks53` (jungle temple: tripwire hook ticks, 600), `worldticks3` (village, 24,100 ticks: a full day and
  night, darkness 0..11, the siege draw). After every tick: time, World.random's internal state, rain / thunder times
  and flags, darkness, pending tick count; at the end every saved chunk. All identical.
- **Reviewer fixes:** `getActualLight` takes no darkness (only `getRawBrightness` does - reverted); the hook sound draw;
  `initWeather` for loaded worlds. Not exercised: rain / thunder toggling (first at ~170k ticks).
- **Fire is not ported** (still lava panics before setting fire), nor pistons moving, TNT, dispensers firing.

## D43. Fire
- **What:** `world::fire` = `FireBlock`: `onAdded` (tick delay `30 + World.random.nextInt(10)`), `neighborChanged`, `tick`
  (ageing, `burnNeighbor` by burn chance, spreading into air by the highest neighbouring flammability, difficulty,
  humidity, rain - vanilla's spread rain check that uses the fire's z is kept), the flammability table of
  `FireBlock.init`; still lava now sets fire (`LiquidSourceBlock.tick`); `World.isRaining()` / `isRaining(x, y, z)`.
- **Refused (panic):** fire igniting TNT (a primed TNT entity, then an explosion - entities and explosions are not ported),
  fire completing a nether portal frame (`PortalBlock.create`'s checks are ported; only its success path panics).
  `doFireTick` and the difficulty are the defaults (on, 1): neither is wired from level.dat / server.properties yet.
- **Oracle:** `worldfire` (seed 3, a village in a forest): 60 fires lit around spawn after seeding World.random, 1200
  ticks - identical after every tick (World.random state included) and all saved chunks identical at the end (609 fires
  burning). Not exercised: rain, humid biomes, netherrack.

## D44. Random ticks around players, light gaps, and HashMap identity hashes
- **What:** `World::tick_chunks` = `purgeTickingChunks` + `ServerWorld.tickChunks` for the 15x15 chunks around each
  player (only positions are modelled): the light check near a random player, the cave sound (`tickAmbienceAndLight`),
  `WorldChunk.tick` light gaps (`recheck_gap` flags from `populateHeightMap` and block changes), lightning (refused),
  freezing / snow, and three LCG-placed random ticks per section with random-ticking blocks. Random ticks ported:
  leaves decay (the block object's persistent `decayRegion`, read stale when the area is not loaded), grass,
  mycelium, plants, crops (growth speed), farmland, sugar cane, cactus, mushrooms, vines, torches, ice / snow melting,
  lit redstone ore, cocoa; no-op ticks of pumpkins, cake, carpet and of unpowered tripwire, plates, buttons.
  `World.getRawBrightness` (ambient darkness, neighbour light).
- **Identity hashes:** the ticking set is a `HashSet<ChunkPos>` whose `x ^ z` hashes collide into tree bins, ordered
  among equal hashes by `System.identityHashCode` - vanilla's tick order is therefore not reproducible run to run.
  `JavaHashMap`'s `tieBreakOrder` now uses keys' identity hashes (JDK 8: `a <= b ? -1 : 1`); the probe records the
  set's iteration order with each key's identity hash after every tick and the test injects them, so the port must
  reproduce Java's exact order from the same hashes (it does). Otherwise a HotSpot-style xorshift supplies them.
- **Oracle:** `worldplayer` (seed 3, 600 ticks) and `worldplayer24` (seed 24: jungle, snow; 6000 ticks): a player at
  spawn, LCG and cave-sound cooldown set by reflection, mob spawning off. Per tick: World.random, the LCG, weather,
  pending ticks, the ticking-chunk order; all saved chunks at the end. Identical. Not exercised: night (grass death),
  rain, lightning.
- **Refused (panic):** ~~saplings, stems, nether wart~~ (D45), redstone torches, detector rails, portals, powered plates /
  buttons / triggered tripwire, lightning, rain filling cauldrons.

## D45. Saplings, stems and nether wart; `World.random` shared through an `Rc`
- **What:** `SaplingBlock.tick` / `tryGrow` / `grow` (spruce, birch, the jungle 2x2 search from (0,0) towards -x/-z
  with `GiantTreeFeature(10 + nextInt(20))`, else the small jungle tree `TreeFeature(4 + nextInt(7), 3, 3, no vines)`,
  oak with a 1/10 big oak - a fresh `LargeOakTreeFeature` each time), the saplings removed with flags 4 and put back
  (with their type, without the 8 bit) when the tree does not fit; `StemBlock.tick` (growth chance from farmland, fruit
  on a random side over farmland / dirt / grass, flags 3); `NetherWartBlock.tick` (grows, then the survival check);
  their `canSurvive`, neighbour checks and drops (stem: base roll then three seed rolls; wart: 1, ripe 2 + nextInt(3)).
- **Notify:** saplings build their trees with `notifyNeighbors = true`, so `Feature.setBlockWithMetadata` uses flags 3.
  `World::feature_notify` carries that flag into `tree::set` while a sapling grows (population keeps 2); the giant
  tree's dirt is a direct `world.setBlockWithMetadata(..., 2)` in vanilla and stays 2.
- **`World.random` is now `Rc<JavaRandom>`:** the tree takes `&mut World` and the Random at once, and with flags 3 its
  neighbour updates can drop items, which draw from the same `World.random` - a copy would lose those draws. The
  Random is `Cell`-based, so the `Rc` shares one state. `World` is not `Clone`, so nothing else shares it.
- **Oracle:** `worldplants` (seed 3, a player at spawn, 600 seeded plantings around it - see `ServerProbe.plant` /
  `oracle_ticks.rs::plant`, 12,000 ticks): per tick and all final chunks identical. 317 saplings (223 in jungle 2x2
  groups), 108 stems, 63 wart planted; at the end 154 saplings left, 2 pumpkins and 2 melons grown. 11 mutants (big oak
  chance, notify flags, giant search order and heights, stem side / chance / wet farmland, wart and sapling chances, the
  restored metadata) are all caught. Not exercised: bone meal (`grow` from items).
- **Review follow-up:** `feature_notify` is cleared while chunks generated mid-growth are populated (population's
  features are their own `notify = false` instances). `ServerProbe.setups` (Random(78), 200 targeted set-ups after the
  plantings, mirrored in `oracle_ticks.rs::setups`): stem patches in row / column / both / diagonal patterns, ripe
  stems ringed by farmland / dirt / grass / sand, stems and wart on dirt (they break: drops, growth on air), saplings
  on sand (break, then `tryGrow` on air), 3x3 jungle patches incl. one missing its +x+z corner (the 2x2 search order),
  spruce saplings ringed by plants. `worldplants` and `worldrain` stay identical; 21/21 mutants caught (the reviewer's
  9 survivors included).

## D46. Night and rain runs; the village siege starts at state -1
- **What:** the player tick oracle gets variants set after the world's construction, as a running server would see
  them (so the rain gradient starts at 0 and the darkness at its old value): `night` - time of day 13000; `rain` -
  raining with rain and thunder timers of 20000 (rain does not stop, thunder does not start, so no lightning).
- **Bug found:** `VillageSiege.state` starts at -1, not 0. Only a daylight tick resets it to 0, so a server that starts
  at night makes no midnight `nextInt(10)` draw until it has seen a day. The port started at 0 (invisible in runs that
  start in the morning). Fixed (`World::siege_state`).
- **Oracle:** `worldnight` (seed 3, a player in the village, 6000 ticks from 13000 through midnight) and `worldrain`
  (seed 24: jungle, snow; the 600 plantings; 6000 ticks of rain): per tick and all final chunks identical. Mutants
  caught: no grass death in the dark, siege state 0, no snowfall in rain, farmland ignoring rain.
- **Not exercised:** thunder / lightning (refused), rain filling cauldrons (refused), sieges themselves (villages
  form from villagers' AI updates; entities are not ticked, so no village exists).

## D47. Population animals as data; World.random after generation is reproduced
- **What:** `NaturalSpawner.populateChunk` (`populate::spawn_animals`): while `nextFloat() < 0.1` (population Random),
  a species picked by `WeightedPicker` with `World.random` from the biome's creature list, a group size and a start
  column (population Random), each member trying 4 times to stand on `getSurfaceHeight` where `isValidSpawnPos
  (CREATURE)` holds, wandering by `nextInt(5) - nextInt(5)` (re-drawn from the group start while outside the area;
  vanilla tests z against the x range, both 16). A placed animal draws its yaw (population Random), then
  `initialize`: only sheep draw `World.random` (`pickColor`: `nextInt(100)`, pink `nextInt(500)`). Horse type /
  variant, the "Random spawn bonus" and UUIDs come from unseeded per-entity Randoms - not reproducible in vanilla
  either, so not modelled. The animals are recorded in `World::spawned_animals` (entities are not ported).
- **Why it matters:** with structures on, the village and temple start checks reseed `World.random`
  (`setRandomSeed`) for every generated chunk, so its state after generation is deterministic in vanilla (the
  captures are byte-identical run to run) - and now in the port. D36's note (species "unseeded") holds only for
  worlds without structures.
- **Creature lists:** default sheep 12 / pig 10 / chicken 10 / cow 8 (groups of 4); plains + horse 5 (2-6); forests
  + wolf 5; taigas + wolf 8; jungles + a second chicken 10; mushroom islands only mooshroom 8 (4-8); none in oceans,
  rivers, beaches, deserts. All biomes' chance is 0.1.
- **Oracle:** `ServerProbe.generationState` adds to every whole-world dump `worldrandom` (World.random's internal
  state right after generation) and `worldentity` (each `AnimalEntity` in `World.entities` order: key, position and
  yaw as raw bits, sheep colour). The nine worlds with structures (`worlddefault`, `worldlarge`, `worldseed2/53/38/3/
  60/36/138`): 1,419 animals identical (sheep incl. 72 coloured, pigs, chickens, cows, wolves, horses) and World.random
  identical in all nine. Not exercised: jungle hills' (22) list, the bedrock / feet / head rejections of
  `isValidSpawnPos`, a pink sheep (its `nextInt(500)` draw is made), `getSurfaceHeight` = -1.
- **Review follow-up:** the dump is written only when the world generates structures (without them World.random is
  never reseeded, so species and colours vary run to run in vanilla); in ticks mode it is kept (it was overwritten).
  New suite `worldseed4s` (seed 4 with structures: mushroom island, plains) adds mooshrooms: 10 worlds, 1,460 animals.
- **Tick oracles no longer seed World.random:** they start from the state generation leaves (checked before tick 1),
  so all nine tick suites now verify generation and ticking end to end. The random-tick LCG, unseeded
  (`new Random().nextInt()`) in vanilla, is set to a known value in every suite (it was recorded but unset in the
  player-less ones, so those captures were not reproducible) and compared every tick.

## D48. Ticking entities: Entity.move with block collisions, falling blocks
- **What:** `crate::entity` (`Aabb` = `Box` with `intersectX/Y/Z`, `EntityBase` = the fields `Entity.move` uses,
  `FallingBlockEntity`) and `world::entities`: `World::tick_entities` (`ServerWorld.tickEntities` with its idle
  timeout - no players: entities stop after 1200 calls - and `World.tickEntities`' list loop, removing an entity where
  the loop reaches it), `tickEntity` (only with the 65x65 columns loaded), `Entity.move` (clip along y, x, z;
  cobweb; collision flags; fall distance; block collisions; fire timer), `World.getCollisions` (columns from one
  below, x / z / y order), the collision boxes of the classes met so far (default bounds, liquids / plants / torches /
  rails / ... none, snow layers by metadata - a flat plane at metadata 0 -, slabs via `updateShape`, cactus and soul
  sand in float arithmetic, farmland, carpet - a flat plane, vanilla `y + 0 * 0.0625` -, lily pads, fences with their
  connections, 1.5 high), `onEntityCollision` (cobweb, soul sand; plates / tripwire / wooden buttons / detector rails
  / portals refused), `FallingBlockEntity.tick` (the source block removed on the first tick, landing with `canPlace`,
  item drops, the 100 / 600 tick timeouts). `FallingBlock.tryFall` now adds a real entity.
- **Not modelled:** entity collision boxes (boats, minecarts - the oracle removes every generated entity first),
  stepping (`stepHeight` is 0 for falling blocks; refused), anvils and dragon eggs landing (refused), collision boxes
  whose bounds come from `updateShape` state (beds, chests, anvils, daylight sensors: refused). Item entities are
  recorded (`World::entity_drops`, plus `dropped_items`), not ticked: their motion comes from `Math.random`.
- **Oracle:** ServerProbe ticks option `entities` (`tick()` then `tickEntities()`; generated entities flagged removed
  first, since animals tick their AI with unseeded per-entity Randoms; per tick a hash of every falling block and the
  item entities spawned, which are then removed) plus `fallSetups` (Random(79): sand / gravel dropped onto fences,
  snow layers, slabs, cobwebs, carpet, soul sand, farmland, torches, water, lily pads) and `lateSand` (five blocks at
  y 200 after tick 1190, still falling when the idle timeout stops entities). Suites `worldfalling` (seed 3) and
  `worldfalling42`: 1300 ticks, up to 2051 falling blocks at once (6522 spawned), 151 item entities - identical every
  tick and in all final chunks. Mutants: 12 of 15 caught; the survivors are equivalent (the landing bounce: the
  entity is removed; liquids and fire are already replaceable; the fire timer has no effect). Not exercised: the
  source block changing before the first tick.
- **Review follow-up:** block-entity ticks are now checked, not assumed: a chest's first tick reads its four neighbours
  (refused where a neighbour's chunk is unloaded - vanilla would generate it), a burning or loaded furnace is refused,
  spawners and dispensers are inert with no players; ticking with players present is refused (spawners, ender
  chests). Cobweb collision also resets the fall distance. Fence gates (collision box, signal-driven `neighborChanged`)
  ported; set-ups add fences beside stone / pumpkin / fence gate, cactus, and carpet on falling sand (it breaks).
  Equivalent for falling blocks (a 0.98 box falling straight down only meets its own column's post): fence
  connections, the cactus inset, open gates, the fall distance - they will matter for items. Not ported: `inChunk`
  bookkeeping (entities never change chunk yet).

## D49. Item entities, pinned spawn randomness, chunk entity sections
- **What:** `ItemEntity` (`world::items`): `Entity.baseTick` for items (water drag via `World.applyLiquidDrag` and
  `LiquidBlock.getFlow` - flow towards lower neighbours, through gaps, down by 6 beside solid faces for falling
  liquid, `Vec3d.normalize` with the float `MathHelper.sqrt` -, the burning timer, lava damage, the void), gravity,
  `pushAwayFrom` (out of full cubes towards the nearest open side; vanilla computes "down" but never tests it),
  `Entity.move` with cactus and fire damage, lava bounces from its own Random, merging (`mergeWithNearbyItems` over
  the chunks' entity sections in their order; the smaller stack merges into the larger), friction from the block
  below's slipperiness, the 6000-tick despawn. Block drops (`Block.dropItem`: position from three `World.random`
  floats) and `Entity.dropItem` now add real item entities.
- **Entity storage:** `World::entity_order` + `entity_map` (ids stand in for Java references) and `entity_sections`
  (`WorldChunk.entities`, per section, as id lists): `addEntity` refuses unloaded chunks; `tickEntity` moves an
  entity between sections like vanilla (the clamped / unclamped section comparison re-adds entities outside y 0..255
  every tick); removal takes the first occurrence.
- **Bounds state:** fences' `addCollisions` and slabs' `updateShape` leave the shared block object's bounds changed;
  `getCollisionShape` (used by `isFullCube`) reads them back (`World::block_bounds`).
- **Pinned randomness:** an item's yaw and x / z velocity come from `Math.random`, and its own `Random` is unseeded, in
  vanilla. The oracle's `ItemPinner` (a `WorldEventListener`; `notifyEntityAdded` runs before the first tick) sets
  them for the k-th item from `new Random(9000 + k)` and seeds its Random with k - equivalent to `Math.random` having
  returned those values; `World::add_entity` does the same. The listener is registered before any set-up, so every
  item from the start is pinned.
- **Oracle:** `worldfalling` / `worldfalling42` now also hash every item every tick (position, velocity, age, pickup
  delay, health, stack, ground) and list each added item in order; `itemSetups` (Random(81)): items on the ground, in
  spreading water and lava, in fire, on ice, inside stone, side by side (merging), dropped onto cactus. Identical
  every tick (up to 228 items at once, 313 added) and in all final chunks. Mutants 21 of 24 caught; not exercised:
  the liquid surface-height check, `(int)` versus floor (negative coordinates crossing 0), slab bounds state.
- **Not ported:** merging stacks with NBT (refused), portals, pickup (no players), hoppers.
- **Review follow-up:** containers' contents dropped while entities tick are refused (vanilla scatters them with the
  block's unseeded Random); the item hash now also covers each item's fire timer and Random state; set-ups add merges
  that do not fit (40 + 40), differing metadata (wool), and chains of three. Not exercised: the fizz of a burning item
  in rain, the void, the 6000-tick despawn (entities stop at the 1200-tick idle timeout), push-out tie-breaks, the
  liquid surface check, the lava box's exact height.

## D50. Primed TNT, explosions, block ray tracing
- **What:** `world::explosion`: `PrimedTntEntity.tick` (falls like a falling block; at fuse 0 it is removed and
  explodes with power 4), `ServerWorld.explode` = `Explosion.damageEntities` + `damageBlocks(false)`: 1352 rays
  (strength `power * (0.7 + nextFloat * 0.6)` from World.random, minus `(resistance / 5 + 0.3) * 0.3` per block and
  0.225 per 0.3 step), the reached positions in a `HashSet<BlockPos>` whose JDK iteration order is the destruction
  order (tree bins refused: their order would come from identity hashes); entities within twice the power (the
  `World.getEntities` section clamping) hurt (items) and pushed by `(1 - distance) * density`, density from
  `World.getBlockDensity` (a float-stepped grid of rays, `World.rayTrace` with each block's `updateShape` /
  `rayTrace`: snow layers, slabs, fences, torches; the default on the rest; others refused); then the sound's two
  floats, and per block: drops with chance 1 / power, removal (flags 3), `onExploded` (TNT primes with fuse
  `nextInt(20) + 10`). `TntBlock` ignites from a signal (`onAdded` / `neighborChanged`). The redstone block is placeable.
- **Drops with a chance:** `drop_items_luck` (`Block.dropItems(..., luck, 0)`: each base drop only if
  `!(nextFloat() > luck)`; leaves, cocoa and wart ignore it); new rules: stone, grass, dirt, cobblestone, sand,
  gravel (flint `nextInt(10) == 0` after the roll), logs, clay (4 balls), redstone block.
- **Pinned randomness:** primed TNT's x / z velocity comes from a `Math.random` angle; the oracle's listener sets it
  for the k-th TNT from `new Random(7000 + k)`, sin / cos as `StrictMath` (so it is a value `Math.random` could give);
  the port does the same.
- **Oracle:** ServerProbe ticks option `tnt` (with the entity ticks) and `tntSetups` (Random(83): 16 TNT sites with
  chains, items, sand above, double TNT, a TNT block powered by a block of redstone); suite `worldtnt` (seed 42, 400
  ticks): primed TNT (up to 21 at once), falling blocks, 435 item entities - identical every tick (TNT, item and
  falling-block hashes, World.random) and all 625 final chunks. Mutants 14 of 17 caught; survivors: the landing bounce
  (equivalent: the move already zeroed the velocity), the torch's ray shape and gravel's flint roll (not reached).

## D51. Lightning during thunder
- **What:** `tickChunks`' lightning branch (`nextInt(100000) == 0` while raining and thundering, a position from the
  random-tick LCG, a bolt where it rains there) now adds the bolt instead of refusing: `World::lightning_strikes`.
  `LightningBoltEntity`'s constructor draws only its own Random and sets fire only at difficulty >= 2 (refused; the
  server default is 1). Bolts tick with the global entities in `tickEntities`, which is refused when any exist (they
  strike entities: items burn, pigs turn into zombie pigmen, creepers charge).
- **Oracle:** ServerProbe variant `thunder` (raining and thundering, both timers 20000, set after the world's
  construction) lists every bolt added each tick (`World.globalEntities`, then cleared - they are never ticked in the
  player suites); suite `worldthunder` (seed 24, a player, 18000 ticks): 18 bolts at identical positions, every tick
  (World.random, LCG, weather, darkness 0..11) and all 625 final chunks identical.


## D52. Fire burning TNT; drop rules for what explosions reach
- **What:** `FireBlock.burnNeighbor` on a TNT block now primes it (`TntBlock.onBroken(.., 1)` -> a primed TNT at the block
  centre, fuse 80) after the block was replaced by fire or removed; the refusal is gone. New drop rules (`drops.rs`):
  planks, sandstone (damage = metadata), mossy cobblestone, obsidian, gold / iron / coal / lapis / diamond / emerald
  ore (`OreBlock`: lapis count `4 + nextInt(5)` first, a luck roll per count, then the XP amount
  `MathHelper.nextInt(min, max)` only when the drop is not the block itself) and redstone ore (`4 + nextInt(2) +
  nextInt(1)`, then `1 + nextInt(5)` XP). XP orbs are not entities yet: their motion uses `Math.random` and they never
  draw `World.random`, so only the amount is counted (`World::xp_dropped`).
- **Oracle:** ServerProbe variant `firetnt` (with the entity ticks): 14 sites (Random(85), seed 42): a fire beside one to
  four TNT blocks (rows, stacks, planks) or beside a row of 20 drop-rule targets (ores, lit / unlit redstone ore, sandstone
  and planks metadata, slabs, wool, bookshelf, glowstone, glass, stairs), 24 sites, 600 ticks. Suite `worldfiretnt`: every tick identical (World.random, item
  entities - 489 added, up to 302 at once - primed TNT up to 19 at once, falling blocks up to 1765) and all 626 final
  chunks.
- **Review:** no draw-order bug; follow-ups applied: orbs consume entity ids (`drop_xp` splits by `roundSize`, one id per
  orb: vanilla's `nextNetworkId`), drop rules for glass, bookshelf, wool, slabs (a double slab drops two), glowstone,
  stairs, crafting tables, fences. Mutation check: redstone ore's `nextInt(1)` draw is caught; glowstone's and the slab /
  wool / bookshelf rules are **not exercised** by the oracle yet (drops of unreached blocks still panic when a rule is
  missing: chests, spawners (XP draws), furnaces, pistons, signs, glass panes, melons / pumpkins are the next ones).

## D53. Drop rules for structure and terrain blocks; stairs and pane collision boxes
- **What:** drop rules: mob spawner (no item, `15 + nextInt(15) + nextInt(15)` XP), melon (`min(3 + nextInt(5) + nextInt(1), 9)`),
  huge mushroom blocks (`max(nextInt(10) - 7, 0)`), glass panes (the roll, no item), iron bars, pumpkin, jack o'lantern,
  hay, sponge, mycelium / farmland (dirt), stone bricks (damage = metadata), furnaces, dispensers, pistons, chests.
  `PumpkinBlock.onAdded`'s golem checks now apply to jack o'lanterns too (it is the same code). Item entities falling past
  `StairsBlock` (base slab, inner-stair shape, corner step - three boxes, all float arithmetic) and `PaneBlock`
  (iron bars, glass panes: up to two bars per axis) now collide: `entities.rs`.
- **Oracle:** `worldfiretnt` grew a second target row (kind 6) and 36 sites: 1,274 item entities (536 at once), up to 35
  primed TNT, identical every tick and in all final chunks. Mutation check: the stairs base slab is caught; the pane box
  mutant survived (its branch is not hit), and ray tracing through stairs / panes is still refused.

## D54. Pistons, block events and moving blocks
- **What:** `ServerWorld.addBlockEvent` / `doBlockEvents` (two queues, de-duplicated against the queue being filled, run at
  the end of `tick_server`), `PistonBaseBlock` (`checkExtended`, `doEvent` types 0/1, `push` with the 13-block line,
  sticky pull including a still-moving block two cells away, one `World.random.nextFloat` per sound), `PistonHeadBlock`
  (neighbour check, `onRemoved` removing an extended base, two collision boxes per facing) and `MovingBlock` /
  `MovingBlockEntity` (progress +0.5 per tick, `finish`, `moveEntities` with float arithmetic and `Entity.move`, NBT
  "Piston"). Module `world/pistons.rs`.
- **Block-entity bookkeeping:** the world's ticking list, pending list and removed flags are modelled for moving blocks
  only (`World::moving_list` / `moving_pending`, `Arc<Mutex<MovingBlockEntity>>` shared like the Java object; `Arc` so
  chunks stay `Send` for the client): `getBlockEntity`'s three-step lookup, `setBlockEntity` / `removeBlockEntity` in both
  the ticking and the idle form, `WorldChunk.setBlockEntityAt` marking the replaced entity removed, and the
  block-entity phase of `tickEntities`. Other kinds do nothing when ticked; setting or removing one while block entities
  tick is refused. `getBlockEntity` of a moving block with no stored entity is null (`createBlockEntity` returns null).
- **Oracle:** ServerProbe variant `pistons` (Random(86), seed 42, entity ticks, 600 ticks): 40 machines of 9 kinds - single
  and sticky pistons, rows, the 12/13 limit, breakable plants (drops), obstructions (obsidian, bedrock, chest, furnace),
  a piston pushing a sticky piston, vertical pistons, heavy blocks (sand, gravel, leaves, snow layer, TNT, cactus,
  pumpkin) - with power removed before tick 1/2/3/12 and restored later or in the same tick. The probe lists the moving
  block entities of `World.blockEntities` per tick (hash of position, block, facing, progress, removed). Suite
  `worldpistons`: identical every tick (World.random, items, falling blocks, moving entities up to 76 at once) and all
  626 final chunks. Branch coverage measured with temporary counters: re-power while extended, cancelled event,
  retract finishing the head, sticky finishing a moving block, sticky pull, push breaking a block, `finish`, entities
  carried (7 moves).
- **Mutation check:** progress step, the 0.0625 entity push margin, a dropped sound draw and an inverted sticky branch are
  caught; the piston head's upper (rod) box height survived - nothing collides with a rod in this run.
- **Review:** no divergence in the covered paths. Known gaps, all refused or untested rather than silent: an extended
  piston with facing 6/7 (ghost metadata) uses the stale bounds on the `addCollisions` path (vanilla resets to a full
  cube first); no read path for a saved "Piston" block entity (loading chunks with block entities is refused anyway);
  `Chunk` clones share moving-block state; not exercised: entities other than items, players, world-height limits,
  two moving blocks meeting at one cell. Ray tracing through pistons / heads / moving blocks and a falling block landing
  in a moving block are still refused.

## D55. Powered, activator and detector rails
- **What:** `PoweredRailBlock` (powered rail 27, activator rail 157): `updateState` (powered by a signal beside it, or by
  the connected rails forwards or backwards, at most 8 deep, short-circuit order), `onAdded` (shape, then
  `neighborChanged`), `onRemoved` (neighbour updates above, at and below), the always-straight `RailNode`; the detector
  rail (28): signals, `onAdded` / `tick` -> `updateOutputState`, random ticks. `rails.rs`, dispatch in `world.rs`.
- **Detector rails assume no minecarts:** minecart entities are not ported, so `updateOutputState` always finds none and
  releases a pressed rail (a pressed detector rail in an imported world would be released at its first update even with
  a minecart on it). Comparators next to a detector panic (`updateNeighborComparators`).
- **Oracle:** ServerProbe variant `rails` (`ticks 300 player rails`, Random(87), seed 3, a player at spawn so detector
  rails get random ticks): 40 lines of 4..15 rails (flat, rising or falling one block per 3 cells; mixed kinds with
  metadata 0 or 8, or pure powered-rail lines), cobblestone below each, a redstone block beside a cell / past the end
  / none, power removed at tick 3 or 8 and restored 5 ticks later, or the middle rail / the stone under it removed.
  Suite `worldrails`: every tick identical (World.random, LCG, pending ticks) and all 625 final chunks.
- **Mutation check:** the 8-rail depth limit, the slope-up notification, the forward/backward power search and shape
  selection are caught; the shape-compatibility rejections in `isPoweredByRail` (perpendicular powered rails side by side)
  and the removal-time neighbour updates survived (equivalent or unreached).
- **Review:** no divergence found; metadata 1-7 / 9 on powered rails and plain curved rails with raw metadata are not
  set by the probe.

## D56. Drop rules for mineral / brick / quartz blocks; ray tracing through panes
- **What:** drop rules for lapis / gold / iron / diamond / emerald / coal blocks, bricks, netherrack, soul sand, nether
  bricks (block, fence, stairs), end stone, hardened clay (plain, stained: colour), quartz blocks (pillar variants 3 and 4
  drop 2), quartz stairs and nether quartz ore (`OreBlock`: quartz item 406, XP `nextInt(2..5)`). Explosion ray tracing
  through iron bars and glass panes (`PaneBlock.updateShape`: float bars towards connected sides).
- **Oracle:** `worldfiretnt` grew a kind-7 row of these blocks and 48 sites (was 36): 1,591 item entities (627 at once),
  up to 39 primed TNT, identical every tick and in all 626 final chunks. The extra sites reached panes in a blast, which
  panicked until the pane ray was ported.
- **Mutation check:** quartz damage and stained clay damage are caught; the quartz ore XP bound (draw count identical, only the
  uncounted orb size differs) and the pane bar extent (rarely decides a ray) survived. Ray tracing through stairs is still refused.

## D57. Reading block entities from chunk NBT
- **What:** `Chunk::load_nbt` now reads `TileEntities` (chest, dispenser "Trap", furnace, mob spawner, moving block "Piston")
  instead of refusing: `ItemStack.fromNbt` (unregistered item id -> empty slot), the slot ranges (chest / dispenser
  `Slot & 255`, furnace the signed byte), custom names, spawner defaults, and `WorldChunk.addBlockEntity` /
  `setBlockEntityAt` (stored only where the block has a block entity; an existing entry is replaced). Moving blocks of a
  loaded chunk join the world's ticking list (`World::insert_chunk`). The other kinds are data-only ports too: signs
  (lines cut to 15 UTF-16 units), note blocks (clamped 0..24), skulls, beacons, command blocks, comparators, enchanting
  tables, ender chests, daylight sensors, end portals, jukeboxes (`RecordItem` or the old `Record`), droppers, hoppers
  and brewing stands ("Cauldron"); their ticks that do something (hopper, beacon, a brewing stand with an ingredient)
  are refused in `check_block_entity_ticks`. Still refused: spawners with `SpawnPotentials` / `SpawnData`, positions
  outside the chunk, and `Entities`.
- **Found by the oracle:** `DispenserBlockEntity.hasCustomName` tests only for null, so an empty `CustomName` is written
  back (chests and furnaces drop it) - the writer used one rule for all three.
- **Oracle:** `chunknbt` grew variants 22-27 (28 loads x 12 chunks): all four container kinds with items/tags/custom
  names and out-of-range slots, an entity on a non-holder block (ignored), a spawner with only `EntityId`/`Delay`, two
  furnaces at one position, an empty chest, an unregistered item, negative damage and a count of 200, a moving block with
  a Piston entity (and one on stone); variants 28-31 cover the other kinds (a sign with a wrong-typed line included).
  Loaded then re-written NBT is byte-identical (384 loads). Not testable in the probe: an unknown
  id (vanilla logs through `MinecraftServer.getInstance()`, null there) and two chests at one position (`markRemoved`
  updates the chest's neighbours through the probe's fake world).

## D58. Stairs / wall / cake ray tracing and collisions, redstone lamps (work in progress)
- **What:** `StairsBlock.rayTrace` (eight corner octants through `updateShape`, the two unfilled ones dropped by
  `ROTATIONS`, the hit farthest from the target wins; the bounds are left at octant 7 as in vanilla and read back by
  `getCollisionShape` until a collision resets them), `WallBlock` (`updateShape`, collisions with `maxY` 1.5), `CakeBlock`
  (bite-shaped ray and collision boxes, `neighborChanged`), `RedstoneLampBlock` (`onAdded` / `neighborChanged` / `tick`),
  drop rules for infested blocks, cake, walls and lamps. `Block.rayTrace` now returns the nearest hit point.
- **Oracle:** `worldtnt` has 40 sites (kinds 6 and 7: stairs, walls, cake, infested blocks and lamps between the TNT and
  items, six differently-kinded items behind a shaped block) - identical every tick and in all final chunks.
- **Direct shape oracle (resolves the weak spot):** `ShapeProbe` (suite `worldshapes`, test `oracle_shapes`): 314
  set-ups on a stone platform at y 200 - every stair beside every other stair in four directions, cake bites, walls in
  all connection patterns, slabs, fences, panes, snow layers, torches - each probed with 100 rays (`World.rayTrace`:
  block, face and hit point as bits) and 40 collision boxes (`World.getBlockCollisions`) and the bounds vanilla leaves
  on the shared block object (`getCollisionShape`, after the rays and after the boxes). 31,400 rays (23,071 hits),
  12,560 collision queries and 628 bounds checks identical. The mutants that survived the blast-density oracle
  (stairs octants / farthest-hit rule / leftover bounds / collision reset, cake and wall shapes) are all caught.
  It found three more gaps, fixed: fence gates' ray shape, panes' `getCollisionShape` reading the mutated bounds, and
  `PaneBlock.addCollisions` leaving its last `setShape` on the block.

## D59. Redstone torches, repeater ticks, `willTickThisTick`, random redstone circuits
- **What:** `RedstoneTorchBlock` (`world/redstone.rs`: `onAdded` / `onRemoved` neighbour updates for a lit torch, signals
  (15 except towards its support; direct only downwards), `neighborChanged` scheduling its tick (2), `tick` with
  `RECENT_TOGGLES` per world - toggles expire only when a torch ticks, eight at one position within 60 ticks burn it
  out: the fizz's two `nextFloat` and five particles' three `nextDouble` each from World.random -, random ticks), the
  repeater's `DiodeBlock.tick` (locked, power on/off with the self-rescheduling off tick at priority -1) and
  `ServerWorld.willTickThisTick` (the ArrayList of ticks still to run in `doScheduledTicks`, which the port now keeps).
- **Oracle:** `worldcircuits` (ServerProbe option `circuits`, test `circuits_match_oracle`): 60 areas of 8 x 8 cells on stone
  platforms in the sky (random wire, stone, repeaters, torches, redstone blocks, lamps, levers, a second layer), every
  6th with a repeater clock ring, some with a torch driven fast enough to burn out (a stone block powered through a
  wire / repeater by a redstone block switched every 3 ticks) and a locked repeater with a switched side repeater, plus 8
  random block changes per ordinary area. The set-ups, timed changes and a per-tick hash of all areas are WRITTEN in the
  golden and replayed, so nothing is mirrored. 300 ticks identical (World.random, pending ticks, the areas every tick, all
  final chunks); 20 torch burn-outs. Mutants: torch burn-out count / fizz draws / relight check / expiry, repeater lock /
  reschedule / delay / priority(powered), willTickThisTick are caught; the burn-out window boundary, the side-signal of
  east-attached torches and the "behind" repeater priority survive.
- **Finding that matters for every tick suite:** world generation leaves ~284,000 scheduled ticks and `doScheduledTicks` runs
  at most 1000 per tick, so anything scheduled after generation waits ~290 ticks behind the backlog. `worldcircuits`
  therefore runs the world until fewer than 300 are pending (`circwarm`, 292 ticks) before setting up. The older suites
  that schedule new work (`worldrails`, `worldpistons`, `worldfalling`, ...) ran partly or wholly under that backlog:
  they stay valid (identical) but test less than their tick counts suggest. `worldrails`, `worldpistons` and `worldfiretnt` now
  get the same warm-up (recorded per tick as `warmstate`, plus `warmorder` identity hashes with a player) and are identical
  through it; `worldfalling*` / `worldtnt` / `worldplants` still run under the backlog.
- **Not ported:** comparators (panic), analog signal sources, `RedstoneTorchBlock` in fire/lava cases beyond the above.

## D58b. The sandbox build: a ticking world with block editing in the client
_(Was numbered D58 in parallel with the stairs / shapes entry above; refer to them as "D58 shapes" and "D58b sandbox".)_
- **What:** the client keeps the live `mc_core::world::World` (created worlds hand it over from the loading thread; saved
  worlds get a `World` built from the chunks that were read plus the chunk generator for the rest) and ticks it 20 times
  a second (`tick_server` with the camera as the only player, then `tick_entities` with none - entities refuse to tick
  with a player). Left click removes the targeted block, right click places the hotbar's block (with the metadata rules of
  stairs, slabs, logs, torches, levers, ladders, buttons, furnaces, chests, dispensers, pistons, pumpkins, repeaters),
  flips a lever, lights TNT with flint and steel, or pours a bucket. A creative inventory (`creative.rs`) lists the
  placeable blocks (`World::can_place_id`, i.e. `PLACEABLE`) with their subtypes. Changed blocks are logged by the port
  (`World::dirty`, off unless `track_dirty`) and the touched sections are re-meshed within a time budget; items,
  falling blocks and primed TNT are drawn as cubes. Chunks within 8 of the camera are generated on demand.
- **Why:** to let the user try the ported behaviour by hand. It is a testing tool, not the verified client: nothing in it
  is differential-tested, the placing rules are lenient (no `canBePlaced`), and the renderer is the preview one (D39).
- **Panics are caught** (`catch_unwind` around every world call) and shown as "Not ported: ..." instead of crashing: the
  port refuses unported behaviour by panicking (D-rule "panic instead of guessing"). After a refusal the world may be in
  a half-updated state; after five in a row the simulation pauses. `SendWorld` (an `unsafe impl Send` wrapper) moves the
  world from the loading thread: `World.random` is an `Rc`, but the world is created, then moved whole, with no clone
  left behind.
- **Also here:** more block models in the preview
  renderer (pistons, heads, stairs, rails, wire, torches, fire, repeaters, furnace / dispenser fronts, panes, fences as
  posts); `docs/SANDBOX.md` and `play-sandbox.bat` document and start it.

## D60. Comparators and analog signal sources
- **What:** `ComparatorBlock` (ids 149 / 150) in `world/redstone.rs`: `DiodeBlock` signal/neighbour/tick/added/removed
  plus `ComparatorBlock` input (analog sources in front or behind one solid block), subtract mode, side inputs of signal
  sources, `shouldBePowered`, output stored in the block entity; `World.updateNeighborComparators` now calls them; analog
  sources: dispenser, dropper, chest, trapped chest (double chests in vanilla's slot order, blocked by a solid block
  above), furnace, hopper, brewing stand (inventory `floor(sum(size / min(64, max)) / slots * 14) + (used > 0)`),
  cauldron, end portal frame, command block, detector rail (no minecarts), jukebox (empty only). Trapped chests and
  droppers got the chest / dispenser callbacks; the tick's `this.powered` is the instance the call was made on.
- **Oracle:** `worldcircuits` now also has 48 comparator areas (two comparators each: one reading the source directly, one
  through a stone block; repeater-or-wire behind; cauldron-driven or wire-driven side inputs; timed container changes
  recorded as `circitem`). The comparator output signal is part of the per-tick hash. 300 ticks identical, all chunks identical.
- **Mutants:** inventory sum / floor / used bonus, cauldron, eye, subtract mode, `>=` tie, priority, `willTickThisTick`,
  block entity removal, solid-above, the second `updateNeighborComparators` case are caught. Survivors: double-chest
  west / north slot order (float sum order rarely changes the floored result), reading through a solid block when the input
  is already 15, `tick`'s flags 4 vs 3, and `this.powered` after the replacement (equivalent: the metadata has bit 8).
- **Lesson:** a switched redstone block next to a dispenser / dropper makes it dispense with its own unseeded Random
  (non-deterministic golden): keep power sources away from them.
- **Not ported:** `ComparatorBlock.use` (players), `doEvent`, `isLockedByOcelot` (no entities), jukebox records, minecart
  contents under a detector rail.

## D61. Furnaces tick (smelting, fuel, lit state)
- **What:** `FurnaceBlockEntity.tick` (`world/redstone.rs`): fuel burns down, new fuel is taken when the input can be
  cooked (`getFuelTime`: wooden slab 150, wood-material blocks 300, coal block 16000, wooden tools / sword / hoe 200, stick
  and sapling 100, coal 1600, lava bucket 20000 leaving a bucket, blaze rod 2400), 200 ticks per item, `canCook` with the
  output stack rules, the `SmeltingManager` table (20 recipes), `markDirty` -> `updateNeighborComparators`, and
  `FurnaceBlock.updateLitState` (setBlock to the other furnace with `ignoreBlockRemoval`, metadata put back, the same block
  entity set again). The lit furnace (62) got the furnace callbacks.
- **Order:** vanilla ticks `World.blockEntities` in insertion order; the port ticks furnaces sorted by position, before the
  moving blocks. Only furnaces that affect each other (through comparators / redstone) could tell; none do in the oracle.
  Track it if a suite ever needs it (model the world's block-entity list).
- **Oracle:** `worldfurnaces` (option `furnaces`: the `circuits` machinery with entity ticks): 80 furnaces with random inputs,
  fuels, pre-filled outputs and timed slot changes, half with a comparator and a lamp; furnace state (fuel, cook time,
  slots) is part of the per-tick area hash. 800 ticks identical (after the warm-up), all chunks identical.
- **Mutants:** 18 / 21 caught. Survivors: the 64-vs-max-stack output rule at 63, an output of the right id but other
  metadata, and the metadata restore in `updateLitState` (equivalent here: `onAdded` recomputes the same facing).
- **Probe fix found on the way:** a new entity-tick variant must also be excluded from the falling-block / item set-up
  `else` branch, or the probe silently adds them (the per-area tick-1 hashes, `circareahash`, located it).
- **Not ported:** XP from smelting (taken by players), hoppers feeding furnaces, furnace NBT `totalFuelTime` (not saved).

## D62. Hoppers, container inventories, the world's block-entity list
- **What:** `world/hoppers.rs`: `HopperBlock` (enabled unless powered: metadata bit 8, flags 4; the bowl + four walls as
  collision boxes, bounds left a full cube; full-cube ray shape; drops and comparator updates on removal) and
  `HopperBlockEntity.tick` (cooldown -1 when new, counts down; `transferItems`: push one item into the faced inventory with
  side `OPPOSITE[facing]`, then always pull one from above - a furnace by its side-0 slots - or the first live item entity in
  the block above; cooldown 8 and `markDirty`). The `Inventory` operations per kind: chest (a double chest's halves in
  `DoubleInventory` slot order; `setItem` / `removeItem` mark dirty), dispenser / dropper (the same), furnace
  (`SidedInventory`: slots by side, output never accepted, fuel slot only fuel, from below only empty buckets come out of
  the fuel slot), hopper (no dirty marking in `setItem` / `removeItem`; a hopper target gets cooldown 8 and is marked dirty
  twice). Merging follows `canMergeItems`.
- **The block-entity list** (`World::be_list`): `World.blockEntities` in insertion order for the non-moving block entities
  (appended by `setBlockEntity`, moved to the end when replaced, dropped on removal, a loaded chunk's in its HashMap order).
  Furnaces and hoppers tick in this order (this replaces D61's position order); a furnace keeps its place through the
  lit-state swap (vanilla cancels the removal of the same object). Moving blocks still tick after the others in their own
  list (vanilla interleaves them): track it if a suite mixes pistons with hoppers / furnaces in one tick.
- **Oracle:** `worldhoppers` (option `hoppers`, circuits machinery with entity ticks; item entities recorded as
  `circentity` and dropped after the generated entities are removed): 40 areas - chest -> hopper -> chest; a furnace fed
  from above and the side, emptied from below; four hoppers in a row into a chest / dispenser / dropper / hopper with a
  switched redstone block; a double chest above two hoppers; a hopper switched off from the start. Container slots and
  hopper cooldowns are part of the per-tick area hash (also for `worldcircuits` / `worldfurnaces`, recaptured). 600 ticks,
  all item entities and all chunks identical.
- **Mutants:** 16 / 19 caught (cooldowns, push-then-pull, enabled bit, push order and side, fuel slot rule, bucket rule,
  merge space, pickup and leftover, double chest order, block-entity list order, bowl collisions, tick countdown).
  Survivors: `furnace getSlots(0)` order [2, 1] vs [1, 2] (equal unless a bucket sits in the fuel slot), `>` vs `>=` in
  `canMergeItems` (equivalent: no space either way), the chest's own `markDirty` in `setItem` (a dirty mark follows anyway).
- **Not ported (panics):** brewing stands as hopper sources / targets, item tags in merging, minecarts, facings 6 / 7.

## D63. Dispensers and droppers firing; chest bounds; item pinning refined
- **What:** `DispenserBlock.tick` -> `dispense` / `DropperBlock.dispense` (`world/hoppers.rs`): `pickNonEmptySlot` with the
  block entity's own Random; the default behaviour (one item out of the face at `getDispensePos`, y - 0.3, World.random: a
  speed and three Gaussians, spread 0.0075F x 6); TNT (a primed TNT in front, `x + 0.5F`); flint and steel (fire in front,
  `takeDamage` without enchantments draws nothing; a TNT in front is primed and removed); droppers push one item into an
  inventory in front (`HopperBlockEntity.pushItem` with the opposite side) or drop it. The other registered behaviours
  (projectiles, potions, spawn eggs, fireworks, fire charges, boats, buckets, bone meal, armour, minecarts) panic.
- **Pinning:** `DispenserBlockEntity.random` is `new Random()` in vanilla: the probe sets each to `new Random(seed)` and
  records `circpin`; the port's block entity holds `Option<JavaRandom>` and refuses to fire unpinned. The item listener now
  replaces an item's x / z velocity only while its y velocity is still the constructor's exact 0.2F - a dispenser sets the
  velocity before adding (same rule in `World::add_entity`). Yaw and the entity Random are pinned as before.
- **Chests:** collision boxes are the block's shared bounds (constructor shape, or `ChestBlock.updateShape` left by a ray
  trace), and ray tracing applies `ChestBlock.updateShape` (towards a neighbouring chest of the same block).
- **Oracle:** `worlddispensers` (option `dispensers`): 80 dispensers / droppers with random facings (set after placement:
  `onAdded` picks its own; recorded as `circmeta`), contents and switched power; droppers facing a chest, a hopper or air.
  500 ticks, 658 dispensed items and all chunks identical. Mutants 9 / 11 caught; survivors: the fire's set-block flags
  (3 vs 2) and the dropper's push side into non-sided containers (both equivalent in this layout).
- **Lesson:** a block's `onAdded` can overwrite the metadata a probe passes to `setBlockWithMetadata` (dispensers, furnaces,
  chests, pistons...): set such metadata afterwards with `setBlockMetadata`, or the random variety silently collapses (here
  every dispenser faced 3 until it was noticed by counting facings).

## D64. Bone meal (DyeItem.fertilize) from dispensers; Item.random pinned
- **What:** `World::fertilize` (`world/hoppers.rs`): saplings (`World.random.nextFloat() < 0.45`: `tryGrow`, the first time
  only the 8 bit), mushrooms (`< 0.4`: removed, `new HugeMushroomFeature(variant)` - the colour draw still happens, then is
  replaced; neighbours notified - or put back), stems and crops (`+ MathHelper.nextInt(random, 2, 5)`, at most 7; full ones
  refuse), cocoa (one stage), grass (128 tries with the static `Item.random`: tall grass 9 in 10, else yellow / red flower
  2 : 1, each only where it can stay). The dispenser's dye behaviour applies it for bone meal (dye 351:15); other dyes are
  dropped.
- **Pinning:** `Item.random` is a protected static `new Random()`: the probe sets it (reflection) and records
  `circitemrandom`; `World::item_random` refuses unpinned use. **Pitfall found:** `JavaRandom` is plain data - a `clone()`
  copies its state, so drawing on a clone restarts the sequence on the next use. Shared Randoms must be borrowed (World.random
  is an `Rc`) or taken out and put back, never cloned per use.
- **Oracle:** `worlddispensers` grew 24 bone meal areas (sapling on dirt, mushroom on mycelium, stem / crop on farmland,
  cocoa on a jungle log, grass field); container items can now carry metadata (`circitem ... i:meta`), and the probe records
  per-area hashes for every tick (`circareahash i:tick ...`) so a divergence names its area. 500 ticks, all chunks identical.
- **Mutants:** 9 / 12 caught. Survivors: the mushroom's 0.4 threshold (no draw fell between 0.40 and 0.45), the huge
  mushroom's neighbour flags (nothing around to notice) and the grass walk's solid-block check (the field is flat and open).

## D65. Nether raw generation
- **What:** `mc_core::nether::NetherGenerator` = `NetherChunkGenerator.getChunk` up to the block array: the 5 x 17 x 5
  density grid (five Perlin noises; the scale and depth noises are sampled and their results never used, as in vanilla;
  the y curve uses `Math.cos`, computed with fdlibm, D29), netherrack / lava below y 32 / air, `buildSurfaces` (soul sand
  and gravel bands at y 60..65 from transposed noise indexing as in vanilla, random-depth bedrock floor and roof with the
  short-circuited second draw), and `NetherCaveCarver` (lava stops a tunnel, y below 120, the carved column one block above
  the loop's y - vanilla's index). Every biome is HELL (8). The fortress records starts only during `getChunk`.
- **Oracle:** `worldnether` (ServerProbe mode `nether`, `NetherProbe`): a fresh `NetherChunkGenerator` on the live server's
  Nether world, 169 chunks around (0, 0) plus 5 far ones (up to |x| 58594). All 174 identical; 10 of 10 mutants caught.
- **Next:** fortress pieces (`FortressPieces`, 1400 lines), Nether population (lava pockets, fire, glowstone, mushrooms,
  quartz), the Nether as a World (no sky light, its brightness table) and a whole-dimension comparison of saved chunks.

## D66. Nether fortress layout
- **What:** `structure/fortress.rs`: `FortressStructure.isFeatureChunk` (a third of the 16x16-chunk regions, at a chunk
  4..11 into it), `FortressStructure.Start` (the start bridge crossing with its facing drawn and the same box for every
  facing, children in random order, `moveBetweenYCoords(48, 70)`), all 14 piece classes' `of` boxes, constructor draws
  (turn chests `nextInt(3) == 0`, bridge end seeds `nextInt()`), `addChildren`, the two weight lists with their static
  counts, `getTotalWeight`'s -1, `previous` and connector rules, and piece NBT (ids NeBCr ... NeStart, Chest / Mob / Seed).
  Vanilla quirk kept: beyond 112 blocks from the start a bridge end is created (drawing its seed) but not added.
- **Oracle:** `worldnether` now also holds a fresh `FortressStructure` over chunks -40..40 (8 starts, HashMap order) and
  300 starts from seeded Randoms (with the Random's state after). All identical as NBT bytes.
- **Not yet:** the pieces' `postProcess` (blocks, chests, blaze spawners) - next, via `j2r`.

## D67. The Nether as a World: population and fortress blocks
- **What:** `ChunkSource::new_nether` (the Nether generator, the fortress as the only structure; chunks get no height-map
  pass, as `NetherChunkGenerator.getChunk` never calls `populateHeightMap`), `populate::populate_nether` (fortress
  post-processing first, lava pockets, fire patches, both glowstone clusters - the same code -, brown and red mushrooms,
  quartz veins in netherrack, hidden lava pockets; `fallImmediately` set), and the fortress pieces' `postProcess`
  (translated by `tools/scripts/gen_fortress.py` with j2r; hand-fixed: the bridge end's own `new Random(seed)`, the blaze
  spawner's entity, the castle entrance's lava ticked at once, the loot table).
- **Pinning:** the Nether's `World.random` is unseeded in vanilla and population fire draws it (`FireBlock.onAdded`'s tick
  delay): the probe seeds it (`netherrandom`).
- **Oracle:** `worldnetherpop` (ServerProbe mode `netherworld`): the server loads Nether chunks -10..10 (x outer) through
  its chunk cache, saves, and the 494 saved chunks are compared byte for byte (entities masked). The area holds a fortress
  (77,807 nether bricks, 5 blaze spawners, 12 loot chests, nether wart) and every population feature. All identical; 12 of
  12 mutants caught.

## D68. The End: generation and population
- **What:** `mc_core::end::EndGenerator` = `TheEndChunkGenerator.getChunk`: the 3 x 33 x 3 grid with the island shape
  `100 - sqrt(x^2 + z^2) * 8` (floats, clamped -100..80), the top faded to -3000 and the bottom to -30, interpolated over
  8 x 4 x 8 cells to end stone; `buildSurfaces` only touches stone, which the End lacks (kept, a no-op); every biome THE_END
  (9); `populateHeightMap` as the overworld. `ChunkSource::new_end`, `populate::populate_end`: the THE_END biome's
  `EndIslandDecorator` with `World.random` - `placeVeins` (no stone to replace, but its draws happen; shared with the
  overworld decorator now), a 1 in 5 obsidian pillar on end stone (height 6..37, radius 1..4, bedrock cap, an ender
  crystal), and the ender dragon at chunk 0, 0 (its yaw drawn). The crystals and the dragon are recorded in
  `World::end_entities` (entities are not ported; the saved chunks' entity lists are masked).
- **Pinning:** the End's `World.random` is unseeded in vanilla: the probe seeds it (`endrandom`).
- **Oracle:** `worldend` (ServerProbe mode `endworld`): 10 raw chunks (up to 3000, 3000) and the server's End, chunks -8..8
  loaded in order: 289 saved chunks identical (6,555 obsidian blocks, 12 pillars, the dragon). 10 of 11 mutants caught;
  the survivor is the scale noise, which vanilla computes and only feeds into an unused value.

## D69. Entity Randoms made reproducible in the oracle (a clean-room java.util.Random on the boot class path)
- **Problem:** every `Entity` gets `random = new Random()` (time-seeded) in its constructor, and code uses it before the
  entity is added - a dispenser's projectile `setVelocity` draws Gaussians from it, mobs' `initialize` draws equipment
  chances. A world listener (D49) is too late, and Mojang's classes must stay untouched.
- **Decision:** suites marked `"boot": True` in `oracle.py` run the probe JVM with `-Xbootclasspath/p:` and
  `oracle/java/boot/java/util/Random.java`: a clean-room implementation of the algorithm the Random API specifies (48-bit
  LCG, `nextInt(bound)` with its power-of-two shortcut and rejection loop, `nextLong`, `nextFloat`, `nextDouble`, polar
  `nextGaussian` with StrictMath, `setSeed`, the private `seed` AtomicLong the probes reflect on). Seeded Randoms behave
  exactly as the JDK's; only an unseeded `new Random()` made directly by the constructor of the class named by the
  property `oracle.entityClass` (the game's `Entity`, set by `ServerProbe.main`) gets the seed `oracleEntityRandoms++`.
  The probe resets the counter before an entity suite's set-ups and records it after every tick (`entrandoms`); the port
  counts constructions in `World::entity_randoms` (incremented in `add_entity`: vanilla constructs before adding, and a
  rejected add still constructed) and checks the count every tick.
- **Alternatives rejected:** a bytecode agent rewriting `Entity.<init>` (needs ASM, more moving parts); seeding every
  `new Random()` in the JVM (the port would have to mirror the server's start-up). Not done: entity constructions the port
  does not model as `add_entity` (lightning bolts, items dropped before entities tick) will show up as count mismatches -
  they fail loudly rather than diverge.
- **Verified:** `worlddispensers` runs on the oracle Random: identical as before, and the counts (658 by the end) match the
  port every tick.

## D70. Thrown projectiles (snowballs, eggs) and atan2
- **What:** `ThrownEntity` (`entity.rs`, `world/projectiles.rs`): `dispense` (`setThrowableHeading`: normalized by a float
  length, Gaussian spread `gaussian * 0.0075F * variation` evaluated left to right - a one-ulp difference otherwise, found by
  the oracle -, times the force; yaw / pitch from `atan2`), the tick (block ray trace, the nearest entity whose box grown by
  0.3 the path clips (`Box.clip`, now `Aabb::clip`), collision removes it, position, yaw / pitch eased by 0.2 with the
  +-180 wrap, drag 0.99 or 0.8 in water, gravity 0.03) and the generic `Entity.baseTick` parts (water with the splash's
  draws from the entity Random, fire, lava, the void). Dispensers throw snowballs and eggs (force 1.1, variation 6, aimed
  y + 0.1F); the entity's Random is seeded by construction order (D69).
- **atan2:** `mc_jvm::strict_trig::atan` / `atan2` port fdlibm (`s_atan.c`, `e_atan2.c`); the `javamath` oracle now checks
  that `Math.atan2` equals `StrictMath.atan2` on the oracle JVM (it does) and 30,169 results bit for bit.
- **Oracle:** `worlddispensers` (boot Random) with snowballs in a third of the slots and water in front of some dispensers:
  thrown entities hashed every tick (position, velocity, yaw, pitch, the entity Random): identical, up to 19 in flight.
  Mutants: gravity, drag, water drag, splash draws, block hits, force, aim, float length caught; yaw easing and the pitch
  wrap survive (equivalent for straight shots), entity hits are not exercised yet (refused paths: eggs hatching chickens,
  portals).

## D71. Arrows from dispensers
- **What:** `ArrowEntity` (`entity.rs`, `world/projectiles.rs`): `dispense` (as the throwables, but every Gaussian gets a
  random sign: `nextGaussian() * (nextBoolean() ? -1 : 1)`), the tick (first-tick yaw / pitch, stuck when the stored
  block's collision box strictly contains the position, 1200 ticks in the ground, leaving the ground scales the velocity
  by `nextFloat() * 0.2F` per axis; in the air a ray trace that passes through blocks without a collision box
  (`World::ray_trace_ext`, `rayTrace(from, to, false, true)`), a block hit stores block and metadata, sets the velocity
  to the float hit offset and backs off by `v / |v| * 0.05F`, one float for the sound; drag 0.99 / 0.8 in water,
  gravity 0.05; `checkBlockCollisions`). Dispensers shoot item 262 with pickup 1 (force 1.1, variation 6).
- **Entity hits:** an entity whose `damage` returns false (falling blocks, primed TNT: the only colliding entities so
  far) bounces the arrow (velocity * -0.1F, yaw and last yaw + 180, air ticks 0). Ported, not yet exercised.
  Refused (panics): a burning arrow hitting an entity, an arrow hitting a block with `onEntityCollision` effects
  (plates, buttons, tripwire, portals, TNT, cobweb, detector rails).
- **Oracle:** `worlddispensers` slots now also hold arrows; the `thrownstate` hash covers thrown entities and arrows in
  entity order. Identical every tick (up to 92 projectiles, 85 arrows at once, arrows stay in the ground past 300
  ticks). 14 of 14 mutants caught (pass-through flag, back-off, sound draw, lifetime, gravity, open box, release
  scale, float hit offset, variation, Gaussian sign, first-tick angles, pitch easing, water drag, block collisions).

## D72. Projectiles hitting entities
- **What:** `worlddispensers` parks a primed TNT with a 2000-tick fuse (`circtnt x y z fuse`, spawned at x + 0.5, y,
  z + 0.5 with the other entities, so its constructor angle is pinned and it counts as an entity Random) three blocks in
  front of about half the horizontal dispensers. Arrows bounce off it (TNT's `damage` returns false), snowballs break on
  it. The `tntstate` hash is now compared whenever the golden has it, not only in the TNT suites.
- **Oracle:** 19 TNT and every projectile identical each tick; 7 entity hits in 500 ticks. Mutants caught (6/6): the
  bounce factor, both yaw flips, the arrow's entity branch, the snowball's, the nearest-entity choice.
- **Stat:** `World::projectile_entity_hits` counts hits for the tests (as `torch_burnouts`).

## D73. Math.random() pinned
- **Why:** living entities' constructors take their yaw (and two other fields) from `Math.random()`; item entities,
  primed TNT and lava fizz particles draw it too. Pinning each value afterwards (as the item / TNT pinners do) does not
  scale to mobs.
- **What:** the oracle's boot `java.util.Random` keeps the instance made by `Math$RandomNumberGeneratorHolder` in
  `Random.oracleMath`; boot suites reseed it with 4242 where the entity counter is reset (D69) and record its state
  every tick (`mathrandom i:tick l:seed`). The port keeps `World::math_random` and draws it at every ported call site:
  `add_entity` (item 4: bobOffset, yaw, velocity x / z; primed TNT 1), `fizz` (16). It is JVM-wide in the original, one
  per World in the port: suites with several dimensions ticking entities would need one shared instance.
- **Oracle:** `worlddispensers`: identical on all 500 ticks; an item drawing 3 instead of 4 is caught at tick 5. Fizz
  draws are not exercised by a boot suite yet. The existing pinners stay (they overwrite the values; the draws happen).
- **Alternative:** recording each `Math.random()` value per call site - more probe code per entity kind, no gain.

## D74. The first mob: bats (LivingEntity, MobEntity, stepping, suffocation)
- **What:** `world/mobs.rs` with `entity::{LivingBase, MobBase, BatEntity}`: the living constructor (three
  `Math.random()`, D73: two render fields and the yaw - in radians, a vanilla bug kept), `Entity.baseTick` +
  `LivingEntity.baseTick` (water splash, in-wall check, breath, timers, death ticks), `MobEntity.baseTick` (ambient
  sound: `nextInt(1000) < delay++`, the bat's squeak chance and pitch), `mobTick` (velocity cut-off, AI, jump, travel:
  slipperiness, `0.16277136 / f^3`, air speed 0.02, climbing, gravity 0.08 * 0.98, water travel 0.04 / 0.8),
  `MobEntity.serverTickAi` with empty selectors (counters only), the move / look / jump / body controls, and
  `BatEntity` (roosting under a solid block at `(int) y + 1`, the box-less `y` snap, the random hang position, signum
  velocity easing, yaw from atan2, `velocityY *= 0.6`). `Entity.move` stepping (step height 0.5) is ported.
- **Damage:** `takeDamage` for sources without an attacker (suffocation reaches it): the half-window of 20
  invulnerable ticks, absorption, `markDamaged`'s `nextDouble`, the swing direction from `Math.random()`, the sound
  pitch draws, death (`tickPostDeath`: removed after 20 ticks, 20 x (3 Gaussians + 3 floats)). Armor and enchantment
  protection are not ported; `EnchantmentHelper.RANDOM.nextInt(1)` is drawn by vanilla (always 0, static and
  unseeded): not modelled, unobservable so far.
- **Oracle:** suite `worldbats` (variant "bats", boot Random): 16 closed stone boxes, water floors, ceiling holes,
  41 bats roosting or flying, ceiling blocks above roosting bats removed and put back (one bat suffocates in the
  restored block). `mobstate` hashes position, velocity, yaw, pitch, head / body yaw, health, the Random, ground and
  roosting every tick: identical for 400 ticks (up to 3 hurt at once), Math.random() too. 30 of 30 mutants caught
  (ambient sound, roost snap, hang position, easing, forward speed, roost / head-turn chances, air speed, gravity
  damping, look / body controls, damage amount / window / draws, the waking, the yaw draw, water travel, stepping,
  breath).
- **Also:** projectile yaw / pitch now evaluate `atan2(..) * 180.0 / (float) PI` left to right (was `* (180 / PI)`,
  which can round differently); the dispenser suite is unchanged.

## D75. Chickens: goals, path finding, navigation
- **What:** `world/ai.rs`: `PathFinder` (A* with vanilla's `BinaryHeap` - strict `<` sift rules, ties as vanilla -,
  nodes keyed by `PathNode.hash` like the `Int2ObjectHashMap`, neighbours +z, -x, +x, -z, blocking types incl. water,
  rails, fences / gates / walls, trapdoors, the fall limit `getSafeFallDistance` 3), `Path` (`equals` by nodes: an
  equal new path keeps the old one's index), `PathNavigation` (`moveTo`, `tick`, `updatePath` with the
  `canMoveDirectly` shortcut and the 100-tick stuck check, swimming surface), `TargetFinder.getTarget`, the movement
  control (yaw at most 30, speed times `MOVEMENT_SPEED`, jumps) and the look control. `world/mobs.rs`: the chicken
  (`ChickenEntity`: its 8 goals in a `GoalSelector` port - every third tick re-evaluated with `canUse`'s priority /
  control-bit rule, else only `shouldContinue`; flapping and slow fall; the egg cooldown draw), jumping, pushing
  (`Entity.push`), `LivingEntity.checkFallDamage` (the water check mid-move, `onFallenOn`), step sounds (walk distance,
  the swim sound's draws), and a chicken's death drops (feathers `nextInt(3) + nextInt(1)`, raw chicken).
  `Entity.move` is split into `move_collide` / `entity_check_fall` / `move_zero_velocity` / `move_tail`.
- **Vanilla quirk kept:** `WanderAroundGoal` never starts once `farFromPlayerTicks` reaches 100, and without players
  nothing resets it: the suite spawns chickens in waves (ticks 0, 100, 200, 300) so wandering and path finding run all
  along.
- **Math.sin / cos:** `LookAroundGoal` uses `Math.cos` / `Math.sin`, which HotSpot may compute an ulp off fdlibm
  depending on JIT state (the `jmath` record). The port uses fdlibm; the offsets only feed an atan2 then a float, and
  the oracle's two-run determinism check would expose a difference.
- **Oracle:** suite `worldchickens` (variant "chickens", boot Random): 12 walled pens (grass / stone floors, stone
  blocks, slabs, tall grass, fence posts, pools), 37 chickens; one suffocates and drops raw chicken. Every tick
  identical for 400 ticks (mobstate, entity counts, Math.random, items). 40 of 40 mutants caught (heap order,
  neighbour order, range, fall limit, node centring, path shortcuts, stuck check, controls, goal selector cadence and
  priority rule, wander / look-around chances, swim jumps, flapping, pushing, jump strengths, egg draw, drops,
  blocking types, path equality, step sounds, the mid-move water check).

## D76. Pigs, cows, sheep: animals by kind, a data-driven goal selector
- **What:** `ChickenEntity` became `entity::AnimalEntity` with an `AnimalKind` (chicken, pig, cow, sheep); the goal
  selector holds `(priority, Goal)` entries (`Goal`: swim, escape danger, player control, breed, tempt, follow parent,
  wander, look at player, look around, eat grass, each with its control bits and state). Per kind: size, health,
  `MOVEMENT_SPEED` (cow 0.2F, sheep 0.23F as floats), `canFloat` (all but chickens: water blocks their paths), goal
  lists (the pig's player-control goal and two tempt goals, the sheep's eat-grass goal: 1 in 1000, 40 ticks, tall
  grass broken or grass turned to dirt at 4 ticks left, the wool regrows), death drops.
- **Bug found by the oracle:** `Entity`'s constructor sets `blocksWalkedOn = 1`; the port started at 0, so an
  entity's first horizontal move in water drew the swim sound's two floats early. Fixed in `EntityBase::new`.
- **Debugging aid:** the probe now writes `mobone` records (every field of every living entity, every tick); on a
  `mobstate` mismatch the test names the first differing mob and field and dumps the port's entity.
- **Oracle:** suite `worldanimals` (variant "animals", boot Random, 1100 ticks - entities stop ticking at 1200
  without players): 12 pens (one kind each, half of them sheep), animals in waves up to tick 900, tall grass. Every
  tick identical (up to 44 animals; one sheep eats grass). 12 of 12 mutants caught (sizes, float speeds, floating, the
  pig's goal list, the eat-grass chance / timer / flags / navigation stop, controls, ambient interval, blocksWalkedOn).

## D77. Fall damage; drops at death
- **What:** `Entity.checkFallDamage` inside a living entity's move calls `LivingEntity.takeFallDamage` (no rider, no
  jump boost: `ceil(distance - 3)` FALL damage, which bypasses armor; the fall / step sounds draw nothing) before
  resetting the distance; chickens override it away. A death's drops now happen inside `die` (the loot kind and its
  state - pig saddle, sheep shear / colour - live in `LivingBase::loot`), so a mob killed mid-move drops at once.
- **Oracle:** `worldanimals` spawns a third of the animals 3 to 14 blocks up: a pig, a cow and a sheep die of the fall
  (porkchop, beef, wool); every tick identical for 1100 ticks. 6 of 6 mutants caught (threshold, the chicken's
  override, the distance reset, the pig's count, the sheep's shear check, the drops).

## D78. Zombies; fire and cactus damage
- **What:** the path-finding mob struct is now `entity::PathMob` with `MobKind` (the animals and `Zombie`). The zombie:
  0.6 x 1.8, 20 health, speed 0.23F, follow range 40, natural armor 2, can open doors (path finding), ambient interval
  80; `initAttributes` draws the reinforcements chance (`nextDouble`) before the living constructor's `Math.random`;
  goals swim, break door, two melee attacks, move towards restriction, wander through the village at night, wander,
  look at player, look around (without players, villagers, villages or doors only the swim / wander / look ones ever
  start; the door check reads the blocks; the target goals never start and draw nothing). `mobTick`: daylight burning
  (sunny, brighter than 0.5 at 0.66 of its height, `nextFloat() * 30 < (b - 0.4) * 2`, open sky: on fire for 8 s), then
  `MonsterEntity`'s arm swing and `farFromPlayerTicks += 2` in the light (so wandering stops sooner); peaceful removes
  it. Drops `nextInt(3)` rotten flesh. Pathfinding favour `0.5 - brightness`.
- **Damage:** burning living entities take ON_FIRE 1 (bypasses armor) every 20 ticks in `baseTick`; a move's cactus /
  fire damage (CACTUS, IN_FIRE: armor applies, `(25 - armor) / 25`) and the fizz of a burning entity put out (water
  flag or rain: 2 floats) are applied in order.
- **Oracle:** suite `worldzombies` (variant "zombies", boot Random, 1100 ticks): 12 walled pens, half roofed, pools,
  cacti on sand, zombies in waves; many burn, 11 rotten flesh drop. Every tick identical. 17 of 17 mutants caught (fire
  cadence and amount, armor, cactus through armor, the reinforcement draw, burn chance / sky / duration, the light
  counter, drops, favour, brightness height, the fizz draws, ambient interval, speed as float, follow range).

## D79. Skeletons and creepers
- **What:** `MobKind::Skeleton` (0.6 x 1.8, 20, 0.25; burns in daylight like the zombie; goals swim, avoid sunlight -
  turns on `PathNavigation.trimPath`, whose `truncate(i - 1)` can make a path's length -1, so `Path::length` is now an
  `i32` -, escape sunlight (10 tries for a shaded spot the monster favours), wander, look goals, and the melee goal
  `updateAttackType` appends last; drops `nextInt(3)` arrows then `nextInt(3)` bones) and `MobKind::Creeper` (0.6 x 1.8,
  20, 0.25; ignite / flee-ocelot / melee goals never start without targets or ocelots; the fuse burns down before
  `super.tick` and fall damage feeds it, `(int) (fuse + distance * 1.5F)` capped at 25; no ambient sound, so no pitch
  draws - a bug the oracle found; drops `nextInt(3)` gunpowder).
- **Oracle:** suite `worldmonsters` (variant "monsters", boot Random, 1100 ticks): 12 pens, skeletons and creepers in
  turn, roofed in pairs, pools, a third dropped from the air. Every tick identical (skeletons burn and drop arrows and
  bones).
- **Mutants: NOT yet valid** - see D80. First real results: the trimPath length (-1 vs 0) and disabling trimming both
  SURVIVE (the suite does not reach a path that trimming changes). To do.

## D80. Correction: the mutation results of D71-D79 were invalid
- **What happened:** the mutation scripts written in sessions 28-32 ran `subprocess.run(["bash", ...])`. On this
  Windows machine that is WSL's `System32\bash.exe`, which fails at once with no output, and the scripts counted
  "no `test result: ok.`" as KILLED - so every mutant was reported killed. The earlier sessions' scripts used Git
  Bash's full path and counted only `FAILED`, so D70 and before are unaffected. The differential tests themselves are
  real (they caught `blocksWalkedOn` and the creeper's ambient pitch), and D73's single mutant was run by hand.
- **Re-run so far (fixed harness: Git Bash by path, KILLED only on `test result: FAILED`):** D71 arrows: 10 killed,
  3 SURVIVED (the pass-through ray-trace flag, the open-box containment `>` vs `>=`, the first-tick yaw / pitch), 1
  invalid (compile error); D72 hits: the first mutant killed, the rest not yet re-run. D74-D79: not yet re-run.
- **To do:** re-run the sets for D72-D79 (lists: the session scratchpad's `mut_*.py`, or rebuild them from the
  D-entries), explain or close every survivor (more oracle set-ups where a branch is unreached), then replace the
  "N of N mutants caught" claims in D71-D79 and FIDELITY.md.

## D81. Redstone inputs and outputs, and a contraption suite
- **What:** `world/redstone_io.rs`: `use` of levers, stone / wooden buttons, wooden doors and trapdoors (no player; sound
  events not modelled), button ticks (stone release 20, wooden 30) and arrows pressing wooden buttons, pressure plates
  (stone: living entities; wooden: any entity; weighted gold / iron: item counts, **weights 64 and 640 in 1.6.4** - the
  wiki's 15 / 150 are later - `ceil(min(w, n) / w * 15)`, tick rate 10, neighbours updated around and below), tripwire
  (collision, 10-tick re-check, hooks told), note blocks (`NoteBlockBlockEntity` now holds `note` and `powered`; a block
  event on a rising edge), trapdoors by signal (and removal when unsupported), daylight sensors (block entity ticking every
  20th world tick; `round(light * cos(eased sun angle))` as `floor(x + 0.5)`). `Entity.checkBlockCollisions` now sees the
  live entity (entities tick on a copy), so plates and tripwire react to entities that moved this tick. Trapdoors drop themselves.
- **Quasi-connectivity** needed no new code: `piston_should_extend` and the dispenser check already read the cell above
  and its neighbours (`getSignal(x, y + 1, z, ...)` two high included) exactly as `PistonBaseBlock.isGettingPower`; the
  suite is what proves it. Block updates are sent in vanilla's order (-x, +x, -y, +y, -z, +z), scheduled ticks run before
  block events, pistons move on events: all already in the port and now exercised by these contraptions.
- **Oracle:** suite `worldredstone` (variant "redstone", boot Random, entity ticks, 600 ticks, `ServerProbe.redstoneSetups`):
  96 areas of 16 kinds - quasi-connectivity of pistons and dispensers / droppers by four source types and update-based
  activation; sticky pulses of 1..10 ticks; pulse shaping through repeaters and a torch into lamps; clocks (repeater loop,
  subtracting comparator, torch-repeater loop); a piston moving wire / torch / lever / repeater / comparator / a redstone
  block; a double piston extender powered by quasi-connectivity; an Etho hopper clock; lamps; note blocks on four floors;
  TNT by redstone; doors, trapdoors and gates by signal and `use`; levers and buttons (and a dispenser shooting a wooden
  button); plates with dropped items; tripwire with items; daylight sensors. The golden also records the pending scheduled
  ticks (`pendinglist`) and each area's cells when its hash changes (`circareadump`), so a divergence prints vanilla's and
  the port's blocks side by side. Every tick identical (blocks, metadata, comparator / note / container state, pending ticks,
  World.random, Math.random, entity hashes, moving blocks). Found by it: the plate weights, the live-entity lookup, the
  trapdoor drop.
- **Mutants (41, fixed harness, D80):** 29 killed. Survivors: equivalent - the flags 2 vs 3 of button / door `setBlockMetadata`
  (client notification only), the trapdoor drop / remove order (the drop uses the saved metadata), the note block's
  instrument for sand and its block-event result (sound only), the sensor's `- ambientDarkness` (0 in this world);
  killed by `worldcircuits` instead - locked repeaters ignoring their side input, the wire's `z + 1` update; not exercised
  here - quasi-connectivity two blocks up and a piston's own cell, the heavy plate's weight bucket, the pressed button's
  box depth, the sensor's 20-tick period and sun-angle easing, a sensor's direct signal.

## D82. Spiders (the old AI) and lava / drowning / void damage
- **What:** `MobKind::Spider` (1.4 x 0.9, 16 health, `MOVEMENT_SPEED` 0.8F, climbs walls, ignores cobwebs) on the **old
  AI** (`aiEnabled` false): `old_ai_tick` ports `PathFinderMobEntity.aiTick` (no players: no target; a wandering path on 1
  tick in 180 without a path / 1 in 120, only while `farFromPlayerTicks < 100`; 10 candidate spots within 6 / 3, the
  strictly most favoured; following nodes with the yaw turned at most 30, jumping at a higher node, when blocked without a
  path or in liquid with 80 %; 1 tick in 100 or no path: `MobEntity.aiTick`'s random turns), the old AI's travel (speed
  0.1F, water 0.02), `LivingEntity.bodyMovement`, the climbing-wall flag set from `collidingHorizontally` after each tick
  (climbing clamps the velocity and sets 0.2 when blocked), string drops. Lava / drowning / void for all living entities:
  `takeLavaDamage` (LAVA 4, armor applies, on fire 15 s, fall distance halved), lava travel (x0.5, -0.02, step up),
  the void (`y < -64`: OUT_OF_WORLD 4 each time the 20-tick window allows), drowning (breath 300 down to -20, then 48
  float draws for the 8 bubbles and DROWN 2 - which skips `markDamaged`'s draw), `EscapeDangerGoal` (burning animals pick
  a spot within 5 x 4 and run at 1.4 / 1.25 / 2.0 / 1.25), path finding through lava while standing in it (-2 otherwise).
- **Oracle:** suites `worldspiders` (12 pens with cobwebs, pools, blocks and walls, a third dropped from the air, 1100
  ticks) and `worldhazards` (roofed deep pools, lava pools, mobs below the world; chickens, pigs, sheep, zombies, skeletons,
  spiders; 1100 ticks: deaths with feathers, wool, porkchops, cooked meat, flesh, bones, arrows, string, gunpowder
  absent): both identical every tick on the first run.

## D83. Squids
- **What:** `MobKind::Squid` (0.95 x 0.95, 10 health, old AI, no steps, no ambient / hurt / death sound): `SquidEntity`'s
  `isInWater()` is a **liquid-drag query** (`applyLiquidDrag(shape.grown(0, -0.6F, 0), WATER, this)`) with the side effect
  of adding the flow to the velocity; it is called from `WaterMobEntity.baseTick` (out of water the air runs down from the
  value before the tick, DROWN 2 at -20 - the stale value is vanilla's), from the squid's `mobTick`, and from
  `Entity.checkFallDamage` inside every move, so the port calls the same query at the same points. `moveRelative` is just
  `move(velocity)`; `aiTick` has no super call (random heading on 1 tick in 50, when out of water or without a target; zero
  target after 100 ticks away from players); `mobTick` runs the tentacle cycle and sets the velocity to target x pulse
  speed, the body yaw / pitch / roll from `atan2` (float casts as written). Ink sac drops `nextInt(3) + 1`. Creepers and
  squids share the `has_ambient_sound = false` flag (no pitch draws).
- **Oracle:** suite `worldsquids` (flooded 3 deep, half flooded with the water spreading over the dry side, dry pens; some
  dropped from the air; 1100 ticks): identical every tick on the first run, 29 ink sacs from squids that suffocated.

## D84. The network protocol codec (`mc-net`)
- **What:** `crates/mc-net` ports the 1.6.4 (protocol 78) packet codecs: every packet registered in `Packet.ID_TO_TYPE`
  (82 ids) with `read`, `write`, `getSize` and a field dump, over `DataInput` / `DataOutput` semantics (`mc_jvm::io`'s
  streams, so truncation fails with the same `EOFException` and `NullPointerException` / `IOException` / `NegativeArraySize`
  classes). Struct fields keep the original names (`gen_names.json` maps ids to Rust names). 54 packets are *generated*
  from the decompiled sources by `tools/scripts/gen_packets.py` (field sequences, constant sizes, subclass constructors
  such as `hasPos = true`, `Packet.readString` limits); the 28 irregular ones (login / respawn with `WorldGeneratorType`
  and `GameMode`, synced data, attributes, compressed chunk packets, explosion, menus, team, key, ping) are hand-ported in
  `packets.rs`. Bug-for-bug points: `AddEntityPacket.getSize` is `(21 + data) > 0 ? 6 : 0`; the chunk packets run **one**
  `Inflater.inflate` call (truncated input leaves zeros, corrupt input is `IOException`); an unknown generator key falls
  back to the default; `MapData` reads an unsigned length; a packet read from the wire that cannot be written back
  (a null public key, a null address) throws `NullPointerException`.
- **Approximation (documented):** `KeyPacket`'s public key is parsed by a small DER reader (`SubjectPublicKeyInfo`,
  `rsaEncryption`, positive modulus of 512-16384 bits) and kept as its canonical re-encoding; a malformed key the JDK would
  reject for another reason is not distinguished. Valid keys are byte-identical.
- **Oracle:** suite `packets` (`PacketProbe.java`): every registered packet is filled with random field values by type
  (hooks for the packets whose fields must agree: explosion, sign, chunks, key), written, read back into a fresh instance,
  written again, sized and dumped by reflection; 40 variants each plus truncations of the valid bytes. `oracle_packets.rs`
  compares 3931 records (bytes, rewritten bytes, `getSize`, every field, truncation error class): **0 differ**.

## D85. A player joins: `mc-server`, the chunk map, the packet stream
- **What:** new crate `mc-server` (depends on `mc-core` and `mc-net`): `Net` (the server's state: `MinecraftServer.ticks`,
  `PlayerManager.players`, `ChunkMap`, each connection's handler counters and the log of packets sent) lives in the
  world's `hooks` slot (`mc_core::world::ServerHooks`), because `ServerPlayerEntity.tick()` runs inside `World.tickEntities`
  (it sends the pending chunks, 5 per tick) and `ChunkMap.tick()` inside `ServerWorld.tick` (after `tickChunks`, before the
  village code): the world calls back at those two points. `Server::tick` is `MinecraftServer.tick()` for the overworld
  (time sync every 20 ticks, world tick, entities, connection tick = keep-alive id every 21st handler tick from
  `ServerPlayNetworkHandler.random`, `PlayerManager.tick`). `PlayerManager.onLogin` is ported statement by statement
  (Login, MC|Brand, spawn point, abilities, held slot, time, player info, teleport, time again, the player menu's 45 empty
  slots and cursor). `World::new_server_player` is `new ServerPlayerEntity(...)` (the entity Random takes the next seed, three
  `Math.random()` draws, the spawn search within `max(5, spawn-protection - 6)` with two draws of the entity's own Random,
  moving up out of blocks). The world logs `notifyBlockChanged` (`flags & 2`, before the neighbours are told) and entity
  add / remove events (`log_changes`); the chunk map drains them before every operation that can add or remove a holder, so
  its holders see what vanilla's immediate listener calls saw. Chunk data (`writeChunkData`, the one-call `Deflater` into a
  buffer of the input's length, so an incompressible chunk is truncated), block updates (1 change: `BlockUpdate`, 2-63:
  `BlocksUpdate`, 64: whole sections + block entities) and block entity packets (sign, spawner without `SpawnPotentials`,
  command block, beacon, skull) are built from the world.
- **Oracle:** suite `worldjoin` (`PlayerProbe.java`, mode `players`): a player joins through an in-process `Connection` that
  records every packet (id, length, FNV-1a 64 of the bytes, and the bytes when short), `MinecraftServer.tick()` runs 300
  times (seed 3, the world warmed up and its entities dropped first, the item pinner and the keep-alive Random pinned).
  `oracle_join.rs`: every packet (chunks, 7316 / 1098 block updates, entity spawns / velocity / moves / data, keep-alives,
  time) is identical, as is `World.random` after every tick.
- **Entity tracker (same slice):** `EntityMap` / `TrackedEntity` (`tracker.rs`) for the player, item entities, falling blocks,
  TNT and arrows: the `HashSet<TrackedEntity>` is a `JavaHashMap` keyed by the network id (its iteration order is the packet
  order), the add / velocity / data packets of `updatePlayer`, the move / teleport / velocity / data packets of `tick` (rounding
  by `Entity.Size`), `SyncedData` with `collectDirty` / `getAll` semantics (entries start dirty; `getAll` does not clean). The
  entity listeners run in registration order: the server's `notifyEntityAdded` (the tracker) sees the constructor's
  `Math.random` values (an item's yaw and velocity, a TNT's velocity: `World::add_entity` sets them), the oracle's pinner then
  replaces them - the pinned values reach the client in the next velocity packet. Synced data follows the entity's state
  (`current()`): a value that changes and changes back inside one entity tick would be dirty in vanilla and is not here
  (accepted approximation, tracked). `ItemEntity.synced_version` stands for `setItem` (update + `markDirty(10)`), `fire_flag`
  for `setFlag(0, onFireTimer > 0)` in `baseTick`.
- **Not ported yet:** mobs in the tracker (attributes: the trackable set is a identity-hashed `HashSet`, so its order needs the
  probe's identity hashes), the entity-event / sound / world-event packets, chunk unloading (`ServerChunkCache.unloadChunk`
  panics), player movement / input packets, a second dimension.

## D86. Player movement, chunk unloading and reloading
- **What:** the connection handles the client's movement packets (`handler.rs`): `ServerPlayNetworkHandler.handlePlayerMove` is
  ported statement by statement (the teleport acknowledgement, the stance and position checks, `tickPlayer`, the "moved too
  quickly" test - which compares `min(|delta|, |velocity|)` per axis, so any distance passes while the server-side velocity is
  small -, `Entity.move` with collisions, the "moved wrongly" test whose vertical error is always zeroed, the floating-time
  kick, `PlayerManager.move`, `handleFall`). The scripted client packets are queued per tick (`Server::queue_incoming`) and read
  by the handler's tick, after the world and the tracker, as `connection.tick()` does. `ServerPlayerEntity.tickPlayer` is
  `World::player_tick_player` (`PlayerEntity.tick`: `LivingEntity.tick` with the player's `mobTick` - arm swing, bob, tilt, the
  hunger manager) plus the `PlayerHealth` / `PlayerXp` packets when the values changed. `ChunkMap.movePlayer` adds and
  removes holders after 8 blocks of drift; an emptied holder queues its chunk in `ServerChunkCache.chunksToUnload` (a
  `HashSet<Long>`: the unload order is its iteration order), 100 chunks are unloaded per tick; **an unloaded chunk is saved**
  (`Chunk::write_nbt`, with the pending ticks within 2 blocks) and **any access to it reloads it** (`Chunk::load_nbt`, its
  ticks, the structure scan, population of neighbours) - a scheduled tick on a chunk border does that in vanilla and did here.
  Unloading a chunk that holds entities panics (their save / reload is not ported).
- **Oracle:** suite `worldfly` (`PlayerProbe` variant `fly`): the same login, then 70 ticks of move packets (3 blocks east per
  tick at 40 blocks of altitude, bobbing, turning) and 400 ticks in all; the packets are recorded (`clientpkt`) and replayed.
  `oracle_fly.rs`: after every tick the player's position, angles, velocity, fall distance, health, food, saturation and
  exhaustion (raw bits), the pending chunk count, `World.random`, the pending scheduled ticks, and every packet except the mob
  tracker's: 14503 packets identical. A hundred or so new chunks were generated and populated on the way and 100+ unloaded.
- **Found:** the chunk population's animals are **real entities** in the original (they take network ids and entity Randoms,
  draw `Math.random()`, and are tracked and ticked): the port still only logs them (`World::spawned_animals`), so network ids
  drift after the first population during the test (id 0xd15 vs 0xd00) and the mob tracker packets are excluded. Next slice.

## D87. Entities as NBT; the entities of an unloaded chunk; the mob tracker; `spawn-animals=false`
- **What:** `mc_core::entity_nbt` writes (`Entity.writeNbt`) and reads (`Entities.create(nbt, world)`) the 14 ported kinds:
  the shared base (`Pos` with the sneak offset, `Motion` clamped at 10 on read, `Rotation` wrapped `% 360` on read - so a read
  is not idempotent -, `FallDistance`, `Fire`, `Air`, `OnGround`, `Dimension`, `Invulnerable`, `PortalCooldown`, the UUIDs,
  which are random in the original and kept as opaque pairs here), living entities (`HealF`, `Health` as `ceil`, the timers,
  `Attributes` in registration order - `byName` is a `LinkedHashMap` -, equipment, drop chances), and each kind's own tags. A
  construction by NBT takes the next network id and entity Random seed and makes the constructor's `Math.random()` calls
  (an item: one). **An unloaded chunk saves its entities with it** (`saved_entities`: section by section in list order) and the
  entities leave the world at the next `tickEntities` (`entitiesToRemove`, announced as removed); a reload reads them back, puts
  them into the chunk's lists and hands them to the world (`add_loaded_entity`: the tracker, the oracle's pinner).
- **The mob tracker (same slice):** population animals are real entities (`World::population_spawn`: constructor, placed with
  the population Random's yaw, added, then `MobEntity.initialize` - one `nextGaussian` from its own Random and a follow-range
  modifier -, sheep colours from `World.random`); the tracker sends `AddMob` (rounded by `Entity.Size`), the synced data
  (registered in each class's order: the `HashMap<Integer, Entry>` order), the trackable attributes (`maxHealth`,
  `movementSpeed`: a `HashSet` of instances, iterated by **identity hash** - the oracle records them per network id, `attrhash`)
  and the HashSet of tracked entities is a `JavaHashMap` whose table is as large as generation made it (8192 buckets: `trackcap`).
  `ServerWorld.tickEntity` removes animals and water mobs when `spawn-animals` is false (the probe's server.properties) - the pigs of a
  freshly generated chunk live one tick. `markDamaged` (fire / lava damage to falling blocks, items, TNT) makes the tracker send
  the velocity. A chest's first tick reads its four neighbours (loading, generating, chunks). `MobEntity.checkDespawn` with players.
- **Oracle:** `worldentitynbt` (93 entities of 14 kinds ticked 6 and 120 times, saved, read back and saved again in the original):
  `oracle_entity_nbt.rs` reads each saved tag into the port's entity and writes it: the bytes are the original's re-saved bytes.
  `worldfly{,n,w,s}` (flights in four directions): all packets identical for 23 / 68 / 42 / 14 ticks - up to the first entity the port
  does not have (a chest minecart from a mineshaft, a horse) or the first thing not ported (a chest's contents dropped with the block's
  unseeded Random).
- **Not ported:** minecarts (mineshafts create chest minecarts in generation), horses, wolves, mooshrooms, ocelots, villagers (village
  generation), the second dimension, entity events / sounds / world-event packets, player-aware AI (looking at, tempting, attacking).


## D88: TCP layer and `mc_serve` (real client joins the Rust server)
`mc-server/src/netio.rs` is a non-blocking listener polled twice per 50 ms tick: handshake (version 78, offline key "-"), RSA-1024 key exchange (PKCS#1 v1.5), AES/CFB8 with the secret as key and IV, ClientStatus -> `Server::login`, ping (254) reply, 600-tick login timeout. In `net_mode` `Net::send` appends id+body to the player's `outbox` instead of the differential `sent` log; client packets 10-13 are queued for the next tick, all other play packets are ignored (logged once). Not ported yet: removing a player on disconnect (the entity stays), keep-alive replies, chat, block interaction. Unported features still panic and stop the server. Verified by hand: the original 1.6.4 client logged in and stayed connected (server log); no differential test applies (the packet content was verified by D86).

## D89: Second player join and leave (worldtwo)
PlayerProbe variant "two": a second player logs in between ticks 39 and 40 and its connection is lost (`onDisconnect`) between 119 and 120; both connections are recorded (`sent` / `sent2`). Packets made between ticks are logged at the tick that follows (`Net.log_tick`). Ported: the joined / left system chat (Gson JSON, color first), PlayerInfo online / offline (ping 9999), `PlayerManager.remove` (entity flagged removed, leaves world players, `ChunkMap.removePlayer` sends mask-0 chunk packets and drops empty holders), `disconnect(reason)` (Disconnect packet, then the same). The handler loop goes by entity id so a player removed mid-loop is skipped. Fix found by the test: the player's movementSpeed base is 0.1F (initAttributes), not the LivingBase default. Removed players go to `Net.departed` (the socket layer writes their last packets, then closes). Player files are not saved yet.
Mutation check (27 mutants on the join/leave code, `oracle_two`): 12 killed. The 15 survivors are equivalent in this scenario: the holder bookkeeping on removal (`chunks`, `dirty`, inhabited time, `ChunkMap.players`) is not visible in packets within 200 ticks; ServerPlayer initial values (tracked x/z, teleport target, last hunger / xp sentinels) are overwritten before use; removing the leaving player from `world.players` changes nothing because the second player stands in the first player's chunk (same ticking area). A scenario with a distant second player would cover the last one.

## D90: Survival digging (worlddig)
PlayerProbe variant "dig": the first player (answering its teleport on the ground) starts digging the nearest grass / dirt column top 2 blocks away at tick 60, swings every tick, finishes at 75 (the client's 1.0), then starts on an air position at 90 and aborts at 95; a second player joined at 40 watches. Ported (`mc-server/src/interact.rs`, `mc-core/src/world/mining.rs`): `ServerPlayerInteractionManager` (tick progress, start / finish (0.7 threshold, else the delayed `wasMiningBlock` path) / stop, `tryMineBlock`), `handlePlayerHandAction` actions 0-2 (reach 36, height check; no spawn protection without operators), `handleEntityAnimation` (`swingArm`, sent to the trackers), `Block.getMiningSpeed` with an empty hand (hardness, tool-not-required materials, /5 in water and in the air), `afterMinedByPlayer` (stat, fatigue 0.025, drops), the listener's mining progress (others within 32) and `doEvent` 2001 (others within 64). `Stats.BLOCKS_MINED` ids come from the blocks with stats and `mergeBlockStats` (grass and farmland count as dirt; crops, liquids, doors, signs ... have none); the test checks all 256 against the original. Block classes overriding a mining hook (doors, beds, leaves, ice, TNT, ...) panic as not ported; dropping items and using items too.
Found by the test: an entity added while the server state is taken out (a hand packet handled inside `with_net`) had the oracle's item pin applied before the tracker saw it; the pin now waits for its Added event (`World.pending_pins`).

## D91: Item pickup and the player inventory (worldpickup)
PlayerProbe variant "pickup": the dig of D90, then from tick 85 the scripted client walks to the dropped item (0.25 a tick toward it, stepping up / down 0.5 by the block collisions; each move recorded as `clientpkt`), and picks it up at tick 93. Ported: `PlayerInventory` (`mc-core/src/inventory.rs`: 36 + 4 slots, `addItem` / `addItemStack` / `getSlotWithSpace` with their stacking rules; tags panic), `ItemEntity.onPlayerCollision` (pickup delay, the pop sound with the item's own Random, `sendPickup`, removal when empty; the log / leather / diamond / blaze-rod achievements panic), `ServerWorldEventListener.playSound` (to every player within 16, x8 fixed point, pitch x63 clamped), `EntityPickupPacket` to the item's trackers, and `PlayerMenu.updateListeners` (45 tracked slots: armor helmet-first at 5-8, main 9-35, hotbar 36-44) every player tick and after a pickup. Sounds and pickups go through the world's ordered listener queue (`EntityEvent::Sound` / `Pickup`), drained right after the player's tick. The world ticks a copy of the player: the interaction manager now runs on the world's entry and the copy is refreshed (a delayed finish inside the player's own tick would otherwise lose its fatigue and inventory changes).

## D92: Placing blocks (worldplace)
PlayerProbe variant "place": dig and pickup as D91, then at 100 the dirt goes on the block the player first stood on (face 1), at 105 an empty-handed click on the block under the player, at 110 a click in the air (face 255). PlayerUsePackets have no public constructor: the probe writes the client's bytes and reads them into one. Ported: `handlePlayerUse` (the teleported + distance < 64 condition, the height rule, the two block updates, the emptied slot, the silent menu update under `useItemCooldown` and the slot packet when the client's item differs), `useBlock` (block `use` first: classes that override it panic as not ported), `ItemStack.useOn` (the used-item stat), `BlockItem.useOn` for plain blocks (snow / vine / tall grass / dead bush targets, `canPlace` with `isUnobstructed` for the entities that block building, the place sound at the block centre in float, volume (v + 1) / 2, pitch x0.8). `Stats.ITEMS_USED` comes from the registered items plus `mergeBlockStats`; the test checks ids 0-511 against the original. Items other than plain block items, creative placement and the build-height message panic as not ported.

## D93: Chat (worldchat)
PlayerProbe variant "chat": the first player sends a plain message, one with characters Gson escapes (quotes, `<`, `>`, `&`, `=`, `'`, backslashes, non-ASCII), and one with runs of spaces and a tab; the second player (joined at 40) sends 11 messages in one tick and is kicked (`disconnect.spam`). Ported (`mc-server/src/chat.rs`): `handleChatMessage` (100-char limit, `StringUtils.normalizeSpace`, `isValidChatChar`, `chat.type.text` to everyone, the 20-per-message cooldown and the kick above 200 with no operators), Gson's HTML-safe escaping (`\u003c` ...; the joined / left messages use it too), and the handler's tick continuing on a player it just disconnected (the keep-alive still goes to the closed connection and draws the shared Random). Commands and chat visibility (client settings) are not ported.

## D94: Client state packets (worldactions)
PlayerProbe variant "actions": with a second player watching from 40, the first player sneaks (50), sprints (52), picks hotbar slot 3 (54), stops sprinting (56) and sneaking (58), sends settings (60: chat commands-only, cape hidden), chats (62: refused), a plugin message (63), a keep-alive answer with a wrong id (64), settings again (66: chat hidden, cape shown), chats (68: dropped), sprints twice (70, 71). Ported: `handlePlayerMovementAction` 1/2/4/5 (`setSneaking`, `LivingEntity.setSprinting` with the sprinting boost modifier 662A6B8D-..., 0.3, multiply-total, sent with its modifiers when the attribute changed), the flags byte (fire 0, sneaking 1, sprinting 3), sprint fatigue on the ground, sprint speed in the air, the sneaking edge clamp of `Entity.move` (ported; this probe does not walk while sneaking), `handleSelectSlot`, `updateSettings` (chat visibility; the cape bit of player flags 16), `ServerPlayNetworkHandler.sendPacket`'s chat filter (hidden: nothing; commands-only: system messages only - the refusal itself is dropped when hidden), `chat.cannotSend` (a translatable without arguments has no `using`), `handleKeepAlive` (the ping from wall time: network mode only). Plugin channels with server handling (books, trades, command blocks, beacons, anvil names) panic as not ported.

## D95: mc_serve keeps its world on disk
`mc-core/src/world/storage.rs`: `RegionStorage` reads and writes Anvil region files through the ported `RegionFile` (kept in memory, flushed to `region/r.X.Z.mca`); the world loads a chunk it does not have from storage (the chunk's `Entities` go to the saved-entity list, made when it loads) and writes it there when it unloads (with its entities). `save_all_chunks` writes every loaded chunk (sorted by position; vanilla's 24-per-autosave limit and `shouldSave` dirtiness are not modelled: all are written, which only changes when `LastUpdate` advances in the file), `level_dat` writes level.dat (the new-world fields plus spawn, time, day time and weather; previous file kept as level.dat_old). `mc_serve --world DIR` (default `world-rs`, gitignored) loads level.dat + regions when present (else generates a new world), saves every 900 ticks (`MinecraftServer.tick`) and on the console's `save-all` / `stop`. Not saved yet: player files (players start at the spawn point again), the Nether / End, structure data.
Verified by `tools/scripts/check_world_export.py`: mc_serve creates and saves seed 3; the ORIGINAL server loads it (0.3 s: read, not regenerated; no errors) and re-saves it at once; all 625 chunks are identical except `LastUpdate` and, in 38 chunks with entities or pending ticks, the one tick the original runs before handling `stop`. The other way (the original's save loaded by mc_serve) also loads.

## D96: Player files (players/NAME.dat)
`entity_nbt::write_player` is `Entity.writeNbtWithoutId` for a player (base, `LivingEntity` tags, attributes maxHealth / knockbackResistance / movementSpeed / attackDamage in registration order, `PlayerEntity`: Inventory (Slot 0-35, armor 100-103), SelectedItemSlot, Sleeping, SleepTimer, XpP, XpLevel, XpTotal, Score, food, abilities, EnderItems; `ServerPlayerEntity`: playerGameType). A modifier list is written when the instance has modifiers, but the sprinting boost is not serialized: the list is empty (found by the actions golden). `read_player` is `readNbt` for what the port has (sleeping players, own spawn points, status effects panic as not ported). PlayerProbe now dumps the first player's data at the end of every player run (`playernbt`, UUIDs zeroed); the place (empty inventory), pickup (dirt in slot 0; also read back and written again) and actions (sprinting) tests compare the bytes. The server reads the file on login (`PlayerManager.load`, after the constructor's spawn fuzz) and writes it (gzip, via `.dat.tmp`) when a player leaves and on every save (`saveAll`).

## D97: Crafting results (recipes)
`RecipeProbe` (suite `recipes`) dumps `CraftingManager.recipes` in its sorted order (special recipes first by size, shaped before shapeless) and `getResult` for 5525 grids: every shaped / shapeless recipe laid out in 3x3 (and 2x2 when it fits), shifted, mirrored, with a slot replaced or cleared, with bigger stacks; tool repairs; 4000 random grids from the ingredient pool (wildcard metadata 32767 made concrete 0-3). The obfuscated class names of the original jar are replaced by `instanceof` labels. `tools/scripts/gen_recipe_table.py` makes `mc-core/src/recipe_table.rs`; `mc-core/src/crafting.rs` ports `getResult`: the repair of two damaged items of a kind (`isDamageable`: max damage, no subtypes; 5% bonus), `ShapedRecipe.matches` (every offset, mirrored first; reads past the grid's width are null), `ShapelessRecipe.matches` (first fitting ingredient taken), and the special recipes' `matches`. Results that need tags or saved data (fireworks, dyed leather armour, map copies, map upscaling - which even renumbers the map in the original) report `NotPorted`. `oracle_recipes`: 5522 grids identical, 3 not ported (map upscaling). The crafting menu itself (clicks, taking the result) is the next slice.

## D98: The inventory menu (worldmenu)
PlayerProbe variant "menu": the probe gives the player logs, cobblestone, two damaged iron pickaxes and a leather helmet before tick 2, then sends one click per tick from 50 (built at that tick, carrying the item the client would report: the slot's stack for pick-up and shift-clicks, nothing for the other modes): logs into the grid (planks), the result taken, a shift-click, a drag over the four grid slots (a crafting table), a shift-click on the result (the repeated quick move, the achievement), a repair, the right-click on the result (`CraftingResultSlot.removeAmount` counts half the stack, the whole stack is taken), a number-key swap, single and whole-stack drops, a helmet shift-clicked into the armour slot, a drop outside, a close (the grid drops), a rejected click (the client named a diamond: confirmation false, the full contents and the cursor resent), a click while unsynced (ignored), the confirmation, a double-click collection. Ported: `mc-core/src/menu.rs` (`PlayerMenu` slots and rules, every `onClickSlot` mode, `moveItem`, `quickMoveItem`, dragging, the result slot, `close`), `mc-server/src/menu_net.rs` (`handleInventoryMenuClickSlot` with `useItemCooldown`, `handleInventoryMenuConfirm`, `handleCloseInventoryMenu`), `PlayerEntity.dropItem` (`ServerPlayerEntity.getEyeHeight()` is 1.62F; the player's Random scatters it; pickup delay 40), the crafted-item stats (`Stats.ITEMS_CRAFTED`: recipe results, 16842752 + id) and the crafting achievements (5242880 + index), equipment (`AddPlayer.itemInHand`, `EntityEquipmentPacket`s when a player is first tracked and when `LivingEntity.tick` sees a change; tool and weapon attack-damage modifiers, written in the player file). Java shares stack objects between slots, the cursor and the tracker: an in-place size change of a grid stack does not refresh the result, and the tracker's item entry is the live stack (a merge that grows it in place is sent with the new size: `SyncedData.set_silent`). Found on the way: the movement statistics used the living eye height for players (1.53) instead of the server player's 1.62. Not ported: recipe remainders (buckets), mining while holding a tool, creative menus, other menus (chests, furnaces, crafting tables).

## D99: Tools (worldtools)
The recipes suite also dumps every item's `getMiningSpeed(stack, block)` and `canMineBlock(block)` for every block where they are not 1 / false (710 entries) and each damageable item's durability; `tools/scripts/gen_tool_table.py` makes `mc-core/src/tool_table.rs` (checked by `oracle_recipes`). PlayerProbe variant "tools": an iron shovel at 249 of 250 digs two grass blocks (the second use breaks it), then the bare hand digs a third, with a second player watching. Ported: the held item's mining speed and `canMineBlock` (the drop decision is made before the item wears), `Item.mineBlock` (tools 1 damage unless the block breaks at once, swords 2, shears on their blocks), `ItemStack.takeDamageAndBreak` (not in creative; `onBrokenItem`: the break sound - a player's own sound goes to the others only, `playSound(PlayerEntity, ...)` - and the five particles' draws: the player's Random three times and Math.random once each), the broken-item stat (`Stats.ITEMS_BROKEN`: damageable items, 16973824 + id), then the used-item stat, the emptied hand. Enchanted tools (efficiency, unbreaking) panic as not ported.

## D100: Crafting tables and other menus
`menu.rs` is generic over `MenuKind` (the player's own 45 slots; a crafting table's 46: result, 3x3 grid, main, hotbar) with each menu's `quickMoveItem` ranges; a player has its own menu and at most one open menu (`PlayerEntity.open_menu`), each with its own tracked stacks and sync state on the server (`ServerPlayer.open_id / open_tracked / own_synced`, transactions by menu id). PlayerProbe variant "table": the probe puts a crafting table next to the player and gives planks and sticks; the player right-clicks it (`CraftingTableBlock.use` -> `openCraftingTableMenu`: `incrementSyncId` (id % 100 + 1), `OpenInventoryMenu` "Crafting", then `addListener`: every slot and the cursor, then `updateListeners` sends each non-empty slot once more), drags planks over the top row (one each), right-clicks sticks into the middle column, takes the wooden pickaxe (achievement), shift-clicks, closes (the grid drops), reopens; the probe removes the table while the menu is open: the next player tick's `isValid` fails and `closeMenu` sends `CloseInventoryMenu` and drops the grid; a click on the stale menu id is ignored. `handleCloseInventoryMenu` closes the current menu whatever id the client names. The use-packet's slot resend goes to the current menu's slot for the held item. `oracle_table` identical on both connections.

## D101: Chests
`mc-core/src/world/chests.rs` ports the rest of `ChestBlockEntity`: `updateShape` (the four neighbours, kept as positions, and `combineWithNeighbor`, which the original does by object identity), `clearBlockCache` from `ChestBlock.neighborChanged`, `markRemoved` (neighbours look again), the tick every tick (shape, `ticks`, the viewer recount every 200 ticks from the players within 5 whose chest menu shows this chest, the lid's animation with the open / closed sounds - only from the chest without a north or west neighbour, offset towards its partner - drawing `World.random`), `doEvent` type 1 (viewers), `onOpen` / `onClose` (the block event and the neighbour updates at and below it). Block events that happen are now sent to the players within 64 (`BlockEventPacket`, also for pistons and note blocks). `MenuKind::Chest` over one or two chests (`ChestBlock.getInventory` through the existing `chest_halves`; "container.chest" / "container.chestDouble"); its slots are the chests' (read into the menu before a click and before the listener compares, put back after a click - a chest whose slots changed gets one `markDirty`, i.e. comparator updates, where the original marks it dirty per slot set), `ChestMenu.quickMoveItem`, `isValid` (each chest's block entity still there, within 8). PlayerProbe variant "chest" (opened, shift-clicks both ways, closed; a second chest makes it double; reopened; a log moved between the halves and back; the emptied second half removed under the open menu). Not ported: a chest's contents dropping when it is broken while entities tick (`ChestBlock`'s own Random), ocelots on chests, three or more chests in a row.

## D102: Player damage, death and respawn (worlddeath)
PlayerProbe variant "death": the player gets items, takes 100 void damage between ticks 49 and 50 (`takeDamage` from the probe), and its client asks to respawn at 70 (`ClientStatus` 1), with a second player watching. Ported: `ServerPlayerEntity / PlayerEntity / LivingEntity.takeDamage` for sources without an attacker (spawn protection except against the void, the invulnerability window, `PlayerEntity.applyDamage`: absorption, health, the damage-taken statistic 2021 in tenths, `markDamaged`, entity status 2 to the trackers and the player itself, the hurt / death sound "damage.hit" to the others with the player's Random pitch), `ServerPlayerEntity.die` (the death message `death.attack.<source>` to everyone, `PlayerInventory.dropAll` with the dead-drop scatter, the deaths statistic 2022; the client learns of its death from the health packet: no status 3 for players), `handleClientStatus` 1 and `PlayerManager.respawn` (the trackers forget the player, its tracking ends, the chunk map lets go - 441 unload packets -, `removeEntityNow` at once, a new `ServerPlayerEntity` at the spawn (its constructor draws, the network id counter moves, the old id is kept), `copyFrom` without keepInventory, `copyGameMode` syncing the abilities twice, the respawn / teleport / spawn point / xp / time packets, the chunk map, the world, `initMenu`). The server's player list follows connections (`ServerPlayer.conn`): a respawned player moves to the end of the list with a new entity, and the handler and the socket layer keep finding it. `oracle_death` identical on both connections. Not ported: damage with an attacker (knockback, armour), status effects, the death's experience orbs (no experience yet), beds and spawn points of their own, hardcore.
D97 mutation check: 60 mutants of `crafting.rs`, 35 killed by the first golden; the 25 survivors were all in the special recipes' matchers (dyed armour, map copies, fireworks) that random grids never reach. The recipes suite now adds 48 hand-made grids around those matchers (matching and just missing: other armour tiers, two pieces, a non-dye; one / two filled maps, paper; paper and gunpowder counts, shapes, effects, charges with and without dyes) in 2x2 and 3x3, and a shapeless recipe with a wildcard ingredient at odd metadata: 5583 grids identical, 35 not ported (results with tags). The re-run of those mutants is pending.

## D103: Containers' contents when broken
`ChestBlock / FurnaceBlock / DispenserBlock / HopperBlock.onRemoved` scatter each stack with the block object's own `Random` (`new Random()` per block instance: unseeded in vanilla): an offset in the block (three floats), pieces of `nextInt(21) + 10`, Gaussian velocities of 0.05 (+0.2 up). PlayerProbe pins those Randoms in every player run (6000 + the block id, reflection on the block objects); `World.container_randoms` starts from the same base (`container_seed`; `mc_serve` seeds it from the clock). Before entities tick (generation and its tests) the drops are still only recorded. PlayerProbe variant "breakchest": a chest with 40 cobblestone, 3 logs and a damaged sword broken with an iron axe (tool speed on wood, wear): 5 item entities in the original's order (the cobblestone in two pieces, then the chest item from `dropItems`). `oracle_breakchest` identical on both connections; the furnace, dispenser and hopper share the code without their own scenario yet.

## D104: Eating
The recipes suite dumps every `FoodItem` (hunger points, saturation modifier, status effect and chance, always edible, subclass); `mining::food` holds the 20 plain and plantable foods (checked against it; stew and the golden apple have their own `finishUsing` and are left out). PlayerProbe variant "eat": a hungry player (food 10) with bread right-clicks the air at 50 and at 90 (the second interrupted by a hotbar change at 100), its client sending a move packet every tick (the server's `PlayerEntity.tick` runs from them). Ported: `FoodItem.startUsing` (`canEat`), `setItemInUse` (the timer, the using-item flag 4, `ServerPlayerEntity`'s eating animation 5 to everyone and the player), `PlayerEntity.tick`'s item use (the selected stack must still be it - the port compares the slot and that it holds a stack, the original the object -, bites every 4 ticks from 25: `onConsumeItem` particles' draws and the eat sound to the others), `ServerPlayerEntity.finishUsingItem` (status 9 to the player first), `FoodItem.finishUsing` (the stack shrinks, `HungerManager.eat`, the burp by `World.playSound(Entity, ...)`: to everyone, the effect roll with `World.random` only for foods with an effect), `clearItemInUse`. Other items' `use` (bows, buckets, potions, ...) panic as not ported. `oracle_eat` identical on both connections.

## D105: Furnaces
`MenuKind::Furnace` (input, fuel, result, then the player's 36; the furnace's slots read into the menu around a click and before the listener compares, put back after with a `markDirty` when they changed), `FurnaceMenu.quickMoveItem` (the result to the player from the end; a smeltable to the input, a fuel to the fuel slot, else between the main slots and the hotbar), `FurnaceResultSlot` (not allowed in; `removeAmount` counted on removal; `checkAchievements`: the crafted stat, the experience - whole parts, a fraction rolled with `Math.random`, orbs at the player: orbs are not ported and panic -, the iron and fish achievements), the properties (cook, fuel, total fuel time; `addListener` sends the three after the slots, `updateListeners` each one that changed, also inside a click: `onDataChanged` is not held back by `useItemCooldown`), `FurnaceBlock.use`, `isValid`, `totalFuelTime` (set with new fuel, from the fuel slot on reading). `Stats.ITEMS_CRAFTED` now covers smelting results too (checked against the original for all 32000 ids); the smelting experience table is checked against `SmeltingManager.getXp`. PlayerProbe variant "furnace": two iron ores smelted with coal over 400 ticks, taken by a shift-click and a click (both experience rolls miss in this run), with a move packet every tick. `oracle_furnace` identical on both connections for 480 ticks.

## D106: Experience orbs
`Entity::XpOrb` (`mc-core/src/world/orbs.rs`): `ExperienceOrbEntity` with its constructor's four `Math.random` draws (yaw, then the velocity: x and z as `(float)(r * 0.2F - 0.1F) * 2.0F`, y as `(float)(r * 0.2) * 2.0F`; drawn by `add_entity`), its own `Random` from the next entity seed (unseeded in vanilla, made deterministic by the oracle like every entity's), the tick (`Entity.baseTick` shared with items: water drag, fire, lava, void; gravity 0.03; lava bounce with the fizz sound; `pushAwayFrom` - which, unlike the item's, does not set `noClip`; the nearest player within 8 looked up only when `lastTargetUpdateTick < renderTicks - 20 + networkId % 100`, kept while within 8; the pull towards the player's eyes at 1.62F; ground friction; the -0.9 bounce; despawn at 6000), `onPlayerCollision` (pickup delay and the player's `xpCooldown` 2; the orb sound to everyone, `sendPickup(orb, 1)`, `increaseXp`: the score - synced data 18, now real -, the total, the progress in float steps of `getNextLevelExperience`, `addXp` with the level-up sound every fifth level at most every 100 ticks), the NBT (`XPOrb`: Health as `(short)(byte)`, Age, Value; an orb read from NBT is 0.25 x 0.25, not 0.5 - the other constructor, kept), the tracker (160, 20, velocity; `AddExperienceOrbPacket`). The orb keeps its player as an id plus the last position it saw (vanilla keeps the entity object: a player gone from the world stays where it was). `World.player_ids` follows `World.players` for `getNearestPlayer`. `Block.dropXp` and the furnace result now spawn real orbs (previously only counted / a panic). PlayerProbe variant "orbs": five orbs added between ticks near the player (values 7, 7, 17, 3, 1; the 3 out of reach), picked up one per cooldown, the player reaching level 1 with 32 xp. `oracle_orbs`: 4209 packets on both connections identical over 160 ticks; all other suites unchanged with real orbs from ores.
D106 strengthened: PlayerProbe now records every non-player entity's state after each tick in the orbs and tempt runs (`estate`: position, velocity, yaw, pitch, head yaw; compared bit for bit by `compare_estates`), and three 20-xp orbs arrive at once at tick 100 (the pickup cooldown, the level-up sound at level 5: 92 xp).

## D107: Animals and players (worldtempt)
PlayerProbe variant "animals" (suite `worldtempt`; `worldanimals` was taken by the D75 boot suite): spawn-animals on, the gamerule `doMobSpawning` off (natural spawning is not ported: the probe keeps it out), a pig, a cow, a sheep and a chicken created with `Entities.create` beside the player (not initialized), wheat in its hand from 80 to 140, a second player from 40. Ported: `LookAtEntityGoal(PlayerEntity, 6 / 8)` (the 0.02 chance, `getNearestPlayer`, 40-80 ticks, kept while alive and within range; looks at the eyes, 1.62F) and `TemptGoal` (after its delay, the nearest player within 10 holding the kind's item - wheat, carrots and carrot-on-a-stick, seeds; navigation float set aside; looks at the player with 30 / 40, stops within 2.5 or paths to it; stopping sets the delay to 100), `PathNavigation.moveTo(entity)` / `World.findPath(entity, target)` (the target's x, box bottom and z, a region of range + 16; no path changes nothing, unlike `moveTo(x, y, z)`). Sounds that were only drawn are now sent: the mobs' ambient sounds (`mob.<kind>.say`, cow 0.4, bat `mob.bat.idle` 0.1 x 0.95 pitch), step sounds (the kind's own at 0.15, else the block's), swim and fizz. Two tracker bugs found by the golden: `LivingEntity.jump` sets `velocityDirty` (the tracker's early update), and `createAddEntityPacket` for a mob resets `lastHeadYaw` (a player starting to track it). Players are kept by entity id in the goals; a goal still following a player who left the world panics as not ported. `oracle_tempt`: 6604 packets and every entity's state identical over 220 ticks (the sheep follows the wheat and stops within 2.5; the cow wandered off in the original too).
D106 / D107 mutation check: orbs 18/30 killed with the strengthened scenario; the 12 survivors are states the scenario does not reach (an orb on the ground: friction and bounce; two orbs touching the player in the same tick: the cooldown; the level arithmetic at an exact boundary; `pushAwayFrom` out of a block; the target re-check timing within the 20-tick window; the vertical `Math.random` factor's float rounding). Tempt 16/23 killed; survivors: the 100-tick delay after a stop and the float flag (the wheat is never offered again after a stop), the tempt range 10 vs 9 (the sheep is always within 9), the entity path's target height and the no-path case (the paths found are the same). Tracked for a later scenario.

## D108: Natural spawning (worldspawning)
`world/spawner.rs` ports `NaturalSpawner.tick` (`ServerWorld.tick` runs it after the weather when the gamerule `doMobSpawning` is on): the chunks within 8 of each player in a `HashMap<ChunkPos, Boolean>` (inner chunks false, the ring true unless already present; the table outlives `clear()`; hash `x ^ z`, so its buckets become tree bins ordered by identity hashes - PlayerProbe records each key's identity after every tick, `spawnorder`, and the test feeds them in like the ticking set's), per `MobCategory` (monster 70, creature 10 - only when the world time is a multiple of 400 -, ambient 15, water 5; the count of non-persistent entities of the class against `cap * chunks / 256`) a random spot in each inner chunk (x, z, then y below the top of the highest section), three groups of four tries wandering by `nextInt(6) - nextInt(6)` (and the y's `nextInt(1)` draws), `isValidSpawnPos`, no player within 24 and at least 24 from the spawn point (float arithmetic), the biome's entry picked once per group with `World.random`, the mob constructed (a mob that cannot spawn still spent its network id, its Random seed and its constructor's `Math.random` draws), `setPositionAndAngles` with a `World.random` yaw, `canSpawn` (animals: grass below, light above 8, a favoured spot; bats: below 63, the light against their own Random - a coin first unless it is Halloween, 20 Oct to 3 Nov by `World.getCalendar()`, recorded by the probe (`calendar`) and taken from the clock by `mc_serve`, in UTC -; squid: between 45 and 63, unobstructed; then `MobEntity.canSpawn`), added, then `initialize` (the follow-range bonus, a sheep's colour), at most 4 per chunk. Fixes found by the golden: a squid's `aiTick` ends with `checkDespawn` (far squid vanish at once), `Entity.addVelocity` (pushing) marks the velocity dirty, the default movement speed is `0.7F` as a double, bats take off from a player within 4 (world event 1015, now sent: `EntityEvent::WorldEvent`). The `estate` records now carry each living entity's Random. The port's world defaults to spawn-monsters off: monsters, wolves, horses and mooshrooms spawning panic as not ported. PlayerProbe variant "spawning" (spawn-animals on, monsters off): `oracle_spawning` 6639 packets on both connections and 41 entities' states (with their Randoms) identical over 220 ticks (squid from the first tick, cows and chickens at time 400, bats in the caves).

D108 mutation check: 20/29 killed; survivors are thresholds the scenario never reaches: the caps (the counts stay far from them), the follow-range bonus scale (no path reaches the range), the squid's 45, the animals' light 8 and the bats' 63 (no candidate on the edge), the bats' Halloween bound (their spots have light 0: `0 > nextInt(n)` is false for any n), the take-off range (no player near a bat). Tracked for a later scenario.

## D109: Players attacking mobs (worldattack)
`handleInteractEntity` (packet 7): the target by network id, within 6 when the player sees it (`World.rayTrace` from its eyes, 1.62F, to the target's, `height * 0.85F`), else 3; attacking an item, orb, arrow or oneself kicks; interacting with an empty hand does nothing on the ported mobs (holding an item panics as not ported). `world/combat.rs` ports `PlayerEntity.attack`: the attack damage attribute (1 plus the held item's modifier), the critical hit while falling (x1.5, animation 6 to the player's trackers and itself: `EntityEvent::CritAnimation`), `takeDamage` with the player as attacker (an animal first sets its flee cooldown to 60 and leaves love), the sprint knockback, the overkill achievement, `ItemStack.attack` (swords wear 1, tools 2; the broken and used-item stats), the damage-dealt stat in tenths, the fatigue 0.3. `LivingEntity.takeDamage` now handles an attacker: `setAttacker`, the player hit timer (100) and attacking player, entity status 2, `markDamaged` (velocity sent), the knockback away from the attacker (`Math.random` while it stands on the spot) and the swing direction; the hurt and death sounds are sent (kind's names and volumes; squid none, bats 0.1 at 0.95 pitch); `die` gives the killer the mobs-killed stat, rolls the rare drop (`nextInt(200)`) when a player hit it, and sends status 3; `tickPostDeath` drops the experience (animals and squid `1 + World.random.nextInt(3)`, monsters 5) as orbs when a player hit it within 100 ticks; the attacker is forgotten when it dies; `EscapeDangerGoal` starts for an attacked animal. Found on the way: fall damage plays `damage.fallsmall` / `fallbig` and the landing block's step sound; `menu_net`'s achievement ids for enchantments and bookcase were one too high (24, 26); the item pickup achievements (log, leather, diamond, blaze rod) are sent instead of panicking; two pickups in one tick each send the slots as they were then (`World.pickup_snapshots`: vanilla's `updateListeners` runs inside `sendPickup`). Not ported (panics): attacking a monster or a player, a monster's rare drops and the killEnemy achievement. PlayerProbe variant "attack" (a pig, a cow and a chicken placed level with the player; punches at 20, 22 - inside the invulnerability window - 25, 35; an iron sword from 60; the chicken killed at 64, the cow at 100; drops picked up): `oracle_attack` 5996 packets on both connections and every entity's state identical over 200 ticks.

D109 mutation check: 15/29 killed. The check of each living entity's Random in `compare_estates` had never run (an off-by-one on the token count) - it does now, and every suite still passes. Survivors: unreachable in the scenario (critical hits, attacks on unseen targets, the knockback loop on the very same spot, a vertical push above 0.4, the chicken's hurt sound - it died at the first hit, the timer boundaries) or not observable on the server (the swing direction is the client's animation; the flee cooldown only drives the old AI; the exhaustion stays under the next hunger step within 200 ticks; whole damage values round the same; `nextInt(3)` and `nextInt(4)` advance `World.random` alike and the orb happened to get the same value).

## D110: Breeding (worldbreed)
`PlayerEntity.interact` (packet 7, action 0) reaches the kind's `interactMob`: an animal fed its breeding item (wheat; carrots for pigs; the seeds items for chickens) at age 0 and out of love uses one up (not in creative) and falls in love for 600 ticks (entity event 18); leads, name tags, milking, shearing, saddles, spawn eggs and curing zombie villagers panic as not ported. `AnimalBreedGoal` (the nearest of its kind in love within 8, strictly nearer wins; looks at the mate with 10 / 40 and paths to it every tick; after 60 ticks within 3: `breed`), `breed` (`makeChild`: a new animal of the kind - a lamb's colour is the crafting result of its parents' two dyes, else one of them by `World.random.nextBoolean()`; both parents 6000 and out of love; the child -24000 at the animal's position; the hearts' draws on the animal's Random; an orb of `nextInt(7) + 1`), `FollowParentGoal` (a child: the nearest adult of its kind within 8 x 4, the last of equals, unless within 3; kept between 3 and 16; a path every 10 ticks), `PassiveEntity.setBreedingAge` (synced data 12; half size while a baby, growing up moves the box back by the width gained), the age counting towards 0 every tick, the love timer with its hearts' draws every 10 ticks, a baby's sound pitch (1.5), no drops or experience from babies, lambs eating grass (1 in 50) growing by 60 seconds. Found on the way: players make step, swim and fall sounds too (pushed by the animals, the server moves the player), heard by the other players only (`PlayerEntity.playSound`). PlayerProbe variant "breed" (two cows and two sheep level with the player, eight wheat, each fed by a right-click, one cow twice while in love): `oracle_breed` 18241 packets on both connections and every entity's state identical over 400 ticks (a calf at 82, a lamb at 88, both following their parents).
D110 mutation check: 19/24 killed; survivors: the mate search box and its tie rule (the mates are always the only candidates, well inside 8), the parent search's tie rule and the 16-block follow limit (one adult in reach, never far), and the lamb colour's coin (both parents are white: either choice gives white).

## D111: The verification pipeline (testpar, verify, mutate, skills and agents)
**Why:** a slice spent most of its wall time waiting: `cargo test` runs the 58 test binaries one after another (most hold one long oracle test, so a few of the 32 threads worked), and the debug run - kept only for overflow checks and debug assertions - took about 45 minutes unoptimised. **What:** a `checked` cargo profile (release, with `overflow-checks` and `debug-assertions`: overflow checks belong to the operations, not the optimisation level) replaces the debug run; `tools/scripts/testpar.py` builds each profile once and runs every test as its own process (`--exact`, one test thread) on a pool of cores - 2, longest first by the previous run's timings, holding back while free memory is under 3 GB (tests peak at about 200 MB); doc tests are one more job. First measurement: 258 tests (checked + release) passed, build 51 s, tests 98 s wall for 2028 s of test time (the debug run alone used to take about 45 minutes). `tools/scripts/verify.py REV` runs that plus clippy on a snapshot worktree (`U:/mcwt/verify`, own target dir) so the main tree stays editable; `tools/scripts/mutate.py` (moved from the scratchpad) runs mutants in N worktrees with incremental release builds; `oracle.py -j N` captures world suites and their determinism reruns in parallel (the boot classes are compiled once). `.claude/skills` (`slice`, `verify`, `mutate`, `capture`) and `.claude/agents` (`porter` on Sonnet, `triage` on Haiku) put the working loop into a pipeline: the coordinator specs and reviews, the porter writes probe + port + test, verification and mutants run in the background. **Alternatives:** `cargo-nextest` (the same parallelism; needs a download), keeping the debug profile (no extra checks over `checked`, 20x slower).

## D112: Shearing, milking, saddles (worldshear)
`PlayerEntity.interact` in vanilla order (`combat.rs`): `MobEntity.interact` (leads, name tags: not ported), the kind's `interactMob` - a cow given a bucket (not in creative; `size-- == 1` turns the slot into a milk bucket, else the milk goes into the inventory or is dropped), a sheep given shears (not sheared, not a lamb: sheared, `1 + nextInt(3)` wool of its colour each dropped a metre above it and then pushed with the sheep's Random, the shears wear by 1, `mob.sheep.shear`; then `AnimalEntity.interactMob`), breeding, a saddled pig ridden (riding: not ported, panics) - and, when that returned false, the held item's `interact` (`SaddleItem`: a pig neither saddled nor a baby gets the saddle, one used up; true for any pig; in creative it works on a copy); a stack left at size 0 is cleared. `SaddleItem.attack` (hitting a pig with a saddle saddles it and counts as used) is in `player_attack` (not exercised). The wool's push lands after the oracle's pin of its constructor velocity: `World::add_item_velocity` applies it at once when the pin already ran, else queues it for `pin_after_notify` (a mutant applying it at once is killed). Dyeing a sheep now panics as not ported instead of being ignored. First slice done by the `porter` agent (Sonnet) from a brief: one capture, the differential test identical on the first run, 107 regression tests passing; reviewed against the Java before the commit. `oracle_shear`: 5756 packets on both connections and every entity's state identical over 200 ticks.
D112 mutation check: 20/25 killed in 215 s (incremental worktree builds); survivors: the saddle's baby / already-saddled conditions and the saddle-hit path (one adult pig, saddled once, never hit), the milk dropped from a full inventory, the lamb check on shearing.

## D113: Signs (worldsigns)
Ported by a second `porter` agent in its own worktree, in parallel with D112. `world/signs.rs`: `SignItem.useOn` (face 0 refused, a solid clicked block - a sign's material counts, so a sign goes on a sign -, `canUseItemOn`, `canBePlaced`; a standing sign with the yaw's rotation in float arithmetic `floor((yaw + 180) * 16 / 360 + 0.5) & 15` - the probe uses a yaw where float and double round differently - or a wall sign by the face; the stack used; `OpenSignEditor` (133) to the player before the stat and block packets), `handleSignBlockEntityUpdate` (130: loaded chunk; a sign not editable or edited by another player is refused; each line with a character outside `VALID_CHAT_CHARACTERS` - generated from the server jar's `font.txt` - becomes "!?", before the sign check, as vanilla; copied, comparator update, `notifyBlockChanged` -> block and block-entity packets), `SignBlockEntity` editable / editor (editable stays true after an edit: the editor may edit again; read from NBT: not editable), `SignBlock.neighborChanged` (a sign losing its support breaks and drops item 323). A line longer than 15 cannot arrive: `SignUpdatePacket.read` refuses it (as the port's codec). Also found: `netio.rs` did not forward packet 7 from real clients (attacks and feeding only worked in the tests) - fixed. Expected survivors: the faces 4 / 5 offsets (the wall block has solid neighbours there) and the yaw mask (`& 15` vs `& 7` agree for the yaw used). `oracle_signs`: 3934 packets on both connections and every entity's state identical over 160 ticks (placing, editing, refused edits from the second player and for wrong positions, digging the supports). Mutation check (`mutgen.py`, 40 mutants): 31 killed; survivors: the support checks of wall signs facing 3, 4, 5 (only the face-2 wall sign loses its block), the face-4 offset, the non-solid clicked block, the item-use whitelist line, a character inside the valid-characters constant (a duplicate in effect); one generated mutant did not compile (a struct field: the generator now skips declarations and string contents).

## D114: Pipeline tuning after the trial (profiles, generated mutants, scenario files, more agents)
**Why:** the D112 / D113 trial showed where the time and tokens went: the coordinator's own context (750k tokens) re-read every turn, Haiku spending ~100k tokens writing 25 mutants, two porters colliding in `PlayerProbe.java` and the suite table, an agent worktree starting at the pushed `main` (without the newest scripts), background mutation runs slowing a porter's builds. **What:** profiles `/conservative`, `/normal`, `/aggressive` (`.claude/profiles.md`: models, efforts, parallel porters, verify and mutant cadence, a usage check only at session start and every 2-3 slices, the hand-off threshold) and `/handoff` (end a long coordinator session: a fresh one reading the docs is cheaper); `tools/scripts/mutgen.py` derives mutants from a commit's diff (comparisons, `&&`/`||`, literals, `+`/`-`, booleans, `!`, deleted calls; each `old` grown until unique) so mutant lists cost no tokens; new probe scenarios are classes of their own (`oracle/Scenario<Name>.java`, found by name; `Scenario.java` holds the shared helpers: standing still, placing mobs level with the player, interactions, slot changes) and suites are files of their own (`oracle/suites/*.json`, merged into `oracle.py`'s table, duplicates refused) - the built-in variants are untouched, so their goldens cannot change; `verify.py` / `mutate.py` run at below-normal CPU priority; the porter brief has a template (`.claude/skills/slice/brief.md`) and the porter rules gained a worktree catch-up (`git merge --ff-only main`), token discipline (ranges, one regression run) and a scope line; agents `architect` (Opus) and `fable` (Fable) for the hard cases. **Deferred:** sharding `oracle_shapes` (the longest test, 98 s) needs a test run to confirm each shard sets up the same world; mutation schemata (one build for all mutants).

## D115: Right-click block interactions - doors, trapdoors, fence gates, levers, buttons (worlddoors)
Ported by a porter in its own worktree (in parallel with D116 and the D117 spec). `block_use(x, y, z, nid, yaw)` in `mining.rs`: `DoorBlock.use` (both halves; iron doors and iron trapdoors return used and do nothing), `TrapdoorBlock.use`, `FenceGateBlock.use` (the opening direction from the player's yaw, flipped when it faces the player), `LeverBlock.use` and the buttons (`random.click` 0.3 at pitch 0.6 / 0.5 before the neighbour updates; the release by the scheduled tick - stone 20, wooden 30 - clicks too); `World.doEvent(player, 1003, ...)` goes to everyone but the clicking player (`EntityEvent::WorldEvent` gained `except`), and the 1003 event and click sounds are now also sent from the redstone paths that skipped them (door `updateOpenState`, the fence gate and trapdoor signal cases, button releases). `useOnBlock` order: sneaking with an item in hand skips `Block.use`; the events of `use` go out before the block-update packets (drained right after). Not ported (panic): the other usable blocks (anvil, bed, cake, note block, flower pot, dragon egg, ...), adventure mode. `oracle_doors`: 4322 packets on both connections and every entity's state identical over 160 ticks.
D115 mutation check (`mutgen.py`, 40): 25 killed; the survivors are the redstone-driven paths with no player at the block (a door opened by a signal, the button releases' clicks, the `World::use_block` probe path: their events reach nobody in the scenario) and two equivalent metadata masks - a scenario with a player next to signal-driven doors would catch them.

## D117: Zombies target and attack players (worldzombieattack)
Specced by the `architect` agent (Opus, brief `docs/briefs/D117_zombies.md`), ported by a porter in a worktree. `world/targets.rs`: the mobs' second goal selector for targets, ticked before the normal goals - `RevengeGoal` and `ActiveTargetGoal(PlayerEntity)` through `TrackTargetGoal` (`canSee`, the follow range, the unseen-memory countdown; `MobVisibilityCache` is not modelled: it only memoises `canSee` within a tick), `MeleeAttackGoal` (the path update countdown `4 + nextInt(7)` that only counts down while the target is seen, the attack cooldown that only counts while the goal ticks, the f32 reach 2.04F), `MobEntity.getSafeFallDistance` once a mob has a target (every mob path search uses it), `ZombieEntity` / `MobEntity.tryAttack` (attack damage, knockback, no item, fire only when burning - its draw only then), the player's mob damage (`PlayerDamage::Mob`: spawn protection, easy scaling 3 / 2 + 1 = 2.5, the damage-taken stat 2021 now sent in `PlayerEntity.takeDamage` with the scaled amount before the invulnerability window - the D102 port sent it after absorption behind a guard no vanilla code has; `oracle_death` unchanged -, exhaustion 0.3, the knockback from the player's own Random), a player hitting a zombie (its target, the walk target; reinforcements draw only on hard), the zombie's death (killEnemy 5242893 after 2023 and before the drops, the rare drop `nextInt(3)`: iron, carrot, potato). Also found: `PlayerEntity.travel` adds the movement statistics' exhaustion for what the player's own travel moved (a knockback) - now in `player_tick_player`. The probe sets the time of day to 15000 (dark, before the siege's midnight draw); the oracle's difficulty is the default, easy. Not ported (panic): skeletons and creepers acquiring a target or being hit, reinforcements on hard, a burning zombie's fire, zombies with items, mobs hitting non-players, a player killed by a mob (the death message), sword blocking, armour. `oracle_zombieattack`: 8520 packets on both connections, every entity's state and the player's state identical over 300 ticks. Mutation check (`mutgen.py`, 40): only 17 killed - the target selector's guards are unexercised (the target leaving the follow range, 60 ticks without sight, the revenge timing, a target that is the mob itself or a creeper, the safe-fall formula's difficulty term, the hit-back walk target): a scenario where the player walks out of range and behind a wall, and a second zombie hit while out of sight, is the next step for this slice.

## D116: Bows (worldbow)
Ported by a porter in a worktree. `projectiles.rs`: `BowItem.use` (in creative or with arrows: `setItemInUse` for 72000 ticks; without arrows the menu is resent), the release (packet 14 action 5 -> `stopUsingItem` -> `BowItem.onStoppedUsing`: the charge from the ticks used, the power curve and its 0.1 cut-off, `new ArrowEntity(world, player, power * 2)` from the eyes at 1.62 - 0.1 with the shooter's angles and `setVelocity`'s draws, crit at full power, the bow's wear, `random.bow` to everyone with its pitch from the static unseeded `Item.random` - pinned by the probe and read from the golden -, the arrow used up unless creative), the arrow hitting a block (`random.bowhit`, stuck, shaking) and a living entity (`ceil(speed * damage)`, the crit bonus, the shooter as attacker, the stuck-arrow count - synced data 9 - and its decay), a stuck arrow picked up by a player. `useItem` for items with a use duration (bows, food) skips the slot copy and menu sync. The tracker names a player's arrow's shooter and now refreshes an entity's synced data before building its add packet (vanilla's watcher is live: a squid's air was one tick stale). Not ported (panic): enchanted bows, arrows hitting players or monsters, burning arrows, skeletons shooting. Mutants (27, by the porter): 23 killed; survivors: the 0.1 cut-off (whole-tick draws never land between 0.09 and 0.1), the shooter immunity window (equivalent in practice), the stuck-arrow decay (600+ ticks). `oracle_bow`: 6708 packets on both connections and every entity's state identical over 200 ticks.

## D118: Right-click block interactions, part II (worldblocks2)
Ported by a porter in a worktree (`world/block_use.rs`, `mining.rs`, `redstone*.rs`, `pistons.rs`): note blocks (the note cycle of 25, played only with air above, the instrument from the material below; `NoteBlock.doEvent` now sends the `note.*` sound - volume 3, pitch 2^((note - 12) / 12) - before the block event), repeaters (the delay cycle), comparators (the mode, the click), cake (a slice when the player can eat, the last one removes the block), flower pots (a plant or sapling from the hand), jukeboxes (insert: world event 1005 with the record, eject: the record item), dragon eggs (the teleport's 1000 tries with `World.random`, the falling egg landing). `block_use` takes the player only for the blocks that need it (cake, pot). Not ported (panic): the other usable blocks (anvil, bed, beacon, brewing stand, cauldron, enchanting table, ender chest, hopper / dispenser menus, ...), left-clicking cake / note block / egg, a comparator reading a jukebox with a record, a sapling on a filled pot. Mutants (24, by the porter): 17 killed; survivors are thresholds and flags the scenario does not reach (explained in its report: flags 2 vs 3, a cake food bound of 20, the record's pickup delay, the egg's neighbour tick after `onAdded`). `oracle_blocks2`: 5720 packets on both connections and every entity's state identical over 200 ticks.

Parallel wave note (D115-D118): three porters in worktrees plus the architect ran at once; all four branches merged without a conflict (new scenarios and suites are files of their own), and the merged tree passed 134 release tests before the verify.

## D119: The target selector's guards exercised (worldzombiewall)
The D117 mutation check left the target selector mostly untested (17/40). `ScenarioZombiewall` (360 ticks): zombie A as in D117; zombie B two blocks away behind a 3 x 3 stone wall (no line of sight: it never targets on its own) hit at 60 - `RevengeGoal` without sight, the path around the wall; the player boxed in stone at 150 - both zombies lose sight, after 60 ticks without it `TrackTargetGoal.shouldContinue` drops the target and they wander - and freed at 250 - they re-acquire; A killed at 90 .. 135. Blocks set by the probe at an iteration are recorded (`wfill i:tick ...`) and the test sets them before the same tick. `oracle_zombiewall`: identical on both connections, every entity's state and the player's state, on the first run - the D117 port needed no change. The D117 mutants re-run against this test: 27/40 killed (17 before); the survivors left are the creeper / self-target guards, the follow-range check (40 blocks: never left), the difficulty term of the safe-fall formula and the hit-back walk target. One mutant made the test loop forever: the timeout counted it as killed, but the test process outlived the shell and held a worktree for an hour - `mutate.py` now kills the process tree on a timeout.

## D120: Skeletons target players and shoot them; arrows hit players (worldskeleton)
Ported by the `fable` agent in a worktree (first test run identical). `SkeletonEntity.setEquipment` -> `updateAttackType` (the melee or the bow's `ProjectileAttackGoal(1.0, 20, 60, 15)` appended at priority 4), the goal (its own target; stops within 15 once the target was seen 20 ticks, else `moveTo`; look 30 / 30; the countdown `floor(f * 40 + 20)` re-armed from the distance), `doRangedAttack` (`new ArrowEntity(world, shooter, target, 1.6F, 14 - difficulty * 4)`: y = eyes - 0.1F, aimed at the target's `minY + height / 3`, placed one block towards it, the lead `dist * 0.2F`, `dispense` from the arrow's Random; this constructor never calls `setSize`: the arrow keeps the 0.6 x 1.8 default box, which changes its entity-hit search - confirmed by the golden; the damage `range * 2 + nextGaussian * 0.25 + difficulty * 0.11F` from the skeleton's Random; `random.bow` at `1 / (nextFloat * 0.4 + 0.8)`), the arrow hitting a player (`PlayerDamage::Arrow`: the shooter is the attacker - `setAttacker`, the knockback from its position -, not scaled with difficulty: `isScaledWithDifficulty` looks at the arrow; exhaustion 0.3; a stuck arrow on the player, synced data 9), an invulnerable player target voiding the whole hit for that tick, a mob's `itemsInHands` sync (the equipment packet goes out at spawn and again on the first tick when the item was set before `addEntity`) - the tracker now sends equipment at spawn for every living entity -, `dropEquipment` (`nextFloat < 0.085`, the damageable wear), players hitting skeletons (`MonsterEntity.takeDamage`). Not ported (panic): creepers, a player killed by an arrow, PvP arrows (`GameEvent 6`), shooterless arrows hitting living entities, arrows hitting monsters, enchanted bows on skeletons, wither skeletons. `oracle_skeleton`: 8260 packets on both connections, every entity's state and the player's state identical over 300 ticks (six arrows hit the player: health 20 -> 8). Mutation check (`mutgen.py`, 40): 20 killed; the survivors are the skeleton's death paths (`dropEquipment`, the bow's wear roll, the kill stats: the skeleton survives this scenario) and the melee-goal fallback (it has a bow) - the D123 `skeletonkill` scenario covers the former.

## D124: Dispenser, dropper and hopper menus (worlddispensers2)
Ported by a porter in a worktree (first test run identical). `MenuKind::Dispenser` (9 slots; droppers too; `OpenInventoryMenu` types 3 / 10, "container.dispenser" / "container.dropper") and `MenuKind::Hopper` (5 slots, type 9), their `quickMoveItem` (the hopper's has no size-unchanged check, as vanilla), the block entity's slots read into the menu around a click and written back with one `markDirty` when they changed (vanilla marks per slot operation: a comparator beside an open container would tell), `isValid` (the block and its entity still there, within 8), the menu closed when the block is broken under it (its contents drop). Not ported (panic): custom names, opening one of these menus over another open menu (vanilla swaps without closing), brewing stands, beacons, enchanting tables, anvils, ender chests, horses. `oracle_dispensers2`: 5371 packets on both connections and every entity's state identical over 200 ticks (clicks of every mode, a cursor drop on close, a hopper feeding a chest under the open menu, the dropper broken under its menu).

## D123: Scenarios for the D115 and D120 survivors (worldredstonedoors, worldskeletonkill)
A porter wrote two scenarios to reach what the mutation checks left unexercised. `redstonedoors` (doors, a trapdoor and a gate opened only by redstone - a lever, a wooden and a stone button - with the player next to them): identical on the first run; the D115 mutants against it: 25/40 killed, the signal-driven 1003 events and the trapdoor close mask now caught; still surviving: the hand-click paths (`oracle_doors` kills those), click-sound pitches (to look at: a watcher at 40 should hear them), the arrow-pressed wooden button. `skeletonkill` (a skeleton 3 blocks away killed by the sword at 60) found two real divergences, fixed in `mobs.rs`: `dropEquipment` wears the very stack in the equipment slot (so the next equipment sync sends the worn bow), and `MobEntity.getXpDrop` adds `1 + nextInt(3)` of the mob's Random for every filled equipment slot with a drop chance of at most 1 (the skeleton gives 7, one orb of 7, not 5) - both ported now; the D120 mutants against it: 21/40 killed, the rest equivalent for a bow (chance 0.085) or shooting-side code `oracle_skeleton` covers. Both suites identical; 116 regression tests.

## D121: The client's HUD, survival inventory and creative inventory ported from vanilla
By the `architect` agent (Opus) in a worktree - the first client slice of the pipeline. `GameGui.render` (vignette, pumpkin overlay, the `widgets.png` hotbar and selection frame at z -90, the crosshair also with a screen open, the items under `Lighting.turnOnGui` with the pop animation, the survival bars and the empty experience bar, the held item's name fade), `ItemRenderer` (3D / flat / layered, the glint, counts, damage bars) and `BlockRenderer.renderAsItem` (the six faces with their UV rotations, the special render types, the chest model with the Christmas texture), `InventoryMenuScreen` (draw order, the `0x80FFFFFF` hover, the cursor item at z 32 / 200, tooltips, every click mode routed to mc-core's verified `Menu::click` for the survival screen), `CreativeInventoryScreen` (the tabs in `CreativeModeTab` order, the search over tooltips, the scroll maths, the inventory tab with the bin, the static selected tab, the never-blinking search cursor - a vanilla bug kept). Item data (tabs, lists, tooltips as translation markers, sprites, tints, 3D shapes) is generated from the original client jar by `tools/itemgui/ItemGuiDump.java` / `gen_item_gui_table.py` into `crates/client/src/item_gui_table.rs` (deterministic; no lang text, resolved from the user's own lang files at run time). Keys: E (creative or survival screen by the sandbox's mode, F4 switches it), inventory screens no longer pause the world; screenshot flags `--gui creative[:TAB]|inventory|survival`, `--mouse X,Y`, `--no-tips`. Differences, all recorded: no player model (the renderer has none), the label colour `0x363636` vs vanilla's lighting-dependent `0x404040` (an original screenshot would settle it), one texture per sprite instead of an atlas (same texels), animated sprites at frame 0, fixed status values (no player entity in the sandbox), no touchscreen / chat / vanilla F3. Verified by screenshots of every tab and screen (looked at, the layout matches the vanilla screen) and 5 unit tests; **no pixel diff against the original client yet** - an oracle screenshot capture of the original client at a fixed window size and GUI scale is the next client step.

D124 mutation check (`mutgen.py`, 21): 14 killed; the survivors are the dropper's name / type branch (the scenario's packets for it are identical either way: to check), the custom-name panic, the `markDirty`-when-changed rule (no comparator next to the containers) and two equivalent range bounds.

## D122: Creepers target players, swell and explode (worldcreeper, worldcreeperwall)
Ported by a porter in a worktree. `CreeperIgniteGoal` (a target within 3 ignites; the fuse direction -1 when the target is gone, further than 7 or unseen, else 1 - synced data 16 / 17), `CreeperEntity.tick` (`fuseTime` up or down, `random.fuse` at the start, the explosion at 30: `createExplosion(this, radius 3, mobGriefing)` - gamerule default true -, removed), the explosion's damage to players (`PlayerDamage::Explosion`: scaled with difficulty, the knockback from the creeper), items, orbs and creepers (other mobs panic as not ported), `random.explode`, `ExplosionPacket` to every player within 64 with that player's own velocity, `markDamaged` on primed TNT in a blast (unobserved before), players hitting creepers (`MonsterEntity.takeDamage`; `tryDamage` of a creeper does nothing), creepers killed (killEnemy, gunpowder). Not ported (panic): charged creepers, a player killed by an explosion, a creeper killed by a skeleton (the music disc), the ocelot flee, explosions hurting other mobs or bats. `oracle_creeper`: 6104 packets on both connections and every entity's state identical over 240 ticks (creeper A explodes at 62: both players get the packet, the first falls into the hole and is kicked for flying at 143; B killed by the sword); `oracle_creeperwall` (220 ticks): the fuse burning down when the player is boxed in, revenge through a wall, the player stepping up 5 blocks (still swelling) and 9 (given up beyond 7), the explosion hurting the other creeper - identical. The porter's first 22 mutants: 17 killed (before the rework; to re-run).


D122 mutants re-run on the merged tree (22): 15 killed; the survivors are the path reset on ignition, the creeper's xp formula (`3 + (health - 1)`), the 4096 squared-distance bound of the explosion packet (players always near), the `tryDamage` comment line (equivalent), the attacker record of the blast and the hit-back walk target.

## D125: Beds - placing, sleeping, waking, the spawn point, the night skip (worldbeds)
Two porters in worktrees (the first parked a WIP branch; the second finished it). `BedItem.useOn` (top face, the facing from the yaw, both halves free, foot then head | 8), `BedBlock.use` (noSleep by day, notSafe with monsters within 8 x 5 x 8, occupied, a bed removed under a sleeper), `PlayerEntity.trySleep` / `wakeUp` (the 0.2 x 0.2 box, the position on the bed, `sleepingTime` 0 or 100, the spawn point; `ServerPlayerEntity.setEyeHeight` sets 0, so the wake y is the spawn point's + 0.1F; the wake animation is action 3), the sleeping branch of `handlePlayerMove` (ticked only once the client echoed the teleport, and that branch also runs `tickEntity(player)`), the leave-bed packet (19 / 3), `updatePlayersSleepingStatus` / `canSkipNight` / `wakeSleepingPlayers` and the skip in `ServerWorld.tick` right after the weather, NBT (Sleeping, SleepTimer, SpawnX/Y/Z, SpawnForced), the bed respawn (`findWakeUpPosition`, "tile.bed.notValid" when it is gone). Engine fixes found on the way: `World.players` positions must follow the live player positions when a player moves without `PlayerManager.move` (sleep / wake: the ticking-chunk set and so `World.random` diverged otherwise; `sync_player_pos`); handlers tick in connection order (a respawned player moved to the end of the net's list); packets from a block set between ticks are logged at that tick (`Server::world_edit_at`). Not ported (panic): beds in the Nether / End, reading a player file saved asleep, riding into a bed, adventure-mode placement; not verified: disconnecting while asleep (`onDisconnect`'s `wakeUp(true, false, false)` not ported), a late joiner seeing a sleeper. `oracle_beds`: 8049 packets on both connections identical over 270 ticks (both players sleep, the night skips at 196, two deaths with the bed respawn and the bed-gone event).

## D127: A walking player - PlayerEntity movement physics in mc-core, the Rust client's body (worldwalk)
The sandbox's free camera is replaced by a player body moved by the ported vanilla physics: `World::player_travel_input` (`crates/mc-core/src/world/walk.rs`) runs the `PlayerEntity` tick with the input `InputClientPlayerEntity` leaves (forward / sideways speed, jumping, sneaking, sprinting); `living_travel` gained the player parts (flying: the fly speed, vertical x 0.6, the water and lava branches skipped; the movement-speed attribute with the sprint modifier; a sneaking player holding a ladder), the jump's sprint boost, jump fatigue, the ladder collision box, the sneak edge check. Oracle: the server only runs `PlayerEntity.tick` from the move-packet handler, so `ScenarioWalk` sends no packets and calls `tickPlayer()` itself each tick after setting the client's input fields (recorded as `winput`), with the client's eye height 1.62 and step height 0.5 given at each lane start (`wtp`) - a real vanilla trace of the shared physics. Eight lanes (flat walk / sprint / jump / strafe, a wall, slab / stair / block step-ups, a sneak edge and a 2-block fall, a pool swum up, a ladder, creative flight, a lava pool with the player invulnerable). `oracle_walk`: 860 ticks bit-identical (position, velocity, angles, fall distance, onGround, health, food, saturation, exhaustion). `LivingBase.damage_immune` (from `abilities.invulnerable`) now refuses damage except the void, as `PlayerEntity.damage`. Client (`game.rs`): the body (eye at its `y`, minus 0.08 sneaking), keys from the options, sprint by double-tap forward, creative flight toggled by double-tap jump. Not oracle-checked: `WalkClient` (the client-only key timers: the double-tap sprint and fly toggle, landing ending flight, `pushAwayFrom`); a Ctrl sprint key is a client extension (1.6.4 has none); the client prelude (sneak offset, flying climb) runs before the base tick here and after it in vanilla (differs only flying in flowing water). The client body is invulnerable, hunger reset each tick, no fall damage (`checks_fall` false as for server players) - player damage is D128.

D127 mutation check (`mutgen.py`, 30, against `oracle_walk` alone): 6 killed. 18 of the 24 survivors are client-only code that no server oracle can run (`WalkClient`'s sprint / fly timers and `pushAwayFrom`, which only the original client exercises: to be covered by a client-side capture); the rest are mob paths (`living_mob_tick` without a player, the 0.1F old-AI speed: other suites cover them, not this test) and the jump-fatigue / speed-modifier lines the course reaches only in one form (no operation-0 modifier, the exhaustion cap of 40 never hit). D125 mutation check (30, against `oracle_beds`): 18 killed; survivors are the NBT read / write (the scenario saves no player file), facings 0 / 2 / 3 (both beds face one way), the occupied-bed `set_block_metadata` flags, the wake-position search's skip counter and free-cell test (the first candidate is always free here) and the join / leave status refresh.

## D129: Container screens in the Rust client (crafting table, chest, furnace, dispenser / dropper, hopper)
A client slice by a porter (screenshots and unit tests, no golden: as D121). Right-clicking blocks 58, 54, 146, 61, 62, 23, 158, 154 in the sandbox runs mc-core's `block_use` (a sneaking click with an item skips it, as vanilla); the returned `BlockUse::Open*` opens a screen over a local copy of the container's slots, clicked and closed with mc-core's oracle-tested `Menu::click` / `Menu::close`, written back to the block entity before each world tick and read again after it (furnace cook / fuel times for the flame and arrow). Screens in `crates/client/src/container_screens/` (slot positions from the Java menu constructors, the vanilla textures and titles). Vanilla goes through packets (the server's menu, the client's copy); the sandbox's local copy is synced once per tick - the result is the same, a mid-tick furnace change shows a tick later. Not done: custom names (panic), the chest lid animation and the open / close sounds, furnace result xp and stats (the sandbox has no stats). Unit tests: the slot layout of all six against the constructor loops, every slot's click point maps to its slot id, crafting clicks / the result / the drops on close.

## D130: Survival mining, drops and pickup in the Rust client
A client slice by a porter over mc-core's oracle-tested mining code. `crates/client/src/mining.rs` ports `ClientPlayerInteractionManager`'s `startMiningBlock` / `tickBlockMining` / `stopMiningBlock` / `finishMiningBlock` (progress += `player_mining_speed` per tick, the break at 1.0, the 5-tick cooldown, the instant break, creative's every 6 ticks and no breaking with a sword, reach 4.5 / 5.0 from `getReach`); the break runs the server's packet-14 sequence (`player_mine_block`, `held_item_mine_block`, `player_can_mine_with`, `player_after_mined`) on the local world and the body, so drops spawn as items and tools wear. The crack overlay (`destroy_stage_N`, blend `DST_COLOR, SRC_COLOR`, alpha 0.5, polygon offset) is drawn on the target's selection box (six faces; plants get a box, not their model; no brightness). The survival body picks items up (`player_collide_entities`, split out of the server player's tick unchanged); one inventory: the HUD's is swapped with the body's around every body call (`with_body`). Not done: the dig sounds, particles, the arm swing, stats; the body is still invulnerable, so mining adds no exhaustion (vanilla's rule for invulnerable players). Unit tests: break ticks for stone by hand / wooden / iron pickaxe and dirt by hand from the f32 accumulation, the crack stage, wear and drops, the cooldown, creative timing; screenshots of a stage-4 crack and a mined block picked up into the hotbar.

## D128: Player damage and death - the survival hazards (worldsurvival)
Ported by a porter in a worktree. `crates/mc-core/src/world/hazards.rs`: the player's base tick (burning: `ON_FIRE` 1 a second, put out by water / rain; lava: `LAVA` 4 + 15 s of fire; the void; suffocation `IN_WALL` 1; drowning: air 300 down to -20, then `DROWN` 2, refilled out of water, synced data 1), the cactus / fire hits met while moving (`HazardOp`s drained after the move), the fall with its landing sounds, and the death message from a `DamageTracker` / `CombatTracker` port (`death.fell.accident / assist / finish / killer`, the attacker names of mob / arrow / explosion kills: `death.attack.mob`, `.arrow`, `.explosion.player`, `.explosion`). `PlayerDamage` gained Fire, OnFire, Lava, InWall, Drown, Starve, Cactus; armour and exhaustion follow `bypassesArmor`; fall damage is not refused by spawn protection (a dedicated server with pvp on); a sleeping player wakes when hit; drowning skips `markDamaged`; starvation hurts (it panicked). Fixes found on the way: entity events drained after each move packet (a damage statistic goes out before the keep-alive), `liquid.splash` when a living entity enters water, explosion knockback never sent as -0.0 (vanilla's `Vec3d` constructor). The suite is `worldsurvival` (`worldhazards` was taken by the terrain probe): nine lives in 970 ticks - lava, a 12-block fall, drowning, a zombie, a skeleton's arrow, a creeper, ownerless TNT, cactus + suffocation + fire + water then a fall after that damage (`death.fell.killer`), starvation on hard - each ending in the death message and a respawn; the probe's reflective sets (health, air, food, difficulty, blocks, mobs) are recorded and replayed. `oracle_survival`: 28800 packets on both connections, every entity's state and the player's state identical. Not ported (panic): a player as the killer, named mobs, armour worn when hit, sword blocking, farmland falls, fall locations other than ladder / vines / water, item-named death variants. Two of the porter's captures were flagged NON-DETERMINISTIC (one `tickorder` record, the identity-hash chunk order, at tick 900: cause not understood); the re-capture at merge was deterministic and byte-identical to the kept golden - watch it.

D128 mutation check (`mutgen.py`, 30, against `oracle_survival`): 9 killed. A triage of the 21 survivors: 8 equivalent (whole damage values, no armour, the splash volume clamp never reached, an initial value always overwritten, ...), 1 on a non-player path (items burning), 12 real gaps - the void, a ladder fall location, the damage tracker's 100-tick reset, the second-record fall, two living attackers with equal damage, a natural fire burn-out, the fizz of a burning player walking into water, a sleeping player hit, HurtTime / AttackTime (only NBT reads them: the test compares no NBT), and suffocation (the triage reads the golden as showing no in-wall damage although the scenario means four hits: to check). A follow-up scenario (`survival2`) is queued for these.

## D131: Survival in the Rust client - damage, the HUD bars, death and respawn, eating
A client slice by a porter over mc-core's oracle-tested damage (D128) and movement (D127). The survival body is no longer invulnerable (creative is: `GameMode.setAbilities`); hunger and exhaustion are kept; the fall goes through `player_handle_fall` after each movement tick, as the server does for the move packet; lava, fire, drowning, cactus, suffocation and starvation hurt it through mc-core's tick; the difficulty comes from the options. `render_status_bars` ports the vanilla bars (hearts from `ceil(health)` with the blink and the low-health jitter, food with the saturation jitter, air bubbles, armour, the xp bar and the outlined level number). `DeathScreen` (`crates/client/src/death.rs`, the gradient, "You died!", the score line, buttons enabled after 20 ticks); respawn makes a new body at the spawn or the bed (`respawn.rs`'s logic), the inventory and the death xp dropped as vanilla (`World.last_player_death`, `player_death_xp`). Eating by holding right-click (`player_start_eating`, the 32-tick timer). Differences: mc-core's fall damage ignores spawn protection (the oracle is a dedicated server; an integrated server blocks it in the first 60 ticks - an `integrated` flag would fix it), damage in armour panics (D132), the death message is on the sandbox's message line (no chat), the player name is "Player", no hurt tilt / red overlay, the air test uses the camera block. Unit tests: fall damage for 3 / 4 / 10 / 23 / 30 blocks, creative immune, sprint food drain, drowning onset, eating bread, death drops and a clean respawn, the heart blink timing; screenshots (`MC_SANDBOX_SURVIVAL=hearts|air|death|eat`).

## D135: Block placement parity, part I - the plain block items and the subtype items (worldplaceblocks)
The first coding slice of a Haiku porter. `block_item_use_on` accepted only a list of block classes; it now accepts the 70 item ids whose vanilla placement is plain (`PLACEABLE_ITEMS`, `is_placeable_item`): a plain `BlockItem` over a block class overriding none of `getPlacementMetadata` / `onPlaced` / `canPlaceAt`, plus the subtype items (`VariantBlockItem` / `ColoredBlockItem` / tall grass: placed metadata = the stack's damage, `item_block_meta`), with the two short `canPlaceAt` checks copied (plants on grass / dirt / farmland; carpet on a non-air block). The order of `block_item_use_on` is unchanged. Excluded: the cauldron (its collision box is not ported), leaves (`LeavesItem` places damage | 4; the client sandbox places raw metadata, so client-placed leaves would decay - add both sides together). Part II (still panicking; the porter's list by override): logs / hay / quartz (axis metadata), torches, stairs, slabs (`SlabItem`), ladders, levers, buttons, pressure plates, rails, doors, trapdoors, gates, pumpkins, pistons, diodes, chests / furnaces / dispensers / droppers / hoppers and the other block-entity blocks, plants with own soil rules (dead bush, mushrooms, cactus, sugar cane, lily pad, crops), snow layers, vines, cocoa, tripwire hooks, anvils. The client sandbox still uses `can_place_id` with raw metadata and no soil / support checks: it should call the server's rule. `oracle_placeblocks`: 8803 packets on both connections and every entity's state identical over 300 ticks (every accepted id, two damages per subtype, side faces, a replaceable target, liquids). Not covered: y 255, the ceiling face, flowers on farmland, falling sand landing.

## D136: Right-click on air - the no-op items audited, sword blocking, the milk bucket (worlduseair)
A Haiku porter audited every item's `startUsing` (vanilla `Item.use`) against `use_not_ported`. 103 ids are now let through as no-ops (base `use`), including many that panicked for nothing (coal, ingots, redstone, compass, clock, shears, seeds, records, ...). Two bugs in the old list: the egg 344 was silently let through (it throws an egg: now panics), and swords were no-ops - they now start blocking (`setItemInUse(stack, 72000)`, `World::player_start_using`); the milk bucket 335 is drunk (32 ticks, the drink sound every 4 ticks from 24 and at the end, an empty bucket back, creative keeps it). Still panicking, with their `use` summary in the porter's report: stew 282 and golden apple 322 (food not in `FOODS`), buckets, snowball, boat, egg, fishing rod, ender pearl, potions, glass bottle, ender eye, spawn egg, xp bottle, books, empty map, carrot on a stick, the filled map 358 (holding one sends MapData every tick: not ported), sword blocking's damage halving (the damage path panics with a blocking sword). `Item.random` (static) feeds the egg / snowball / rod sounds: those scenarios need the bow-style pin. `oracle_useair`: 5685 packets on both connections identical over 200 ticks.

## D133: Natural monster spawning, slimes, endermen, spiders, old AI (worldnightspawn)
Ported by a porter in a worktree. `SpawnHelper` for `MONSTER` (the cap 70 * chunks / 256, every tick; the group `EntityData` carried from one mob to the next), the biome monster entries as this source has them (Spider / Zombie / Skeleton / Creeper / Slime 10 each, Enderman 1 in groups 1-4 - not the 100 / 10 of later versions; swamp slimes, jungle ocelots, witch huts from the temple structure starts; mushroom islands none; Nether / End panic), `HostileEntity.canSpawn` (the sky-light roll against `nextInt(32)`, the block-light roll against `nextInt(8)`, thunder darkness 10, `getPathfindingFavor`), the slime's (size 1 or difficulty > 0, the swamp roll, the slime-chunk test with Java int overflow), `initialize` (zombies: loot pickup, baby / villager data through the group, random armour, `EnchantmentHelper.addRandomEnchantment` with all 22 enchantments, the Halloween helmet; skeletons' range goal; spiders' effect data), the local difficulty (moon phase, `inhabitedTime`). New `world/monsters.rs` and `world/old_ai.rs` (`PathFinderMobEntity` / `MobEntity.aiTick`: spiders target at night and leap; endermen stare, anger, carry blocks, teleport; slimes jump, hurt by collision, split on death). Mobs pick up loot; baby zombies' speed modifier; enchanted equipment travels with its tag (`ItemStack.matches` compares tags, and a save renames live stack tags to "tag" so the next equipment sync re-sends the stack - a vanilla bug kept). Fixes found by the diff: the vine ray-trace shape, knockback resistance, a size-1 slime's health entry dirty from the constructor's `setHealth(20)`. Not ported (panic): spider jockeys, leader zombies, reinforcements, witches, a spawnable ocelot, spider potion effects (hard), Nether / End lists, an enderman hit by a projectile, flat worlds. The scenario shifts `World.random` by two draws at tick 3 so the stream avoids a spider jockey and a leader zombie (whose random UUID would be non-deterministic). `oracle_nightspawn`: 47401 packets on both connections and every entity's state identical over 889 ticks (147 entities at the end: ~57 creepers, 41 zombies, 37 skeletons, 17 spiders, 4 endermen, 9 slimes).

**Capture non-determinism at the autosave (open).** Three slices (D128, D132, D133) saw captures turn non-deterministic at tick 900 / 1800 - the server's autosave interval - (a differing `tickorder` record, then different random block updates and `World.random`), and under `-j 4` at random ticks. Workaround until understood: keep suites under 900 ticks or loop until `deterministic`; capture `worldnightspawn` with `-j 1`. Suspect: something in `saveAllWorlds` iterates an identity-hashed collection (chunk providers' maps, entity lists) or the save thread races the probe.

## D132: Armour, sword blocking, equipping; the D128 gaps (worldsurvival2)
Ported by a porter in a worktree. `applyArmorCalculations` (`25 - protection`, `PlayerInventory.damageArmor`: `max(damage / 4, 1)` per piece, broken pieces removed with the broken-item stat and `random.break`), sword blocking (`(1 + damage) * 0.5` for sources not bypassing armour, before the armour), equipping armour by right-click (into the empty slot, the menu re-sent; an occupied slot does nothing), an arrow hurting a player through a clone (the old remove made a death drop panic), explosion rays through a bed, `RainChanged` (game event 1 / 2 to every player; `send_world_info` follows `isRaining()`), the burning flag's history in the tracker (a flag changed and changed back in one tick is still dirty: the DataWatcher semantic). `ScenarioSurvival2`: 14 lives in 1790 ticks - armour against zombies, arrows, TNT and a fall, armour wearing out, equipping, sword blocking, suffocation, the void, a ladder fall, fire burning out and the fizz in rain, the assist / accident falls with the damage tracker's 100- and 300-tick windows (300 after a mob attacker: `inCombatWithMob`), a sleeper woken by an explosion; the test also compares HurtTime / AttackTime / fire / air / the invulnerability timer every tick. Vanilla findings: spawn protection stops every hit (fire too); a burning player walking into water cannot fizz (the entity tick puts the fire out before the move packet) - only rain gives it; a zombie next to a bed never reaches the sleeper. `oracle_survival2`: identical on both connections. The D128 mutants against both tests: 23/30 killed (9 before); the 7 survivors are equivalent or unobservable for a player victim. Not ported (panic): enchanted / dyed armour, player-vs-player kills, monsters other than creepers hurt by explosions, potions and status effects.

## D134 part I: Mining hooks of the simple overriding blocks (worldmining)
A Haiku porter from the triage-written brief `docs/briefs/D134_mining_hooks.md`. `tryMineBlock` now runs `beforeMinedByPlayer`, the removal and `onBroken` in vanilla order (they were missing), `startMining` reads the speed of the block captured before the hook, and the overriding blocks got their hooks: the shears branches of leaves, tall grass, dead bush and vine (the block dropped, no fatigue), tripwire with shears (meta | 8, flags 4, before the removal), the note block playing on `startMining`, redstone ore lighting (its 18 draws), ice (fatigue, water when the block below is solid or liquid), snow layers (snowballs only with a tool, one stack, the stat after the drops), TNT broken with meta bit 1 primed, powered repeaters / comparators updating neighbours; stairs, trapdoors, buttons and doors only had empty hooks (doors also got their collision boxes, needed by items landing next to them). A real divergence found: `tnt_ignite` lacked `random.fuse` (every ignite path). Still panicking: cake, dragon egg, infested stone (needs the silverfish), skull (block entity type, SkullOwner NBT), piston head - vanilla retracts a piston base placed extended without power on the next tick (`onAdded` -> `checkExtended`), which the port does not: a piston slice. Harness note: packets produced while a scenario places its stage (before tick 2) are not in the port's tick-2 list; keep setups side-effect free. `oracle_mining`: 12045 packets on both connections, every entity's state and the player's state identical over 380 ticks.

## D137: Entity rendering in the Rust client - mob, player and item-entity models
A client rendering slice by a porter (screenshots and model-geometry unit tests, no golden). `crates/client/src/entity_model.rs` ports `ModelPart` / `Box` (the box UV layout, normals, pivots, rotation order Z Y X, mirror, children) and the models with their `setupAnimation`: quadrupeds (pig + saddle, cow, sheep + fleece), chicken, humanoids (player, zombie, skeleton, enderman), creeper (+ the charge layer), spider, slime, squid, bat. `entity_render.rs` ports `LivingEntityRenderer.render` (body / head yaw, limb swing, the 1.5078125 translate, the flip, the death roll, the hurt and creeper-flash overlays) and the per-mob layers (sheep colours and shearing, slime shell, additive spider / enderman eyes, the carried block, wither skeleton scale), plus item entities, xp orbs, arrows, primed TNT and thrown items. Differences: no lightmap unit (the light at the entity scales the vertex colour; full-bright layers switch lighting off), non-living entities are not interpolated (no previous position kept), the dropped item's hover phase comes from its id (mc-core keeps no `bobOffset`), slime stretch / squid history not kept, no angry-enderman jitter, zombie villagers use the zombie model, the player skin is fixed to steve; not done: held items, armour layers, capes, shadows, name tags, stuck arrows, models of entities mc-core lacks (wolves, villagers, horses). Screenshot mode `MC_SANDBOX_MOBS=all|items|row1|row2|row3`.

Mutation checks D133-D136 (a Haiku: `mutgen.py` / hand-written, triaged): D133 10/30 killed (survivors: equipment NBT not in the records, enderman sounds / gaze / carrying, boundary constants, unreached branches - Halloween, witch huts, water), D134 11/30 (18 survivors are door collision boxes: only closed facing-0 doors and items landing in them), D135 16/24 (a real scenario gap: entries beyond the 8-block reach silently do nothing in both games - stained clay, a wool side - and the farmland floor, a flower on stone, carpet over air and a replaceable target are missing although the docstring names farmland), D136 6/12 (the gold sword never clicked, the blocking duration not observable in 20 ticks). A follow-up scenario pass is queued for D134 / D135 / D136.

**Shared goldens across worktrees (open, workflow).** Agent worktrees link `oracle/golden` to the main checkout's, so a porter re-capturing an existing suite (D140 re-captured `worldmining` / `worlduseair` with strengthened scenarios) changes the goldens every other tree tests against: the main tree's verify of aed173a failed `oracle_mining` / `oracle_useair` until the scenario change is merged. Fix to do: `oracle.py` writes a re-captured existing suite to a per-worktree overlay (or `worktree.py link` links per-file and copies on write), merged with the branch.

## D142: Launcher - offline profiles with skins and capes, texture packs, world import into the Rust port
A Haiku porter. Launcher: a Profiles tab (offline names validated as vanilla: 3-16 chars `[A-Za-z0-9_]`, unique ignoring case; `run/profiles.json`), a skin (64x32) and cape (64x32 or 22x17) per profile with previews, 1.6.4 resource packs (zip or folder with `pack.mcmeta`, imported into `run/resourcepacks/`, 1.5 texture packs refused), the Play tab using the profile name; for the Java builds the pack is copied into their `resourcepacks/` and selected by `skin:` in `options.txt` (1.6.4's key) - skins and capes show in the Rust port only (no skin server: offline only). Worlds: import into "Rust port saves", "Open in the Rust port", and a per-world report of what the port cannot load. Client: `--skin`, `--cape`, `--resourcepack` (pack before the jar), the local body named from `--username`, the cape drawn as `PlayerRenderer.renderSpecials` (the swing uses walk distance at both ends: no `lastWalkDistance`). Not visually checked: the skin / cape on a rendered player.

**Data loss in the Rust port (open, priority).** The port's chunk loader drops entities whose kind it cannot read (`read_entity` returns None), and they are gone after the next save - opening a vanilla world in the Rust port loses its unported entities (villagers, item frames, paintings, minecarts, ...). Vanilla also drops unknown ids, but knows every 1.6.4 kind. Fix: keep an unported entity's NBT verbatim (an inert placeholder saved back unchanged), and likewise for block entities; the launcher report lists them meanwhile.

## D138: Block placement parity, part II - oriented, special and item-placed blocks (worldplace2)
A porter in a worktree. `block_item_use_on(p, stack, x, y, z, face, fx, fy, fz)` now ports placement metadata, `onPlaced` and the per-class `canBePlaced` for 116 ids: logs / hay / quartz (axis), torches and redstone torches, ladders, levers, buttons, all stairs, slabs (`SlabItem`'s double-slab merge), pumpkins, furnaces, chests (the partner facing, no third chest), dispensers / droppers / pistons (facing incl. up / down; a powered piston extends on placement: `checkExtended`), hoppers, dead bush, mushrooms, cactus, snow layers (`SnowLayerItem` stacking), vines, lily pads (clicked face), rails, leaves (`LeavesItem`: damage | 4); `is_item_use_on_ported` covers items whose own `useOn` places a block (seeds, carrot, potato, nether wart, sugar cane, cake, string, repeater, comparator, redstone dust, cocoa beans). Two divergences fixed on the way: `PistonBaseBlock.doEvent` drew its sound pitch but sent no `tile.piston.out / in`, and `World.breakBlock` (cactus `neighborChanged`) now sends event 2001 before the drops. The client sandbox places through `block_item_use_on` on the body's stack (the old metadata rules only as a fallback with no body). Still panicking: golem patterns, bone meal, named block-entity stacks, adventure mode, lily pads by the water ray trace, cauldron, brewing stand, flower pot, anvil, doors, trapdoors, fence gates, pressure plates, tripwire hook, end portal frame, skulls, ender chest, enchanting table, beacon. `oracle_place2`: identical on both connections over 660 ticks (~300 placements from several faces and yaws); 12 hand mutants, 11 killed after two scenario additions (the last is unreachable).

## D139: Multiplayer basics - the Q drop, non-operator chat commands, mushroom stew (worldmpbasics)
A Haiku porter. Packet 14 actions 3 / 4 (ctrl+Q / Q: `dropSelectedItem`, an empty hand drops nothing); a "/" chat line runs the command registry as a non-operator: unknown -> `commands.generic.notFound`, registered but not usable -> `commands.generic.permission` (only tell / help / me are usable at level 0), `/me` (`chat.type.emote`), `/tell` / `/msg` / `/w` (the italic gray pair, the not-found / same-target / usage errors), `/help` (one page; command lookups for help / me / tell); mushroom stew (6 / 0.6F, a bowl back). Not ported (panic): `/help <other command>`, target selectors, the golden apple. `oracle_mpbasics`: 5225 packets on both connections identical over 200 ticks.

## D141: Throwing snowballs, eggs and ender pearls (worldthrow)
A Haiku porter. `player_throw` (the stack used unless creative; `random.bow` at `0.4F / (Item.random.nextFloat() * 0.4F + 0.8F)`; the thrower constructor), impacts: snowball / egg damage 0 to players, animals and squid (`PlayerDamage::Thrown`), eggs hatching (`nextInt(8)`, 1 or 4 chicks as babies), the ender pearl landing (32 particle draws, the teleport, 5 fall damage); the thrower exemption for 5 ticks; spawn packets 61 / 62 / 65; eggs are not saved (EggEntity is not registered in 1.6.4's entity list), pearls save as ThrownEnderpearl. Not ported (panic): throwables hitting monsters / bats / blazes, portals, a thrower that is gone, creative paths unverified. `oracle_throw`: 15677 packets identical over 300 ticks (5 chickens hatched).

**Live play: vanilla's unseeded Randoms (fix).** `Item.random` (static, `new Random()`) and each dispenser's `new Random()` were None outside the oracle, so `mc_serve` and the client panicked on the first bow shot, throw, or dispenser fire. `World::seed_unpinned(time)` (called by `mc_serve` and the client's world loader) seeds `Item.random` once, as the class load does, and gives each dispenser a Random on first use from `live_seed`; the oracle never calls it and keeps pinning them.

## D144: Unported entities and block entities are kept, not dropped
A Haiku porter. An entity whose id the port cannot make (`read_entity` -> None: villagers, paintings, item frames, minecarts, horses until D143, ...) is kept as its stored compound in `World.foreign_entities[chunk]`, in list order, and written back unchanged after the port's own entities on every save; a block entity with an id the port does not read is kept in `Chunk.kept_block_entities`. Both are inert - never ticked, tracked or sent - and leave only when the port removes or replaces a block entity at their position. Why: the first save of a vanilla world in the Rust port deleted its unported entities (D142's data-loss note). Alternatives: refuse the chunk (blocks opening the world), or tick them (fake behaviour). Vanilla drops unknown block-entity ids on load; the kept branch only fires for non-vanilla ids (every 1.6.4 block-entity id is read by the port). Tests: 4 storage unit tests (byte-identical round trip, a kept block entity leaving with its block, unload / reload), and `tools/scripts/check_unported_entities.py` end to end: the original server's world with injected villagers / paintings / item frames / minecarts, opened and saved by `mc_serve`, then re-saved by the original - the same entity and block-entity counts in all three. Found, not fixed: the port keeps the block entities of beacons, enchanting tables and skulls when their block is removed (vanilla's `BlockWithBlockEntity` removes them: ghost entries are saved); `add_block_entity` silently drops a ported block entity whose block has none (vanilla keeps it).

## D145: Buckets, flint and steel, hoes, bone meal (worldbuckets, worldtooluse, worldbonemeal)
A porter in a worktree. `player_use_target` is `Item.getUseTarget` (the eye from the interpolated position and angles, reach 5.0) over a new `ray_trace_full(from, to, liquids, ignore)`; buckets fill from a liquid with metadata 0 (a stack of 2+ adds the filled bucket to the inventory or drops it) and empty into the offset cell (a non-solid block there is broken with its drops first); flint and steel (`Item.random`'s pitch, fire, wear; the broken stat before the used stat), hoes (farmland with the step sound), bone meal (`DyeItem.useOn` -> the existing `fertilize`, now verified for players: every sapling type, the 2x2 jungle, crops, stems, mushrooms, cocoa, the grass scatter; world event 2005), TNT right-clicked with flint and steel ignites (other items do nothing). Divergences fixed on the way: `fizz()` drew its Random but never sent `random.fizz`; primed TNT now keeps its igniter, so the explosion is "explosion.player" (the attacker is the igniter, not scaled with difficulty, the hit timer and attacking player set). The client sandbox routes buckets / flint and steel through the same functions. Not ported (panic): water evaporating in the Nether, adventure mode, death by a player-lit explosion, mobs other than creepers hurt by it. All three tests identical on both connections.

## D143: Wolves, horses and mooshrooms (worldmooshroom, worldwolves, worldwolfbite, worldwolfwalk, worldhorses; population worldseed37s / 57s)
A porter in a worktree (`world/pets.rs`, `world/horses.rs`). Mooshroom: a cow in every respect plus the bowl (stew) and shears (a cow and 5 red mushrooms), id `MushroomCow`, type 96, population only (natural spawning needs grass in 1.6.4). Wolf: attributes, the goal and target lists in constructor order, angry following the attack target, taming with bones (hearts / smoke), sitting, food healing, collar dye, following the owner, begging, pounce, bites, pack revenge, breeding with owner inheritance, the dynamic despawn, NBT, tracker metadata; quirks kept: the dirty-flag resend after taming / a hit, a damaged wolf resetting its sit goal and halving non-player damage. Horse: `initialize` (type / variant / health / speed / jump from the Random, 1 in 5 foal, group-shared data), goals, sounds and their draws, the anger, the timers, the foal growing, feeding, hurt / death / drops, fall damage, NBT, the jump-strength attribute; quirk kept: `HorseBaseEntity.isDead()` replaces the health check, so a dead horse keeps running its AI. Population and natural spawning of wolves (group limit 8) and horses wired in; `oracle_population_pets` checks the populated animals and `World.random` after them (26 wolves on seed 37, 56 horses on 57). Not ported (panic): riding, anything on a tame horse (inventory, saddle, armour, chest), horse breeding, spawn eggs on horses, wolves biting other mobs or joining player fights. The client draws mooshrooms as cows and skips wolves / horses until D149. All six tests identical.

## D148: Status effects - the system, food effects, golden apples, milk (worldeffects)
A porter in a worktree (`world/effects.rs`). The active-effects map (Java HashMap order), `addStatusEffect` (combine, the undead check, the apply / upgrade / remove callbacks with packets 41 / 42), `tickStatusEffects` for players and mobs with the particle draws, `clearStatusEffects` (milk), absorption, resistance (`25 - (amp + 1) * 5`), fire resistance, haste / mining fatigue in the mining speed and the arm swing, water breathing, invisibility (flag bit 5), the data watcher 7 / 8, `ActiveEffects` NBT, effects sent on login and when an observer starts tracking. Food effects: raw chicken, rotten flesh, spider eye, poisonous potato (the `nextFloat < probability` draw), golden apples (normal and enchanted). `oracle_effects`: identical over 600 ticks (hunger, poison, milk clearing two effects, both apples, a zombie hitting an absorbing resistant player). Not ported (panic): wither, instant health / damage, saturation, the attribute modifiers of strength / weakness / health boost / speed / slowness, jump boost.

## D146: (number skipped; no decision recorded)

## D147: Block entities removed with their block (worldblockents)
A Haiku porter. `set_block_in_chunk` now removes a block entity when the old block is a block-entity provider (the original's set: 23 25 36 52 54 61 62 63 68 84 116 117 119 130 137 138 144 146 149 150 151 154 158) instead of an explicit list that missed beacons, enchanting tables, brewing stands, end portals, ender chests, command blocks and skulls (which panicked or left ghost block entities); `onRemoved` per class (brewing stands scatter their stacks without a comparator update, skulls drop their item unless metadata & 8, jukeboxes eject); the skull collision shapes. A loaded block entity under a block without one is dropped, as vanilla (unit test). `oracle_blockents`: 105 block sets and 24 saved chunks (TileEntities in map order) identical. Found: items dropped by a block set between ticks are not sent at that tick by the port (harness / spawn path; the skull drop is therefore not oracle-verified); a comparator once dropped twice after a hopper removal (not reproduced in the final layout - to check).

## D140: The D134 / D135 / D136 mutation gaps closed by stronger scenarios
A Haiku porter re-staged `ScenarioPlaceblocks` (every click within 7 blocks of the feet, checked in Java; nearest cells first; a farmland floor, a flower refused on stone, carpet over air refused, real tall-grass replacements), `ScenarioUseair` (the diamond sword blocked 50 ticks, the gold sword 30; 240 ticks) and `ScenarioMining` (doors in every facing, open, both hinges, four dirt items dropped onto each, an upper half mined, a TNT blast reaching the door row; 1100 ticks), re-capturing those three suites. A real unported path was found and ported: ray tracing through a door (`DoorBlock.rayTrace` = `updateShape` then the box) panicked in an explosion. Mutants (re-run serially): D134 11 -> 19 / 30 (the rest shift a door box by 0.1: items rarely land in that strip), D135 16 -> 22 / 24 (an accept-all table and y 254 unreachable), D136 6 -> 8 / 12 (equivalent or dead branches).

**mutate.py reliability (open, tooling).** The porter saw a verdict flip between runs (a mutant SURVIVED in `mutate.py`, KILLED when applied by hand) and re-ran serially. Suspects: forced incremental release builds in the mutation worktrees (`CARGO_PROFILE_RELEASE_INCREMENTAL`, a stale artefact surviving a one-line change), and `U:/mcwt/reports/mutate-<name>.txt` shared by concurrent sessions. To do: a per-run report directory, and a check that each mutant's build actually recompiled (or non-incremental builds for the touched crate).

## D149: Client renderers - wolves, horses, mooshrooms, held items, armour layers
A client rendering slice by a porter (model-geometry unit tests, screenshots). `animal_models.rs`: `WolfModel` and `HorseModel` box for box with their animations (wolf sitting, tail from health, begging head roll and shake from mc-core's `TameState`; horse rearing / grazing / mouth, foal scale, donkey / mule ears and chests, saddle, armour); `equipment_render.rs`: the biped armour layers (inflation 1.0 / 0.5, the leather dye overlay), the block helmet, held items at the `PlayerRenderer` / `UndeadMobRenderer` transforms (the bow's pull sprite). Textures: wolf / tame / angry with the collar layer, the horse `LayeredTexture` (coat + markings + armour), the mooshroom's mushroom blocks (crossed-plane items added to `renderAsItem`). Differences: the horse's grass / rear / eat progress is stepped in the renderer (mc-core keeps none: a freshly loaded horse starts at 0); armour layers are lit by the entity light (vanilla white: no lightmap unit); no enchantment glint; skull helmets panic; the held item's extrusion assumes 16 x 16. Kept quirk: `HorseModel.prepare` tests the rear counter field, not `getType()`, for the tail wiggle. Sandbox rows `MC_SANDBOX_MOBS=row4|row5|row6`.

## D151: Block sets between ticks go through `world_edit_at` in every test (harness fix)
A Haiku porter settled the D134 / D147 "items dropped by a block set between ticks" note: the cause was the harness, not the port. The oracle tests applied the probe's between-tick `put` / `wfill` / `set` records with a direct `set_block_with_metadata`, outside `Server::world_edit_at` (D125), so the packets that set causes (an item's SpawnObject 23, metadata 40, velocity 28) were not logged at that tick; through `world_edit_at` the item spawn, its `Math.random` velocity and the `World.random` offsets were already identical. `tests/common/mod.rs` has `set_block_at(run, t, ...)` and 18 tests use it now; `oracle_betweendrop` (new: skulls removed between ticks, a bit-8 skull dropping nothing, a torch mined inside a tick) is identical, and fails at tick 10 with the direct set. The D147 / D134 notes about the port are superseded: scenarios may now have setup-time side effects.

## D153: mutate.py verdicts made reliable (tooling)
A Haiku porter rewrote `tools/scripts/mutate.py` (CLI kept). Found: the restore was not byte-identical (`read_text` dropped CRLF, the restore wrote LF) and nothing guaranteed a newer mtime than the last build, so cargo could test a stale binary; verdicts were never checked against a rebuild; one shared report file per mutant list; no worktree locking. Now: every write (mutant and restore) sets mtime = max(now, previous + 1 s) and the restore keeps the original bytes; a verdict counts only if the build printed `Compiling <crate>` for the mutated crate (else one retry, then `STALE-BUILD`); per-run reports `U:/mcwt/reports/<name>-<timestamp>/` (results.txt, a log per mutant); `U:/mcwt/w<N>.lock` with the pid (stale locks taken over, busy numbers skipped); `--recheck` re-runs survivors (`FLAKY` on a change). The D140 flip was not reproduced (no flaky verdict in the test run), so its cause is likely but not proven. Mutant lists go stale as code changes: 13 of the 24 D135 mutants no longer apply at HEAD (SKIP) - re-generate a list with `mutgen.py` before re-running it.

## D152: Equipment attribute modifiers - mobs and players holding weapons / tools (worldarmed)
A porter in a worktree. The equipment sync now swaps the held item's attack-damage modifiers (`ItemStack.getAttributeModifiers`: swords, tools, `AttributeModifiers` NBT) for mobs and players, including tagged stacks (the panic that stopped a night in the Rust client - D133 zombies get random swords / shovels - is gone); a monster's hit uses the attack-damage attribute plus the enchantment extra (sharpness 1.25 / level, smite and bane 2.5 / level by mob type) and knockback; zombies and skeletons swing when attacking with an item (`updateArmSwing`, animation 1); the player's attack adds the enchantment extra, the enchanted-crit animation 7 and the `dmg > 0` crit rule; unbreaking in `stack_take_damage_and_break`; the menu listener compares stack tags (a tagged stack counted as changed and sent a SetSlot the original never sends). Attack damage is not trackable in 1.6.4, so no attribute packet - the golden agrees. `oracle_armed`: identical over 540 ticks (zombies with an iron sword, a stone shovel, a sharpness-II diamond sword, one picking up a sword mid-run; the player with hand / pickaxe / axe / swords / sharpness / smite and a falling crit). Not ported (panic): fire aspect, thorns, op 1 / 2 attack modifiers.

## D126: The enchanting table (worldenchant)
Two porters (the first parked a WIP with the enchantment data; the second finished it). One `EnchantmentHelper` (`crates/mc-core/src/enchant.rs`; D133's copy in `world/monsters.rs` now delegates to it). `MenuKind::Enchant` (`onContentsChanged` with the menu's own Random - pinned by the probe, from `live_seed` in live play -, the bookshelf count capped at 15 inside `getRequiredXpLevel`, the three costs, `onButtonClick`: the level check, `buildEnchantmentList`, a book becoming an enchanted book with `StoredEnchantments`, the levels taken), `OpenScreen` type 4 (custom names), packet 108, the window properties 105. Vanilla details the golden showed: every `onContentsChanged` is observable (`setItem` marks dirty twice, mode 0 / 1 clicks once more), `updateListeners` runs mid-click so slot and 105 packets go out before the confirm, opening sends the three 105 packets twice, `addXp` resets `lastSentXp` (packet 43 follows), the table slot cuts a stack to 1 in place (the rest vanishes). The client gets the enchanting screen (costs, too-dear states, the galactic phrases from `ascii_sga.png`; `--gui enchant`); `--open new:` worlds are now live-seeded too. Not ported (panic): a drag over the table slot with other slots (HashSet identity order), opening it over another menu, `§` codes in the galactic text. `oracle_enchant`: 12501 packets identical over 400 ticks (0 / 8 / 15 / 32 bookshelves, nine item kinds, every click mode, a named table, the table removed under the menu).

## D155 (part 1 of several, in progress): a screenshot oracle on the original client
By the `architect` agent (Opus); the renderer work itself has not started. `tools/screens/SceneShot.java` subclasses `Minecraft` and runs Mojang's original client offline (remapped like the probes, D30): a creative singleplayer world on the integrated server (no network port), chat commands for no daylight cycle / no mobs / no fire tick / time / weather / teleport; every tick it pins the camera (eye position, yaw, pitch; flying, so the FOV has vanilla's x 1.1), the torch flicker 0, the animation ticks, partialTick 0, removes client entities, hides the GUI, and reads the frame with `glReadPixels(GL_BACK)` at exactly 854 x 480 once the dirty-chunk list is empty. `tools/scripts/screens.py oracle [-j N] [SCENE ...]` writes `oracle/golden/screens/<scene>/` (gitignored: Mojang-derived output, never commit): the PNG, the client's loaded chunks, the world, options and log. Scenes are `tools/screens/scenes/*.txt` (seed, camera, time, weather, wait, anim, `opt.<vanilla option>` lines; both clients read the same options.txt). `tools/scripts/screendiff.py A B [--diff OUT] [--tol N]` (pure Python): % of pixels differing by more than `tol` (start exact; record any accepted tolerance per scene), a red / grey diff image. Seven scenes captured (plains, forest, sunset, night, water - seed 13; ice - seed 42; rain); the captures are not yet reviewed. Caveat: the integrated server keeps random-ticking, so the saved world may differ slightly from the frame.
Next (in order): `mc-client --scene` (open the scene's save, load only the listed chunks, the same camera / time / weather / pins, 854 x 480 physical pixels) and the baseline mismatch; then the lightmap (second texture unit, `updateLightMap`), sky / fog / clouds, a real `BlockRenderer` port with AO / flat shading (replacing the approximate mesher), the translucent pass, rain / snow, view bobbing, and the video settings screen. A torch-lit cave scene needs torches placed through the interaction manager (1.6.4 has no `/setblock`).

D155 part 2a (Fable): the part-1 captures were unusable - every capture crashed in `capture()` (`IllegalAccessError` on `WorldChunk.chunkX`: the original jar's members are not public although the decompiled source shows them so), leaving an empty `chunks.txt` and a half-saved world. `SceneShot` now scans `ClientChunkCache.getChunk(cx, cz).isEmpty()` for the chunk set, writes the stitched atlas (`atlas.txt`), pauses the integrated server (`LocalConnection.setPaused(true)`, no screen) so the save is exactly the frame's world, waits 40 ticks after the pause, and pins the smoothed fog brightness, the flying FOV multiplier 1.1F and the animated sprites' frame (`anim % frames`); captures use `particles:2` (rain splashes / smoke use unseeded Randoms); capture scenes one at a time (`-j 2` once closed the rain window). All seven scenes re-captured (441 chunks each). `mc-client --scene <file> --screenshot` loads the scene's save and exactly those chunks (no ticking), pins the camera / FOV, hides the HUD and outline, renders at 854 x 480 physical pixels. Baseline mismatch with the old mesher (no lightmap, sky dome, clouds, fog colour, AO): plains 99.7 %, forest 99.0 %, sunset 100 %, night 100 %, water 99.9 %, ice 99.6 %, rain 100 % - geometry lines up; the shading / sky pipeline is the difference. Next: the lightmap (render-gl brightness texcoords on unit 1, `updateLightMap`), clear colour / fog (`World.getSkyColor` needs `Color.HSBtoRGB`), `renderSky` + clouds, then a faithful `BlockRenderer` with the `Stitcher` atlas checked against `atlas.txt`.

## D150: Villagers - spawning in villages, AI, village tracking, trading (worldvillage, worldvillagemate, worldvillageflee, worldtrade, worldvillagepop)
A porter in a worktree (`village.rs`, `world/villagers.rs`, `world/trade.rs`). `MobKind::Villager` (attributes, sounds, type 120, metadata 12 / 16, NBT Age / Profession / Riches / Offers) added during chunk population as the village pieces place them; every villager goal in constructor order, the village-restricted `TargetFinder`, doors in path finding (`DoorBlock.canWalkThrough`), zombies' real `WanderThroughVillage` goals and zombies targeting villagers; `mobAiTick` (village lookup, level-up after a trade, regeneration); `VillageSet` / `Village` / `VillageDoor` with the full `Village.tick` in `ServerWorld.tick` order, saved as `data/villages.dat` (unit round trip only); trading: `MenuKind::Trade` (the whole `TraderMenu` / `TraderInventory` / `TradeResultSlot` logic), `OpenScreen` type 6 then `MC|TrList`, `MC|TrSel`, the five profession tables with `Collections.shuffle` (a clock-seeded static Random in vanilla: pinned by the probe, `world.shuffle_random` seeded by `seed_unpinned` for live play), `TradeOffers.improve`. Side fix: `tickAmbienceAndLight` drew its Random but never sent `ambient.cave.cave`. Vanilla findings: the decompiled `profession` field is the village-lookup divider; the siege's `findSpawnPos` never returns anything; `LongDoorInteractGoal.start` skips the super's `start`; a villager's pathfinding favour is 0; the open packet has `hasCustomName` true with "". Tests: population (seeds 3, 60, 36), four 880-tick village scenarios (day, dusk, mating with a baby, a zombie pen and fleeing), `oracle_trade` (880 ticks, offers growing 1-2-3-3-4), villager NBT round trip - all identical. Not ported (panic): iron golems, sieges, villagers hurt / killed (reputations, zombie villagers), trading over another menu; the client does not draw villagers yet and has no trade screen.

## D154: Mutation checks with the fixed tool (a Haiku)

Mutation checks with the fixed tool (D154, a Haiku; `--recheck`, no FLAKY or STALE-BUILD in any run): D138 5 / 12 killed, D141 19 / 32, D143 16 / 30, D145 19 / 30; D147 and D148 not run (the run was stopped at the pause; their lists are committed). Survivors are not triaged yet. One to look at first: a D138 mutant moving the piston sound's x by 0.6 survived - sound packets carry x * 8, so either the scenario never sounds that piston or the test does not compare sound coordinates (a harness gap would affect every suite).

D154 follow-up (a Haiku): the piston-sound survivor is not a harness gap - `compare_sent` hashes the whole packet buffer - but wire equivalence: sound x is sent as `(x * 8) as i32`, truncating toward zero, so +0.6 on a non-negative block centre gives the same int (a negative x or +0.625 would show it). The D147 skull-drop survivors were stale (killed by `oracle_betweendrop`, D151). New `worldthrow2` (creative snowball kept, creative pearl doing nothing): D141 19 -> 21 / 32. Counts now: D138 5 / 12, D141 21 / 32, D143 16 / 30, D145 19 / 30, D147 14 / 28 (with the chunk unit tests), D148 13 / 30; most survivors are unreachable branches (potions, haste, donkeys, natural horse spawning) or equivalent. Open: no projectile hits a player in any golden (the throw2 aim is off: the snowball's yaw does not match the sent aim); cheap gaps - rotten flesh to a wolf, a wet wolf shaking, the wolf follow-owner walk, a bucket filled into a solid cell, skull shapes, brewing stand next to a comparator. **Suspicion to check:** D145 bucket fill / empty mutants (tools.rs ~50-88) survived although `worldbuckets` exercises those paths - instrument before trusting D145.

## D157: Iron and snow golems, villagers in combat, zombie villagers, the village siege (11 golem / zombie suites)
A porter in a worktree (`world/golems.rs`, `zombies.rs`, `siege.rs`). Iron golems (attributes, sounds - the string "none" is sent as a sound -, goals in constructor order, the rose look, `pushAway` picking a monster 1 in 20, `tryDamage` `7 + nextInt(15)` with the +0.4 throw, drops, `PlayerCreated`; village spawning in `Village.tick`), snow golems (mob-thrown snowballs, rain / heat damage, the snow trail), `PumpkinBlock.onAdded` building both (the 360 particle draws), villager hurt / death hooks (reputation -1 / -3 for a child, event 13; -2 for a player killer; a player-killed village golem -5), `TrackIronGolemTargetGoal` / `getNearestAttacker` / `getNearestPlayer`, mobs hurting mobs (golem, zombies vs villagers, snowballs), zombie conversion on normal (the killer's `nextBoolean`), curing (weakness + golden apple, the countdown sped by iron bars and beds, `convertToVillager`), zombie-villager NBT, `BreakDoorGoal` (world event 1010, mining-progress packets), `VillageSiege` exactly (its `findSpawnPos` never finds a spot: kept), Strength / Weakness as mob attack modifiers, attribute modifiers saved for knockback resistance / speed / attack damage (saved zombies lacked them). Oracle tooling: `PinRandom` (a Random that pins `nextInt(bound)` after still drawing) with `JavaRandom::pin_next_int` replaying `wpin` / `epin` records, to reach rare rolls (`nextInt(7000)` golem spawns, the siege's `nextInt(10)`). All 11 scenarios and the 9-entity NBT round trip identical. Not ported (panic): leader zombies (random UUIDs), hard-difficulty reinforcements, max-health modifiers on load, mobs hurting endermen / wolves / horses, Strength / Weakness on players; not covered: snow golems melting in a hot biome (tests start seed 3 only), doors actually broken on hard.

## D156: The Nether, part I - portals, the second dimension, travel, zombie pigmen (8 portal / pigmen suites)
A porter in a worktree, from `docs/briefs/D156_nether.md`. Portal blocks (`world/portal.rs`: creation from fire on obsidian, `neighborChanged`, the random tick's `nextInt(2000) < difficulty` pigman spawn, `HazardOp::Portal`, the portal timers). Two dimensions: the Nether is a second `World` swapped into `Server.world`'s slot (with its chunk map and tracker) only while it runs - between ticks `Server.world` is always the overworld, so every existing test is untouched; the statics vanilla shares across worlds move with it (network / entity ids, entity Randoms, `Math.random`, item serial, container Randoms, block bounds, `Item.random`); tick order overworld, Nether, then each player's handler in its dimension; per-dimension time, sound, explosion, block-event and tracker recipients. Travel (`mc-server/src/dimension.rs`): the portal step hoisted to the start of `server_tick_player` (asserted: alive, not eating / sleeping, no menu), the vanilla sequence (stat, Respawn, removal, x / z by 8, `PortalForcer` with its own seeded Random - find / cache / build incl. the narrow and platform fallbacks -, re-add, teleport, world info, menu, slot, effects), death in the Nether respawning in the overworld, login with `Dimension: -1`. Nether findings from the oracle: `NetherChunkGenerator` resets `nextBorderLightCheck` and `WorldChunk.checkBorderLight` (8 columns a tick) is now ported; a spawn-less dimension with no players unloads all chunks; ambient light 0.1; no sky light in chunk packets. Zombie pigmen (old AI, anger `400 + nextInt(400)` spreading within 32, the attack speed boost, golden sword, fire immunity, `Anger` NBT, drops, type 57) and the Nether's spawn list (ghasts 50, pigmen 100, magma cubes 1). Bug fixed on main: entity NBT wrote unserialized attribute modifiers (sprint / flee / pigman / enderman boosts); `AttrMod::serialized()` filters them. `mc_serve` saves and loads `DIM-1`; `tools/scripts/check_nether_export.py`: the original loads and re-saves the port's Nether unchanged (121 chunks). Not ported (panic): non-player entities changing dimension, ghasts / magma cubes / blazes, fortress spawning, the End.

**A lead on the capture non-determinism.** The portal suites were flaky (20-40 %) at the tick after a return to the overworld: the save of unloaded chunks races on the original's "File IO Thread" (one chunk per 10 ms). `ScenarioPortal` calls `ChunkIo.INSTANCE.waitUntilFinished()` before every tick; a residual flake remains. The same race likely explains the autosave non-determinism at ticks 900 / 1800 (D133): to do - call it in every probe's tick loop and re-test long suites.

## D158: The Nether, part II - ghasts, magma cubes, blazes, fortresses, entities through portals (7 suites + netherpop49)
A porter in a worktree (`world/nether_mobs.rs`). Ghasts (flying movement, the waypoint AI, the charge with world events 1007 / 1008, large fireballs exploding and setting fire, deflection by a hit, kills by a deflected fireball, data 16, drops), magma cubes (every size, the split, magma cream, x 4 jump, armour, fire immunity), blazes (hover, the fire cycle, small fireballs, water / rain / snowball damage), fortress natural spawning (`isInsideBounds`, the fortress list) and wither skeletons (type 1, the wither effect, drops, NBT), non-player entities through portals both ways (items and mobs, the 900-tick cooldown; `changeDimension` ends with `setWorld(toWorld)`, so the old object finishes its tick in the destination, flagged removed, and the copy is taken from NBT before that - the golden shows it). Bug fixed: the `WanderAround` goal treated only zombie / skeleton / creeper loot as monsters, so wither skeletons used the animal path favour. `Explosion.random` is unseeded in vanilla: the fireball scenarios use glass so no fire roll happens; the port uses a fixed stream. All identical. Not ported (panic): shooterless fireballs, fireballs in portals, arrows / throwables / orbs / falling blocks / TNT / bats changing dimension, explosions hurting other mobs, the End.

## D161: The capture non-determinism - root cause and fix (Fable)
**Cause.** A chunk save (`AnvilChunkStorage.saveChunk`: the autosave every 900 ticks, unloads, the Nether's unloads after a dimension change) puts the chunk's `ChunkPos` into `HashSet<ChunkPos> queuedChunks` on the server thread, and the original's File IO thread removes it after writing (one chunk per 10 ms). `ChunkPos.hashCode()` is `x ^ z`, so the spawn area's 625 chunks share about 16 hash values; the bins are treeified, and `HashMap.putTreeVal` -> `tieBreakOrder` calls `System.identityHashCode` on the inserted key - but only when the bin is already treeified, which depends on how many entries the IO thread has removed meanwhile. HotSpot's identity hashes are a per-thread xorshift, so one draw more or less on the server thread shifts every later identity hash: the `tickorder` records (which the port replays) differ, then random ticks and `World.random`. Measured: an idle tick draws 240 hashes, tick 900 draws 867 (+625 queued chunks); every diverging run drew 865 / 866 there. A chunk re-saved while still queued is replaced without an `add` (no draw), so a later save's count depends on the IO thread's progress long after the autosave.
**Fix (probe harness only; the game's computation is unchanged).** `oracle/java/server-src/net/minecraft/world/chunk/storage/io/ChunkIo.java`: a clean-room `ChunkIo` (the original's task list, priority-1 thread, 10 / 25 ms sleeps, counters, API) that precedes server.jar on the class path and is remapped to the official name; without its system properties it behaves as the original. `PlayerProbe` drives a gate through string-keyed system properties (no identity hashes, reflection or class loads on the server thread): the IO thread stays parked during a tick and drains completely between ticks (`drainIo()`, only when a task was registered). `-Doracle.nogate` restores the racy behaviour; `-Doracle.diag` records queue sizes and identity-hash samples per tick. Results: new `worldlong1000` / `worldlong1900` (useair, across the autosaves at 900 and 1800) deterministic 8 / 8 and 5 / 5 at `-j 4`, and `oracle_long` identical in the port; a dozen kept goldens re-capture byte-identical (portal, nether, village, trade, golem, siege, ticks, entitynbt suites); older goldens differ only by records newer probes added. `worldsurvival2` (1790 ticks) depends on the old race after tick 1425 and must be re-captured with the fixed probe. **The 880-tick cap (D150) and the `-j 1` advice no longer apply.**
**Harness rule found on the way.** The server thread's identity-hash stream is part of every golden: loading a class from a jar on it costs 2 identity hashes (5 for a jar's first class), the first reflective access to a class 1, `Field.set` 1, a lambda 114; thread start / join, monitors and directory class loads cost 0. Nothing may load a jar class, reflect or create a lambda on the server thread inside `PlayerProbe.run` after the warm-up unless the goldens are re-captured.

## D159: Client renderers for villagers, golems, Nether mobs, fireballs; the trade screen
A client rendering slice by a porter (model unit tests, screenshots). `crates/client/src/mob_models.rs`: `VillagerModel`, `ZombieVillagerModel` (and its armour variant), `IronGolemModel` (the attack / rose / walking arms), `SnowGolemModel`, `GhastModel` (the nine tentacle lengths from `Random(1660)`), `MagmaCubeModel`, `BlazeModel` (the three rod rings); renderers for villagers (six profession textures, the baby scale), zombie villagers (the conversion shake), pigmen (the zombie renderer with its texture and the golden sword), golems (the walking roll, the rose from `holdRoseTick`, the snow golem's pumpkin), ghasts (the shooting face from data 16), full-bright blazes and magma cubes, fireball billboards (scale 2.0 / 0.5). The trade screen (`container_screens/trade.rs`: villager.png, the payment and result slots, the page buttons calling `Menu::trade_select`, the out-of-stock cross, the offer items with tooltips), opened by right-clicking a villager (`updateTargetedEntity`'s reach and grown box). Differences: the ghast's squish stays 4.5 (the real client never ticks its AI either), slime / magma stretch not kept by mc-core, fireballs not interpolated, the sandbox player is not the villager's customer (it keeps walking). Sandbox rows `MC_SANDBOX_MOBS=row7|row8|row9|row10`, `--gui trade`.

## D162: Potions, brewing stands, glass bottles, cauldrons (worldpotions, worldsplash, worldbrewing, worldcauldron)
A porter in a worktree. `crates/mc-core/src/potion.rs`: the 1.6.4 `PotionHelper` bit system (`parseRecipe`, `getStatusEffects`, `applyIngredient`, the ingredient table, colour mixing, the splash bit); drinking (32 ticks, a glass bottle back), splash potions (`ThrownKind::Potion`: gravity 0.05, power 0.5, the -20 pitch offset, spawn packet 73 with the potion value; the impact's 4 x 2 x 4 box scaled by distance, instant effects through `affectHealth` with undead inverted, world event 2002, `PlayerDamage::IndirectMagic`); speed / slowness / strength / weakness modifiers on players with Java's `HashSet`-of-UUIDs modifier order in packet 44 and NBT, the player's attack damage over operations 0 / 1 / 2. `world/brewing.rs`: the stand's tick, `canBrew` / `brew` (vanilla compares cached effect lists by reference: a redstone ingredient on an instant potion changes nothing - reproduced by comparing metadata), the metadata bits, `MenuKind::Brewing` (a stack of glass bottles shift-clicked goes whole into one slot: the move ignores the slot limit), `OpenScreen` type 5, property 0. Cauldrons (`use`: bucket to level 3, bottles take a level - the menu packet goes out before the bottle stack shrinks, shown as the old count -, leather washing; rain fill 1 in 20; placement, collision, drops) and glass bottles (the liquid ray trace). Side fixes: the autosave's `touch_saved_tags` now covers players' inventories; `useOn` of potions / bottles returns false. Client: the brewing stand screen, splash potion sprites. All four tests identical (incl. a 1900-tick brewing run - D161 removed the cap). Not ported (panic): custom potion effects, saturation / health boost / jump boost, creative splash, dispensing potions, a stand as a hopper target, named stands, witches throwing.

## D160: Vehicles - minecarts, boats, riding pigs and horses (worldcarts, worldcarts2, worldcarts3, worldboats, worldpigride, worldhorseride)
A porter in a worktree (`world/vehicles.rs`, `boats.rs`, `pig_ride.rs`, `horse_ride.rs`). Rideable and chest minecarts on every rail (slopes, curves, powered / detector / activator rails), cart collisions and pushing, damage / breaking / drops, chest cart contents, arrows hitting carts; boats (`BoatItem` placement, water physics, steering, the speed boost, breaking, pushing); riding (start / stop, attach packet 39, the input packet 27, the move handler's vehicle branch, the dismount teleports, the tracker's spawn / attach packets); pigs (saddle, carrot on a stick, `PlayerControlGoal`); horses (the bond goal and bucking, taming, saddling, ridden movement with the jump strength, the rearing offset, the rider's fall damage, saddle NBT and drop). Vanilla quirks kept: pig steering reads the stale `LivingEntity.speed` (a freshly saddled pig does not move until lured); `MathHelper.sqrt(double)` returns a float (the cart push); `World.rayTrace` mutates its `from` vector (`ray_trace_mutating` for the boat item); a refused boat still consumes a network id and a Random seed; horses never climb (`isClimbing` false); ridden entities are not saved with their chunk; every dismount candidate sends a teleport. All six identical. Not ported (panic): furnace / TNT / hopper / spawner carts, the tame horse's inventory / armour / chest / breeding, reading `Riding` NBT, leaving the server while riding; a chunk-order mismatch seen once on a long ride (~tick 440) not investigated.

## D164: Paintings, item frames, anvils, ender chests, beacons, flower pots (worldhanging, worldhanging2, worldenderchest, worldanvil, worldbeacon, worldflowerpot)
A porter in a worktree (`world/hanging.rs`, `anvil.rs`, `world/anvil.rs`, `world/beacon.rs`). Hanging entities: placement (`DecorationItem.useOn`, the motive picked with the entity's Random over the fitting ones, `canSurvive` with the 101st-tick re-check), breaking (hits, arrows, explosions, pistons, throwables, the wall removed), item frames (put / turn 4 states / drop chance 1.0), tracker packets 25 / type 71, NBT in both old and new forms - no longer kept as foreign NBT (D144). Ender chests (the player's 27 `EnderItems`, carried over on respawn; the lid, viewers, sounds). Anvils (`anvil.rs`: the cost formula, repair, combining enchantments, rename via `MC|ItemName`, the 40-level limit, `RepairCost`; wear events 1020 / 1021 / 1022; falling anvils hurting entities, `PlayerDamage::Anvil` / `FallingBlock`). Beacons (the 80-tick pyramid scan, effects within `levels * 10 + 10`, `MC|Beacon`, OpenScreen 7 - the D147 "beacon tick" panic is gone). Flower pot item placement. Fixes on the way: item stack tags read from NBT are named "tag"; menu `same()` uses the packet tag's name; item entities with equal NBT merge; an empty synced item entry writes `writeItem(null)`. Vanilla findings: a painting's thin axis has min > max (boxes never intersect: paintings can overlap); `MC|Beacon` resets the primary first, so an unallowed choice leaves 0 and still takes the payment; regeneration is secondary-only. All six identical. Not ported (panic): maps in frames, falling blocks on helmeted entities, renaming to a default item name or non-ASCII, leash knots. To check: `check_unported_entities.py` now shows the Item count drifting (64 -> 63 after mc_serve, 61 after the original's re-save; the original drops two too - likely item merging while ticking).

## D163: The End - eyes of ender, end portals, the third dimension, crystals, the ender dragon, the exit (worldendeye, worldendcrystal, worldendenter, worldenddragon, worldendspawn)
A porter in a worktree (`world/the_end.rs`, `world/dragon.rs`). Eyes of ender (the stronghold lookup, the eye's flight and its survival roll), end portal frames (bit 4, the completeness check, the nine portal blocks), the server's dimension list (the End as a third world in D156's swap design), entering through the portal in the middle of a move, the obsidian platform, population (the dragon and crystals), ender crystals (punched / hit by a snowball, power-6 chain explosions, healing the dragon), the dragon (flight, parts with the head multiplier, the 200-tick death, orbs, global event 1018, the exit portal and egg), items and orbs falling into the exit portal, the exit for a player (the credits game event, the respawn keeping everything), the End saved under `DIM1/` by `mc_serve`, End natural spawning and Enderman NBT. `tools/scripts/check_end_export.py`: the original loads and re-saves the port's End unchanged (121 chunks). All five scenarios identical. Kept quirks: leaving the End runs once per portal touch with no guard, from both the tick move and the packet move; the old player object relocated by the new player's teleport still attracts xp orbs. Not ported (panic): xp orbs entering the End, non-player entities through an overworld end portal, arrows / fireballs hitting dragon parts (part ids not audited), real crystal / dragon renderers in the client.

D155 part 2b (Fable): the lightmap (`render-gl`'s Tesselator in vanilla's 32-byte interleaved layout with the brightness on texture unit 1; `LightMapTexture` with the 1/256 + 8 texture matrix; `GameRenderer.updateLightMap` exactly in `crates/client/src/sky.rs`, with `Biome.getSkyColor` through a port of `Color.HSBtoRGB` verified against JDK 8 - the old constant 0x7AA7FF for plains was wrong, it is 0x79A7FF), `setupClearColor` / `setupFog` (radial NV fog when available), `renderSky` (sky lists, sunrise fan, sun, moon phase, stars from `Random(10842)`, the void box) and fast / fancy clouds (`sky_render.rs`), `render_world` in `GameRenderer.renderWorld`'s order. Oracle fix: every scene's saved world lacked 86-288 of its 441 chunks - the pause's save only queued them and `System.exit` killed the File IO thread; `SceneShot` now waits for `ChunkIo`, and `chunks.txt` carries the camera. Mismatch (exact) before -> after: **night 100 % -> 0.000 % (pixel-identical)**, sunset 100 -> 34.3 %, plains 99.7 -> 37.4 %, forest 99.0 -> 41.2 %, rain 100 -> 52.3 %, water 99.9 -> 75.8 %, ice 99.6 -> 99.8 % (its camera sits inside leaves: move it); everything left is terrain from the old approximate mesher. Step 4 is written but not wired in (WIP commit): `tools/blockrender/BlockRenderDump.java` -> `block_render_table.rs` (163 blocks' sprites per face / meta, render types, bounds), `atlas.rs` (a `Stitcher` port: all 279 sprite positions identical to the captured `atlas.txt`), `block_renderer.rs` (standard blocks with and without AO, crosses, crops, stems, torches, lily pads, liquids, cactus, fences, stairs, pillars, vines, ladders, rails). Next: wire `block_renderer` into `render_world.rs` (per-chunk display lists as `RenderChunk.compile`, the render offset and 1.000001 scale, `DistanceChunkSorter`, the 17 x 16 x 17 chunk window), switch to the stitched atlas, re-measure; then rain / snow and the video settings screen.

## D165 (part 1): Every dispenser behaviour, spawn eggs, xp bottles, firework rockets, fire charges (worlddispense, worlduseitems)
A porter in a worktree (`world/dispense.rs`, `world/spawn_eggs.rs`). All 1.6.4 dispenser behaviours: arrows, eggs, snowballs, xp bottles, splash potions (a drinkable one drops), spawn eggs, fireworks, fire charges, boats, buckets, minecarts, flint and steel, bone meal, TNT, armour onto an entity in front, the default drop; world events 1000 / 1001 / 1002 / 1009 / 2000 / 2005 (never sent before). The player's own spawn eggs (most mobs), xp bottles (`ThrownKind::XpBottle`, type 75), firework rockets (the entity: flight, status event 17, type 76, NBT), fire charges, fences' `use` (false: leashes not ported). Kept quirks: boats / buckets / minecarts falling back to the default drop play both events twice; the fire charge's y offset uses the direction's x; the flint / dye behaviours' sticky flags (now in `SharedStatics`); two water buckets become one empty bucket; a firework's spawn packet shows the stack before the decrement. Bug fixed: container scatter and firework positions are `int + float` in Java (float arithmetic), the port added in double (up to ~5e-6 off). Both tests identical. Not done: the tame horse inventory / breeding, maps; panics for furnace / TNT / hopper carts, named stacks, cave spider / silverfish / bat / witch / ocelot eggs, spawn eggs on a mob.

D155 step 4 (a Sonnet porter, wiring Fable's code): `render_world.rs` rewritten around `block_renderer` - `compile_chunk` as `RenderChunk.compile` (y, z, x; the second layer only when needed; `offset(-origin)`; `TessBuffer`s), per-layer display lists with the render offset and the 1.000001 scale, the 17 x 16 x 17 window with `sortChunks` placement and a stable merge sort for `DistanceChunkSorter` (Rust's `sort_by` may panic on an inconsistent comparator), `ChunkRenderer` grouping, the stitched `Atlas` everywhere (the old slot atlas removed), live re-meshing kept. A transcription gap fixed: `LiquidBlock.getLightColor` takes the larger light of the cell and the one above (water was too dark). Mismatch (exact) part 2b -> now: night 0.000 -> 0.000 %, plains 37.4 -> **0.017 %**, sunset 34.3 -> 0.115 %, forest 41.2 -> 0.832 %, explore 61.2 -> 1.93 %, water 75.8 -> 5.01 %, ice 99.8 -> 5.96 % (camera in leaves), rain 52.3 -> 24.2 % (the rain / snow streaks are not ported yet). Left: water / shoreline edge lines (1-3 levels brighter: a UV or blend question for `tesselate_liquid`), leaf-canopy speckles (depth ties or the face set of `tesselate_leaves`), render types 3 / 12 / 16 / 17 / 22 (fire, redstone wire, pistons, chests) drawn as boxes, frustum culling, live texture animation, runtime option changes not re-meshing.

D155 step 5 (a Sonnet porter): `weather.rs` ports `GameRenderer.renderSnowAndRain` (the radius-10 column loop, the per-column seeded Random, rain / snow by biome temperature, `getPrecipitationHeight`, the lightmap brightness, alpha from the rain gradient); the Video Settings screen (already complete) is now wired: fancy graphics / smooth lighting / advanced OpenGL re-mesh the world (`Game::reload_renderers`; the queue drains behind the options screen), view bobbing (`applyViewBobbing`, the client tracks `lastWalkDistance`), the max framerate (`Display.sync`: 200 / 120 / 35, the title screen 35). A vanilla detail fixed: fast graphics use the `leaves_*_opaque` sprites (`LeavesBlock.getSprite` with `spriteIndex` 1). The ice scene's camera moved over the frozen river and re-captured; new scenes `plains_fast` (fancy off) and `forest_noao` (smooth lighting off). Mismatch: rain 24.2 -> **0.012 %**, plains_fast **0.004 %**, forest_noao **0.000 % (pixel-identical)**, ice 2.02 % (new capture), night 0.000, plains 0.017, sunset 0.115, forest 0.832, explore 1.93, water 5.01. Left: leaf speckles only with smooth lighting (forest_noao is identical, so the cause is in `tesselate_with_ambient_occlusion` for leaves: 1-2 levels darker on sparse faces - dump per-vertex brightness of one leaf face on both sides), water edges, render types 3 / 12 / 16 / 17 / 22 drawn as boxes, the hurt / portal camera, anaglyph.

D155 step 6 (a Sonnet porter): **every scene renders pixel-identical to the original client** - water, explore, forest, plains, ice, night, rain, plains_fast, forest_noao, a new water_noao and 15 new block scenes (blocks1a-o) at 0.000 % (blocks1l: one chest-edge pixel), sunset 0.028 % (116 pixels off by 1 in the sky fan). The water-edge lines and the leaf speckles had one cause: in `tesselateWithMin/MaxAmbientOcclusion` vanilla shifts the coordinate (`y--`, `z++`, ...) before the `IS_TRANSLUCENT` corner checks, so they sample one cell further out; the port used the unshifted cell (fixed on all six faces). Ported: every special render type (doors, beds, end portal frames, brewing stands, cauldrons, flower pots, anvils, panes, levers, tripwire hooks, diodes, pistons, dragon eggs, beacons, hoppers by hand; fire, redstone wire, tripwire, walls, fence gates, cocoa, piston heads generated by `tools/blockrender/java2rs.py` / `gen_special.py`, a typed Java-to-Rust translator deriving every cast from Java's numeric promotion), the block bounds kept apart from the renderer's (`shouldRenderFace` reads the block's own bounds), block-entity renderers (chests incl. double / trapped / ender with the lid and the Christmas rule, signs with text, skulls, the enchanting table's resting book), byte-quantised model normals (`(byte)(x * 127)`: removed +-1 lighting on every entity model). Scene tooling: `tools/screens/build_world.py` builds synthetic flat worlds (no Mojang data) - **their lighting must be the server's settled fixed point** (`computeLightValue`), else the original's capture varies run to run (1.5-72 %). Not ported: the spawner's spinning mob, the beacon beam, end portal rendering, moving pistons, the book animation; panics: a chest with metadata 0, a named player skull, a repeater beside a comparator. Block-entity render order in vanilla is a HashSet (identity order) and skulls leak GL state into later signs: not reproducible, scenes keep them apart.

## D166: Mutation checks D156-D164, the item-count drift, a bottle bug
A Haiku porter. (a) The `check_unported_entities.py` Item drift was not a port divergence: item entities merge while the world ticks (`ItemEntity.mergeWith`), so stack counts change between phases while the total per item id is conserved; the check now compares every other kind exactly and the stack size per item id. (b) A real bug found by a new scenario (`worldbottles`): a stack of glass bottles used on water - the port took the held stack out of its slot before adding the water bottle, which then landed in the held slot and was overwritten; vanilla decrements in place (fixed in `brewing.rs`). (c) New `worldgolemhalf` / `worldgolemsand` (iron golem builds). Mutants (30 per slice, final after reruns with the tests that share the code): D156 19 / 30 killed, D157 20 / 30, D158 12 / 30, D160 12 / 30, D162 21 / 30, D164 anvil 14 / 30, D164 hanging 24 / 30; of 84 survivors 15 unreachable, 13 equivalent, 56 real gaps - mostly cart physics on curves / slopes / powered rails at speed, ghasts with targets and snowballing snow golems, anvil menu details (rename removal, the 40 limit, incompatible enchantments), portals blocked on one side; the zombie door-breaking mutants need a Hard-difficulty probe.

## D168: Hard-difficulty zombie doors (a Haiku)

D168 (a Haiku): `worldzombiedoor` - Hard difficulty at dusk, three zombies outside a room with a wooden and an iron door; `oracle_zombiedoor` identical over 400 ticks (no not-ported path on Hard). The D157 mutants against it: 8 more killed (door finding, door metadata, the knock roll, break stages); the door-removal mutants (#17, #18, #26, #29) still survive - the zombies knock from tick 40 to 200 but the break does not complete within 400 ticks: a longer run (or a probe line for the door cell) is needed.

## D171: Public-release audit (the repository stays private)
A Haiku audited the whole history (398 commits): no Mojang file was ever committed (no jar / class / asset / lang / world / golden / screenshot; largest blob ~308 KB), no personal data (only the GitHub noreply author), no secrets; a fresh clone builds with no Mojang files. **Blocker for a public release:** the Rust port is a transcription of the decompiled 1.6.4 source (decompiler variable names, vanilla method names, a machine-translated `BlockRenderer.java`), likely a derivative work - in every commit. Also: no licence; `item_names.rs` holds 393 names copied from `en_US.lang` (no generator); two verbatim Mojang strings in `title.rs`; a decompiled excerpt in `docs/briefs/D134_mining_hooks.md`. Decision is the owner's (options: keep private and showcase with screenshots / videos; publish only the original tooling - harness, oracle, mutation tools, launcher - as a separate repo; a clean-room rewrite; legal advice). Merged from the audit: a public-style README, `.gitignore` entries for run output and `settings.local.json`, `gen_packets.py` deriving its root from its own path.

## D167: The tame horse inventory, horse breeding, maps (worldhorseinv, worldhorsebreed, worldmaps)
A porter in a worktree (`world/horse_inv.rs`, `world/maps.rs`). Horses: `HorseState.inventory` (2 slots, 17 with a chest), saddle / armour updates with their sounds, armour into the armour value and data 22, donkey / mule chests, `dropInventoryAndChest`, NBT `Items` / `ArmorItem` / `SaddleItem`, `OpenScreen` type 11 and `MenuKind::Horse` (slot rules, quick move, `isValid`), opening from a saddle / armour in hand / a sneak-click / key packet 7; breeding (golden carrot / apple, `canBreedWith`, `makeChild` with double attribute bases, mules). Maps: `EmptyMapItem.startUsing`, `idcounts`, `FilledMapItem.update` (height shading, water depth, dithering), `tickHolder` (a removed holder makes the loop skip the next one - kept), packet 131, maps in item frames (the frame decoration), `data/map_N.dat` / `idcounts.dat` in `mc_serve`. Vanilla findings: a tame horse fed an item it cannot use puts the player on its back; a foal keeps the constructor's health 53. All three identical (the map files byte for byte). Not ported (panic): spawn eggs on horses, zombie / skeleton horse menus, creative empty maps, maps outside the overworld, map recipes; the client has no horse screen yet (a panic arm).

## D169: The client sandbox plays vehicles, portals and dimensions; renderers for carts, boats, crystals, the dragon, frames, spawners, beacon beams, end portals
A client integration slice by a porter (unit tests, scripted sandbox runs; the oracle scenes stay identical). Renderers: `MinecartModel` (rail snap and slope tilt, the id jitter, damage swing, the chest block), `BoatModel`, the ender crystal with the beam to the dragon, `DragonModel` from the 64-entry flight history (wings, neck / tail, jaw; the exploding-texture pass, the hurt flash, glowing eyes, death rays), eye / firework sprites, item frames, the spawner's spinning mob, the beacon beam (the per-frame `getBeamAngle` quirk), the end portal's 16 `glTexGen` layers, the End sky; carts / boats interpolated. Sandbox: right-click mounts via mc-core's `player_interact_entity`, the movement keys drive the vehicle (as packet 27), sneak dismounts; boat / eye / throwable / frame / painting / spawn-egg item uses; left click attacks the entity under the crosshair incl. dragon parts; the body mirrored into the world's entity map for riding and in other dimensions (its box never rebuilt from `y`: rounding drift sank it); the Nether and End as further `World`s swapped in (shared statics carried, time from the overworld, renderer reset), portal travel (the timer, x / z by 8, `PortalForcer`, the End platform), the End exit ("end poem skipped", the respawn keeping inventory), per-dimension sky / fog, `compile_chunk(..., has_sky)`; a 256 MiB main-thread stack (`crates/client/build.rs`: generating the Nether on the main thread overflowed the default). Modes `MC_SANDBOX_VEHICLES=show|cart|boat|pig|horse|dragon|blocks|portal|end`. Not done: maps in frames, TNT / furnace / hopper carts (mc-core panics), shadows, name tags, the horse jump bar and inventory screen, saving the other dimensions in the client, no pixel oracle for these renderers yet.

## D170: The screenshot oracle covers entities; every scene pixel-identical (46 scenes)
A Sonnet porter (Fable was not used). Scenes list entities (`e<N>=<kind> x y z key=value ...`): the original builds them client-side (`tools/screens/SceneEntities.java`, `SceneKinds.java`) and re-pins every renderer-read field after each client tick; the port builds the same frozen entities (`crates/client/src/scene_entities.rs`); new keys `partial=`, `nametags=1`, worlds `ents` / `ents_torch`; `entities.txt` dumps the original's light and position per entity; `tools/scripts/screencrop.py` zooms a region. Every kind of mob, players (armour, held items, stuck arrows, sneaking, riding), items, orbs, arrows, TNT, paintings, thrown items, fireballs, fire, invisibility, name tags (Dinnerbone / Grumm flipped), a partial tick 0.35. Fixes: shadows (`renderShadow`), the real `getLightColor` with the neighbour rule and `yOffset`, the xp orb light override, everything the original draws through its Tesselator now through the port's (byte normals), clamped sprites with the atlas's 0.01-texel inset, the overlay passes' lightmap state, the eye layers' light coordinate, fire, creeper fuse / squid interpolation from the previous tick, horse progress limits and stirrups, Java2D `SrcOver` layered textures, the ender pearl sprite name, `ChestModel` for the chest item, and the sunset: the sunrise fog mixes with the look vector exactly as `getLookVector`. **All 46 scenes 0.000 %** (sunset included). Not covered: leashes, enchantment glint (time-based), the angry enderman's unseeded jitter, capes / custom skins, skull helmets, dyed leather, item frames in a scene, non-living entities' interpolation.

## D173: Client screens - horse, anvil, beacon, filled maps (a Sonnet)

D173 (a Sonnet porter, client): `HorseScreen` (the HorseMenu layout, the armour slot inactive on donkeys, opened by a sneaking click or a saddle / armour in hand, the model preview turned by the mouse), the horse jump bar replacing the xp bar and mount hearts replacing the food row, `AnvilScreen` (rename through mc-core's path, the green / red cost, "Too Expensive!"), `BeaconScreen` (per-level effect buttons, payment icons, Done / Cancel), filled maps (`MapRenderer`: the `MapColor` palette and shades, decorations; held in first person with both arms, and in item frames; empty maps create `map_N`); custom names in tooltips; the horse preview switches the lightmap unit off (the GUI pass left unit 1 on: models were tinted red). Unit tests and screenshots only (no pixel oracle). Not done: first-person held items other than maps (`renderHand`), the item / block use bump, the hurt camera; enchanting table / brewing stand / ender chest not yet in the sandbox's right-click list.

## D172: The remaining mobs - leader zombies and reinforcements, spider jockeys, silverfish, cave spiders, mob spawners, witches, ocelots (9 suites + NBT)
A porter in a worktree (`world/reinforce.rs`, `silverfish.rs`, `mob_spawner.rs`, `witch.rs`, `ocelot.rs`). Leader zombies (the reinforcement chance and max-health bonus, packet 44 and NBT; `UUID.randomUUID` is not pinnable in the JVM, so the probe swaps each leader's modifier for an equal one with a counter-based UUID and records it), reinforcements on hard (player / mob / arrow / anvil hits), spider jockeys (`rideTick` for riding mobs), arrows hitting monsters, silverfish (old AI, the call for help breaking infested blocks, hiding in stone; `InfestedBlock.onBroken`), cave spiders (poison by difficulty), `MobSpawner.tick` (delay, weighted `SpawnPotentials`, `SpawnData`, NBT - the D147 "spawner with a player in range" panic is gone), witches (goals, the three drinks with the speed penalty and status 15, `doRangedAttack` potions, the 0.15x magic factor), ocelots (goals, fish taming, cat skins, sitting on chests / beds / furnaces, kittens, creepers fleeing ocelots, the jungle spawn). Fixes on the way: `findPath`'s chunk cache loads its region; animals of every kind are removed without spawn-animals; sprint-particle draws for sprinting mobs; villagers flee zombie pigmen too. All identical. Not ported: spawner entries with `Riding`, a cave spider poisoning a mob, ocelots / witches hurting other kinds; unverified: the witch hut spawns, natural silverfish. Found: a squid in flowing river water differs from the original (a velocity zero's sign and the flow velocity) - its own slice. The client does not draw the four new kinds yet.

## D174: Witch, ocelot, silverfish and cave spider renderers (a Sonnet)

D174 (a Sonnet porter, client): `WitchModel` / renderer (the nose wobble, the item at the nose), `OcelotModel` / renderer (sneak / sprint / sit stances, kittens, the cat skins, the tamed 0.8 scale), `SilverfishModel`, cave spiders (the spider model at 0.7 with its eyes layer), `ModelPart.translate*` (the witch's nose uses it). Two fixes the pixel check found: `LivingEntity.getItemSprite` ignores the layer (a mob draws a layered item's main sprite on both layers - `mob_item_in_hand`), and a potion with effects glints in hand (the glint scrolls with the wall clock: not pixel-checkable). New scene `ents_d172` (17 entities): **0.000 %**; all 47 scenes 0.000 %.

## D175: A redstone contraption, original vs port (a Sonnet)

D175 (a Sonnet porter): a redstone contraption, original vs port - the minecraft.wiki "simplest 1x2 piston door" (two stacked pistons, a lever) plus a 4x3 dust ring with two repeaters, a lamp and a sticky piston, operated with levers including 1 / 2 / 3-tick re-toggles over 300 ticks (`worldcontraption`); every one of 270 cells compared per tick, plus both players' packets, entity states, the World random and scheduled-tick counts: **identical, every piston / lamp / repeater / dust change on the same tick.** No published block-exact schematic was found, so the ring is the porter's own design (its pulse dies after ~10 ticks: not a sustained clock). Next: a real flush 2x2 door / T flip-flop from a schematic, a self-sustaining torch clock, a 12-block push.

## D181: Live chunk meshing differs from vanilla (review only; resolved below)

D181 (review only - the porter's shell calls were blocked after the build): live chunk meshing in the client (`game.rs` `remesh`, `MESH_BUDGET_MS = 12`) differs from vanilla: (1) dirty sections come out of a randomly seeded `HashSet` (`iter().take(8)`), not nearest-first as `updateRenderers` / `RenderSorter` - the likely cause of half-meshed screenshots; (2) a block edit dirties only face-adjacent sections, vanilla `markBlocksForUpdate` the full 3 x 3 x 3 (AO reads diagonals: stale corner shading); (3) light changes dirty nothing (`World.dirty` only on block / metadata sets) - neighbours keep old brightness ("dark until re-mesh"); vanilla marks render chunks on every light update (needs mc-core to track light changes); (4) a new chunk queues only its four side neighbours, not the diagonals. To do after D176 merges: sort the queue by squared distance each tick, the 3 x 3 x 3 dirty region, light-change dirtying in mc-core, diagonal neighbours on load, a scripted fly mode for screenshots.

D181 resolved (Sonnet porter): client live meshing follows `WorldRenderer`. `crates/client/src/mesh_queue.rs` holds dirtyChunks; markDirty marks the 3 x 3 x 3 box (block and light changes), with Y wrapping `% 16` as vanilla; a new chunk marks region +-1 (all 8 neighbour columns, as the map-chunk handler). mc-core `World.light_dirty` (only under `track_dirty`) logs `setLight`, height-map columns and created sections; the client drains it. compileChunks takes all sections within 16 blocks plus the best far one per call (`DirtyChunkSorter`: visible, nearer, lower id); `Frustum` / `FrustumCuller` ported (f32), cullChunks per frame with the 16-frame stagger. Accepted deviations: absolute section keys instead of the slot torus; compile per tick in a 12 ms budget; `World.dirty` ignores flag 2. Verified: 13 unit tests, screens 80 scenes 0.000 %, `MC_SANDBOX_PLAY=torch` + `tools/scripts/check_remesh.py` (fails with the light drain disabled), testpar 414 passed.

## D177: Sound and music in the Rust client
A Sonnet porter. `crates/client/src/sound.rs` ports `SoundEngine` / `Sounds` (file names to sound names with numbered variants picked at random, range 16 or 16 x volume, volume capped and scaled by the slider, pitch 0.5-2.0, 28 voices, GUI sounds at x 0.25 unpositioned, delayed sounds, music after `nextInt(12000)` then 12000 + `nextInt(12000)` ticks, only in a world and never over a record, jukebox records at range 64 stopping the music, the listener from the interpolated camera); `sound_mixer.rs` is a software mixer on `cpal` with `lewton` Ogg decoding (linear distance gain and stereo pan: an approximation of OpenAL, not bit-exact). Sounds come from the user's own assets (`assets/virtual/legacy/{sound,records,music}`; `MC_ASSETS`, beside `--jar`, the game dir or `%APPDATA%/.minecraft`) - no audio is committed. Hooked: the sandbox world's sound / world / global events (`World.log_sounds` + `heard`, drained by the client), the body's own step / hurt / fall sounds, mining hits and breaks, button clicks. 1.6.4 has no title-screen music (`tickMusic` runs only in a world). Not ported: looping entity sounds (minecarts), the "now playing" overlay. `MC_SOUND=off|null`, `MC_SOUND_LOG=1`. Unverified by ear.

## D176: Client playability - block use, first-person hand, screen effects, sleeping
A Sonnet porter. Right click runs vanilla's order (mc-core `block_use`, then the item's `useOn`, then `startUsing`; repeat every 4 ticks held), for all ported `Block.use` classes; item use (eat, drink, throw, bow, buckets, flint, hoe, spawn eggs, fireworks, armour); beds and sleeping (pillow camera, fade, `SleepScreen`; night skip after 100 ticks is a client-side emulation of `canSkipNight` because the body is not a world player - an accepted deviation of the sandbox, not of mc-core); HUD bars (air, armour, effects, boss). Verified by pixel oracle: SceneShot keys `hand`, `swing`, `use`, `hurt`, `fire` and worlds `water_pool`, `bed`; 25 new scenes (`hand_*`, `view_hurt*`, `view_fire`, `view_wall`, `view_water*`) at 0.000 % (hand_pickaxe and hand_bow_pull2: one edge pixel each). Unverified: the sleeping player's own body (`view_sleep` capture failed on the original). Seen mc-core limits: ray trace through tripwire panics; a snowball hitting a boat hits an `unreachable` (no collision) - to fix in mc-core.

## D180: Squid in a river (resolved)
`worldsquidflow` (built pool) and `worldsquidriver` (seed 3 natural river) are identical. The river divergence (tick 20, `velocity_y` -0.0 vs +0.0) was not liquid flow (`getFlow` there is correctly (0,0,0)): overlapping squids push each other through `Entity.push`, which calls `addVelocity(-dx, 0.0, -dz)` - the `velocityY += 0.0` turns -0.0 into +0.0, and the port skipped the y term. Fixed in `push_away_colliding` (mobs.rs) and the boat-to-boat push (boats.rs). Mutants `tests/mutants/D180_flow.py`: 3 killed, 3 survived - two boats.rs (no scenario has two boats pushing; to add), and deleting the pusher's `+= 0.0` (its y is overwritten by the mob tick before the compare: equivalent). Lesson: a velocity differing only in the sign of zero means a skipped `+= 0.0`. Open: `hasLiquidCollision` (flying player) is not checked in `apply_liquid_drag`.

## D182: F1 hides the GUI, F2 saves a screenshot
`crates/client/src/hotkeys.rs`. F1 toggles `Game.hide_gui` (per game, not `options.hideGui` persistence); F2 reads the framebuffer before the swap (HUD included, as vanilla) into `screenshots/YYYY-MM-DD_HH.MM.SS[_N].png`. Deviation: no `screenshotKeyDown` edge detection, so key repeat in text screens can take several. The message goes to the sandbox message line (no chat yet).

## D185: mc-core panics - tripwire ray trace, snowball hitting a boat
A Haiku porter. `block_ray_hit` had no arm for 132: added `TripwireBlock.updateShape` bounds (ground 0..0.09375, suspended 0..0.5, attached 0.0625..0.15625). `thrown_damage_entity` had no Boat arm (`unreachable!`): it now calls `boat_take_damage(b, 0.0, attacker)`. Repro tests `crates/mc-core/tests/tripwire_trace.rs`, `boat_snowball.rs`. Oracle scenarios `ScenarioTripwire` / `ScenarioSnowboat` (suites `worldtripwire`, `worldsnowboat`) are committed but NOT captured yet (see the tools incident in PROGRESS 38j); their tests wait in the coordinator's scratchpad until the goldens exist.

D167 / D172 mutation follow-up (Haiku): D167 survivors classified - equivalent (A): horse_inv.rs:24 (slot 1 accepts only armour), :45 (`can_have_chest` has no callers), :77 (`updateSaddle` idempotent), :104 (64 -> 64 no-op), menu_net.rs:87 (empty queue drain); reachable but unprobed (B): menu.rs:977 (shift-click from a horse slot), horse_inv.rs:14 (a lead in the armour slot), :153 (a wild horse near a tame in-love one), :192 (1/9 probabilistic), horses.rs:373 (a non-food item on a tame adult). `ScenarioHorsemenu` / `worldhorsemenu` + `tests/mutants/D167_horsemenu.py` target three B cases; capture pending (tools incident), test waiting in the coordinator scratchpad. D172 (oracle_silverfish + oracle_cavespider): 10 killed / 10 survived, 0 flaky (report `U:\mcwt\reports\D172_mobs-20261013-201755`); survivors: block_entity.rs spawner NBT (Weight, MinecartChest, SpawnData), mob_spawner.rs `r < 0`, silverfish.rs (host ids, delay, dx range, `1 => 4`, floor position), spawn_eggs.rs 59 - the spawner / egg ones are outside these tests, to rerun against a spawner test.
D172 rerun against oracle_spawnernbt / cavespider / useitems / dispense (`tests/mutants/D172_rest.py`, report `U:\mcwt\reports\D172_rest-20261013-210054`): SpawnData-put deletion and mob_spawner `r <= 0` killed; survivors spawner `Weight` default (unwrap_or(1)), the MinecartChest arm, and spawn egg 59 (no probe uses a cave spider egg - to add to a use-items scenario).
D167 horsemenu mutants: all 3 killed (menu.rs:977, horse_inv.rs:14, horses.rs:373; report U:\mcwt\reports\D167_horsemenu-20261013-211416).
D185 snowboat captured: deterministic after pinning `Item.random` (throw-sound pitch; seed 171, as ScenarioSplash); `oracle_snowboat` identical (419 packets in 40 ticks, the boat swung for 10 ticks).

## D186: boat-to-boat push and spawn eggs on a block (mutation gaps closed)
A Haiku porter. `worldboatpush` (two overlapping boats, 60 ticks, 954 packets) and `worldcaveegg` (eggs 59 / 60 / 50 on a block, 40 ticks, 454 packets) are identical and deterministic. Both boats.rs D180 mutants and the egg-59 mutant (`tests/mutants/D186_caveegg.py`) are now killed. Found: an explosion hurting a PathMob or Bat (a creeper next to a mob) still panics in `explosion.rs` (`pathmob_take_damage_src` has no optional attacker - see `docs/briefs/D184_dye_leads_explosions.md`); the scenario keeps the creeper away.

## D179: The Rust client joins a server (parts 1 + 2)
Two Sonnet porters. Join Server / Direct Connect -> `ConnectScreen` ("Connecting to the server...", "Logging in...") -> `DownloadingTerrainScreen` -> world; offline only (refuses a server whose key packet is not "-"); failure, kick or lost connection -> vanilla `DisconnectedScreen`. `crates/client/src/game/remote.rs` (`Game.remote`): the client `World` is a non-ticking chunk store (51 / 56 into the D181 `MeshQueue`, unload, 52 / 53), entities in `net_client::Entities` with interpolation; the body ticks with `WalkClient::tick` (no `handle_fall`; the server's health / hunger re-asserted after each tick), packet 13 answered, `sendMovement` every tick (10-13), health / time / weather / keep-alive, dig / use / slot / swing (14 / 15 / 16 / 18); a server game ticks while a screen is open with zero input (vanilla); leaving sends "Quitting". Chat: T and "/" open `ChatScreen`, HUD lines 200 ticks with a 20-tick fade, Tab sends 203 (unanswered by mc_serve). Verified against mc_serve only (`tools/scripts/check_multiplayer.py`: login, chat line, 81 chunks, walk 3.2 blocks seen by a second client within 0.01) - NOT yet against the original server. Server side: `mc_serve` 256 MiB stack (overflowed on a new world on Windows), tracker pseudo identity hash per entity (was a panic), chat logged. Not ported: inventory / container screens over the network (closed with a HUD note), attack / use entity, riding, player list, packet sounds / particles, chat links, SRV lookup; `useOn` / `onPlace` prediction approximated. Found: `mc_serve` panics on stop / save-all with a player online (`entity_nbt.rs:87`).

## D188: mc_serve save with a player online

D188 mc_serve save with a player online: `write_entity` (mc-core entity_nbt.rs) now returns None for players, as vanilla `writeToNBTOptional`; players stay in players/<name>.dat. Test `a_player_in_a_chunk_is_not_written_into_it`. Open: a minecart variant other than 0 / 1 still panics on save.

## D189: Build throughput with parallel agents - heavy-run slots and a shared compile cache
**What.**
- Full test runs (testpar, verify, mutate) now take one of `MCR_HEAVY_SLOTS` (default 2) machine-wide OS file-lock slots in `U:/mcwt/locks`, and queue for a free one. mutate.py holds one slot for its whole run; its per-mutant children skip the lock (`MCR_NO_HEAVY_LOCK=1`).
- All builds go through sccache v0.18.0 (Mozilla release, SHA-256 checked) in `tools/rust/sccache`, with its cache in `U:/mcwt/sccache` (40 GB). The cache is wired up in `testpar.cargo_env`, `tools/env.sh` and `tools/env.ps1`; `MCR_NO_SCCACHE=1` skips it. `cargo_env` resolves `tools/rust` through the worktree junction, so every worktree compiles registry crates from the same absolute paths and gets cache hits.
**Why.**
- Five or six agents each built and ran the whole suite on all 32 cores at once, so every run slowed the others down.
- Every new worktree compiled all dependencies from scratch. A clean `mc-core` release build took 68 s cold and 3.3 s from the cache.
**Alternatives.** A shared `CARGO_TARGET_DIR`: cargo's build lock would serialise builds, and switching sources between worktrees would thrash the fingerprints. Remote compute: the user declined.

## D178: Particles in the Rust client (verified)
Two Sonnet porters. Particles are verified against the original with the screenshot oracle: 13 `part_*` scenes (smoke, break, explode, large, splash, crit, potion, mine, item, tile, misc, misc2, foot) are 0.000 %, and all 85 scenes are 0.000 %. `part_foot` is weak because footsteps are barely visible. A particle uses three random sources: its own Random, `Math.random()`, and the client world's Random (witchMagic's colour). `tools/screens/SceneParticles.java` recovers each particle's own seed by running the LCG state backwards and matching the seed uniquifier and `nanoTime` window. It writes the seeds to `particles.txt`, and the port builds the same particles from them without ticking. Vanilla's `lastX/Y/Z` start at 0, so a particle drawn before its first tick appears at the world origin; the scenes pin them to the position (`fresh=1` keeps vanilla). Bugs the oracle found: a shared Random stream, ender eye 381 vs pearl 368 (also in world event 2003), the 0.01 texel inset on item particles, and tilecrack block colours. Live play: the sandbox block-break grid, plus remote world events (61), particles (63), statuses (38), explosions (60) and mining chips. Not ported: frozen hugeexplosion / lava / bubble / suspended scenes, sounds for 61 / 62, the other item sprites, fireworks, `EmitterParticle`, and `EntityPickupParticle`. Rejected alternative: pinning `Random.seedUniquifier`, because it does not cover the `nanoTime` XOR.

## D183: PvP (verified)
A Sonnet porter.
- **Damage rules.** `ServerPlayerEntity.takeDamage` refuses a player's blow, arrow, throw or potion when pvp is off. With pvp on, every source except `fall` is still blocked by spawn protection.
- **Kills.** `ServerPlayerEntity.die` adds `LivingEntity.score`, which nothing writes, so a kill changes the killer's synced score by 0. It also adds the players-killed stat. A dead player's xp comes only from `getXpDrop(level)`, never from mob xp. Death messages are `death.attack.player` / `death.attack.arrow`.
- **Arrows.** With pvp off, an arrow passes through a player; spawn protection makes it bounce. The shooter gets game event 6.
- **Leaving while riding.** `PlayerManager.remove` saves `Riding`, removes the vehicle, then dismounts the player.
- **Crits.** The missing blindness condition on crits was added.
- **Tests.** `worldpvp` / `pvpoff` / `pvpbow` / `pvpbowoff` / `pvpquit` (`oracle_pvp.rs`) are identical: 5556 / 5240 / 5600 / 5308 / 2699 packets.
- **Mutants.** `D183_pvp*.py`: 11 killed, 10 survived. The survivors are unobservable or equivalent (hit timer with a player victim, name interning, cleanup, a zero player xp) or unexercised (a potion at a player with pvp off, jump crits on a player).
- **Open.** A dead player not respawned when its body is removed (20 ticks) panics in the tracker (missing key). A named weapon or thorns armour on a player still panics. Test trap: tests that move a player by hand must call `world.sync_player_pos_from_map`.

## D190: Performance work in two tiers (performance study, docs/PERF.md)
An Opus study. Performance work keeps two tiers. **The core** takes only mechanical, order-preserving fixes, each proven by testpar (both profiles) plus a byte-identical region-file comparison (`crates/mc-server/examples/perf_probe/regcmp.py`). **The later performance layer** is feature-gated: pure work runs anywhere, and everything observable is committed on the tick thread in vanilla order. Two core fixes are in:
- a per-chunk tick index, so a chunk save no longer copies every pending tick in the world: save-all 18.6x faster, flying back 2.9x, busy area 2.6x, new terrain 1.4x;
- allocation-free `JavaHashMap` iteration.

Both are verified: 906 passed, clippy clean, and 6 probe runs gave byte-identical regions (2158 chunks). Next core candidate: a fast deterministic hasher for the chunk map (2.3x generation, identical files; it changes client type signatures, so it needs the screens check). The probe is behind the `perf-probe` feature (off by default) and has its own sampling profiler. Rejected: parallel tick phases (no vanilla `Random` stream survives them), zlib-ng / libdeflate (different bytes), deferred lighting (game logic and chunk packets read it within the same tick). Prior art: Pumpkin (GPL-3.0, ideas only: a staged generation dependency graph with a rayon pool, which fits only our pure terrain stage), FerrumC (MIT: not vanilla-accurate; a stress-test bot, a key-value chunk store), Valence (MIT: a Bevy ECS framework).

## D191: Reusing code from other Rust Minecraft servers
**What.** The user decided (2026-10-14) that this project stays personal and private forever. So code may be adapted from proven projects, not just their ideas: Pumpkin (GPL-3.0), FerrumC and Valence (MIT).
- Every copied or closely adapted piece carries a comment naming the source project, the file and the licence.
- Parity rules are unchanged: reused code must be proven byte- and pixel-identical, like any other change.

**Why.** Faster progress on a performant core. Under GPL-3.0, private modification and use carry no obligations; the obligations start only when the work is conveyed (distributed) to others.

**Caveat.** If any build of this project is ever shared, even a launcher or exe given to a friend, the GPL terms cover the combined work. The source-attribution comments make it possible to find and replace that code first.

## D192: The natural-world soak test (first part)
A Fable run (three attempts, two of them interrupted). `worldsoak` (seed 3, animals and monsters on, a probe player at spawn) is identical to the original for 6000 ticks. Fixes it found:
- A sheep eating grass now sends its events.
- `ChickenEntity.mobTick`: a grown chicken counts its cooldown down and at 0 plops (`mob.chicken.plop`, pitch from two `nextFloat` draws), drops an egg, then re-rolls `nextInt(6000) + 6000`. The port had asserted "not ported" and also counted babies down.

oracle_soak buckets the golden per tick, so 6000 ticks run in 23 s. Next: lengthen it to 13000+ ticks (a full night), now with an Opus. The user notes Opus 5.5 is stronger and cheaper than Fable, so Fable is being phased out. Branch `worktree-agent-a5f033e2da857de83` holds the 13000-tick suite bump (not captured yet).

## D187: Block use, items on blocks, and enchanted mining (verified)
Done by three Sonnet porters, two of them interrupted. Every block class with a `use` override now has a `block_use` arm, matching vanilla:
- stairs call the base block's `use`
- pistons and daylight sensors fall through to false
- redstone ore's `use` lights the ore

Doors, skulls, leads and slabs can be used on a block. Every other non-block item uses the default `Item.useOn`, which returns false. Mining a cake, piston head, skull or dragon egg is ported. Enchanted mining follows `afterMinedByPlayer`: efficiency, silk touch, fortune and unbreaking. `dropItems` has a rule for every 1.6.4 block class.

Tests: `worldblockuse2` (150 ticks), `worldenchmine` and `worldmineodd` are identical and deterministic. The stage scenarios share `StageBase.java`.

Mutants: `tests/mutants/D187.py`, 20 mutants, 16 killed. The 4 survivors:
- aqua affinity, which needs a submerged player
- ice mined in the Nether
- an unreachable assert boundary in the chicken egg guard
- client `player_start_mining`, which no server test reaches

Open: creative placement (`interact.rs:654`), adventure-mode placement, named-container placement, armour with tags.

D179 part 3 (verified; Sonnet porters, two of them interrupted).
- **Against the original server.** The Rust client is verified against Mojang's original 1.6.4 server on loopback with offline accounts only (`tools/scripts/check_multiplayer_net.py --server original` and `check_multiplayer.py --server original --vanilla-client`), and against mc_serve.
- **Scenarios.** Each runs on a fresh copy of the deterministic `mp_net` world (`build_world.py`), in survival. Coverage:
  - player-window click modes 0-6 and throws
  - six block windows
  - packet 7 on a cow and on a player
  - riding a minecart (39 / 27)

  Each scenario is compared with the server's own inventory record. The original issued zero refused transactions.
- **Fix: missing chunks.** The original server sends chunks after packet 13, so a client world reads a missing chunk as `ClientChunkCache`'s `EmptyChunk` (`World.empty_for_missing`: block 0, meta 0, no sky, height 0).
- **Open: body ticking.** Vanilla's body ticks even in empty chunks (`hasChunk` is always true); the port skips until its own chunk exists. This is unverified.
- **Not ported:** the player list, packet 61 / 62 sounds, creative packet 107 over the network, the horse and trade windows, and mc_serve's packet 27 dismount and saving a riding player.
- **Harness rule:** `goto` jump keys cause crits, so attacks wait 20 ticks after a `goto`.
D192 part 2 (Opus): `worldsoak` is identical for 24000 ticks, dusk to the next dusk (870969 packets, 180 entities at the end).

Fixes:
- Eggs are item 344. `ItemStack::new(88)` passed the constructor argument instead of `Item.EGG.id`.
- Mineshaft corridor chest minecarts are real entities, with network ids and entity Randoms. The port had only logged them, so every later id shifted by 2.
- Zombie and skeleton helmets now block daylight burning and take damage instead (`nextInt(2)`, a break sound when one breaks), and fire protection applies. This change is NOT yet checked against the oracle.

Harness:
- A leader zombie's random modifier UUID made the capture non-deterministic. The opt-in `oracle/java/boot-uuid/java/util/UUID.java` (clean-room) returns counter-based UUIDs after the original SecureRandom draw, and `leaderuuid` records feed `World.leader_uuids`.
- Suites may set `heap` and `uuid`. The soak needs `-j 1` and a 12G heap.

Cost: the golden is 1.31 GB, and the test takes about 6.5 GB of RAM and 166 s. Every test of the suite reads the whole file, so going longer needs streamed probe output and lazy golden reading.

## D184: Dye, name tags, leads, and explosions hurting mobs (verified)
Three Sonnet porters (two interrupted).
- **Dye.** A sheep's colour is `~damage & 15`.
- **Name tags.** A name tag names the mob and makes it persistent.
- **Leads.** `LeashKnot`, leash physics, attach packet 39, a lead on a fence, freeing a mob, and the leash NBT.
- **Explosion damage.** All of it goes through `pathmob_take_damage_src` with an optional attacker: a player for lit TNT, a creeper, or none. Bats are included.
- **Explosion rays.** `ray_shapes.rs` gives rays the shapes of the thin-block classes. Trap doors, cocoa and daylight detectors also get collision boxes (`ray_extra_bounds`, the same `updateShape`).
- **Teleport fix.** A server `teleport` now moves `world.players` at once, because vanilla `tickChunks` reads the live `player.x` (handler.rs).

**Tests.** `worlddyesheep`, `worldlead` (130 ticks) and `worldcreepermobs` (24 mob kinds, 130 ticks) are identical. The mob oracle keeps silverfish on dirt: on stone they hide.

**Mutants.** `tests/mutants/D184.py`: 22 of 33 killed. The survivors are:
- equivalent: knot width 9 vs 10
- unreachable: the bat egg assert, a defensive arm
- not covered by the oracle: leash NBT by UUID; persistence after age 600; pigman reinforcements, which need Hard

**Open.** Rays through a moving piston; an end portal or skull hit by a blast.

## D193b: Performance round 2 (docs/PERF.md section 8; an Opus)
**Core changes, no flag:**
- fast position hasher for the chunk maps (client types adapted)
- single-lookup chunk reads
- `pop_first` / `VecDeque` scheduled ticks
- chunk loading moves the NBT instead of copying it
- pending ticks bucketed per chunk, so a save no longer scans the whole world (off for priorities >= 2^30, with a debug check)

Verified: testpar 924 (both profiles); regions and per-tick packet digests identical in 18 runs across 6 binaries; screens 85 / 85 at 0.000 %. Gains vs main (CPU, under load, indicative only): generation 2.6x, fly 2.5x, back 1.4x, save 1.6x.

**Performance layer** (`perf-layer`, off by default; `MC_PERF_LAYER` / `MC_PERF_WORKERS` / `MC_PERF_JITTER`; `testpar --features`):
- terrain + height map + sky light on workers, with the generator Random state copied back on the tick thread (structure scans and population stay there, in order)
- region read-ahead, invalidated when a write overlaps its sectors
- write-behind zlib for region saves, applied in order
- chunk-packet zlib encoded into reserved stream slots at tick end
- client meshing on scoped threads

Verified: suite 930 / 465 / 465, including 1 and 3 workers with jitter; 21 stress runs (off, 1 / 2 / 8 / 16 workers, with and without jitter) identical to main; screens 85 / 85. Quiet-machine gains: generation 1.75 -> 1.05 s, fly 11.9 -> 8.7 s wall, save 3.3x, savebusy 6x. It stays off by default because on a saturated machine the workers get no cores and wall time can be worse.

**Client:**
- tooling: `MC_FRAME_LOG`, sampling profiler (`perf-probe`), `MC_SANDBOX_PLAY=fly`
- default build: fast render-chunk hashing, 3 x 3 chunk window for meshing, no allocation per tesselator batch (meshing 1.19x, screens byte-identical)
- layer: parallel `compile_all` (7.5x wall); grouped meshing can change which sections are ready in which frame, so it stays behind the flag

**Next, ranked:** load-aware meshing scheduler, chunk store with a last-chunk cache, SIMD noise, client entity rendering, region writes off the tick thread, per-connection encryption.

**Merge note:** D179's `empty_for_missing` and the single-lookup reads were combined as: fast path first, then `EmptyChunk` 0 / false when a client world is missing the chunk.

## D193: Placement gaps and the dead player's body (verified; a Sonnet)
- **Creative placement** follows `ServerPlayerInteractionManager.useBlock`: the stack's size and damage are put back after `ItemStack.useOn`. `Server::set_game_mode_at` sends abilities, then game event 3.
- **Adventure mode:** `canUseItemOn` is true for any held stack (`Item.canUseOnBlockInAdventureMode` is always true). So only mining is restricted, by `PlayerEntity.canMineBlock(x, y, z)` in `startMiningBlock` / `tryMineBlock`.
- **Named containers** (furnace, chest, trapped chest, dispenser, dropper, hopper, brewing stand) keep the item's display name as `CustomName`, with window names and the custom-name flag. The dispenser counts any non-null name.
- **Armour with tags** can be put on.
- **Dead player's body:** a player whose body is removed (`tickPostDeath`) leaves the entity list and the tracker but stays in the player lists with its connection. So its entity stays in `entity_map`, unticked, until it respawns or quits. This fixes the tracker panic and respawning after 20 ticks.
- **Tests:** `worldpvpdead`, `worldcreativeplace`, `worldadventure`, `worldnamedcont`, `worldarmortag` are identical.
- **Mutants:** 48, 42 killed; the 6 survivors are equivalent or unobservable.
- **Open:** creative mining; in creative, the bucket, boat, bottle, carrot on a stick, empty map and splash potion; a named spawn egg; a named mob killing a player; thorns or a named weapon against a player.

## D194: Creative mining, creative item use, mob helmets, chest minecart NBT (verified; a Sonnet)
- **Creative mining** follows `startMiningBlock` / `tryMineBlock`. Fire is put out; otherwise the block is mined at once with the 2001 event for others, then `beforeMinedByPlayer` (bed foot, door lower half, the piston behind a head, a skull marked with bit 8), the removal and `onBroken`. The player gets a BlockUpdate. There is no wear, drop or stat. A creative player holding any sword (267, 268, 272, 276, 283) mines nothing.
- **Creative `useItem`** gives the result stack the old size, plus the old damage when the item is damageable. The empty map, splash potion and glass bottle panics are gone. The bucket, boat and carrot-on-a-stick never change the stack in creative.
- **Mob helmets:** the D192 port matches the oracle. Fire protection is observable only at level 6 or above on a worn piece (burns under 20 ticks, no damage). Lower levels draw fire damage from the unseeded static `EnchantmentHelper.RANDOM`, so they are non-deterministic.
- **Chest minecart NBT** with loot saves, reloads and saves again identically (`World::saved_chunk_root`).
- **Tests:** `worldcreativemine`, `worldcreativeuse`, `worldmobhelmets` and `worldcartchest` are identical. Mutants: `tests/mutants/D194.py`, 16 of 24 killed; the survivors are unreachable or equivalent.
- **Open:** protection enchantments (they need the static RANDOM pinned, and a draw on every damage).

## D196: Reachable gaps closed (verified; a Sonnet)
- **Farmland.** `Block.onFallenOn` runs for a player (`handleFall`) or a mob after the water check. It draws `nextFloat() < fallDistance - 0.5F` and sets dirt (flags 3). A mob returns after the draw if `mobGriefing` is off.
- **Beds.** Outside the overworld, `BedBlock.use` removes the head (and a foot that is a bed) and explodes at the block beyond the head: power 5, fire. `trySleep` dismounts a rider after its checks.
- **Beacon.** Jump boost changes fall damage: `ceil(distance - 3 - (amplifier + 1))`.
- **Named eggs.** `setCustomName` runs after `addEntity`, so the spawn packet carries no name and the metadata follows.
- **Death messages.** The attacker's custom name is used. The `.item` keys apply when the attacker's hand stack has a custom name.
- **Thorns.** `ThornsEnchantment.applyDamageWildcard` uses the attacker's own Random: a roll `< 0.15F * level`, then `1 + nextInt(4)`, then the damage, the sound and the wear.
- **Sprint.** A sprinting player over a block draws two `nextFloat` for the crack particle.
- **Containers.** Scattered stacks keep their NBT (the brewing stand's don't). A player skull keeps `SkullOwner`. `ChestBlock.getInventory` nests west / east / north / south.
- **Explosion.** An item that is still waiting for the oracle's pin gets the push after the pin.
- **Tests.** `farmland`, `beaconjump`, `netherbed`, `bedriding`, `eggnamed`, `eggdisp`, `namedkill`, `pvpthorns`, `chestmulti`, `contags`: all identical.
- **Mutants.** `tests/mutants/D196.py`, 28 of 33 killed. The survivors are unexercised or need too many rolls.
- **Open.** Thorns on mob victims and from arrows. A named stack in a mob's hand. A nether star in an explosion. A bed in the End (same path, untested).

## D195: The client's multiplayer gaps closed against the original server (a Sonnet)
`check_multiplayer_net.py` adds scenarios `download`, `sounds`, `playerlist`, `creative`, `creativeinv`, `trade`, `horse`, `horseride` and `ridequit`. `riding` and `pvp` now run on both mc_serve and the original server. All pass on both. `check_multiplayer.py` passes on both, with the vanilla client in the original run. Screens are 85 / 85 at 0.000 %.
- **Body:** ticks from login at (8.5, 65, 8.5), because `ClientChunkCache.hasChunk` is always true, and falls in empty chunks. After a teleport to unloaded chunks, the original's correction packet equals a position the client sent. The pre-teleport start is not checkable (login and the first position packet arrive in one burst).
- **Player list and sounds:** packet 201 drives the Tab list, in join order with ping bars (no scoreboard or teams). Packets 61 / 62 play through `sound.rs`.
- **Creative inventory (107):** the listener keeps `playerMenu.items`; `dropItemFromCreativeMenu` is slot -1.
- **Trader window:** parses `TradeOffers.deserialize`. Horse window: the armour slot comes from synced data 19.
- **mc_serve:**
  - adds `handleCreativeMenuSlot` with `dropItemCooldown`
  - the socket layer now forwards 27 / 107 / 108
  - `onLogin` reads `Riding` and mounts the player
  - `addEntity` honours `teleporting`
  - the spawner's `getRandomPosInChunk` loads its chunk
  - new console `tp` / `gamemode`
- **Harness traps:**
  - `give`, creative throws and trade leftovers become item entities, so scenarios throw forward or return leftovers first
  - vanilla `tp` adds 0.5 to coordinates written without a decimal point
  - shift-clicking a trade result repeats the trade
  - mobs wander, so each use is preceded by `goto`
- **Open:**
  - scoreboard / team entries in the player list
  - mc_serve's `give` should throw the items
  - mc_serve sent far-away `dig.grass` events once, probably animal spawning; not chased
  - no mutation run on this slice
D195 mutation check (Haiku): `tests/mutants/D195.py`, 30 mutants, 10 killed and 20 survived, none flaky (report `U:\mcwt\reports\D195-20261014-060525`). The survivors sit on paths that only the live multiplayer scripts exercise (`check_multiplayer_net.py`), not cargo tests:
- console `gamemode`
- the creative drop cooldown and slot -1 throw
- the NBT copy and creative flag in `handleCreativeMenuSlot`
- the teleporting flags at login and in the tracker
- the spawner `chunk_at`, which is already loaded in the tests
- socket forwarding of packets 27 / 107

These need cargo-level oracle tests, which are queued.

## D198: Performance round 3 (docs/PERF.md section 9; a Sonnet)
- **Core, noise.** Branch-free Perlin gradients make `ImprovedNoise::add` 3x faster. They are bit-identical to the old code: `noise_tests.rs` compares every hash, the special operands, and more than 1M samples.
- **Core, chunk lookups.** `ChunkLookup` (`world/chunk_lookup.rs`) puts a lookups-only, 64-slot direct-mapped cache of chunk addresses in front of `World.chunks`. Iteration order is untouched, and debug builds verify every hit. Lookups dropped from about 20 % of generation to 8 %.
- **Soundness fix (coordinator).** `get_mut` now reuses only slots filled by `HashMap::get_mut` (a `writable` flag). Before, it cast an address from a shared borrow to `*mut`.
- **Core gains.** Generation 1.65x faster (CPU, interleaved runs, under load); fly 1.25x.
- **Client.** No per-frame `glIsEnabled`, and model parts draw from display lists (about 10 % fewer cycles, indicative only).
- **perf-layer.** A load-aware meshing scheduler; `MC_MESH_SCHED=fixed` brings back the old one for A / B runs.
- **Verified.** testpar 486 release, 486 checked, 489 with the layer on. 9 region / digest runs identical. Screens 85 / 85 at 0.000 % in both builds.
- **Not done.** SIMD noise: `add` is now 13 % of generation, and the lanes would have to reproduce vanilla's corner-reuse quirk. zlib: 40 % of fly, and a speedup that keeps the same bytes means patching the vendored C. Tick buckets by id. NBT key allocation.
D192 part 3 (Opus): `worldsoak` is identical to the original for **300000 ticks**: thirteen nights, with rain at 151057-164149 and from 294048 onwards.

**Streaming capture.** Suites with `"stream"` write their records before each tick (`ServerProbe.flushLines`). Suites with `"gzip"` write `<suite>.golden.gz`; other suites are unchanged. The capture now needs a 4G heap (was 12G) and runs with `-j 2`. The 300000-tick golden is 4.56 GB gzip, about 30 min to capture under load. Its first 24000 ticks are byte-identical to the old plain golden.

**Probe rule (new).** The probe uses JDK classes only. Loading a probe class from the jar draws two identity hashes on the server thread (ZipFile's WeakHashMap of streams), which shifts every recorded hash.

**Reader.** `mc_golden::TickStream` reads per-tick buckets on a parse-ahead thread. A reader panic fails the test.

**Test length.** The suite's `"test-ticks"` (48000, two nights) is the everyday run. `SOAK_TICKS=300000` compares the whole capture in about 7-9 min. Peak memory dropped from 6.42 GB to 0.13 GB.

**Fixes:**
- `EndermanEntity.takeDamage` sets angry for every damage source. Synced entry 18 is resent after a change and back within one tick (a version counter).
- `Entity.move`'s sneak edge check applies to players only.
- Attributes added after the spawn (a leader zombie's health bonus) still follow the `HashSet` identity-hash bucket order in packet 44.
- A bat that roosts and then touches fire in one tick wakes up, and entry 16 is resent.

**Mutants.** `tests/mutants/D192c_soak.py`: 8 of 8 killed. Two of them only die under `SOAK_TICKS` >= 123237 / 243000.

**Open.** Thunderstorms (lightning still asserts "not ported" at difficulty 2).

## D199: Cargo-level oracles for the D195 survivors (a Sonnet)
New tests:
- `worldcreativeslot`: packet 107, the drop cooldown, the synced flag, and console `gamemode`, which is now queued and run at the end of `tickWorlds` like `DedicatedServer.queueCommand` (`mc_server::console`).
- `worldridelogin`: a saved `Riding` boat, packet 27 steering, a sneak dismount, and a third player.
- `worldridelogin2`: teleporting adds into unloaded chunks.
- `socket_forward`: a real client sends 27 / 107 through `netio`, over RSA / AES.

All identical. Fix: `Server::login_at` allocated the vehicle's network id twice and reset `teleporting` before the tracker saw it. It now uses `add_read_entity`, drains events, runs `startRiding`, then resets. D195 mutants: 27 of 30 killed; #14, #15 and #27 are equivalent. Open: a ridden boat landing from a fall with a non-flying rider now panics "not ported" (vanilla passes the fall damage to the rider). This needs a mutable rider in `boat_tick`, and it can be hit in live play, so it is a high priority.

## D197: Protection enchantments, thorns on mobs and from arrows, named mob stacks, nether star, End bed (verified; a Sonnet)
- **Protection.** `getDamageAfterEffectsAndEnchantments` calls `modifyProtection(getEquipment(), source)` after resistance. The sum is capped at 25, then becomes `(sum + 1) >> 1 + RANDOM.nextInt((sum >> 1) + 1)`, clamped to 20 and applied as `(25 - p) / 25`. The static `EnchantmentHelper.RANDOM` is `World::enchant_random`: the probe pins it (`enchrandom`), and live play seeds it from the clock (`seed_unpinned`).
- **Mob armour points** now add the worn armour to the kind's base value. This was a latent bug: worn pieces were ignored.
- **Burns** go through `modifyOnFireTimer`. `modifyExplosionDamage` reduces only the entity's push.
- **Thorns.** On a mob victim it uses the attacker's Random. On arrows it uses the arrow's Random and hurts the shooter.
- **Named stacks in death messages.** A named bow gives `death.attack.arrow.item`. A named sword in a zombie's hand gives plain `death.attack.mob` (there is no `.item` key for it).
- **Nether star.** `ItemEntity.takeDamage` ignores explosive sources for it, but it is still pushed.
- **End bed.** Takes the Nether path.
- **Skeleton bows with power** now add the power damage (any tagged bow used to panic).
- **NOT_PORTED.md:** 282 sites.
- **Tests:** `protect`, `protect2`, `thornsmob`, `thornskill`, `mobnamed`, `mobnamed2`, `endbed` are identical. Mutants: `tests/mutants/D197.py`, about 33 of 38 killed; survivors are equivalent float / boundary cases or unexercised paths.
- **Open:**
  - A burn-timer lead: a fire-out-then-relight variant differed at tick 340, a missing own-health metadata packet. Reverted, not chased.
  - Mob-vs-mob thorns.
  - Punch / flame skeleton bows.
  - The player's enchanted bow on release (this one is reachable in live play).

## D201: A ridden boat landing from a fall (verified; a Sonnet)
A boat landing from a fall now runs `Entity.checkFallDamage` → `takeFallDamage` → `rider.takeFallDamage`:
- players go through `player_take_fall_damage` (no damage if they may fly)
- mobs go through `living_take_fall_damage` (the creeper fuse applies; no-fall mobs are skipped)
- bats take nothing

1.6.4's `BoatEntity` has no fall breakage: a 40-block fall kills the zombie rider, but the boat survives. Boats only break from a horizontal hit at speed.

`get_block_collisions` (`World.getBlockCollisions`) no longer includes boats' boxes. The old behaviour pushed a zombie's drops wrongly when they spawned inside its boat.

Oracle `worldboatfall` (`oracle_boatfall`) is identical. Mutants `tests/mutants/D201.py`: 6 of 8 killed; the 2 survivors are equivalent dead-end arms.

## D200: Thunderstorms and lightning (verified; a Sonnet)
`LightningBoltEntity` is a global entity in `World::global_entities` (`world/lightning.rs`), ticked first in `tick_entities`.
- **Construction:** it takes the next network id and entity Random seed, draws `nextLong` (the render seed) and `nextInt(3) + 1` fire attempts, and at difficulty >= 2 sets fire at its position plus 4 random spots.
- **Tick:** stage cycle, thunder / explode sounds, and a strike box 3 wide and 6 + 3 tall.
- **Struck entities** get `struckByLightning`: 5 fire damage and burning. A pig becomes a zombie pigman and a creeper becomes charged. 1.6.4 has no villager-to-witch conversion.
- **Packets:** 71 (type 1) goes to players in the dimension within 512 blocks.
- **Random strikes** roll `nextInt(100000)` with the `tickChunks` LCG position.
- **Fix:** `Category::Creature` now counts ocelots (`OcelotEntity` extends `TameableEntity` extends `AnimalEntity`). Without it, a spawn at the cap boundary went wrong.

Tests: `oracle_storm` (680 ticks, 23470 packets, up to 240 bolts at once) and `oracle_stormsoak` (4000 natural ticks, streamed gzip) are identical. Mutants `tests/mutants/D200.py`: 25 of 28 killed.

Open:
- Bolts striking boats, minecarts, arrows, a dragon part, a fire-resistant mob, or lava still panic (reachable in live play during storms).
- `worldstormsoak` captures are not stable across runs. Five captures split into variants diverging at tick 479 / 566 in identity-hash order. Each capture is self-consistent, but the cause is unknown: a harness non-determinism like D161.

## D202: Animated textures and the enchanting-table book in live play (verified; a Sonnet; user report)
- **Block texture animation.** `TextureAtlas.bindAndTick` runs once per unpaused game tick (`Game::tick`). Each animated sprite keeps its own `activeFrame` / `frameTicks` and follows the `.mcmeta` `frametime` and per-frame `time`. Only the changed sprite is uploaded, with `glTexSubImage2D`. A live game starts from strip frame 0; scenes keep their pinned `anim % frames` frames.
- **Compass and clock.** `CompassSprite` / `ClockSprite` (`special_sprites.rs`) are ported, including the `Math.random()` branch outside the overworld.
- **Enchanting table.** Its client `tick` is ported, using one shared Random as vanilla's static `RANDOM` does: the book turns toward the nearest player within 3 blocks, opens, and flips pages. A server never sends a table's block entity, so the client creates block entities when it compiles a section (`RenderChunk.compile`). Before this, the book was missing in server games.
- **Verified.** 9 new `anim_*` scenes (water, lava, fire and portal at pinned ticks; the book at pinned states) and all 94 scenes are at 0.000 %. The new SceneShot key `table=<ticks>:<seed>` seeds the static RANDOM. Also verified: `check_anim.py` (the atlas matches an independent vanilla tick for 60 ticks) and `check_table_remote.py`.
- **Open:**
  - Item-frame and map compasses / clocks are not updated.
  - Several tables share the RANDOM in position order rather than vanilla's creation order.
  - Block entities created at compile time are not cleaned up on chunk unload.

## D203: Enchanted bows, lightning on every entity kind, mob-vs-mob thorns (verified; a Sonnet)
**Bows.** `BowItem.stopUsing` handles:
- infinity (51): no arrow used, pickup 2
- power (48): `damage + level * 0.5 + 0.5`
- punch (49): `ArrowEntity.punch_level`, an `addVelocity` on a living target
- flame (50): `setOnFireFor(100)`

Skeleton bows get punch and flame. A burning arrow sets its target on fire for 5 s before the damage (an enderman excepted) and primes a TNT block. A bow that breaks leaves the selected slot (a live-play bug).

**Lightning on every entity kind:**
- boats and minecarts break
- paintings and frames drop
- projectiles, TNT, falling blocks, rockets and fireballs are only marked damaged
- fire resistance refuses fire damage
- a bolt in lava burns

**Thorns and fire.** Mob-vs-mob thorns works, and a burning zombie's hit ignites its victim. Burning arrows and rockets mark themselves damaged every 20 ticks.

**Tests.** `worldbowench` (600 ticks), `worldboltmix` (260 ticks, 13 bolts) and `worldthornsmm` (360 ticks) are identical. Mutants `tests/mutants/D203.py`: 42 of 55 killed. The survivors are equivalent, unobservable, or untested (dragon part, rocket burn tick, a punch edge).

**Coordinator follow-up.** The D203 change made a burning boat, falling block or rocket put out by water or rain hit an assert. They now play `random.fizz` (volume 0.7, pitch `1.6 + (r - r) * 0.4`, from their own Random) as `Entity.move` does, matching the orb code. This is NOT yet checked against the oracle. Primed TNT keeps its assert, because it has no own Random in the port yet.

**Open:**
- the mob damage tracker (`getInitialAttacker` for mobs)
- explosions should break boats and minecarts
- arrows vs endermen (teleport)
- arrows vs pressure plates, tripwire and buttons (panic)
- a mob riding a struck boat or minecart (panic)
- primed TNT fizz
- an oracle test of the boat, falling-block and rocket fizz

## D204: TNT craters (verified; a Sonnet; user report "too circular")
The crater shape is vanilla's. `worldtntcrater` covers mixed materials (obsidian shields, water, glass, wood, sand, gravel), a TNT chain, an offset blast, 24 flat dirt sites, and 4 blasts in seed-3 terrain. It is identical: 9116 packets, 53 explosions, 34 crater regions.

A vanilla power-4 blast on flat dirt removes 125.5 ± 2.9 cells, a bowl of radius 5 and depth 3. That is the round look the user saw.

Two live-play deviations were fixed:
1. **Remote client.** The client added the blast position again to packet 60's cell list, which the reader had already made absolute. This carved a ghost copy of every crater, offset by the blast coordinates. The packet's player push was also dropped. Both now match `handleExplosion`.
2. **Live seeding.** `seed_unpinned` had left `World.random`, `math_random` and `explosion_random` at constant seeds. Live TNTs also took the oracle's pinned hop, so every TNT hopped the same way. All three Randoms are now clock-seeded, and the hop is random.

Checks:
- `tools/scripts/check_tnt_crater.py`: remote against both servers, plus `--sandbox`. Client blocks equal the server's saved world, and the witness boxes are untouched.
- `tnt_live_craters`: the live mean is 124.3 vs the oracle's 125.5. The gap comes from the oracle's pinned hop.
- Mutants `tests/mutants/D204.py`: 12 of 12 killed.

Open: the live item-scatter pins (`pin_after_notify`, item branch) still make drops scatter identically every session.

## D205: Performance round 4 - lessons from the vanilla-feel mods (docs/PERF.md section 10; an Opus)
**Studied** (licences checked): Lithium (LGPL-3.0), C2ME (MIT; `c2me-opts-accel-opencl` is All Rights Reserved), FerriteCore (MIT), ImmediatelyFast (LGPL-3.0), Krypton (LGPL-3.0), Dynamic FPS (MIT), Better Block Entities (LGPL-3.0).

Lessons:
- Lithium's parity rests on small patches that can each be turned off and on deviations it names, not on tests against vanilla.
- C2ME's determinism is no stronger than modern vanilla's own, which isn't deterministic. Only pure terrain stages map onto 1.6.4, and round 2 already moved those to workers.
- Krypton is protocol-compatible but not byte-identical.
- Our display lists are already the 1.6.4 form of ImmediatelyFast's batching.

**Adopted** (all same-output):
- explosion rays read each block once
- NBT lookups without a key copy
- `JavaHashMap` nodes in one array (boxed, so NBT values got smaller)
- the fast hasher for the entity map
- a debug env var read once
- faster CFB8 encryption, same bytes (`mc-net/src/cfb8.rs`)
- zlib's own `UNALIGNED_OK` compile option via `.cargo/config.toml`: same output bytes, about 10 % of compression
- fewer copies when loading chunks

**Bug fixed:** a client display-list leak from round 3. Chests, signs, skulls, the chest item and capes compiled new GL lists every frame and never freed them (about 102 a frame in the chest scene). Block-entity scenes are now 1.6-3.2x faster, with byte-identical screenshots.

**Gains** (CPU, interleaved): chunk reload 1.33x, busy world 1.25x, TNT chain 1.26x, fly 1.10x.

**Verified:** testpar 523 (release and checked), 526 with the layer; 16 region / digest runs identical; screens at 0.000 %; mutants 13 of 13 killed.

**Rejected:**
- Lithium's skip-air explosions (changes behaviour)
- NBT on another map type (changes key order and saved bytes)
- libdeflate (different bytes)
- Better Block Entities' baking (not pixel-identical: lighting rounding, vanilla's 64-block range, the frame a chest switches)

**Added (non-vanilla, off by default): background FPS cap.** `MC_BG_FPS=N` / `--bg-fps N`, or the launcher's "Background FPS cap" option on the Play tab for the Rust port build. Unfocused, the client draws at most N frames a second; minimized, none. Ticks stay at 20 a second, and scene and screenshot runs ignore it. CPU per 15 s: unfocused 11.5 -> 1.8 s, minimized 10.4 -> 3.6 s.

**Next:** a display list per block entity for its static draw, Lithium's entity raycast for explosion damage, map texture upload only on change, NBT keys from literals. zlib is still about 40 % of flying, and its cost decides the output bytes.

## D212: The F3 screen like vanilla's, the F6 diagnostics overlay, an FPS cap for test clients (a Haiku; user play test)
- **F3** is vanilla `renderDebugInfo`, ported line by line: the same text, positions and colours (`render_f3`, `debug_info.rs`). The memory figures are the process's own (working set / committed / total RAM), not a JVM heap. Not ported: the Shift+F3 profiler chart. The occluded count is always 0, since there's no advanced OpenGL.
- **F6 diagnostics overlay** (non-vanilla, off by default; docs/SANDBOX.md): fps, frame time (current / average / p99 plus a graph), client and server tps, chunk updates, mesh queue, entities, particles.
- **Agent test scripts** (`check_multiplayer*.py`, `check_table_remote.py`, `check_tnt_crater.py`) run the client with `MC_BG_FPS=30`. Screenshot runs are exempt, and normal play keeps the cap off.
- **Scene tooling:** `SceneShot` `debug=1` keeps the real GUI; `screendiff` supports masks.
- **The `f3_debug` scene is pending** (`tools/screens/scenes/f3_debug.pending`). Vanilla reports F 895 rendered chunks on the same frame where the port reports 805. A direct frustum test gives 805 too, so the client's frustum geometry diverges (queued).
- **Verified:** testpar 539 passed, clippy clean, all 94 existing scenes at 0.000 %.

## D206: Client pause semantics and sleeping (a Sonnet; user play test P3 / P4)
- **When the game pauses.** `Minecraft.paused` is true only in single player while a screen with `pauses_game()` is open. It is computed at the end of each frame and read before the next `Timer.advance`, which freezes the partial tick. While paused, the GUI, hand and message ticks, the fog and `render_ticks` stop. This fixes the shaking on the Esc screen.
- **Non-pausing screens.** Inventories, chat, death and sleep leave the world and the player ticking: the player gets no key input but still picks up items. Before, the sandbox ticked only the world behind any screen, which froze movement and the sleep timer. A server game never pauses.
- **Sleeping.** The camera's own body goes through `culler.isVisible(shape)`, and vanilla culls the 0.2 box under the pillow. This fixes the sleep x-ray. The integrated-server night-skip emulation now runs: the player wakes at morning.
- **Scenes.** `view_sleep` and `view_sleep_turn` are at 0.000 %. The earlier capture failure was a panic in `sleeping_player` (a surface-height search in an empty world). 96 scenes in total, all 0.000 %; testpar 539.
- **Open.** Remote bed use (packet 17) and the wake-up animation; chunk loading in `simulate_world` while paused; the non-vanilla P-key pause still shakes.

## D215: Client frame pacing and world load time (docs/PERF.md section 11; an Opus; user play test P1)
**Causes.**
- Meshing ran once per tick with a 12 ms budget (D181's accepted deviation), so every frame with a tick took about 25 ms against 5 ms for the rest; 364 of 2221 frames were over 20 ms.
- A new world was meshed whole before its first frame (6.8 s, plus 1.7 s of display lists).
- Saving a new world was serial.
- About a third of meshing was lookups: a binary search per block and a SipHash per block and face.

**Fixes.**
- `compileChunks` runs once per frame after `cullChunks`, with vanilla's `renderTimeLimit`: at fps limit 0, one call; otherwise until `lastWorldRenderTime + 1e9 / targetFrameRate`. A live world starts with every section dirty, as vanilla's `reload()` does. Scene runs still mesh whole at load. D181's per-tick budget deviation is withdrawn.
- World creation compresses chunks on up to 8 threads and writes them in order. The region files and level.dat are byte-identical apart from timestamps.
- The mesher's lookups are table / index based and give the same answers (tested). MeshQueue culling does one lookup per column.

**Results** (interleaved runs):
- fly at the default fps limit: p99 34.4 → 19.1 ms, frames over 20 ms 292 → 12
- uncapped at 100 % load: p99 41 → 19 ms
- new world to first frame 11.1 → 3.1 s
- loading a save 10.4 → 1.2 s

Verified: testpar 540 (release and checked), clippy clean with and without perf-layer / perf-probe, screens at 0.000 %.

**Rejected.** A per-section neighbourhood cache: no gain.

**Open.**
- The single-player world ticks on the main thread (vanilla's integrated server has its own thread), so frames with a tick are still 2-15 ms longer.
- One distant section can cost 1-10 ms at max fps.
- Meshing still runs outside the drawn window at short view distances.
- Entities are about 20 % of a frame.

**Merge note.** It merged with D212's `count_render` (cull → count → compile).

## D216: Background test windows don't steal focus (coordinator; user request)
`MC_NO_FOCUS=1` (non-vanilla, tests only): the window opens with `with_active(false)` and grabs the mouse only while it has focus. Losing focus releases the grab without the `Mouse.setCursorPosition` warp. Every script that starts the Rust client sets it (`check_multiplayer*`, `check_table_remote`, `check_tnt_crater`, `check_remesh`, `check_anim`, `screens.py rust`). `screens.py oracle` starts the original client with STARTUPINFO `SW_SHOWNOACTIVATE` (best effort: LWJGL may still take focus).

## D209: Rendering fixes from the play test (verified by the screenshot oracle; a Sonnet)
- **Block outline and aim.** The box is `Block.rayTrace` + `updateShape` + `getOutlineShape`, for every block class (`BlockRenderer::selection_box`). That covers vines, torches by facing, the end portal frame (13/16), connected panes / bars, cake, tripwire hooks, rails, wall signs and skulls. 13 `outline_*` pixel scenes pass, and 4 shape dumps compare 2891 blocks (every id × 16 metas) with 0 differences.
- **Falling blocks** are drawn with `tesselateFallingBlock`, using fixed face shades and the entity cell's brightness with lighting off. They now cast a shadow and render in remote games too (`FallingBlockEntity.last_x/y/z`).
- **Night vision.** `getNightVisionScale` now feeds the lightmap and the fog colour. The lightmap is rebuilt once per tick with the torch flicker (7 `nv_*` scenes).
- **Hotbar stretch / shake.** `popAnimationTime` was only counted down in server games, so in single player a picked-up stack stayed at pop 5 and shook for good. It now counts down in the local tick (scenes `hud_hotbar*`).
- **Totals.** 26 new scenes; all 120 compared scenes are at 0.000 %.
- **Open.**
  - Pop is per slot here, per stack in vanilla.
  - GUI sprites are per-sprite textures: a rounding tie at integer partial ticks.
  - The flicker draws an unpinned `Math.random` in live play.
- **Merge notes.**
  - Combined with D206: hand / GUI ticks only when not paused, and the pop countdown only when not paused.
  - Combined with D212 in SceneShot (`debug` together with `outline` / `hotbar`).
- **Tooling fix (coordinator).** `tools/env.sh` takes `RUSTUP_HOME` / `CARGO_HOME` from the main checkout (`git rev-parse --git-common-dir`). The shared sccache server inherits them from whoever starts it, and had kept a deleted worktree's toolchain path. Stop the server (`sccache --stop-server`) before removing a worktree whose agent may have started it.

## D211: Overhang lighting in new sandbox worlds (a Sonnet; user play test P2)
A freshly generated chunk leaves the shadows under its overhangs unlit until the first server tick's `lightGaps` pass (`WorldChunk.tick`). Vanilla runs that pass before any chunk reaches the client. The sandbox's `create()` meshed and saved the world first, which left black pockets: 32471 cells too dark around spawn on seed 3. Saved worlds stayed dark too.

`World::relight_ticking_gaps` (in `tick.rs`, draws no Random) now runs in `create()` before the save and the first compile. Worlds created before the fix stay dark.

Generation and the server light stream were already identical, now proven by `oracle_lightstream`: 31518 packets and 1977 per-section light CRCs across a 450-block flight, with and without perf-layer. Screens `overhang_b` / `overhang_c` are at 0.000 %.

## D210: Play-test gameplay fixes (a Sonnet; P10, P11, P14)
- **End portal frames and tripwire hooks.** Placement now goes through `block_item_use_on`:
  - frame facing comes from the player's yaw (`onPlaced`), and a completed ring forms the portal
  - hooks check `canBePlaced(face)`, take the clicked-side meta, run `updateState`, and play their click sounds
- **Mob spawning.** It was never switched on outside the probes (`World::set_allowed_mob_spawns`).
  - `mc_serve` now defaults it on; `--no-monsters` turns it off.
  - The sandbox follows `difficulty > 0`.
  - The Nether fills with pigmen.
- **Feet / eye height.** The sandbox body keeps `y` at the eyes, and `isInWall`, `isSubmergedIn` and the throw / arrow start added 1.62 on top of that. That caused portal suffocation, the wrong drowning check, and throws and arrows starting 1.62 too high. All three now use the eyes measured from the feet.
- **Tests.**
  - `oracle_placeframe` (140 ticks) and `oracle_throwarc` (360 ticks): identical.
  - `a_sandbox_throw_follows_the_original`: sandbox throws are bit-identical to the golden.
  - `nether_spawning_live`, plus `tools/scripts/check_d210.py`.
  - Mutants: 18 of 20 killed.
- **Open.**
  - The remote client doesn't simulate projectiles between server packets.
  - Fence gate, cocoa and skull `onPlaced`.
  - `mc_serve` now spawns monsters, so any unported spawn path panics its tick loop. This needs a soak before friend hosting.

## D214: Projectile interpolation, moving pistons, F5, the inventory player model (a Sonnet; P14b, P15, P16)
- **Interpolation.** Every entity is drawn at `prev + (pos - prev) * partial`. A remote client also ticks arrows, throwables, fireballs and fireworks itself between server packets (`world/client_ticks.rs`).
- **Pistons.** A moving piston is drawn at its interpolated offset (`MovingBlockRenderer`), in the sandbox and in scenes.
- **F5.** Perspectives 0 / 1 / 2, with the 8-ray camera cut and the player's own body drawn with the default Steve skin.
- **Survival inventory.** The player model is drawn, following the mouse.
- **Scenes.** `piston_push`, `view_back`, `view_front`, `view_back_wall` and `ents_projectile` are at 0.000 %. `inv_player` is at 0.255 % (max one level, on the "Crafting" label and the armour-slot icons), so it is parked as `.pending`.
- **Findings.**
  - An open container screen ends its frame with `Lighting.turnOn()`, so the next frame's sky dome is lit.
  - `renderEntity` does not call `turnOn` again after the rotation.
- **Open.**
  - Remote moving pistons (block event 54).
  - The F5 reset to first person when the camera is in a wall, and F5 ignored while a screen is open.
  - The creative inventory model.
  - The `inv_player` diff.

## D213: Sound coverage (docs/SOUNDS.md audit; a Sonnet; P5)
In 1.6.4 `WorldRenderer.playSound` is empty, so a client hears packets 62 / 61 plus whatever its own code plays. The single-player bug: the sandbox's world events went to the particle queue and never reached the sound engine, so placing a block, and most world sounds, were silent. `audio::hear_logged` now copies them across.

Added:
- **Server games:** the client's own sounds (eating bites, fall, hurt, its own door click, the arrow ding) via `mc-core/world/client_player.rs`.
- **Both modes:**
  - display-tick sounds (fire, water, lava, portal) and `tickRain`
  - minecart loops, fireworks blast / twinkle
  - zombie cure, dragon wings
  - the record "Now playing" overlay

Verified:
- `tools/scripts/check_sounds.py` gives identical names, volumes and order against mc_serve and the original server.
- 20 unit tests of the formulas.
- testpar 572.

Open: wither and bobber sounds, firework sparks, server-game dragon / portal sounds, rain using the block's own `minY`.

## D207: Player item interactions (a Sonnet; P8)
The drop key sends packet 14 (status 4, or 3 with Ctrl) in server games and calls `PlayerEntity.dropItem` in the sandbox, with a pickup delay of 40.

`Minecraft.doPick` is ported (`pick_block.rs`):
- `getPickItem` / `getPickItemMetadata` for each block class
- entity picks in creative
- `selectSlot` / `creativePickItem`
- packet 107

The sandbox picks up items, orbs and arrows in every game mode. XP orbs home in on a mirrored body. Packet 22 plays `random.pop` / `random.orb` with an `EntityPickupParticle`. The remote client ticks items locally, and a metadata rebuild no longer loses an orb's value or an item's velocity.

Verified by `check_interactions.py` and by `check_multiplayer_net.py --only drop,dropcreative,xp,pick` on mc_serve and the original server.

Merge note: D207 and D213 both copied sandbox sounds into `heard`; only D213's `audio::hear_logged` is kept, because two copies would double every sound.

Open: remote orbs don't move locally, partial-stack pickups, and one flaky rust-server `drop` run.

## D208: Vanilla commands, server files, common panics (a Sonnet; P17)
**Commands.** `mc_server::commands` is one implementation shared by chat, the console and packet 203. It covers all of 1.6.4's `CommandManager` except `scoreboard`, `spreadplayers` and `debug`, which answer "not ported" instead of panicking. Supported:
- op levels and `chat.type.admin` notices
- `@p` / `@a` / `@r` with their arguments
- tab completion in vanilla's HashMap order
- the game rules `doDaylightCycle`, `keepInventory`, `doTileDrops`, `doMobLoot`, `doFireTick` and `naturalRegeneration`

**mc_serve.**
- New flags: `--op NAME`, and `--files DIR` for `ops.txt`, the ban lists and the **white list**, which are enforced at login.
- `--jar` gives English console text.
- Console commands run after the connections tick, as `DedicatedServer.tickWorlds` does.

**Sandbox.** Commands run in `game/commands.rs` when the world's `allowCommands` is on.

**Panics fixed:**
- a mob entering a moving rideable minecart
- cart and mob riders taking fall damage
- a destroyed cart's mob rider
- explosions hurting carts and boats
- primed TNT's own Random
- health boost and saturation

**Tests.** `oracle_cmds` 1-4 and `oracle_fixes` are identical. Mutants: 9 of 28 killed. Most survivors are untested paths. The TNT fizz and the cart explosion are weakly covered.

**Open:**
- `scoreboard`, `spreadplayers`, `debug`
- about 13 block items still panic on placing: pressure plates, trapdoor, fence gate, note block, jukebox, enchanting table, daylight sensor, tripwire hook, spawner, end portal frame (re-check after D210)
- sandbox tab completion

### D208 follow-up: the survivors (GCP; 28 mutants, 7 killed -> 21 killed)
The 21 survivors of the first GCP run (`oracle_cmds`, `oracle_cmds2`, `oracle_cmds4`, `oracle_fixes`; `oracle_cmds3` fails on Linux by one ulp of a thrown stack, so the mutants only it caught survived) are killed by six new scenarios, all captured on the GCP VM:
- `cmds5` = `cmds3`'s script without the one `/give @a` that differs on Linux, plus: the radius (4th positional argument) of `@a[x,y,z,r]` with two players apart, `/xp` tab completion, `/whitelist list` after a reload (a files directory; the saved-player count needs a `players/` directory), every game rule's default, every potion effect's name, the time packet with `doDaylightCycle` off at time 0, a burning primed TNT in the rain (the fizz, from its own Random, in a column where it rains) and a lightning bolt with `doFireTick` off. The stage replay did not compare the player's state (`pstate`); `stage::compare_pstate` does now, for `cmds5`, `cmds6` and `beds2`.
- `cmds6`: `/defaultgamemode` on a `force-gamemode=true` server resets the fall distance (the player is kept off the ground by a not-on-ground move packet).
- `fixes2` = `fixes` + a TNT that destroys the cart the pig rides and hurts a second cart without breaking it, a pig in a cart at rest, arrows into a stone and a wooden plate, a detector rail and a cobweb. `beds2`: a lone sleeper, `/time set 23999` in the tick the sleep timer reaches 100 (the night skip). `portal2pcmd`: selectors run by the overworld player while the other is in the Nether (`@a` reaches every dimension, a position or radius argument keeps to the sender's).

**Two real divergences found and fixed (bug for bug):**
- A pressure plate pressed or released played no click (`AbstractPressurePlateBlock.updateOutputState`: `random.click` 0.3 at `y + 0.1`, pitch 0.6 pressed / 0.5 released, after the neighbour updates).
- A mob that stands in a cart destroyed in the same entity pass boards it again (`MinecartEntity.push` does not look at `removed`); the tracker then looks up the removed vehicle's network id: `World::removed_network_ids` keeps it for the tick (the Rust tracker panicked).

**Survivors left (7), none observable:**
- `commands/mod.rs` `seed` + `singleplayer`: the oracle is a dedicated server, `singleplayer` is never true there (the sandbox's flag is outside the oracle).
- `commands/mod.rs` `scoreboard players` selector index: `scoreboard` answers "not ported", so the arguments are never used. Untestable until it is ported.
- `effects.rs` `health > max_health` -> `>=`: assigns `max_health` to a health that equals it.
- `projectiles.rs` plate (70) / detector rail (28) in an arrow's block-hit path: the arrow's box at that moment is the box the previous tick's `checkBlockCollisions` already used, so the same block was told then; the next call at the end of the tick follows. Mutating the match arm of the stone plate (70 -> 71) makes `rustc` 1.99 crash on `mc_serve` about one run in three, which is a compile error, not a kill.
- `projectiles.rs` cobweb `fall_distance = 0.0` on a stuck arrow: `Entity.checkBlockCollisions` sets it again at the end of the same tick, and an arrow's fall distance is never read.
- `vehicles.rs` `rider_remount`'s `riding_pitch_delta = 0.0` for a mob rider: the cart is removed in that call, the rider is let go at its next turn before `updateRiding` reads the delta, and boarding again resets it.

Evidence: `remote.py mutate tests/mutants/D208.py --test mc-server/oracle_cmds{,2,4,5,6} --test mc-server/oracle_fixes{,2} --test mc-server/oracle_beds2 --test mc-server/oracle_portal --vm gcp -n 12 -- --recheck --allow-baseline-fail`: 18 killed, 7 survived, 3 compile errors (a `rustc` ICE under load; the effect clamp 14 survived and was flagged flaky because its recheck hit one); rerun alone: 3 killed (help footer, saturation, cart boarding), the clamp survived again, the plate arm crashed `rustc` again. Final: 21 killed, 7 survived.

## D217: Placing the remaining block items (verified; a Haiku)
Pressure plates (4 kinds), trapdoors, fence gates, note blocks, jukeboxes, spawners, enchanting tables and daylight sensors now place through `block_item_use_on`:
- Plates need a solid top or a fence below.
- Trapdoors use `canBePlaced(face)`, with metadata from the clicked side and hit height.
- Fence gates need solid support and take their facing from the yaw.
- An enchanting table keeps the item's custom name.

Trapdoor support now counts stone and wooden slabs (vanilla `instanceof SlabBlock`); the port's check named a class that never matched.

Verified: `oracle_placeextra` (worldplaceextra, 60 ticks) identical; mutants 15 / 15 killed.

Open: command block (137) placement still panics.

## D218: (no entry written; the remote.py VM workflow cited as D218 is in docs/CLOUD.md)

## D219: Arrows against every mob kind, plate clicks, TNT-lit vehicle breaking (verified; a Sonnet; panic sweep)
**Found by the sweep of D203's open panics.** Of the listed "panics", most were stale: arrows on plates, tripwire and wooden buttons, a mob riding a struck boat or minecart, and a blast breaking boats and minecarts were already ported and matched the oracle. What really differed or panicked:
- **Arrow vs mob kinds.** `arrow_damage_entity` handled only a hand-picked set (zombie, skeleton, creeper, spider ...); a zombie pigman panicked and an enderman took the animal branch. All path mobs now go through `pathmob_take_damage_src` with the PROJECTILE damage flag (the monsters' walk target, the pigman's anger, the animals' flee).
- **Enderman** (`EndermanEntity.takeDamage`): a `ProjectileDamageSource` clears `attackedByPlayer` and teleports (up to 64 `teleport()` tries) instead of taking damage; it returns true on the first success. The arrow is not removed after hitting an enderman (it flies on).
- **Pressure plate click** (`AbstractPressurePlateBlock.updateOutputState`): `random.click` 0.3 at `(x + 0.5, y + 0.1, z + 0.5)`, pitch 0.6 on, 0.5 off, was never sent (the older plate tests did not compare it).
- **A TNT lit by a player breaking a boat or minecart** took the player out of the entity map while the broken vehicle's drops were added: the tracker indexed the missing player (panic). A copy of the player is hurt and put back.
- `random_ticks.rs`: asserts for pressed plates / tripwire / buttons were dead code (`tick_block` dispatches them first); replaced by the real calls.

**Tests** (golden captured on the GCP VM): `worldplates` (260 ticks), `worldarrowmobs` (140), `worldvehhaz` (160) identical. Mutants `tests/mutants/D218_hazards.py`: 13 of 24 killed; survivors are dead-code arms (6), 64 failed teleport tries (unobservable), a plate level of exactly 1, and the sound's x offset (equal at the packet's 1/8 resolution).

**Not done / open:**
- Arrow without a shooter (a dispenser) against a living mob still panics (`DamageSource.arrow(this, this)`: the arrow itself is the attacker, a non-living attacker the `Attacker` struct cannot express); a shooter that left the world panics too.
- A snowball / egg thrown at an enderman should teleport it too (ProjectileDamageSource); not ported, untested. A dispensed throwable hitting a non-animal still panics.
- An arrow vs an ender dragon part, creative-player arrows vs vehicles.
- A lone iron golem in a cell diverges from tick 6 (its Random), unrelated to arrows.
- The 12 older tests (`skeleton`, `protect`, `namedkill`, `wolves`, `naturaljockey`, `survival`, `death`, `furnace`, `cmds3`, `place`, `farmland`, `adventure`) fail on the VM with and without this change (Linux-captured goldens differ).
## D220: Why Linux goldens differed from Windows ones - the identity-hash stream and Linux JVM math (an Opus)
**Question.** On the GCP / Oracle VMs 224 of 283 goldens differed in size from the PC's and 18 tests failed in both
profiles. Tool: `tools/scripts/golden_diff.py SUITE A B` (sides `local`, `gcp`, `oracle`, `gcp:/dir`). Each machine
hashes its own golden record by record; only the hashes and per-token summaries of the first differing records travel.
Differences are bucketed: identity-hash (with stream indices), NaN sign, ulp, order, missing, path, other.

**Cause 1 - harness / JDK: the main thread's identity-hash stream (almost all of the differences).** HotSpot 8
(`-XX:hashCode=5`) draws identity hashes from a per-thread xorshift. The main thread is seeded by the VM's first
`os::random()` (1422014746 everywhere), so every recorded `System.identityHashCode` maps to its draw index
(`golden_diff.py` prints it). In every player suite the first recorded hash (the player's `attrhash`) is draw 177876
on Windows and 177877 on Linux: the Linux JDK makes one draw fewer on the main thread before the world is generated.
From there the tree-bin orders differ and the worlds drift apart (entities, chunks, packets).
- Proof: a Linux capture with one extra draw at the start of `ServerProbe.main` is **byte-identical** to the Windows
  golden for worldbowench, worldcreativeplace, worldcmds4, worldfixes, worldplaceextra and worldthrowarc. The
  insensitive worldticks / worlddefault stay identical. worldcmds3 then differs only in 2 `estate` records (cause 2).
- Intel (GCP) and AMD (Oracle) give the same goldens (180 of 182 common files identical): the CPU model does not
  matter. JVM flags, locale, encoding, line separator, paths, time zone and CPU count (`-XX:ActiveProcessorCount`)
  change nothing.
- A JVMTI agent (wrapping `Object.hashCode` / `System.identityHashCode` under `-Xint`, replaying the xorshift) listed
  every Linux draw with its stack. The platform-dependent JDK code on the main thread before world generation is the
  security provider list (`UUID.randomUUID` in `MinecraftServer.<init>`, BouncyCastle's `Security.addProvider` in
  `init`: Linux's `SunEntries` registers 3 NativePRNG services, Windows loads SunMSCAPI), plus NIO, logging and locale
  set-up. Which single Windows draw it is was not traced (no Java on the PC).

**Fix (probe harness only).** `ServerProbe.main` draws one identity hash first when not on Windows (`identityDraw`:
allocation + `identityHashCode` only) and checks that it is draw 111. A JDK build whose start-up draws differently
fails loudly instead of capturing silently different goldens. `-Doracle.noalign` turns it off; `-Doracle.hashperturb=N`
adds N draws (diagnosis). The Windows stream stays the reference, so **the existing Windows goldens stay valid** and
nothing needs re-capturing on the PC.
- Re-captured on GCP with it: worldadventure, farmland, namedkill, protect, protect2, throwarc, bowench, creativeplace
  and packets are byte-identical to the Windows ones. Their tests pass on GCP, and so do death, naturaljockey,
  skeleton, survival, wolves and the client throw test (20 of 23 run).
- Tried and dropped: aligning the stream to a fixed index (2^22) at the start of main plus running the platform JDK
  set-up on a helper thread. It is platform-independent by construction (perturbations of 1 to 5000 draws gave the
  same golden; no security / NIO frames were left on the main thread), but it changes every player golden on every
  platform: a full re-capture and a re-check of every scenario assertion. Kept in the D220 worktree history
  (169bb53c, 813bbb5b) in case the Linux rule ever breaks.

**Stale goldens (not platform).** Several PC goldens predate later probe changes that shift the stream (D161: a jar
class load or reflection on the main thread costs draws). worldfurnace and worldplace (2026-10-12), for example,
predate D150's `worldvillager` records (3 records, 5 draws). Re-captured with today's probe on either OS they differ,
and `oracle_furnace` (sent tick 257, one packet differs) and `oracle_place` ("the dirt was placed": the scenario
relied on the old world) fail on the fresh goldens. That is port / scenario work, not platform.

**Cause 2 - genuine JVM platform math (Linux HotSpot 8, Zulu 8.0.504).** Measured by sweeping the probe's 200000
`javaMath` inputs on both VMs (Intel and AMD agree bit for bit):
- `Math.sin` / `Math.cos`: x87 `fsin` / `fcos` at 64-bit precision for |x| < pi/4, fdlibm (StrictMath) otherwise
  (HotSpot 8's `MacroAssembler::trigfunc`, the same in the interpreter and C2). This model has 0 mismatches; 599 of
  the 10283 inputs inside pi/4 differ from StrictMath by 1 ulp. The Windows goldens match StrictMath at the sites seen
  (worldcmds3 tick 71, `PlayerEntity.dropItem`'s `Math.cos(var10)` scatter: Linux ...4b43, Windows and the port
  ...4b44).
- `float %` / `double %` with an invalid result: Linux gives the negative default NaN (glibc `fmod`: `+inf % 360` ->
  `0xffc00000`), Windows the dividend's sign (`0x7fc00000`; `mc_jvm::java_frem` follows Windows). Seen in math.golden.
- `Math.pow(x, 2.0)`: interpreted it differs from `x * x` on 44 of 200000 inputs (1 ulp); C2 compiles it to `x * x`.
  So it depends on the JIT state on Linux (javamath `jmath` powOk false). `Math.pow(2, y)` differs from StrictMath on
  about 10 % of inputs, deterministically.
- `Math.atan2` / `atan` / `sqrt` and MathHelper are identical (fdlibm, exact, tables).

Non-MathHelper call sites (server): sin / cos in LookAroundGoal, EnderEyeEntity, PlayerEntity.dropItem (scatter),
PrimedTntEntity, BoatEntity (3 places), MinecartEntity, Dimension (celestial angle, `cos(x * pi)`),
NetherChunkGenerator (cos table), LargeOakTreeFeature and StrongholdStructure; pow in NoteBlock (pitch),
EnderDragonEntity and LargeOakTreeFeature.

**Plan (`mc_jvm::java_math`, not implemented yet).** `sin`, `cos`, `pow`, `frem`, `drem` per target:
- `linux-x86_64`: the x87 model above (inline `fsin` / `fcos`; the |x| < pi/4 boundary pinned by a probe sweep at and
  around pi/4) and glibc's NaN sign for `%`.
- Windows: today's behaviour (StrictMath, the dividend's sign).
- The call sites above switch from `strict_trig` to it. A probe suite (`javamath2`: raw bits of sin / cos / pow / frem
  over sweeps and boundaries), captured per platform, pins it. `oracle_math` / `oracle_strict_trig` compare against
  the golden of the platform they run on (on Linux the javamath fact powOk is false).
- `Math.pow(x, 2.0)` stays `x * x` (C2): the interpreted 1-ulp cases cannot be reproduced without modelling the JIT.
- Expected to fix oracle_cmds3, oracle_math and oracle_strict_trig on Linux, and probably the Linux soak divergence
  (oracle_soak 300000, tick 32720, a skeleton's x). That soak golden was captured before this fix, in the Linux-stream
  world; it is being re-captured on the Oracle VM (see the ledger).

**Gate.** Once the player suites are re-captured on GCP with this probe, `remote.py verify` on GCP can gate pushes for
everything except the Linux-math tests (cmds3, math, strict_trig, possibly soak) until `java_math` exists, and
furnace / place / d172_nbt, which need the porter work above (they would fail on the PC too after a re-capture).

## D221: Placing every registered block id as a BlockItem (placeholder number; parallel agents; a Sonnet-class porter)
Brief items 1 and 3 were already done: the drop arms of hopper, dropper, jukebox, fence gate, enchanting table, trapped chest, weighted plates and daylight sensor exist and are covered by `oracle_mineodd`; custom names on placed containers are D193 (`oracle_namedcont`). The NOT_PORTED rows for them were stale (the sandbox client's named menus remain unported).
Real gap: `block_item_use_on` panicked for the 31 block ids whose item form is another id (bed 26, piston head 34, moving piston 36, fire 51, wire 55, wheat 59, lit furnace 62, signs 63/68, doors 64/71, cane 83, portal 90, cake 92, repeaters 93/94, April Fools chest 95, stems 104/105, wart 115, brewing stand 117, cauldron 118, end portal 119, cocoa 127, command block 137, pot 140, carrots 141, potatoes 142, skull 144, comparators 149/150), reachable with a /give of the block id. Now all place through the plain BlockItem path:
- `can_be_placed`: piston head / moving piston never; April Fools chest always; fire (solid top or flammable neighbour); doors (solid top, both cells free); crops and stems need farmland, wart soul sand.
- `onPlaced`: the lit furnace shares the furnace facing and naming; cocoa and skull take their yaw metadata; a named command block keeps its name.
- The April Fools chest (95) is added to REMOVABLE / PLACEABLE in world.rs.
Verified: `oracle_placeall` (worldplaceall, 70 ticks, 1325 packets identical), 33 clicks incl. refusals on wrong ground. Scenario lesson: clicks farther than 8 blocks from the feet are silently ignored by the server, so the grid keeps within 6 in x.
Not done: the sandbox client's named-container menus (client/src/game.rs).
Mutants (tests/mutants/D221_placeall.py, GCP): 10 killed; survivor: the door height limit `y >= 255` (needs a click at y 254; the scenario's floor is at the surface, an equivalent-looking boundary left untested, listed as follow-up); one mutant dropped the use of `top_free` and failed to compile (unused variable lint), so the upper-cell check is not mutation-covered either.
## D222: mc_bot protocol bot and the first live mc_serve soak with players (a Sonnet)
**What.** `mc_bot` (`crates/mc-server/src/bin/mc_bot.rs`): N offline players that log in over the real protocol (key exchange, no session server), tick at 20 Hz, walk, chat, run commands (`/gamemode`, `/tp` high up, `/kill`, `/give`, `/time`), dig / place, attack mobs, and respawn after every death. Results and rerun recipe: docs/SOAK_SERVE.md.
**Why.** The 48-minute soak had no players, so no mob spawning, AI, combat or death path ran. A respawn panic had reached a real user.
**Decisions.**
- The bot has no world model: it falls with gravity until the server corrects it. Cheaper than parsing chunks, and it exercises the server's move validation; the price is "Flying is not enabled" kicks (kept: they exercise the disconnect paths).
- Three panics found in about 1500 deaths over 7 runs, all fixed with regression tests (`dead_quit`, `arrow_gone_shooter`): a viewer without a connection in the trackers (quit while dead; several players leaving in one tick) and an arrow whose shooter left the world. For the tracker, vanilla leaves such a viewer in the set and sends to a closed handler, so skipping it (and dropping it when a dead player quits) is not observable; for the arrow, vanilla keeps the shooter object, so its last position and name are used (as D-thrown / fireball code did).
- Alternatives: let the tracker panic keep surfacing (rejected: one stray disconnect would stop a hosted server); parse chunk data for ground (rejected for now).
**Open.** An arrow shot by a player who has left still panics; the kick rate against the original server is unchecked; the `/tp` console line prints `%.2f` unsubstituted.
**Verified.** Bot soak: last build `b4203d1` ran 35 min with 6 bots, no panic, clean stop. Tests via `remote.py test --vm gcp`: see the commit messages; the full regression run is in the report.

## D223: The wither (verified; an Opus; the number is a placeholder: several agents run in parallel, the coordinator renumbers)
**Ported** (`world/wither.rs`, hooks in `mobs.rs`, `nether_mobs.rs`, `explosion.rs`, `targets.rs`, `golems.rs`, `effects.rs`, `entity_nbt.rs`, `mc-server/src/tracker.rs`):
- `SkullBlock.trySpawn` (placing the third wither skeleton skull on soul sand in a T): both orientations and the three windows, the no-drop mark (metadata 8), the ten blocks cleared (flags 2), the wither at the right spot and `bodyYaw` (90 for the z-axis T only), `onSummoned()` (220 ticks, a third of the health), the 120 particles' `World.random` draws, the seven neighbour updates. Difficulty 0 builds nothing. The row of NOT_PORTED.md is closed.
- `WitherEntity`: the goal AI (swim, `ProjectileAttackGoal` 1.0 / 40 / 20, wander, look, revenge and an `ActiveTargetGoal<MobEntity>` with the non-undead filter = `TargetGoal::ActiveNonUndead`), `mobTick` (the vertical damping and climb, the pull towards the first head's target, the yaw), `serverTickAi` (the 220-tick countdown with the heal of 10 every 10 ticks and the explosion of power 7 + global event 1013; then the side heads: cooldowns, the charged shots at hard enough difficulty, the target search with its `Random` draws, the skull from head `h + 1` (an off-by-one of vanilla: heads 2 and 3 shoot), the first head's target, the block breaking countdown, the regeneration), `takeDamage` (refused when invulnerable, drowning, summoning, an arrow at half health, a non-player undead attacker; the countdown of 20 and the charged counters + 3), armour 4, `addStatusEffect` / cobwebs / falls ignored, `checkDespawn`, drops (a nether star), xp 50, NBT (`WitherBoss`, `Invul`), the tracker (AddMob 64, range 80 / interval 3 / no velocity sync, synced data 17 to 20), the particle arguments' `Random` draws.
- `WitherSkullEntity`: a `FireballEntity` with `wither` / `charged` (drag 0.73 charged, no collision, `takeDamage` false so the explosion does not mark it damaged), the hit (8 damage as the shooter's mob attack, the shooter heals 5 on a kill, the wither effect 10 / 40 seconds at normal / hard, power 1 explosion with the charged blast resistance cap 0.8 but for bedrock and the end blocks), NBT (`WitherSkull`), spawn object type 66 with the acceleration.
- **Not in 1.6.4 (checked in the decompiled sources):** no wither achievement, no sound or event on its death. The side heads' angles (`sideHeadYaws` / `Pitches`) only feed the renderer: unobservable on the server, ported all the same.

**Found on the way, fixed:**
- `LivingEntity.getLastAttacker()` is the `DamageTracker`'s initial attacker (the player with the biggest single hit if it is at least a third of the biggest hit of any living attacker, else that attacker), then the attacking player, then the attacker. The port used the last two only: a mob a wither skull hurt for 8 and a player shot for 2 gave the player a kill statistic the original does not send. `LivingBase::record_damage` / `initial_attacker` (mobs only; the player's own tracker and its death messages are not touched).
- A ranged attack goal keeps its target after it died and was removed from the world (the navigation still runs): the port panicked ("a ranged attack's target that left the world is not ported"), also for witches, snow golems and skeletons. `World::removed_bodies` keeps the body (position, eye height, box bottom, width) a removed living entity had; `target_body` falls back to it.
- The explosion marked a small fireball / wither skull in its box as damaged (`Entity.takeDamage`); their `takeDamage` is false.
- `DamageFlags::arrow` (the wither refuses arrows at half health; thrown snowballs and eggs are not arrows).
- `mob_deal_damage` handles bats, crystals, minecarts, boats, hangings, falling blocks and primed TNT (as the explosion's arms do). Untested: a skull's direct hit on any of them.

**Deviations that stay (not ported, avoided by the scenarios):**
- `Vec3dPool` reuse: the explosion's per-player velocity vector comes from the world's vector pool; `Vec3d`'s constructor turns a -0.0 component into 0.0 but a reused pooled vector does not (`subtract`), so a player whose blast density is 0 gets -0.0 or 0.0 in the `ExplosionPacket` depending on the pool's high-water mark. The port always sends 0.0. `oracle_protect` on the VM differs in an `ExplosionPacket` at tick 282, perhaps for this reason (not checked). The wither scenarios keep the player where it has a non-zero velocity (creative, in the open) or out of reach.
- A player whose health went down and up between two metadata sends: the original's data entry stays dirty (a packet with the same value); the port's tracker compares values and sends nothing. The fight scenario heals only when the health did not change in the tick before.
- A kicked player (`Flying is not enabled`: 80 move packets without a block under it): the original's disconnect releases the item in use (a drawn bow shoots an arrow); the port's does not. The fight scenario puts bedrock under the player.

**Tests** (goldens captured on the Oracle VM, Linux):
- `oracle_witherbuild` (`worldwitherbuild`, 780 ticks, a creative player; six T shapes: three summon a wither in both orientations and three windows, one complete T at peaceful, two decoys with a skeleton skull in the middle; the wither hit during its summoning; sand above the skulls falls; two groups of animals die to the explosions or the skulls; charged skulls after a long time without targets; the saved NBT of the first wither three times, read back and written again) and `oracle_witherfight` (`worldwitherfight`, 380 ticks, hard difficulty; an iron-armoured player with a Smite sword and a bow; arrows that hurt and, at half health, bounce; hits 19 ticks apart; blocks round the wither that its block breaking takes or spares; the wither's death with the nether star and the experience; the saved NBT of the wither and of a skull): the packets of the connection and every entity's state, with its `Random`, identical.
- Mutants `tests/mutants/D223_wither.py` (118, from `mutgen.py`): 95 killed, 23 survived (VM, `-n 8 --recheck`, 0 flaky). Survivors explained: the side heads' angles and head 1's height (client-only, 9 mutants); `get_int("Invul")` default when the tag is missing; the 11th target candidate (`tries <= 10`); easy difficulty gives a 0-tick wither effect (`duration > 0`: no easy-difficulty skull hit in the scenarios); a drowning wither (no water in the arena); a hit that comes when the block breaking countdown stands at exactly 1 (`<= 1`); the skull's box 0.3126 (no grazing hit); `vy < 0.1` (a climb speed between 0 and 0.1); two neighbour-update list entries whose neighbours are inert; the metadata 9 instead of 8 (the same no-drop bit); the extra window `dz` 1 (cannot contain the placed skull); the lava branch of a skull's burning; the large fireball's `ExplosionPower` tag (`oracle_entity_nbt` covers it); `nid > 1` (no entity has network id 1 here); a bat or a player as a non-player attacker (unreachable).
- Regression (VM, `testpar -p mc-server -p mc-core --no-doc`): the same tests fail as before this change (the known Linux-golden failures plus the suites whose goldens are not on that VM).

**Open:** a skull hitting a large fireball (panics); a wither read from a chunk (its skulls lose their shooter: the hit panics); `WitherBoss` in a mob spawner; the wither in the Nether / End (portals); riding (`startRiding` is a no-op in vanilla); the skull's flight through lava; a wither on easy difficulty; the client does not draw it.

## D224: Arrows without a shooter, throwables vs endermen, arrows vs dragon parts and vehicles (verified; a Sonnet; panic sweep, D219's open list)
**What the live server could hit.** A dispenser's arrow (no shooter) against any mob or player panicked, so did an arrow whose shooter had left the world, a snowball / egg / bottle from a dispenser against a zombie, skeleton, ..., an arrow against a part of the ender dragon (the pseudo id is not in the entity map), and a creative player's arrow against a boat or minecart.
- **`Attacker.living`.** `DamageSource.arrow(arrow, shooter)` is `new ProjectileDamageSource("arrow", arrow, shooter == null ? arrow : shooter)`, so a dispenser's arrow is its own attacker, a NON-living entity. `Attacker` (and `PlayerDamage::Arrow`) got a `living` flag, false only for that case; everything keyed on `instanceof LivingEntity` follows it:
  - `LivingEntity.takeDamage`: `setAttacker` (and `VillagerEntity.setAttacker`) does not run; `playerHitTimer` / `attackingPlayer` only for a player; the knockback and the swing point away from the ARROW's position; the wolf halves the damage only for `!(PlayerEntity) && !(ArrowEntity)` (so a dispenser's arrow, like a player's, is not halved); `die`: `ZombieEntity.onKill` is not called, no kill score or stat.
  - `MonsterEntity.takeDamage` makes the attacker the WALK target: the arrow. Its consumers cope (the old AI tests `isAlive`, the pigman's speed boost follows `walk_target`); `ZombieEntity.takeDamage`'s reinforcement call reads `getWalkTarget() instanceof LivingEntity` and `getAttacker() instanceof LivingEntity` - both false, so on hard no `nextFloat()` is drawn (it is for a living attacker).
  - A player hit by one: `setAttacker` is not run, the damage tracker's record is not a mob's (not "in combat with a mob", never the best attacker), and the death message names `Entity.getDisplayName()` of the arrow: the translated key, "arrow" (verified in the golden; the tracker's spawn packet for such an arrow carries its own network id, as `TrackedEntity` has it).
- **A shooter that left the world** is still the arrow's object: at its last position (`removed_positions`), named as it was (`removed_names`, kept for mobs and players), `player` when it was one. A villager killed by such an attacker, and a gone player shooter's other effects, panic ("not ported").
- **A blaze's dead walk target** (found by this test, not part of the brief): `BlazeEntity.updateAITasks` reads the target's `y` and `getEyeHeight()` BEFORE `MobEntity.updateAITasks` clears a dead target, so for one tick it reads a dead object (the arrow that hit it, a shooter that left): the position and eye height of removed entities are kept now (`removed_eyes`) and the blaze uses them. Before, the blaze skipped the boost.
- **Throwables** (`thrown_damage_entity`): `DamageSource.thrown` is a `ProjectileDamageSource` (setProjectile), so an enderman teleports instead of taking it (`attackedByPlayer` cleared; from the player's snowball and egg and from a dispenser's); every path mob goes through `pathmob_take_damage_src` with the thrower (none when dispensed) as the attacker; a bat, a minecart (a creative thrower breaks it, like a boat) are handled; before, a dispensed throwable against a non-animal panicked and a bat hit `unreachable!`.
- **Dragon parts.** The arrow loop now sees the parts (`EnderDragonPart.hasCollision()` true, their own boxes); a hit goes through `EnderDragonEntity.takeDamage(part, source, amount)` (true always: the arrow is removed, no stuck arrow, the dragon turns away; only a PLAYER's arrow goes on to `damageDragon`, a part but the head taking a quarter plus one). A burning arrow against a part, a throwable against a part: "not ported".
- **Vehicles.** The shooter (a copy of it, put back) is the attacker of `boat_take_damage` / `minecart_take_damage`: a creative player's arrow breaks it at once with no drop, riders put back on it.

**Tests** (goldens captured on the GCP VM, deterministic; the old goldens had `spawn-animals false`, which removes every animal at its first tick - ServerWorld.tickEntity - so all the new suites run with it true): `worldarrownoshoot` (140 ticks: 19 kinds of mobs in 1x1 holes, hard difficulty, waves of no-shooter / ghost-shooter / skeleton-shooter arrows, kills, the player hit and killed), `worldarrowlone` (130: a player killed by dispenser arrows alone), `worldthrowmobs` (130: dispensed snowballs and eggs into 18 cells incl. a bat, a minecart, a boat; the player's own throws at two endermen, a minecart and a boat), `worldarrowveh` (150: creative, survival and dispensed arrows against six vehicles x three), `worlddragonarrow` (200: 29 arrows at the dragon's seven parts, player-shot and dispensed) identical. Mutants `tests/mutants/D224_arrows.py` (+ `D224_retry*.py` for the builds that hit a thin-LTO ICE on the VM, a VM disk/concurrency artefact): 30 of 48 killed; the 18 survivors are explained below (a first run against the earlier 3x3-cell scenarios killed 18 of 44: the arrows and snowballs missed the mobs that wander in a 3x3 cell, which is why the cells are 1x1 now).

**Survivors (explained):** the unload path of `note_removed` (needs a chunk unloaded under a shooter), the player eye height 1.62 of a gone player (a blaze whose target left as a player), `VillagerEntity.setAttacker` and `ZombieEntity.onKill` (no village / a zombie never shoots), the shooter-in-`<5` ticks boundary and a burning arrow against a part (no scenario), `p.living.attacker` of a player (read only after the tracker, which always has the record), the copy of the shooter that is put back (differs only when the shooter rides the broken vehicle), the redundant attacker clause of `nonliving` / the attacker fallback in `zombie_reinforcements` (the walk target already is the attacker), `bypasses_armor` of a dispensed throwable and of the bat's damage (only a silverfish reacts, and the silverfish evades the 1x1 hole), the eye height of a non-living gone target (0.0) for the blaze.

**Not done / open:**
- A burning arrow against a dragon part, a throwable against a dragon part, a villager killed by a gone attacker: panic.
- Zombies and pigmen hit by a living shooter (a skeleton) call for help and retaliate: the first version of the skeleton wave hit them and the pigman's Random diverged at tick 72 (the later waves hit the same cells with dispenser arrows). Not investigated (HurtByTarget with `callForHelp` across the zombie / pigman classes?); the wave now skips the odd cells.
- The old `enddragon` / `endenter` goldens on the VM were recaptured by another job during this work (`enddragon` has a corrupt line 48411 and `endenter` fails at tick 13 on the scheduled ticks): not related to this change.
## D225 (placeholder number; several agents run in parallel): things that left the world (verified on the oracle; a Sonnet)
**The Java object stays.** A goal, a village, a fireball or a dragon that holds a removed mob or player holds the *object*: `isDead`, health, box, eye height and the position of its last tick are still there. The port kept only the id, so nine sites panicked ("X that left the world is not ported"). Now `World::ghosts` keeps a clone of every player / mob / bat that leaves the entity map (`remove_entity_now`, the mid-pass removal, the chunk-unload removal; bounded at 2048, the oldest quarter dropped) and `World::entity_or_ghost(id)` (+ `_mut`) reads the map first, then the ghost. It replaces main's `removed_bodies` (D223): `target_body`, `entity_alive` (so a chunk-unloaded entity is still alive, one that was `setDead` is not), `player_state`, the mate / follow-parent / tempt / pet-owner / villager-mating / follow-golem / enderman-walk-target / village-attacker / dragon-target / fireball-shooter lookups all go through it. A respawned player's old object is moved by the respawn teleport (`set_ghost_position`, already there); a player that changed dimension is the same live object at the scaled coordinates (`ghost_changed_dimension`, frozen at the change: its later moves are not followed; not oracle-tested).
- **A quitting player** stays in the entity map flagged removed (D193), so those cases were never ghosts; the new tests confirm the behaviour.
- **A fireball without a shooter** (a dispenser's) is `ProjectileDamageSource("onFire", fireball, fireball)`: the fireball itself is the attacker, not a living one: no `setAttacker`, no revenge target, the knockback away from it. A player or another fireball hit by one still panics (the "onFire" death message).
- **Fireballs die with their shooter** (`FireballEntity.onUpdate`: shooter dead), so "a fireball whose shooter is gone" only happens for a shooter that left without `setDead` (chunk unload).
- **Siege zombies**: `VillageSiege.findSpawnPos` builds the position and returns null, always, so `initSiege` never sets `zombieCount`: the panic is now an `unreachable!`.
- **Mate removal**: `VillagerMatingGoal` never checks the mate is alive, so a mate killed mid-mating is walked to, looked at and *bred with* (its `mating` flag stays up): ported (baby at 365 in `worldleftvillager`).

**Tests** (goldens captured on the GCP VM; scenario files `ScenarioLeft*.java`, suites `worldleft*.json`): `oracle_left` (creeper whose target quits / dies and respawns, snow golems whose zombie is removed, ghasts removed after their fireballs, enderman whose creeper exploded, cows whose mate is removed, wolf whose owner dies and respawns, ocelot tempted by a player who dies, shooterless fireballs on five mob kinds), `oracle_village::village_left_mate`, `oracle_golems::leftgolemfight / leftgolemlook` identical; full `-p mc-server -p mc-core` run: only the known Linux-golden failures. `oracle_enddragon::leftdragon` is **ignored**: the player dies in the End and respawns; the overworld's pending scheduled ticks differ at tick 83 (47 vs 40), before any dragon stale read (a death in the End has no other test).
**Mutants** (`tests/mutants/D225_left.py`, `D225_left2.py`; 31 + 11): killed the ghost insertion and position moves, the removal-site burials of the mid-pass path, the non-living fireball attacker, the golem look read, the villager mate write, the ghast shooter position. Survivors, explained: the eviction bound (GHOST_LIMIT, the order list: unobservable below 2048 ghosts), `removed_positions` in `remove_entity_now` (a fallback for arrow code), the chunk-unload burial and `entity_alive`'s ghost read (need a held reference to an entity whose chunk unloaded; no scenario), the attacker's y (knockback uses x, z), `entity_network_id`, writes to a ghost nobody reads again, ids are unique so map-first vs ghost-first is equivalent, the player-shooter fireball attacker (no player-shot fireball in the oracle). **Weak**: `AnimalBreed` continuing with a removed mate (`||` mutant) survives `leftmate` (the cow keeps its path either way; only unobserved Random draws differ).
**Open**: dimension-change ghost motion; player / fireball victims of a shooterless fireball; a village attacker that leaves between two village ticks (unreachable except by chunk unload); the End death/respawn divergence above.

## D226: The scoreboard (placeholder number; several agents run in parallel; a Sonnet-class porter)
Ported `Scoreboard` + `ServerScoreboard` (one type: the server is the only user), `ScoreboardObjective`, `ScoreboardScore`, `Team`, the five criteria, `SavedScoreboardData`, packets 206-209, `/scoreboard` (all forms, errors, tab completion), the criteria hooks, team friendly fire, team prefix/suffix in names, the `score_X[_min]` and `team` selector arguments, `data/scoreboard.dat` in `mc_serve`.

**Where it lives.** `mc-core/src/scoreboard.rs` (model, NBT, packet queue `out`), `world/sb.rs` (hooks), `World.scoreboard` (shared by the dimensions through `SharedStatics`, like vanilla's one `ServerScoreboard`), `mc-server/src/commands/scoreboard.rs` (command, suggestions, packet conversion). Packets go `Scoreboard.out` -> `World::sb_flush` -> `EntityEvent::Scoreboard` + `World.scoreboard_packets` -> every player (`PlayerManager.sendPacket`). The join packets are `PlayerManager.updateScoreboard`.

**Java order is kept** by `JavaHashMap`: objectives and teams by name, owners, team members, the `HashSet`s in command replies, the criteria names in the `wrongType` message. The inner `Map<ScoreboardObjective, ScoreboardScore>` is keyed by the objective's identity hash code (no `hashCode`): the oracle records each (`objhash`), the port replays them (`Scoreboard.hash_hints`); a live server makes hashes up. The selector's argument map is a `HashMap` too (`selector::Args`): it decides which `getScore` calls happen (`getScore` creates the 0 entry: visible in `players list` and in the file).

**Quirks kept:** `ServerScoreboard.setDisplayObjective` (old objective still in another slot: a display packet with the NEW objective; then start/stop); `removeObjective` clears its slots through that virtual call; a team colour is checked as `var6 == null` (an unknown name is a `NullPointerException` -> `commands.generic.exception`; `bold` etc. are accepted); `option` reports the lower-cased option name; joining a team that does not exist takes the member off its old team (packet 4) and then fails; `teams leave` throws after its success message; `players add` takes min 1; selector `score_` alone is no score; `canAttack` is `PlayerEntity.canAttack` with `this` = the VICTIM for blows (`ServerPlayerEntity.takeDamage`) but the SHOOTER for arrows; a tamed pet has its owner's team (`RevengeGoal`: `!isInSameTeam`); the `health` criterion runs when health+absorption differs from `completeHealth` (`Float.MIN_VALUE` at login and at respawn).

**Display names** (`PlayerEntity.getDisplayName`): join / leave / chat / death messages and the `/say` selector text; a damage record keeps the attacker's display name as it was when the damage was taken.

**Tests (GCP).** `oracle_sboard` (every command, error, slot combination, the join packets, selectors, 47 tab completions, `scoreboard.dat` written, read back and re-written by a plain `Scoreboard`, the saved data's dirty flag per tick), `oracle_sboard2` (kills, absorption, health, `/kill` + respawn, friendly fire off/on for blows, another team, chat / death / leave names), `oracle_sboard3` (arrows and the shooter's team), `oracle_sboard4` (tame wolves and teams). The stage driver learned `p2health`, `p2at`, `p2quit`, `objhash`, wolf `mobat`, and follows a respawned second player by its connection.
`tools/scripts/check_scoreboard_export.py`: mc_serve's `scoreboard.dat` loaded by the original server, listed, changed, saved again.

**Panics:** NOT_PORTED.md "Scoreboard". `WolfEntity.shouldAttack` between two players is now ported (it panicked).
**Open:** `/spreadplayers` (uses teams) stays unported; the original client's GUI could not be run on the headless VM (the packets are byte-identical to the original server's).

**Mutants** (`tests/mutants/D226_scoreboard.py`, 157 from mutgen on the first commit, GCP, all four tests): 130 killed, 25 survived, 2 did not compile. A second list (`D226_scoreboard2.py`, the survivors the new scenarios were written for: dirty flag, early empty dump, the 16/32 limits, every colour, `score_`, selectors in display names, wolves) killed 13 of 18. Left, none observable: `onObjectiveUpdated` of a displayed objective and `stopDisplayingObjective` in `onObjectiveRemoved` (no command renames or can leave an objective displayed in no slot), `acting_player_names.pop()` (the stack is searched by id), the identity-hash generator, `alive`, `_ => false` of a boolean read that is guarded by `contains`, the `-1` of an unknown slot, `Thorns{player: true}` in `attacker_is_player` (the blow's check precedes it and both read one team's flag), `complete_health` reset constant, and in the binary `save_scoreboard` / its dirty flag / the console chat line (checked by the export script, not by a test). `pet_in_same_team` for an untamed pet and for a non-wolf mob has no scenario.
**Evidence:** `oracle_sboard`..`oracle_sboard4` identical; regression `-p mc-server -p mc-core` on GCP: 349 passed, 4 failed (furnace, place, cmds3, math: the known Linux-golden failures); `check_scoreboard_export.py` OK on GCP.

## D227: Fresh-golden failures on the PC - the pickup's menu update, and three scenarios that relied on the old world (a Sonnet)
Four tests failed against the fresh PC goldens (verify of a746b35).
- **oracle_furnace (port bug).** `ServerPlayerEntity.sendPickup` is `super.sendPickup(...)` followed by `menu.updateListeners()`;
  the listener also sends a furnace's / brewing stand's properties (`onDataChanged`). The port ran the slot part only
  (`Pickup` event in `tracker.rs`), so the experience orb picked up in `tickPlayer` (network phase, after the furnace's block-entity
  tick) sent its cook / fuel properties one tick late, after the `Collect` packet instead of between it and the XP packet (tick 257 and 461
  of `worldfurnace`). `EntityEvent::Pickup` now also runs `furnace_properties` / `brewing_properties` on the player as it was then.
  The stale golden never had an open furnace at a pickup.
- **oracle_place (scenario).** The port was right: in the fresh world the dug dirt fell into a gap beside the dig column, so the player
  never picked it up, held nothing, and the placement was refused in the original too (`103` slot packet empty, the block change
  back to air). The probe's "place" variant now (a) picks a dig column with a flat 3 x 3 floor of solid blocks and open air
  above (offsets up to 4 away), (b) walks the player to the middle of the hole and down into it when the item lies lower than its
  feet (`walkToDrop`), (c) places on the first free spot near the start that the player is not standing in. Recaptured; the dirt
  is picked up and placed. Other variants using `walkToDrop` (dig, pickup) are unchanged unless their drop lies in a hole.
- **oracle_witherbuild (scenario).** A charged skull needs a side head idle for 16 shots (10 to 19 ticks each) with no target. The
  second group at 320 left a pig at a spot the withers could not hurt, so targets lasted until about 570 and the 780 ticks ended
  just before the first charged shot. The second group has one pig fewer; recaptured; a charged skull is fired in the window.
  (Still luck-dependent on the world and RNG: a different JVM platform could shift it again.)
- **mc-net/oracle_packets.** `oracle/golden/packets.golden` was missing from the fresh golden directory (the full recapture had not
  produced it); `oracle.py packets` re-created it and the test passes, no port change.

## D228 (placeholder number: several agents run in parallel) - play-test 2, Q1/Q2: menus over menus, books, anvil names, mob damage, entity portals

**What:** (1) `open_beacon`, `open_anvil`, `open_enchant_table`, `open_brewing_stand`, simple containers, trader no longer panic when a menu is open: vanilla's `openXxxMenu` only `incrementSyncId`s and replaces `menu` (no `onClose`: a crafting grid's items are lost, a chest keeps its viewer count, the cursor stays); only chests close the old menu first. The player's own menu's sync flag (`own_synced`) is saved only on the first replacement. (2) Book and quill: `BookAndQuillItem`/`WrittenBookItem.startUsing` do nothing on the server (`openEditBookScreen` is empty); `MC|BEdit` puts the payload's `pages` into the held book and quill, `MC|BSign` puts author (the player's name), title, pages and turns it into a written book; every invalid payload (unreadable item, no tag, a page over 256 characters, a title over 16, no author, wrong ids, empty hand: all exceptions caught in vanilla) changes nothing. (3) Anvil rename to the item's default name: `default_hover_name` = `Item.getName(stack)` from the recorded English names (`item_display_names.rs`, moved to mc-core; potions, spawn eggs, heads with an owner and written books via the generated `lang_names.rs`, `tools/scripts/gen_lang_names.py`). The "enchanted book does not apply" report could not be reproduced: 22 book/item pairs of `anvil2` are identical to the original (see Open). (4) `FallingBlockEntity.takeFallDamage` and the dragon's `damageMobs` go through the kind's own `takeDamage` chain (`pathmob_take_damage_src`, bats, boats, minecarts, crystals). (5) Entities through portals: `Entity.changeDimension` for thrown entities, arrows, orbs, boats, minecarts and rockets (the portal step in their base tick; a throwable's ray hitting a portal block is `onPortalCollision`, not an impact; the rest of the old object's tick runs in the destination: `resume_after_portal`), and for any entity touching an end portal block in its move (`queue_end_portal_change`, `transfer_to_end`: the End's forced spawn point (100, 50, 0) with the yOffset added twice, the End's `PortalForcer`, a copy from the NBT). Falling blocks and primed TNT have no base tick: a nether portal only sets `inPortal`. (6) `EndPortalBlock.onAdded` outside the overworld removes the block (`world.removeBlock`): placing one in the Nether leaves nothing (oracle: id 0 right after the set, flags 2 and 3).
**Vanilla quirks kept (found by the oracle):** a falling block read from NBT (`new FallingBlockEntity(world)`) is 0.6 x 1.8 with yOffset 0, so a sand block that went through an end portal lands half a block lower; `Entity.changeDimension` is a no-op for an entity already removed (a minecart meets the portal twice in one tick); a position/angle that became NaN goes back to the tick's start (`World.tickEntity`): an arrow that arrives with zero velocity on the End platform divides 0/0 in `onHit` and survives this way; a firework rocket saves its pitch; the portal's `PortalBlock.onEntityCollision` needs no vehicle and no rider.
**Oracle scenarios** (`oracle/java/server-src/oracle/Scenario<Name>.java`, suites `world<name>.json`, tests `oracle_<name>.rs`): `overopen`, `book`, `anvil2` (57 pairs/renames), `anvilmobs` (23 mob kinds under an anvil), `enddragonmobs`, `nethertransfer3` (snowball, pearl, potion, xp bottle, egg, arrow, orb, boat, minecart, rocket, falling sand; two end portal blocks set in the Nether), `endtransfer` (item, pig, orb, boat, minecart, rocket, falling sand, TNT, arrow).
**Open / client side:** /summon does not exist in 1.6.4 (no `SummonCommand` in the reference): the unknown-command reply is what the server and the sandbox give, no crash found. Triple-click storage / breaking a chest with items after a reload: no server panic found (`menu.rs` crafting `not ported` aside); probably the client slice. The Java iron golem in a 1 x 1 shaft draws different random numbers (suffocation) than the port: not in `anvilmobs`. Client needs: the book edit/sign GUI (send `MC|BEdit`/`MC|BSign`), rendering of the transferred entities. `MC|AdvCdm` still panics. Item 8 and the "enchanted book" report are unreproduced.

**Also:** the old rocket's tail after an end portal change runs in the End after the copy was added (its launch sound is sent twice); the tails of the other kinds (TNT fuse, a mob's friction, ...) are not run.
**Mutants** (`tests/mutants/D228_*.py`, mutgen from the slice's commits, GCP, `--recheck`, 0 flaky): menu 2 of 2 survived (both in `open_chest`'s `slots` count, an upper bound of the tracking vector: unobservable), book 12 of 12 killed, anvil names 9 of 12 killed (survivors: `potion.wither` is no brewable potion; the keys of ids 17 and 42 give `entity.<key>.name` either way), mob damage 7 of 12 killed (survivors: a bat under the dragon survived the added bat, the boat and minecart arms under an anvil: a 1.5 wide boat does not fit the one-block shaft), thrown 9 of 11 killed (survivors: `!empty_for_missing`, a client-world guard, and the vehicle/rider check of `on_portal_block_collision`: no ridden entity meets a portal in the scenarios), end portal 9 of 11 killed (the TNT `move_entity_ex(.., true)` argument and `_ => hurt = true` mark a TNT damaged: no TNT is burnt in the scenario).
**Evidence:** `oracle_overopen`, `oracle_book`, `oracle_anvil2`, `oracle_anvilmobs`, `oracle_enddragonmobs`, `oracle_nethertransfer3`, `oracle_endtransfer` identical (GCP); regression `-p mc-server -p mc-core` on GCP before the last scenario additions: 378 passed, 5 failed: math, furnace, place, cmds3 (the known Linux ones) and `oracle_witherbuild` (packets identical, but its own coverage assertion "0 charged skulls" fails on the VM's golden: not touched by this slice, to be checked against a fresh golden). clippy `--release -p mc-core -p mc-server --all-targets -D warnings` clean.
## D229 (placeholder number; several agents run in parallel): client crashes of play-test 2 - respawn in a new world, dimension change, skull helmets, chests (verified on the screenshot oracle; a Sonnet)

**Biome of a world with no chunk source / no chunk.** `Dimension.biomeSource` is part of every world: the Nether's and the End's are `FixedBiomeSource(Hell / Sky)`, the overworld's the layered `BiomeSource`. `World::get_biome` panicked ("getBiome needs the biome source (no chunk source)") for a client world (no `ChunkSource`) and used the *overworld's* layers for the Nether and the End. `biome_from_source` now answers the fixed Hell (8) / Sky (9) there and, for a client's overworld, builds a `BiomeSource` of **seed 0** (`new ClientWorld(.., new WorldSettings(0L, ..), ..)`: the client never knows the real seed) on first use. In a client world (`empty_for_missing`) a missing chunk is the shared `EmptyChunk(world, 0, 0)` (`ClientChunkCache.hasChunk` is always true, `getChunk` answers `empty`): its `getBiomeAt` asks the source for the column of **chunk 0** with the same local coordinates and keeps the answer in the one shared 256-byte array, so every missing chunk answers that (kept: `empty_biomes`); `getPrecipitationHeight` of it is -1 (was "chunk 17,12 not loaded (would be loaded/generated)", the respawn point of the report, hit by the rain / wetness paths of the new empty world after the `Respawn` packet). Tests: `mc-core/tests/client_world_missing.rs`. The server (`mc-server/tests/end_void_death.rs`: a player fell out of the End at chunk 17,12 by position packets, died, respawned; and died on the platform) did not crash; the live run (`mc_serve` + client, rain) did not either with the fix - the original panic could not be reproduced on the old code, the two messages are explained by the paths above.

**Portal step.** `Entity.baseTick`'s portal block is `if (!world.isMultiplayer && world instanceof ServerWorld)`: a client of a server has none of it (no counting, no cooldown tick, `inPortal` stays). New `World::is_multiplayer` (set by `client_world`) skips it in `player_base_tick`. On the server / in the sandbox the hoisted step is unchanged; a step the caller did **not** hoist (the flag raised between the hoist and the base tick) no longer panics ("a player changing dimension outside the server's tick is not ported"): `portal_change_pending` is set and the sandbox carries the change out after the tick (the rest of that tick runs where it began - the one divergence from vanilla, which changes mid-tick); `mc_serve` asserts it never happens (its hoist covers every case so far). Tests: `mc-core/tests/portal_pending.rs`. The sandbox could not be made to hit the old assertion by script (portal, End exit, void death all fine); the cause in the user's run is not pinned.

**Chunks of the old dimension stayed drawn.** `WorldRenderer::reset_window` (the server game's `Respawn` into another dimension) and the old sandbox swap kept (or leaked) the compiled sections; the new `WorldRenderer::clear_world` frees every display list, empties `sections` and starts the window over (`Minecraft.setWorld` -> `renderGlobal.setWorldAndLoadRenderers`); both paths use it (the sandbox no longer re-uploads the atlas on a swap).

**Skull helmets.** `PlayerRenderer.renderMore` / `UndeadMobRenderer.renderMore`: item 397 on the head: the head's transform, `glScalef(1.0625, -1.0625, -1.0625)`, `SkullRenderer.render(-0.5, 0, -0.5, 1, 180, damage, owner)`; all five types (0 skeleton, 1 wither, 2 zombie with the 64 x 64 model, 3 player, 4 creeper). A named player head: the owner's skin is downloaded in vanilla; offline accounts have no skin server, so the default skin shows (was a panic). Screens `ents_skulls`, `ents_skulls_close`: **0.000%** against the original client.

**Chests.** `ChestBlock.updateState` returns at once on a client world (`isMultiplayer`; the integrated server's client world is one too), so a chest the world generator made (metadata 0) renders facing 0 and keeps metadata 0 (`ChestRenderer` re-reads it): the renderer's "chest with metadata 0 is not ported" panic is gone. Screen `chests_meta0` (new synthetic world `chest0`: singles with stone on each side, doubles, trapped): **0.000%**. The reported "breaking a chest with items crashes / triple click storage" could not be reproduced otherwise: `mc-core/tests/chest_rows.rs` (single / double / triple rows in x and z, every break order, the world ticking), the sandbox mode `MC_SANDBOX_PLAY=chestbreak:single|double|triple[,meta0][,creative]` and a live `mc_serve` + client run (chest placed, opened, stacks moved, a double click, broken) all pass; the render panic above is the only chest crash found (it fires for any chest the generator placed, every frame, so it recurs after a reload as the report says). **Open:** if the user still crashes, get the stack trace (`RUST_BACKTRACE=1`).

**Transactions.** "transaction .. refused by the server" is `handleInventoryMenuConfirm` (answered with the same confirmation, accepted): a log line, no panic.

**Tools.** `MC_SANDBOX_END_DIE=1|void` (with `MC_SANDBOX_VEHICLES=end`, `MC_SANDBOX_RESPAWN=1`) dies in the End by damage / by falling into the void and respawns; `end_void_death.rs`'s ignored `write_player_file` writes a player file for a live server.
## D230 (placeholder number): Minecart variants - furnace, TNT, hopper, chest menus, named carts (a Sonnet)
Ported from `FurnaceMinecartEntity`, `TntMinecartEntity`, `HopperMinecartEntity`, `InventoryMinecartEntity`, `MinecartItem`:
- **Furnace cart**: coal/charcoal (id 263) in hand adds 3600 fuel, the push direction, `moveOnRail`/`applySlowdown` overrides, the lit flag (synced data 16), the smoke draw (`nextInt(4)` on the cart's Random), NBT `PushX/PushZ/Fuel`.
- **TNT cart**: activator rail primes (entity event 10 + `random.fuse` at y minus eye height), fuse 80, `explode(speed^2)` (power `4 + nextDouble*1.5*min(speed,5)`), fall >= 3, horizontal collision with squared speed >= 0.01, `dropItems` (TNT block unless explosive; explodes on fire/explosive/speed), primed-cart blast resistance 0 and `canExplodeBlock` false for rails and the block under them (`World::cart_blast`). The cart's own copy in the world takes its state during the blast so a chain that comes back to it behaves; a hitting player (out of the entity map during his packet) is put in for the blast.
- **Hopper cart**: an activator rail disables it; `transferItems` = `HopperBlockEntity.pullItem` (block entity above, or an inventory cart above, drawing `world.random.nextInt(n)`; else the item entity above) then pick-up within 0.25. Hopper blocks now find inventory carts (`getInventoryAt`'s entity branch; before, a cart in front of a hopper was silently ignored). A hopper picking up part of a stack now dirties the item's stack entry (a pre-existing missing packet).
- **Chest/hopper cart menus** (`MenuKind::Cart`, `EntityEvent::OpenCartMenu`): type 0 / 9, "container.minecart" or the custom name, `isValid` = not removed and within 8; a hopper cart's menu does not close an open one.
- **Items**: 343, 407, 408 place on rails and dispense; a stack with a display name names the cart; a named cart drops a named plain minecart item (328). Damage sources carry `isFire`/`isExplosive` (`CartHit`): fire/lightning/blast. The detector rail's comparator output reads the first chest/hopper cart. NBT for the new ids and the pre-1.5 `Minecart` + `Type`.
- Spawner minecart (variant 4) stays "not ported" (the spawner logic is tied to block positions and block events; not trivial).

**Tests** (golden captured on the GCP VM): `worldcartfur` (130 ticks), `worldcarttnt` (150), `worldcarttnt2` (90), `worldcarttnt3` (120), `worldcarthop` (130), `worldcartmenu` (90), `worldcartdisp` (80), `worldcartdet` (100): identical, incl. saved chunk NBT where recorded. Learned on the way: a powered/activator rail needs a redstone block placed with flags 3 (set with flags 2 it is recomputed unpowered); a TNT cart running into a buffer on straight rails does not go off (the collision zeroes the velocity first).
Mutants `tests/mutants/D230_minecarts.py` (214, `--recheck`, GCP): 147 killed, 64 survived (0 flaky), 2 did not compile, 1 skipped. The detector-rail comparator mutants survived the first run (the comparators faced away from the rail); after turning them (`worldcartdet` recaptured) its core mutants die (3 of 8; the rest are the pressed bit test on an unpressed rail, the 0.125 inset and the removed-cart filter: equivalent in the scenario). Other survivors are explained: the `CART_MARK` id halves (ids below 2^32), `PlayerMenu::new` sizes 5 / 27 (overwritten by the cart items), the chest-halves / block-entity arms of `getInventoryAt` for single chests, return values nobody reads (`interact`), the furnace cart's smoke draw (its Random is used for nothing afterwards), boundary values (`>= 3.0` fall, `>= 0.01` speed, `> 5.0`), squared-speed sums where one component is 0 on straight rails, and the chain-back sync of a TNT cart's own copy and a rider put back (needs a moving TNT cart in a chain / a ridden cart: not covered). Not covered by a scenario: fire damage to a minecart (the 1.1 mutant), a furnace cart with no push while moving, the furnace drop being skipped for a blast.
Run `python -I tools/scripts/remote.py mutate tests/mutants/D230_minecarts.py --test mc-server/oracle_cart... -n 5 -- --recheck` (12 workers filled the VM disk).
## D231 (placeholder number): Remote rendering in a server game - riders, boats, carts, a bow in use (a Sonnet; Q4 of the play-test 2 report)
What the Rust client drew wrongly for entities that a server tells it about, found by reading `handleAttachEntity`, `World.tickEntity`, `Entity.rideTick`, `BoatEntity.tick` / `lerpPositionAndAngles`, `MinecartEntity.tick` / `lerpPositionAndAngles`, `RemoteClientPlayerEntity.tick`, and by two-client live runs against `mc_serve`.
- **Cause of the boat spinning / shaking / rubber-banding to its placement point, and of the cart glitch.** The renderer interpolates a boat or minecart from its own `last_x/y/z`, `last_yaw` and `last_pitch`; the client's tick never set them (only the server's tick does), so every frame was drawn between the spawn values and the current ones. The client tick now sets them at the start of each tick (`World.tickEntity`'s `prevX`, `lastYaw`).
- **Interpolation per class** (`lerp_position_and_angles` in `net_client/entities.rs`): living entities 3 steps (as before); minecart 3 + 2 steps, pitch included; boat as `BoatEntity` (empty: steps + 5, then drifting on its velocity; ridden: only when more than a block away, 3 steps; the client runs the boat's physics with the local rider's forward input, `World::boat_client_tick`); every other entity (items, TNT, orbs ...) is put at the place at once, with the collision lift of `Entity.lerpPositionAndAngles`. A boat and a minecart keep their constructor's place (`y + yOffset`) at spawn.
- **Riders.** Packet 39 now reaches the table for any rider, not only the camera's player: `startRiding` sets `vehicle` / `rider`, a boat is set empty or not (`setEmpty`), and `World.tickEntity`'s order is kept: the vehicle ticks, then its rider ticks (`rideTick`: no velocity of its own, its own tick, then `updateRiderPositon`, with the pig case of `PlayerEntity.rideTick` keeping the rider's angles and taking the pig's body yaw). A data packet (sneak flag, a boat's damage) rebuilds the entity from its synced data; the rebuild now keeps the ride, the vehicle's lerp and last values and a player's use timer (before, any data packet took a rider off its cart).
- **The camera's own ride** used a minecart's offset for every vehicle (so on a pig the camera was 1 block low, inside the pig, and on a boat it was in the middle instead of 0.4 aside). It now asks `World::vehicle_rider_position`, the same function the server uses.
- **Bow / sword in use by a remote player**: `RemoteClientPlayerEntity.tick` ported: the synced flag 4 starts the use of the held item (duration 72000 for a bow or sword, 32 otherwise), the timer counts down, the flag ending ends it; the renderer already draws the pose and the pulled sprite from the timer.
- **Not reproduced: remote players drawn pitch black at dusk.** On `mc_serve` a flying player over the floor, a rider and players on the ground are lit like the terrain at dusk (`remote_high`, `remote_cart` shots); the entity's light at the flyer is sky 15 (lightmap 0 / 240). Seen from below, the underside is dark (the lighting's own direction). The pure-black figures of the report may be tied to the world (a section whose sky light the server sent as 0?) - needs the user's world. Likewise "heads jitter": the client's head code (`handleEntityHeadAngles`, `lastHeadYaw`, the 3-step ease) matches the decompiled one line by line; if it still jitters it is the tracker's head packets of the Rust server (sheep) - not checked against the original server here.
- **Tests.** Unit tests in `net_client/entities.rs` (boat eases over 8 ticks and keeps `last_x`; cart over 5; a remote rider is carried at -0.8 and a data packet keeps the ride; a boat's `empty`; the bow flag). Live: `check_multiplayer_net.py` scenarios `remote_cart` (the watcher's table has the rider on the cart; shot at dusk), `remote_boat` (the `mp_render` world with a pool: the boat follows, never goes back to the placement point; the rower sits at the boat), `remote_high` (a shot of a high flyer). `riding`, `ridequit`, `horseride`, `entities` still pass (`pvp` is flaky on a busy machine, on the old main build too: a punch lands in the 10-tick window or not).
- **Open.** The original client next to ours on the same shot (the vanilla client cannot be scripted for a screenshot); boats broken by a crash on a client (vanilla: the server removes them); a ridden boat's own-player prediction is not compared with the original's packets; remote players in beds / dead.

## D232 (placeholder number; several agents run in parallel): client UX of play-test 2 (Q5) - FOV, clipboard, Tab completion, non-vanilla keys, inventory lighting and the live model, the rider's height (a Sonnet)

The notes of the second play-test (`.gib/Playtest notes`, Q5 of the ledger). Checked against the decompiled client; the visual changes against the screenshot oracle.

- **FOV when sprinting, flying, with a Speed potion or a drawn bow.** `GameRenderer.tickFov` (every tick that is not paused): `fov = player.getAdjustedMovementSpeed()` (`InputClientPlayerEntity`: 1.1 while flying, times `(attribute / walkSpeed + 1) / 2` - sprinting and the potions are modifiers of the `MOVEMENT_SPEED` attribute -, and a bow being drawn takes up to 15% off by `(ticks drawn / 20)^2`, where `getRemainingItemUseDuration()` is `useDuration - itemUseTimer`), `lastFov = movementFovMultiplier`, `movementFovMultiplier += (fov - movementFovMultiplier) * 0.5`, clamped to 0.1 .. 1.5; `getFov(partial, true)` multiplies the options' FOV by the interpolation of the two. The renderer outlives the worlds and its field starts at 0: the first world after a launch opens up from a narrow view for ~10 ticks (as vanilla). It lives in `Ctx::movement_fov` (`Game::tick_fov`, `World::walk_attribute` is public for it); scenes pin the flying 1.1 as before (`Game::fov_pin`). `MC_TRACE_FOV=1` traces it. Test `the_fov_follows_sprinting_flying_speed_and_the_bow`; a server run traced 0 -> 0.5 -> ... -> 1 standing and 1.1 flying.
- **Clipboard.** `TextFieldWidget.keyPressed`: Ctrl+C `Screen.setClipboard(getSelectedText())`, Ctrl+V `write(Screen.getClipboard())`, Ctrl+X both. New `clipboard.rs`: the Windows clipboard (`CF_UNICODETEXT` by user32 / kernel32 declared by hand, no new crate; a failure reads "" like the `catch (Exception)`), a process-local string elsewhere and in unit tests (a test run never touches the user's clipboard; `cargo test -p client the_system_clipboard -- --ignored` checks the real one). Every text field (server address, chat, anvil, world name, search) is a `TextField`.
- **Tab completion in chat was a server gap, not the screen.** `ChatScreen.reset` / `setMessageHistory` and the packet 203 send and reply were ported; `mc_serve` printed "ignoring packet 203: handling it is not ported": `netio.rs`'s list of the play packets it queues lacked 203 (the handler and the suggestions exist and are oracle-tested, `cmds3`). Now `is_queued(203)`. Checked live: `/ga` + Tab -> "/gamemode, /gamerule" on the chat line and "/gamerule" typed, Tab again cycles. Still ignored by the server: 202 (`PlayerAbilities`: the flying flag; vanilla `handlePlayerAbilities` sets `abilities.flying = packet.flying && abilities.mayfly`) - not in this slice.
- **Non-vanilla keys in a server game.** F7 (the showcase) is gone everywhere (`MC_SANDBOX_DEMO=1` still builds it for scripts); F4 (creative / survival, which sent `/gamemode` on a server), F6 (diagnostics overlay) and the Ctrl sprint key now do nothing when the game is remote (the sandbox keeps F4 / F6 / Ctrl / P; 1.6.4 sprints by the double tap of forward only). `docs/SANDBOX.md` follows.
- **Inventory items darker at night.** `SurvivalInventoryScreen.renderEntity` ends with `GLX.activeTexture(GL_TEXTURE1); glDisable(GL_TEXTURE_2D); activeTexture(GL_TEXTURE0)`: the lightmap unit is off for what is drawn after the model. The port's `draw_entity` turned it off at the start, but the entity renderer switches it on again at the end, so the slots' items (tessellator without a brightness: the last lightmap coordinate, the entity's) were lit by the world's light. Fixed at the end of `draw_entity` (the horse screen shares it). Scene `inv_night` (survival inventory, time 18000, block and sprite items): 2.761% -> 0.000%.
- **Creative inventory tab: the model.** `CreativeInventoryScreen.renderMenuBackground` draws `renderEntity(x + 43, y + 45, 20, x + 43 - mouseX, y + 45 - 30 - mouseY, player)` on the inventory tab. Scene `inv_creative_tab` (tab 11): 1.580% -> 0.000% (the search tab's compass, which a viewed scene does not tick, is masked: `mask=`).
- **The model is live.** The screens held a copy of the body from the moment they opened. `Screen::wants_preview` / `set_preview`: the app hands the open inventory screen `preview_player()` after every tick (`renderEntity` reads `minecraft.player` each frame, at partial tick 1). The survival screen also draws with the previous frame's mouse (`mouseX` is stored after `super.render`, 0 at first).
- **Scenes.** `SceneShot.java`: `invitems=<slot>:<id>:<count>:<damage>,...` and `creative=<tab>` (with `inventory=<mouseX>:<mouseY>`; the capture's client has a survival interaction manager, so the creative scene sets `GameMode.CREATIVE` first). The Rust side reads the same keys (`worlds::SceneExtra`).
- **Riding a pig put the camera inside it.** `tick_remote_body` placed every rider at `vehicle.y - 0.3 + 1.12` (a boat's / cart's `getMountHeight`); `Entity.getMountHeight()` is `height * 0.75` (a pig's 0.675, a horse's 1.05 plus the rearing offset), the boat sets the rider 0.4 to its side. It now uses `World::vehicle_rider_position` (the server's own). Seen: mounted a saddled pig on a server, first person above the pig, third person sitting on it.
- **Placing blocks in your own hitbox: unchanged, it is vanilla.** `BlockItem.useOn` -> `World.canPlace(block, x, y, z, false, face, player, stack)` -> `isUnobstructed(box, player)`: `var5 != ignore` skips the placing player (the other entities that block building still refuse). The port's server path passes `p.base.id` (oracle-tested placement); the client has no prediction in a server game (`remote_use_item` sends the use). The "push out of the block" the notes saw is `pushAwayFrom` of `InputClientPlayerEntity.mobTick`. `PlaceableItem` (reeds, cake, repeaters, ...) passes no entity: those do refuse a player standing in the cell (`placeable_item_use_on` uses `u64::MAX`).
- **Space bar activates the death screen's buttons: not reproduced.** `DeathScreen.keyPressed` is empty in vanilla and in `death.rs`; `Button` reacts to the mouse only. A scripted server run (`--do ... say:/kill|key:57:32|key:28:13|key:1:0` with `MC_SCRIPT_DEAD_OK=1`) kept the screen through Space, Enter and Escape. New script steps `key:CODE[:CHAR]` / `unkey:CODE` deliver a key as the keyboard would; `MC_SCRIPT_DEAD_OK=1` lets a script go on after a death.

Regression (PC, release): `screens.py all`: 134 scenes at 0.000% (the 132 old ones and `inv_night`, `inv_creative_tab`; the 4 `outline_*` scenes are not diffed by it); `cargo test -p client` 234 passed; `testpar.py --profile release -p mc-server -p mc-core --no-doc` 401 passed, 0 failed; clippy -D warnings clean for client, mc-core, mc-server (all targets).
Not done / for later: the server ignores packet 202 (`PlayerAbilities`: the client's flying flag); a probe for placing a block in the player's own cell (the server path passes the player as `ignore`; no scenario puts the feet in the target cell); the rearing horse's rider and the boat's rider x / z are now the server's formula on the client, the rest of the vehicle rendering is the Q4 slice's.

## D233 (placeholder number; several agents run in parallel): play-test 2, Q6 - fidelity items (verified on the oracle; a Sonnet)

Ten items of the user's play-test notes, each checked against the decompiled reference with an oracle scenario first. **Four are vanilla** (the port was right; differential tests keep it so) and **six were ours** (server: creative death, the flying flag; client: portal aiming, the frozen day, the blast's velocity; both: saving worlds).

**Vanilla, kept (the oracle says the port is identical):**
- *Water next to the lowest lava level gives smoke, no cobblestone.* `LiquidBlock.checkBlockCollisions` hardens lava with metadata 0 to obsidian and 1..4 to cobblestone only; flowing lava of metadata 5..7 (the lowest levels of a flow) just fizzes. `worldliquidmix` (`ScenarioLiquidmix`, 4 rows x 8 metadata: water beside, water above, lava over water, a lava source beside flowing water): `oracle_liquidmix` 4068 packets in 160 ticks identical (8 cobblestone, 10 obsidian).
- *A nether portal frame does not light with unrelated obsidian beside the fire.* `PortalBlock.create` finds obsidian on both axes of the fire cell and returns false (plain fire). `worldportalobs` (`ScenarioPortalobs`: four frames, obsidian beside / diagonal / outside / on the other side, then the extra block removed and relit): `oracle_portalobs` identical, two of four frames light at tick 30.
- *Unsupported sand / gravel falling when its chunk first loads.* Population schedules ticks for the sand it places (and a neighbour's population wakes the sand next to it); the tick makes a falling-block entity, or lets it fall at once when the 65 x 65 x 65 area is not loaded. `worldtpfar` (`ScenarioTpfar`: three `/tp` of a creative flier 500 .. 1500 blocks away into ungenerated terrain, 340 ticks): `oracle_tpfar` 8594 packets identical, thousands of first-load falling-block ticks included. Terrain-generated floating sand (no population, no neighbour update) stays, as in the original.
- *Teleporting is slow.* The server part is vanilla: the `/tp` tick generates and populates the 21 x 21 chunks round the new position at once (0.35 .. 0.42 s in the port, `tp_time` probe) and `EntityPlayerMP` sends five chunks a tick (89 ticks, 4.4 s, for the whole view): the golden's packet 56 stream is identical. Nothing to fix server side; faster would be a mod (a bigger batch per tick).

**Ours, fixed:**
- *Creative players do not die from the void or `/kill`.* `PlayerEntity.applyDamage` tests `isInvulnerable()` - the entity's own `invulnerable` flag - not the abilities; `takeDamage` already lets `OUT_OF_WORLD` through `abilities.invulnerable`. `player_apply_damage` returned for `abilities.invulnerable`. `worldcreativevoid` (`/kill`, then the void at y -70 twice, respawn in between): `oracle_creativevoid` identical; it failed before the fix at tick 10 (the death message and respawn were missing).
- *Flying 3-4 blocks over an End portal enters it.* The server ignored `PlayerAbilitiesPacket` (202, `handlePlayerAbilities`: `abilities.flying = flying && canFly`) and the client never sent it, so the server's player was never "flying": it applied gravity between two position packets, its velocity grew to the terminal 3.9 blocks a tick, and `Entity.move`'s `checkBlockCollisions` swept the box through the portal blocks 3-4 blocks below. Now: the server reads 202; `WalkClient` records every `syncAbilities` (the double-jump toggle, the landing reset) and the multiplayer client sends them before the movement packet. Also found by the oracle: `PlayerEntity.makesSteps()` is `!abilities.flying` - a flying player makes no step sounds (the port sent one); `player_move` / the player tick now set it. `worldendportalfly` (`ScenarioEndportalfly`: creative, flying flag, passes over a 3 x 3 plate of end portal blocks at feet heights 5 .. 0): `oracle_endportalfly` 140 ticks identical on both connections; without the flying flag the original itself enters the End at tick 88 (a non-deterministic golden: the End's generation), which is the symptom. The entering itself is `ScenarioEndtransfer`'s.
- *Cannot break a nether portal block in creative.* Server: `worldcreativeportal` (creative mining of a portal block - the frame's other blocks collapse -, an end portal block and an end portal frame; a survivor's attempt fails, hardness -1): `oracle_creativeportal` identical, no change. Client: the sandbox's ray (`Game::raycast`) skipped block 90; vanilla's `canRayTrace` skips fire and (without `allowLiquids`) liquids only, so a portal can be aimed at and mined. Removed from the exclusion.
- *`doDaylightCycle` false keeps setting the time (multiplayer client).* The server side was right (`oracle_cmds4`: the time packet carries the negated time). `ClientWorld.setTimeOfDay` flips the rule on a negative value and `ClientWorld.tick` advances the day only while it is on; the Rust client set `day_time` to the negative number and added 1 each tick. Now the rule is set from the packet and the clock stops.
- *Player explosion velocity too high (client).* The server sends the blast (packet 60: the player's velocity to ADD) and then, the player being hurt, `EntityVelocityPacket` for its own entity, which the client SETS (`handleEntityVelocity` -> `getEntity` finds `minecraft.player` -> `lerpVelocity`). The Rust client ignored packet 28 for its own id, so its own motion plus the blast stayed. New `Event::OwnVelocity`.

**Worlds do not save position or inventory.** `mc_serve` does (checked with `mc_bot`: `players/NAME.dat` is written at the disconnect, read at the login; `riding_login`, `oracle_cmds5`). The sandbox (single player) saved nothing - SANDBOX.md said so. Now it does (`game/save.rs`): the live world reads its chunks through `World::storage` (whole: entities, block entities, ticks - the old view-only read that dropped them is for scenes only), keeps the save's rules / weather / clock, and is written when the world is left ("Save and Quit"), when the window closes and every 2400 ticks (not while riding): every loaded chunk of the Overworld, `DIM-1` and `DIM1` (the dimensions the body visited get their own storage) and level.dat as the save has it with `Time`, `DayTime`, `LastPlayed`, the spawn point, weather, `GameRules` and the host's `Player` compound (`write_player`: position, dimension, inventory, selected slot, health, food, xp, abilities). A save whose player stood in the Nether or the End is entered there. A dead or sleeping player is not written (the file keeps the last good one). Not saved: `villages.dat`, scoreboard, `map_N.dat` (left as they are), a rider's vehicle is saved without its rider. `MC_NO_SAVE=1` disables it. Evidence: `world_load::tests::a_saved_world_comes_back_with_its_changes_and_its_player` (a created world, a block, a player with an inventory, a clock: written and loaded back), and the real game twice (`MC_SANDBOX_PLAY=save:write` / `save:read:x,y,z`, `save:writenether` / `save:readnether`: the block, position, rotation, hotbar, experience and the dimension came back).

**Not done / open:** the sandbox's `Riding` is not written (see above); `/tp` speed beyond vanilla; no differential test for the sandbox's save (the save files' format is the server's, verified by the existing chunk / player NBT oracles).

## D234 (placeholder number; several agents run in parallel): play-test 2, Q7 - gameplay items (ghasts, spawning, sheep, sword, arrows, pearl, squid, slime; a Sonnet)

Seven items of the notes, each reproduced first. **Vanilla, proven (the port was right):** ghast aim, the passive-mob variety, the sheep colours, the ender pearl's damage sound, "slime cannot swim". **Ours, fixed:** the raised sword and drawn bow of the player's own hand in a server game, the squid's swimming on a client, the arrows' crit trail in the sandbox. Open: the slime's squash and stretch.

**Vanilla, kept:**
- *Ghasts aim above your head.* `GhastEntity.aiTick`: the fireball's direction is `(target.x - x, target.minY + height/2 - (y + height/2), target.z - z)` from the ghast's centre, but it is created at `y + height/2 + 0.5` and 4 blocks along the ghast's yaw (`getLookVector`, pitch 0): a parallel ray that starts 0.5 higher and 4 blocks closer in the horizontal plane, so it passes `0.5 + 4 * (drop / distance)` above the aimed point - 2.1 blocks for a ghast 10 above and 25 away, over the player's head (1.8 tall; the fireball's own box is 1 x 1). `oracle_netherghast` (`ScenarioNetherghast`: three ghasts, the fireballs' add packets, positions, explosions) is identical packet for packet, so the spawn offset and the aim are the original's.
- *Natural spawning is mostly sheep and an occasional pig; sheep colours none or all the same.* The lists and weights are the original's (`Biome` constructor: sheep 12, pig 10, chicken 10, cow 8, groups of 4; wolf, horse, chicken entries per biome; `oracle_population` compares every animal's species, place, yaw and colour). The cause is the original's: `VillageStructure.isFeatureChunk` / `TempleStructure` call `world.setRandomSeed(chunkX / distance, chunkZ / distance, salt)` - which reseeds `World.random` - for the structure check of every chunk generated, and `performWorldGenSpawning` draws the species (`WeightedRandom.getRandomItem(world.random, list)`) and the fleece colour (`getRandomFleeceColor(world.random)`) from that same Random, so a whole 32 x 32 region starts from one seed. The original server's own golden (`worlddefault.golden`, the animals it spawned, in order): 173 pigs, 56 chickens, 36 sheep and **no cow** (weight 8 of 40), 35 of 36 sheep white; `worldlarge.golden`: 12 sheep, all white, 92 chickens. `the_originals_population_is_lopsided_and_so_is_ours` (oracle_population) keeps these facts and our identical counts in a test. The running spawner (`NaturalSpawner`, `performSpawningSoGood`) draws from the same Random after the world has run, where it is not reseeded.
- *The ender pearl's damage sound at the old place.* `EnderPearlEntity.onCollision`: `teleport` first (packet 13, then the sound), then `takeDamage(FALL, 5)`; the port has the same order. Compared live against the ORIGINAL server (`check_playtest_q7.py --server original --only pearl`, two clients, `MC_SOUND_LOG`): the listener's `damage.hit` is at (280.25, 4.62, 263.62), the thrower landed at (280.36, 5.62, 263.74) - the original's sound is at the new place; ours: (280.38, 4.62, 263.75) for the listener and the thrower's own client (status 2 after the position packet) at (280.42, 4.65, 263.83), the landing place. (`oracle_throw*` already compare the packets.)
- *Slime cannot swim.* `SlimeEntity.aiTick` sets `jumping` only `if onGround && jumpTimer-- <= 0` (else it clears it), and the water's lift in `MobEntity.tickMovement` (`velocityY += 0.04`) applies only while `jumping`: a slime that is afloat does nothing, one on the pool's bottom hops once. New probe `ScenarioSlimewater` (`worldslimewater`: six slimes, four on the bottom of a walled, 2-deep pool of still water, two beside it, 200 ticks): `oracle_slimewater` 8092 packets and every entity's state identical; the pool slimes never got above 0.70 over the floor (the surface is at 2).
- *Sword blocking, server side* was already ported and compared (`oracle_survival2` "block", `oracle_useair`: setItemInUse 72000, the damage `(1 + damage) * 0.5`).

**Ours, fixed:**
- *No sword block pose, no bow draw in a server game (own player).* The sandbox sets the body's `itemInUse` / `itemUseTimer` (`usage::start_using`, which the hand renderer and the third-person model read); the server game only kept a private `use_state` for the item's sounds, so the body never showed a raised sword or a drawn bow (and walked at full speed: `InputClientPlayerEntity` slows to 0.2 while an item is in use, `walk.rs`). `Game::sync_use_to_body` copies the use state into the body after every change (start, the tick's countdown, the release, the server's status 9). A bow starts only with an arrow in the inventory or in creative (`BowItem.startUsing`; the old table started it unconditionally). The `dump` of a scripted client gained `using=SLOT/TIMER`, `particles=[..]`, `crits=N`, `arrows=[id:critical:in_ground]`. Live (`check_playtest_q7.py --only block,bow`): before the click (-1, 0); with the button down the sword is the item in use, the timer 71987 (running down from 72000), cleared on release; the bow likewise; the shot of the block pose is kept (`run/multiplayer-net/block/block.png`: the sword across the screen, as `ItemRenderer` draws it).
- *Squids "walk" instead of swimming (client).* `SquidEntity.mobTick` runs on the client too (only the velocity assignments are `!isMultiplayer`): the tentacle cycle, `tentacleRotation`, `bodyPitch` / `bodyRoll` and the body yaw from the velocity packets. The client tick had no squid branch, so a squid was drawn rigid. `World::squid_client_tick` (the server's `squid_mob_tick` with the `isMultiplayer` guards) is called from `Entities::tick_body` before the limb and body update, as in `onUpdate`. Unit tests: in water the tentacles beat, the body rolls, the pitch follows the packet's velocity; out of water it sinks to -90.
- *The arrows' crit trail in the sandbox.* In a server game the client's own arrow ticks (`arrow_client_tick`: four "crit" particles a tick while the critical bit - data 16 - is set; live: 13-17 crit particles in the 4 ticks after the shot, drawn - `run/multiplayer-net/bow/crit.png`; they stop beyond 16 blocks of the camera, `RenderGlobal.doSpawnParticle`, as in vanilla). The sandbox shows the server's own world: its `arrow_tick` made none (the server's `spawnParticle` is a no-op) - no trail behind an arrow, none of the bubbles in water. `World::log_client_particles` (set by the sandbox's tick only) collects the trail from `arrow_tick` at the original's place (before the move: 4 crits; after the drag decision: 4 bubbles) in `World::client_particles`, which `ParticleManager::drain_events` makes particles of; a server never sets the flag, so no packet or draw changes. Test: `a_fully_drawn_arrow_leaves_crit_particles_in_the_sandbox` (4 per tick for a critical arrow, none half drawn, none when the flag is off).

**Not reproduced:** crit particles missing in a server game (they are drawn, see above; the trail is short and ends 16 blocks from the camera - fast arrows leave it in 5 ticks).

**Not done / open:** the slime's squash and stretch (`SlimeEntity.stretch` / `targetStretch`, `SlimeRenderer.applyScale`; the port's renderer keeps a resting slime - "stretch is not kept by the port"): on a client it needs `onGround` of a remote mob, which the vanilla client gets from running `moveEntityWithHeading` on every remote entity (gravity, collision) - the port's remote mobs only ease to the packets' positions; that client-side physics is the larger slice (it also explains jitter of remote mobs). Other client effects the server's tick makes through `spawnParticle` (fireball smoke, an ender pearl's portal burst, a thrown item's bubbles) are still missing in the sandbox. A two-player oracle for the pearl's sound (ours and the original's agree live; no differential test with a listener).

## D235 (placeholder number): Remote entities that were not drawn - the End, the Wither, leads, falling anvils, eyes, pistons, the client's own mob tick (a Sonnet; Q4 of the play-test 2 report)
What the Rust client did wrongly for what a server tells it about, found by reading `ClientNetworkHandler.handleAddEntity` / `handleAddMob` / `handleAttachEntity` / `handleBlockEvent`, `LivingEntity.tick` / `mobTick` and the mobs' own `mobTick`s, and by live runs against `mc_serve` (`check_multiplayer_net.py`, scenarios below).
- **Cause 1 - the spawn packets had no mapping.** `add_object` knew types 1, 2, 10, 50, 60-65, 73, 75, 76 and `add_mob` knew no dragon or wither: a crystal (51), a wither skull (66), a falling block (70), an item frame (71), an eye of ender (72), a lead's knot (77), the dragon (mob 63), the wither (mob 64) and the painting packet (25) were all dropped with a note. All are built now (`make` in `scene_entities.rs`, the same constructors as the screenshot scenes). A falling block takes its id from `data & 65535` and its metadata from `data >> 16`; a frame hangs on `(int) x, y, z` facing `data`; a knot hangs on its block; a skull is a 0.3125 `FireballEntity` with `wither` set and its synced byte 10 (`isCharged`). The client ticks a falling block (gravity, `move`, stays where it stops: its landing is the server's), an eye (the flight on the velocity packets, the portal particles) and a crystal (`renderTicks`, and the fire it stands in, which `EnderCrystalEntity.tick` sets on the client too).
- **Cause 2 - a mob on the client had no physics.** `tick_body` only interpolated and swung the limbs: no gravity, no `move`, so `onGround` was always true (a chicken never flapped), no water, the squid's `mobTick` never ran, the slime's stretch (never ported at all, SP included) was 0. New `mc-core/src/world/client_mobs.rs`: `LivingEntity.mobTick` as a client runs it (`lerpSteps`, the 0.98 damping when not interpolating, the dead-input reset, `moveRelative` = `living_travel` / the flying and squid variants), `World.remote_mob_move` makes `living_move_by` stop after the collisions (no fall damage, no step sounds, no block touches: the server's tail of `Entity.move`), then the class' own part: `ChickenEntity.mobTick` (flap speed, progress, the 0.6 glide), `SquidEntity.mobTick` (the tentacles, `rotationSpeed`, the body pitch and roll from the packet's velocity), `SlimeEntity.tick` (`stretch` eases to `targetStretch` first and `lastStretch` becomes it - the original's quirk: no interpolation; landing -0.5, jump 1.0, then x0.6; `setSize(0.6 * size)` every tick on a client) and the wither's side heads. The slime's stretch is also kept by the server tick now (`SlimeState`), drawn by `SlimeRenderer` / `MagmaCubeRenderer.applyScale` and `MagmaCubeModel.prepare` (SP gained the squash too). A data packet rebuilds a mob from its flags: the flap fields, the squid, the stretch, the lead and the mob's `Random` are carried over, and the dragon and the wither are updated in place (their flight history and heads would be lost).
- **The dragon** (`client_dragon_tick`): the wings' downbeat (the sound goes out as an `Event::Sound`), `lastWingPosition`, the 64-segment flight history, the interpolation inside `mobTick` after the history is written, the parts placed by the history, the nearest crystal within 32 (`connectedCrystal`, the beam: the renderer looks the crystal up in the table now), its death (rise, +20 yaw). The flight, the fling, the damage and the blocks it breaks are the server's.
- **The Wither** was not drawn at all (`MobKind::Wither => return`), SP included: `WitherModel` ported (`mob_models.rs`), `WitherRenderer` (texture by the summoning timer, scale 2.0 or 2 - (timer - tickDelta) / 220 * 0.5, the armour swirl at half health = layers 0..2 with the texture matrix, 1.1 x and additive blending, full-bright `getLightLevel`, shadow 1.0), `BossBar.update(entity, true)` with the name (`entity.WitherBoss.name`) and `GameRenderer.skyDarkness` (the sky, the fog and the lightmap darken by 0.7 / 0.6 / 0.6 while a wither is seen; up by 0.05, down by 0.0125 a tick; a viewed scene pins it to 1.0 once a wither was drawn, as the original's 200 ticks of waiting do). `WitherSkullRenderer` uses `new SkullModel()` = offset (0, 35) on a **64 x 64** sheet (not the block skull's 64 x 32); a skull is not burning (`isOnFire` false) and full-bright (`ProjectileEntity.getLightLevel`).
- **Leads** were invisible in SP too: no knot renderer (`LeadKnotRenderer` + `LeashModel`), no lead curve (`MobRenderer.renderRiders`: two 24-segment strips, brown / dark brown, sagging by `(24 - i) / 18 + 0.125`), and the client ignored packet 39 type 1. The holder is looked up through a new `View.holder`: another entity of the table (a knot, a remote player: `RemoteClientPlayerEntity.getEyeHeight()` is **1.82**, `PlayerEntity` 0.12), the local player. The holder leaving the table lets the mob go. Item frames (their item is synced data 2, rotation 3) and paintings of a server game are hung too (they were not drawn at all).
- **Pistons**: packet 54 was dropped. `Event::BlockAction` runs the block's `doEvent` on the client world as `World.addBlockEvent` does (`World::client_block_event`): the piston skips the `shouldExtend` gate (`!isMultiplayer`), makes its moving block entities (the server never sends them), does not drop the broken block, and `World.quiet_neighbors` stops the neighbour notifications (`isMultiplayer` guards most of them in the original; the server's block changes arrive as packets). The moving blocks tick with the client (`client_tick_block_entities`) and finish as the head and the pushed block. Chests keep their viewers (the lid), a note block makes its particle.
- **The End, "blocks not shown until a restart"**: not our server. `client_world()` - the world the client makes at a respawn packet of another dimension - did not set `track_dirty`, which only the first world had: the block packets were stored in the chunks and never reached the renderer's dirty list (so also in the Nether). Fixed in `client_world`.
- **A vanilla bug that is kept**: a dispenser's fire charge has no shooter, so `AddEntityPacket` writes no velocity (`data > 0` only), the client builds `SmallFireballEntity(world, x, y, z, 0, 0, 0)`, its acceleration is 0 / 0 = NaN and the entity's place is NaN a tick later: the original client does not draw it either (the report "the fire charge entity is not rendered"). A blaze's fire charge (shooter id in `data`) flies. Not changed (rule 1).
- **Not reproduced**: "slime cannot swim": a slime in a pool on `mc_serve` hops on the bottom like the original's (its jump sets `jumping` only on the tick it is on the ground). The client bounce / squash is the new part.
- **Server findings (not fixed, outside this slice)**: (1) a creative player that walks into an end portal block: `handle_player_move` places it at the packet's overworld coordinates in the End (vanilla's own `updatePositionAndAngles` after the move; a survival player is sent back by `moved wrongly`), its chunk is unloaded and the player entity leaves the End's `entity_map` while it stays in `player_ids`; the next move packet panics at `handler.rs:163` (`world.entity_map[&eid]`). Vanilla keeps working (`playerEntity` is an object, not a map entry). (2) A wither skull flying near an ender dragon's parts panics: `nether_mobs.rs:402` and `projectiles.rs:139 / 520` index `entity_map` with the dragon parts' pseudo ids (`dragon.rs` names it as not ported: a clean `panic!` would be better).
- **Rendering states the original leaks** (found by the scene `ents_end`): `WitherSkullRenderer` and `LeadKnotRenderer` leave `GL_CULL_FACE` off and `GL_RESCALE_NORMAL` on; `EnderCrystalRenderer` does not set it, so a crystal drawn after a skull in a frame with no HUD (which turns it off) is drawn with it on. The port keeps the leak (the skull does not turn it off), and `ents_end` lists the skulls first.
- **Tests.** Unit (`cargo test -p client`, 248): `net_client/entities.rs` - a falling chicken flaps and folds its wings, a squid swims, a slime squashes, the packets build crystal / eye / anvil / skull / knot / dragon / wither, a dispensed fire charge goes NaN while a blaze's flies, a falling block falls, a lead holds and lets go (and survives a data packet), the dragon keeps its history across a data packet, paintings and frames; `game/remote.rs` - every dimension's client world tracks its changes, a piston block event makes the moving blocks and ends with the head and the block. Live (`check_multiplayer_net.py`, worlds `mp_remote`, `mp_dragon`, `mp_end` of `build_world.py`): `remote_ents` (wither, skulls, a lead's knot and held pig, a gliding chicken, a swimming squid), `remote_dragon` (wings, history, crystal and beam), `remote_dispense`, `remote_piston` (moving blocks 0, 2, 0), `remote_fall` (a falling anvil with id 145 and the eye), `remote_end` (a survival player through an end portal: glass placed and dug in the End shows, the world follows its changes). Screens: `ents_end` (crystals, eye, three withers, two skulls) and `ents_lead` (a knot with three animals, a horse held by a player, a pig with its body turned) are **0.000 %**; every `ents_*` scene is unchanged at 0.000 %.
- **Open.** Block event 54 for the other blocks that the original acts on (the jukebox? spawners: `Block.doEvent` of the rest); wolves / ghasts / blazes / bats keep their client `mobTick` parts out (blaze smoke and its 0.6 fall slowing, the ghast's charge, a wolf's shake, a bat's hanging); step and swim sounds of remote mobs (the original's client plays them; our client world drops its events); the dragon's parts are not targetable in a server game (the client's picking takes the table's boxes, not the parts); `Wither` heads tracking a player uses the local body's place and 0.12, not the camera's; the original server next to ours for the head packets; the two server findings above.
## D236 (placeholder number; several agents run in parallel): Performance round 6 - chunk-load storms and exploring players (docs/PERF.md section 12; an Opus)
**Profile.** A client teleport storm (441 chunks from `mc_serve --view 10`) at the default frame limit: each `compileChunks` call is one far section, 1.4 ms of compile + 0.8 ms of display-list upload on the main thread, so the faithful client's dirty queue was still not empty after 35-50 s. On the server, 8 players flying outwards (new probe phase `crowd`): median tick 36 ms, p90 82 ms on the core, 20 / 53 ms with the layer; with the layer on, 28.5 % of the tick thread was zlib for packet 51 (`ChunkHolder.sendChanges`' whole-chunk resend after population), which round 2's deferral did not cover.
**Decisions.**
- *Packet 51 joins the deferred compression* (`deferred.rs`, layer): the bytes taken at the vanilla moment, one job per packet, the place reserved in every receiver's stream, encoded once at the end of the tick. Crowd of 8: 10.1 -> 7.3 s CPU, median tick 20 -> 12 ms, p90 53 -> 40 ms (2.4x the core).
- *Meshes made ahead from verified copies* (`mesh_ahead.rs`, client layer): workers mesh the likely next picks from a copy of exactly the cells a section's mesh reads (3 x 3 columns, sections sy-1..sy+1, height maps, biomes); a read outside the copy drops the mesh; at the pick the main thread uses it only if the settings are the same and the copy equals the world now, array by array. The mesh is a pure function of what it read, so it is the inline mesh. The picks, their frame and their upload order stay `take_next`'s; the main thread never waits for a worker; workers run below normal priority. Main-thread cost per section 0.77 -> 0.35 ms; storms fill in in 15-20 s where the core never finished.
- With meshes made ahead, the layer no longer groups `compileChunks` calls (round 2's documented deviation): the time limit is checked after each call, as in vanilla.
- Alternatives rejected: invalidating speculative meshes by dirty marks alone (correct only if every change marks; the copy comparison needs no such assumption); in-frame scoped threads for the picks of one call (the main thread joins them, and on a loaded machine it waited seconds); VBOs instead of display lists (a different GL command stream).
**Open (the user's call).** Ship `mc_serve` / `mc-client` built with `perf-layer` (package_friend, launcher, play-sandbox): every worker-thread gain of rounds 2-6 is off in the default build. Next: the integrated world on its own thread, pending-tick time buckets, an incremental far pick.
**Verified.** verify.py 042ba106: 1372 passed, clippy clean; testpar release with both layers: 691 passed; clippy with every perf feature; unit test of the copies (1744 sections byte-identical, every change noticed); the crowd probe (layer off, 1, 8, 16 workers, jitter) has regions and per-tick packet digests identical to the core; screens.py all 138 / 138 identical.

## D237 (placeholder number; several agents run in parallel): The client's own tick of remote mobs, part 2 - sounds, particles, the body control, the carts' data (a Sonnet; Q4 / Q7 of the play-test 2 report)
**Cause 1 - the minecart panic.** `scene entity kind minecart is not ported` (caught, three times per chunk-load storm): the spawn of an entity is followed by a full `EntityData` packet (`TrackedEntity.startTracking`), `Entities::merge` answers every data packet by `rebuild`, which makes the entity again from a scene line - and `scene_entities::make` has no cart (nor boat: the same, silently). A cart's and a boat's data (17 the shake timer, 18 the direction, 19 the damage) is now applied in place (`apply_in_place`), and the cart's tick lets the shake run down (`MinecartEntity.tick`: timer and damage - 1; the boat's tick did). So a hit cart wobbles on a client too (it never did: the values never arrived).
**Cause 2 - the body control.** `MobEntity.bodyMovement` runs `bodyControl.tick()` when the class has `aiEnabled()` (cow, pig, sheep, chicken, horse, wolf, ocelot, villager, zombie / pigman, skeleton, creeper, witch, wither, iron golem, snow golem, bat) - on a client as well, the AI being the server's. The client forced `ai_enabled = false` on every remote mob ("the AI is off") and turned the body by the velocity (`LivingEntity.bodyMovement`) instead. Removed; the tick's tail is `World::client_living_rest` = `living_tick_rest` (the walk, the body control or the velocity turn, the angle ranges) - the very function the server ticks with, for mobs, bats and remote players. This is the likely source of the report's "heads jitter": the head comes from packet 35, the body must follow it (within 75 degrees, decaying after 10 ticks), and the old body ignored the head.
**Cause 3 - the sheep's head.** The grazing counter (status 10 sets 40) never counted down on the client (`SheepEntity.mobTick`: `isMultiplayer` -> `max(0, timer - 1)`), so a sheep that grazed once kept its head in the grass pose. Counted down now.
**Head packets compared with the original server: no server bug.** `TrackedEntity.tick` and `tracker.rs` agree line by line (`floor(headYaw * 256 / 360)`, `>= 4` since the last sent, after the move / look packet, rider branch included), and the packets are covered by differential tests: the original server's recordings carry 2999 packets 35, 1022 packets 32 and 777 packets 33 in `worldnightspawn` (57 sheep and the other animals walking, turning, grazing, an attached client), 373 / 129 / 157 in `worldbreed`, 199 / 53 / 39 in `worldmooshroom`, and `oracle_nightspawn` / `oracle_breed` / `oracle_mooshroom` compare every sent packet (id, length, bytes) identical. Nothing to fix on the server side.
**What a client's tick of a remote mob does now** (`mc-core/src/world/client_mobs.rs`, `World.remote_mob_move` for the whole tick; `remote_sounds` / `remote_particles` collect what the original's client would play and add):
- `Entity.move` as the original's, no longer "the collisions only": `checkFallDamage` (the water check with its splash, `onFallenOn` is `!isMultiplayer`, `takeFallDamage`: `damage.fallsmall` / `fallbig`, the block's step sound at 0.5 / 0.75, a horse's landing), the step sounds (`playStepSound`: the mob's own or the block's, the swim sound in water, the fizz when wet and burning), `checkBlockCollisions` (webs, soul sand, cactus / portals do nothing: `takeDamage` is false when `isMultiplayer`, plates / tripwires / buttons / detector rails are `!isMultiplayer`). `living_take_damage_from` returns false in that mode (`LivingEntity.takeDamage`), `living_sound` collects instead of notifying. The splash also adds its `bubble` and `splash` particles. `firstTick` ends with the water check (a mob that entered the world in the water does not splash).
- Blaze (`BlazeEntity.mobTick`): the crackle (`fire.fire` at +0.5, 1 in 24), the fall slowed by 0.6, two `largesmoke` a tick. Enderman: two `portal` particles a tick. Wolf (`WolfEntity.tick`, the server's `wolf_tick_tail` reused): the begging head roll (data 19), wet from water / rain, the shake from status 8 with its sound and its spray (a data packet's rebuild keeps all of it). Iron golem: the arm / rose timers, the dust of the block below, statuses 4 (with `mob.irongolem.throw`) and 11. Creeper: the `random.fuse` hiss when the fuse starts. Sheep: the graze counter. Silverfish: `bodyYaw = yaw`. Witch: status 15 (`witchMagic`, the count drawn again for every particle). `LivingEntity.doEvent(2 | 3)`: the hurt / death sound the client plays on the status (the server plays its own as well: both are in the original).
- Bats (`Entity::Bat`) had no client tick at all: now the physics of any mob, then `BatEntity.tick` (roosting: no velocity, hung at `floor(y) + 1 - height`; flying: the fall x 0.6).
- The sounds the client now makes beside the server's packets 62 (the original does both: `World.playSound(entity ...)` reaches the client's `WorldRenderer`, and the server's `ServerWorldEventListener` sends the packet).
**Not done / open:** the Enderman's own `teleport()` in rain or fire (not guarded by `isMultiplayer` in the original: a client teleports it until the next packet; not ported, the server's copy is what the player sees); the snow golem's snow trail on the client world (`setBlock` unguarded); horse animations are still derived from the tick counter in the renderer (`horse_progress`), not from `HorseBaseEntity.tick`'s fields; a spider's `isClimbing` from data 16 on the client's physics; the carts' default display blocks other than the chest (furnace / TNT / hopper / spawner carts are drawn as empty carts); minecart sounds (`MinecartSound`); the ghast / blaze / dragon sounds the server plays. The ghast needs nothing more: its AI is `aiTick` (server), the tentacles read `ticks`, the face reads data 16.
**Tests.** Unit (`cargo test -p client`, 264): the cart's and the boat's data in place with the shake running down; step and fall sounds (no damage), the splash with bubbles and spray; the blaze's smoke / glide / crackle; the wolf's shake, spray, begging and a rebuild that keeps them; hurt / death / throw sounds; the graze counter; the bat roosting and flying; the body control of a sheep against the velocity turn of a spider. Live (`check_multiplayer_net.py --only remote_mobs`, new world `mp_mobs`): the blaze's smoke particles and `fire.fire`, a walking sheep's step sounds, a sheep's body within 75 degrees of its head in 25 samples, the bat hanging still under its block, the wolf wet in its pool with `mob.wolf.shake` heard; `remote_cart` now also checks that its log has no "is not ported". No static screen scene (the original renders the same scene lines, frozen: the new state is dynamic); the screens set is unchanged.

## D238 (placeholder number): two server panics from the live checks - a creative player in the End, projectiles over the dragon's parts (verified on the oracle; a Sonnet)
Both found by the D235 live runs (`mc_serve` + the Rust client); each reproduced as an oracle scenario first, then ported bug-for-bug.
- **1. A creative player walking into an end portal.** `ServerPlayNetworkHandler.handlePlayerMove` reads `server.getWorld(player.dimension)` first and goes on after `player.move(...)` with it: the portal block's `changeDimension(1)` has carried the player to the End (teleport to (100, 49, 0), `teleported = false`), a survivor is then sent back by "moved wrongly" (so it never gets as far as the chunk watchers), a creative player is not: `updatePositionAndAngles(packet x, y, z)` puts it at the packet's OVERWORLD coordinates inside the End and `PlayerManager.move` moves the End's chunk watchers there. The platform's chunks lose their last watcher and are queued; **`World.tickEntities` of the next tick removes the entities of an unloaded chunk (`entities.removeAll(entitiesToRemove)`, `notifyEntityRemoved`) - the player's, which `updateEntity` had not yet moved out of the platform's chunk** - while the handler goes on with the player OBJECT (it stays in `players`, only the entity list and the tracker lose it; it is no longer ticked by the world, `tickPlayer` runs from its move packets). The port removed the entity from `entity_map` and the next packet indexed it. Fixed in `World::tick_entities`: an unloaded-chunk removal of a player leaves it in the map (like the D193 dead player's removed body; `removed` stays false), takes it out of the entity order and tells the tracker (`EntityEvent::Removed`). Whether it happens depends on where the player's chunk lies in the unload queue (100 chunks a tick, the Java `HashSet`'s order): with the oracle's view distance 10 the platform chunk was unloaded two ticks later with the player already moved to another chunk, with the live game's view distance 4 (81 chunks queued) at once. The scenario therefore sets `view-distance=4` in its suite and records it (`viewdist i:4`; `start_records` reads it). Probe `ScenarioEndcreative` (`endcreative`): the player is teleported to (254.5, 263.5), made creative, walks 0.5 east twice into a patch of end portal blocks; the client then answers none of the platform's teleports (it falls from the overworld coordinates and sends its own place every tick, as the play-test client did), so `teleported` stays false and the handler repeats the teleport every 20 ticks. `oracle_endcreative`: 200 ticks identical (packets, player state, both worlds). Side find: `read_entity` (NBT) did not take the seven ids and Randoms of a dragon's parts (`add_entity_id` does): a saved dragon that came back with its chunk (the platform chunks reload after the teleport) numbered everything after it wrongly (the first draft of the scenario found it); fixed in `entity_nbt.rs`.
- **2. Projectiles over the dragon's parts.** `World.getEntities(self, box)` offers the parts (they are entities that `WorldChunk.addEntity` lists under the dragon) to a projectile's search; the port's `entities_in_box` offers pseudo ids and the fireball tick indexed the map with them. Ported: `ProjectileEntity.tick` takes the part's box (`hasCollision()` true; `EnderDragonPart.is(shooter)` is also true for the dragon), `FireballEntity.onHit` -> `part.takeDamage(DamageSource.fireball(this, shooter), 6)`, `SmallFireballEntity` (5, then `part.setOnFireFor(5)`), `WitherSkullEntity.onHit` (`DamageSource.mob(shooter)` 8, or `MAGIC` 5 without a shooter; no heal, as `!part.isAlive()` is never true; no wither effect, the part is no living entity): `EnderDragonPart.takeDamage` -> `EnderDragonEntity.takeDamage(part, source, amount)` (always true, the dragon turns - three floats - and only a source whose attacker is a player, or an explosion, goes on to `damageDragon`). **A burning part keeps burning:** the dragon calls `part.tick()` (`Entity.baseTick`) before it places each part, so a part set on fire by a small fireball takes `ON_FIRE` 1 every 20 ticks - a hit that turns the dragon again and draws three more floats (found by the first run: the dragon's Random was 3 draws off one tick after the fireball). `DragonPart.fire` + `dragon_part_tick` (water, lava, void and the portal steps are asserted away). A skull (shooter: a mob) hitting a ghast's fireball goes through `ProjectileEntity.takeDamage(mob source)` (`mob_deal_damage` gained the fireball arm: deflected along the attacker's look vector). Probe `ScenarioDragonskull` (`dragonskull`): the dragon 40 blocks above the platform (an explosion on End stone makes the original's block set tree-bin and non-deterministic, which the port refuses), every 4 ticks a ghast fireball / small fireball / skull / charged skull dropped 0.6 above one of the seven parts, shot by the player, by a chicken or by nobody (the server jar has no shooterless constructor of the ghast's fireball or the skull). `oracle_dragonskull`: 200 ticks identical, with hits by `Other` and `Player` sources on parts 1, 2, 3 and 5 and the fire ticks.
- **Not ported (panic, unchanged):** a thrown snowball / egg / pearl / potion hitting a part (`projectiles.rs`: "a throwable hitting an ender dragon part is not ported", a clean panic), a burning arrow or a shooter other than a player / mob for a skull on a part, a part in water / lava, the shooterless skull on anything but a part.
- **Live:** `check_multiplayer_net.py --only remote_endcreative` (a creative player through a portal of a server game: the server goes on 25 s after; the client, whose terrain is the server's, waits for platform chunks that the End's chunk map no longer sends it: the server side is the oracle's, the client's waiting is not checked against the original client). Tests: `oracle_endcreative`, `oracle_dragonskull`; `cargo clippy -D warnings` clean.
## D239 (placeholder number; several agents run in parallel): Performance round 7 - pending ticks in time buckets, the client's far pick from columns, ore veins (docs/PERF.md section 13; an Opus)
**Profile.** `crowd --crowd 8` (1.57 M pending ticks at the end): adding to and popping from the pending-tick `BTreeSet` + position hash + per-chunk `BTreeSet`s was 10.3 % of the tick thread (a `Vec<i32>` allocated per position, a rehash of a 1.5 M table, two tree inserts per tick). The client's `take_next` scanned the whole dirty list per `compileChunks` call (95-200 us in a 8000-section storm queue) and `likely_next` once per frame (130 us). Ore veins: 14-19 % of a crowd tick, mostly `set_block_in_chunk` and light.
**Decisions.**
- *`PendingTicks` in the faithful core* (`pending_ticks.rs`): a `BTreeMap` from time to priority groups of slab handles in creation order (new ticks are appends, the first tick is the front), a slab with a linked list and a small position hash set per chunk. Same order (`compareTo`: time, `priority - other.priority`, id), same refusals (`Block.areEqual` pairs), the hash set's quirks kept (restore adds to the ordered set regardless; a pop removes the first equal block entry of its position), same chunk-save lists. Core, not layer: a pure data-structure change with the identical observable order, no threads or timing, and every build and the oracle tests run it. Crowd tick 6.79 -> 6.26 s (-8 %), `gen` -14 %, peak memory 690 -> 488 MB.
- *Wild priorities* (|p| >= 2^30: a crafted save only): `compareTo` is then not a total order and Java's `TreeSet` orders by the shape of its red-black tree, which the old `BTreeSet` did not reproduce either; the structure orders by the same comparator and the chunk-save shortcut stays disabled (`wild_priority()`), as before.
- *The client's dirty list by column* (`mesh_queue.rs`): a mask and the marking `seq` per column; near sections from the 5 x 5 columns round the camera, the best far section by a ring walk with the monotone `float` bound `(16 r - 8)^2`, stopping only on a strictly greater bound; `take_next_scan` (the old loop) kept for `force` and unusable cameras and as the reference of a randomised differential test. `take_next` 95 -> 1.5 us, `likely_next` 132 -> 5.2 us. Faithful client code (the same picks in the same frames).
- *Ore veins*: only `while` loops and hoisted invariants (the same double operations): about 1-2 %, kept because it is free of risk; the divisions-once-per-row variant measured no gain and was dropped. The remaining cost is vanilla's block placement and light order.
- Alternatives rejected: sorting ties of a time bucket by a per-bucket tree (the append case is the whole workload); a global chunk-keyed structure only (the order is by time); a persistent best-far heap (the camera and the visibility change every frame, the ring walk needs no invalidation).
**Open.** Ship the layer (the user's call); the integrated world on its own thread; population's liquids and light.
**Verified.** `verify.py 9aaa81ec`: 1412 passed, clippy clean; testpar release with both layers: 538 passed; unit tests against the old structure (24 x 6000 random operations, shuffled ids, priorities near 2^30, a 60 000-tick backlog) and for the column search (300 random queues x 80 operations against the plain scan, 5000+ picks, tie / alias / NaN / far cameras; four mutants killed); crowd probe stress (layer off, 1, 8, 16 workers, jitter) identical to main's core in regions, raw sectors and per-tick packet digests; screens.py all 140 / 140 identical with the default client; with the client layer 139 / 140, and `nv_day` (0.061-1.24 %, max channel 1) flakes also with round 6's layer client: a pre-existing layer non-determinism, listed in PERF.md 13.4.
## D240: `mc_jvm::java_math` - java.lang.Math per platform, so a Linux mc_serve computes like Java-on-Linux (a Sonnet; D220's plan)
**What.** New module `crates/mc-jvm/src/java_math.rs`: `sin`, `cos`, `pow2`, `pow`, `frem`, `drem` (`java_frem` / `java_drem` in `lib.rs` delegate to it). Every non-MathHelper `Math.sin` / `Math.cos` call site of the port (26 in `mc-core`: PrimedTnt, boats, minecarts, `PlayerEntity.dropItem` scatter, the dragon's / End's launchers, LookAroundGoal, celestial angle, Nether cos table, Stronghold, LargeOakTree) calls `java_math::sin / cos` instead of `strict_trig`; `strict_trig` stays pure `StrictMath` (its test is unchanged). The three `Math.pow(2.0, y)` sites (note block pitch, dragon wings, client mobs) call `java_math::pow`, LargeOakTree's `Math.pow(x, 2.0)` calls `pow2`. The client crate keeps `strict_trig` (rendering, no Linux oracle).
**Measured, not assumed.** New probe suite `javamath2` (`oracle/java/src/oracle/JavaMath2Probe.java`, one dispatch line in `Probe.java`, no `oracle.py` change): raw bits of `Math.sin` / `cos` (63k inputs: dense below pi/4, +-70 ulps around the pi/4 boundary for 14 centres and +-1500 ulps around the double pi/4, random, entity-style floats, specials), `float %` / `double %` over every special pair (NaN signs, quiet payloads, infinities, signed zeros) plus 400 random pairs, and `Math.pow` (`x, 2.0` and `2.0, y`, first 150 calls each). It is captured **per machine** (goldens never travel) and `oracle_java_math` (`crates/mc-jvm/tests/oracle_java_math.rs`) compares `java_math` with the golden of the machine it runs on. The records are produced by a child JVM with **`-Xint`**: on Windows `Math.sin` / `cos` and `%` depend on the compilation tier (see below), so an in-process capture is not deterministic (the first try was `NON-DETERMINISTIC`); the interpreter is what the cold call sites get and is reproducible. `javamath2` is deterministic on the PC, GCP and Oracle.
**Findings on the Windows JVM (Zulu 8, `-Xint` / `-XX:TieredStopAtLevel=1` / `-XX:-TieredCompilation` compared):**
- `Math.sin` / `cos`: the interpreter and C1 are bit-identical to `StrictMath` (fdlibm) on all inputs; **C2 differs on 474 sin + 703 cos of 56970 (~1 %, first version of the probe)** (an x87 value at 53-bit precision), only when a loop is hot enough to be C2-compiled. That is the D29 non-determinism. The port models the interpreter / C1 (fdlibm): it is what cold sites (a player's `dropItem`, world generation) and the goldens see.
- `%`: invalid operations (`inf % x`, `x % 0`) give `0x7fc00000` / `0x7ff8...`, **negative only for a -infinity dividend** (not "the dividend's sign" as `java_frem` said: `-0.0 % 0`, `-1 % 0` are positive; the old rule was only ever exercised by `+-inf % 360` in `math.golden`, where both agree). NaN operands come back quieted. A *signalling* NaN operand is tier-dependent: the interpreter's runtime call (`_WIN64` `SharedRuntime::frem / drem`: "x mod infinity is x", then MSVC `fmod`) returns a double sNaN untouched, compiled code quiets it (`math.golden`'s `wrapDegreesD` of `0xfff58f5eba23c2d1` is quiet; the first `-Xint` capture said otherwise and failed `oracle_math`), and NaN % NaN differs between tiers too. The probe leaves signalling NaNs and NaN % NaN out; the port always quiets. The game produces neither.
- `Math.pow(x, 2.0)` is `x * x` and `Math.pow(2, y)` (25 note pitches, 125 more) equals Rust's `powf` bit for bit on all 150 + 150 interpreted calls.
**Findings on the Linux JVM (GCP Intel Xeon 2.80 GHz and Oracle AMD EPYC 9J14):** `sin` / `cos` = x87 `fsin` / `fcos` for |x| < pi/4 (the double `FRAC_PI_4`, strict `<`), fdlibm otherwise (Rust inline asm `fld qword / fsin / fstp qword`; Linux' default x87 control word is extended precision, as in HotSpot; all st registers declared clobbered): 0 mismatches in 125940 values, including all boundary records. Invalid `%` is the negative default NaN (`0xffc00000` / `0xfff8...`) whatever the sign of the dividend; NaN operands are quieted (glibc `fmod`: `(x*y)/(x*y)`), also for `x % inf`. `pow` (interpreted): 0 of 150 `pow(x, 2.0)` differ from `x * x` and 0 of 150 `pow(x, y)` from Rust's `powf` - the "44 of 200000" and "10 % of 2^y" of D220 are real but not reachable by the sites that exist (they cast to float / are cold); `pow2` stays `x * x` (C2's choice; the interpreter's 1-ulp cases would need a JIT model) and `oracle_strict_trig` no longer asserts `powOk` on non-Windows (`cfg!(windows)`).
- **Intel and AMD differ in the x87 instruction itself:** 2 of 125940 `fsin` / `fcos` results (e.g. `sin(0x3fe16b0e955aff63)`: `...d9af` Intel, `...d9ae` AMD, 1 ulp) differ between the two CPUs in the *Java* golden, and Rust running the same `fsin` instruction on each CPU reproduces its own machine's value. So the goldens of the two VMs are not interchangeable for entity doubles near those inputs, but each machine is self-consistent; `golden_diff.py javamath2 gcp oracle` shows them. (D220 had found the VMs agreeing on 180 of 182 files: the two others are this.)
- Platforms other than Windows and Linux x86_64 use the Windows model (no oracle).
**Evidence.** `oracle_java_math`, `oracle_strict_trig`, `oracle_math`, `oracle_cmds3`: PC (Windows, Windows goldens) 4 of 4 pass; GCP (Linux, Intel) and Oracle (Linux, AMD) 5 of 5 pass each with their own Linux goldens (math, sine and javamath captured on Oracle for this; cmds3 was the tick-71 `dropItem` cos scatter: ...4b43 on Linux, ...4b44 on Windows). Mutants of the Linux branch, run on GCP against `oracle_java_math`: x87 off (always fdlibm) is killed (`mcos(0x3fe921fb54442d17)`, line 6); the boundary moved by one ulp (`<=` pi/4, or `< pi/4 + 1 ulp`) survives even with +-1500 ulps recorded each side: at the single input each of them changes, fsin / fcos and fdlibm give the same double, so the golden cannot tell them apart (and neither can the game). The boundary is pinned to where the two models disagree, not to the ulp.
**Verify (commit 55f1e237).** PC: `verify.py` -> `VERIFY OK 55f1e237` (1416 passed in both profiles, clippy clean). GCP (Linux, Intel): the first `remote.py verify` gave 1396 passed, 18 failed = 9 tests x 2 profiles: 7 had **no golden on the VM** (suites added after the D220 capture: tpfar, creativevoid, liquidmix, portalobs, creativeportal, slimewater, endportalfly), `witherbuild` ("0 charged skulls") and `place` ("the dirt was placed"). Capturing the seven suites and `worldwitherbuild` on GCP (`remote.py capture ... -j 8`, all deterministic) fixed eight; the second verify gave **1412 passed, 2 failed = `mc-server/oracle_place` in both profiles**, a stale scenario (D220: re-captured with today's probe the world no longer matches what the test assumed; the PC golden predates D150), not platform math. **`oracle_soak` (300000 ticks, the skeleton's x at tick 32720), `oracle_cmds3`, `oracle_math`, `oracle_strict_trig`, `oracle_furnace`, `oracle_d172_nbt` all pass on GCP now.** So GCP verify is a valid push gate for everything except `oracle_place`.
**Not done / open.** `Math.sin` in C2-compiled code on Windows stays unreproducible (D29); `float`/`double` `%` NaN % NaN payloads; client crate still on `strict_trig`; the Math table of `MathHelper` (built with Rust's `sin`) is untouched (its golden agrees on both platforms).

## D241: One list of client packet ids for the socket layer and the handler dispatch

**What.** `netio.rs`'s `is_queued` was a hand-written `matches!` list of the play-state ids passed to `queue_incoming`; every other id was dropped with "handling it is not ported". Packet 202 (`PlayerAbilities`, `handlePlayerAbilities`) is handled by the dispatch in `handler.rs` but was missing from the list, so a live creative player's flying was lost. Now:
- `handler::HANDLED_IDS` (`pub const`, module level) lists the 24 ids the dispatch handles: 0, 3, 7, 10-16, 18, 19, 27, 101, 102, 106, 107, 108, 130, 202, 203, 204, 205, 250.
- `netio::is_queued` is `HANDLED_IDS.contains(&id)`. 255 (connection closing) stays a socket-layer case.

**Why.** Two lists drifted (D199 patched 27 / 107 the same way). One list cannot drift from the dispatch arms unless an arm is added without the constant.

**Guard.** `socket_forward::every_dispatch_arm_is_passed_to_the_tick` reads the arms of `handle_incoming` from `handler.rs` (lines indented exactly 12 spaces, up to `other => panic!`) and asserts they equal `HANDLED_IDS`; it also checks `is_queued` for all ids 0..=254.

**Vanilla check.** `reference/src/client/.../ServerPlayNetworkHandler.java:806`: `handlePlayerAbilities` sets `abilities.flying = packet.isFlying() && abilities.canFly`. The Rust arm does the same, so 202 is handled, not ignored. Only 202 changes behaviour: the other ids already had arms and were already queued (their vanilla checks are unchanged here).

**Alternatives.** A `fn handles(id)` with a `match` (same drift, one more place); a macro generating both the arms and the list (cleaner, but harder to read). The source-scan test is textual; it is only a guard for the drift direction the bug came from.

**Evidence.** Mutation: removing 202 from `HANDLED_IDS` fails `every_dispatch_arm_is_passed_to_the_tick` and `player_abilities_flying_reaches_the_handler`. Restored: `socket_forward` 3 passed. Regression: `testpar --profile release -p mc-server -p mc-core --no-doc`: 418 passed, 0 failed. Clippy `-D warnings` on mc-server all targets: clean.


## D242: crash safety for mc_serve, and three reachable panics ported

**What.** (A) The port keeps its "not ported" panics, but contains them as vanilla contains exceptions.
- A panic while one connection's packets are handled (`Net::handler_tick`, `catch_unwind` around `handle_incoming`) is
  `ConnectionListener.tick`'s `catch (Exception)`: log "Failed to handle packet for NAME/IP: <message>" (+ the hook's
  location and backtrace), then `disconnect("Internal server error")` = the normal kick/disconnect path. The rest of that
  player's tick does not run (the exception skips it in vanilla). Other players and the server go on.
- It is only contained when the state can be trusted (`Net::contain_packet_panic`): the player is still on the list, its
  dimension can be entered and its entity is in that world's map, and the kick itself does not panic. Otherwise the
  panic goes on as a tick panic.
- Panics no longer lose state on the way out: `handler::with_player` puts the entity back, `Server::with_net` and the three
  `hooks.take()` sites (`World::with_hooks`) put the `Net` back, then re-raise.
- A panic of the tick (`mc_serve` main loop, `catch_unwind` around poll/tick/save) is `MinecraftServer.run`'s catch +
  `finally`: `FILES/crash-reports/crash-<yyyy-MM-dd_HH.mm.ss UTC>-server.txt` (message, location, backtrace, tick),
  then the overworld is put back in the slot (`Server::recover_after_panic`) and the same `save()` as `stop` runs (players,
  chunks of all three dimensions, data files, level.dat), exit code 1.
- Test hooks: `Net::test_panic_packet` / `test_panic_tick`; `mc_serve` reads `MC_SERVE_TEST_PANIC_TICK`.
- (B) Ported, each with the oracle `crashfix` (ScenarioCrashfix, `oracle_crashfix`: 2273 packets in 100 ticks identical):
  1. block at y=255, face 1: "build.tooHigh" (red, arg 256) as a system chat packet, then the two block updates.
  2. anvil rename: `new String(data)` in the JVM default charset (`mc_jvm::JString::from_default_charset`: windows-1252 on
     Windows, UTF-8 elsewhere, like `java_math` per platform), `stripInvalidChars` per UTF-16 unit, limit 30.
  3. enchanting table drag: no panic; the HashSet order of `InventorySlot` identity hashes cannot show (copies per slot,
     cursor replaced after the loop, the table's slot is one Random draw); the golden is `deterministic` over reruns.

**Found by the oracle.** `SharedConstants.isValidChatChar` is `c != 167 && (font.txt contains c || c > ' ')`; the server
jar's font.txt only has the space below 33, so DEL (127) is valid. `chat.rs::valid_chat_char` wrongly rejected it (also in
chat); now `c != 167 && c >= 32`.

**Alternatives.** Treat every packet panic as a tick panic (rejected: one crafted packet stops everyone); catch inside
each handler (rejected: the catch belongs where vanilla has it); a feature-gated panic hook for the tests (rejected: the
plain hook field costs one compare).

**Evidence.** `crash_safety` (3 tests, 127.0.0.1 sockets; the tick test runs the real `mc_serve` binary, checks the crash
report, `players/keeper.dat`, and `level.dat` time >= the panic tick), `oracle_crashfix` identical, regression run
421 passed, clippy `-D warnings` clean on mc-jvm / mc-core / mc-server.

**Open.** The golden's charset is the machine's (the test asserts `charset` against `DEFAULT_CHARSET`); a Linux VM whose JVM
defaults to ASCII needs its own handling. UTF-8 malformed-input replacement was not checked on a UTF-8 JVM.

## D243: The gates report their own verdict (screens, verify, export)

**What.** Review 2.4 found three gates that could pass by being unread. Now:
- `screens.py diff` / `all` end with `SCREENS OK n/n` (exit 0) or `SCREENS FAILED k of n: <names>` (exit 1). A scene fails
  when a pixel differs above `--tol` (the `--tol` meaning is unchanged: per-channel), when its render or oracle file is
  missing, or when screendiff refuses it (size). `summary()` is the one place the verdict is made; `test_screens.py` covers it.
- The four `outlinedump` scenes (outline_b1a, outline_b1b, outline_gridA, outline_gridB) are compared, not skipped. The
  client's `outline dump: N blocks, B different` line (rust.log) must have N equal to the block count of the original's
  outline.txt and B = 0. `outline note` lines (blocks the random ticks changed, or blocks that keep earlier bounds) are
  counted and printed but do not fail; today they are 1, 0, 27 and 8 notes.
- `verify.py --perf-layer` (off by default): testpar `--profile release --features mc-server/perf-layer,client/perf-layer`
  in its own target dir, then clippy `--all-targets` with the same features. `verify.py --export`: builds the snapshot's
  mc_serve and runs `check_world_export.py --exe <it>`. Passes run in order and each runs only when the ones before are
  green; `VERIFY OK` only if every requested pass is green. `remote.py verify` forwards both flags.

**Why.** "140 / 140" depended on someone reading the output; the outline scenes were never compared; the perf layer and the
export purity check were not part of any gate.

**Alternatives.** A per-scene `--max-mismatch` percentage (rejected: the gate is exact, 0 pixels, as before). Counting
notes as failures (rejected for now: the 36 notes on the grid scenes are the accepted "not comparable" cases; the
coordinator may tighten this once the random-tick cases are understood).

**Evidence.** `test_screens.py`: 12 tests pass (summary exit codes and line, outline pass / count / difference / missing
summary / crash, missing files). The four real outline logs from the main checkout compare `SCREENS OK 4/4`.
`verify.py --help` and `remote.py verify --help` print without running the suite. No full verify was run (PC busy).

## D244: golden data backup and VM pull (`tools/scripts/backup_goldens.py`)

**What.** A script that keeps a second copy of `oracle/golden` (27 GB on the PC) on another disk, and pulls the cloud VMs'
goldens that the PC lacks. Default PC backup dir `D:/mc-golden-backup/pc`; VM dir `D:/mc-golden-backup/<vm>`.
- Mirror: only new or changed files (source size and whole-second mtime against `MANIFEST.txt`). Plain `*.golden` files
  outside `golden_gz.DIRECT` are stored as `<name>.golden.gz` (mode `gzip`), every other file byte for byte (mode `copy`).
  Each copy is verified by reading it back (gzip: decompressed) against the source SHA-256, and the source must not change
  while it is read. Nothing is deleted.
- `--restore`: copies back into the golden dir; identical files are skipped; a local file newer than the backed-up mtime is
  refused unless `--force`; restored files get the backed-up mtime.
- `--vm gcp|oracle`: lists the VM's goldens with the same listing code (run by `python3 -I` on the VM over ssh stdin) and
  pulls only the files whose logical name (without `.gz`) or size is missing on the PC. Logical size of a `.gz` is the gzip
  ISIZE trailer, so a gzipped VM copy compares with the PC's plain copy.

**Why.** Review 2.6 / item 8: the goldens have no backup, the VMs' credits end within a week, and the Linux goldens and the
GCP push gate depend on the VMs. The text goldens are gzipped on the backup disk to save space (ratio not measured yet).

**Alternatives.** rsync over ssh (not installed in Git Bash here; would need cygpath translation for D:): not used.
Tar stream over the existing ssh plumbing (`remote.py` VMS / REPO / `_opts`) was chosen: it needs nothing new, and the
extraction is checked against the listed sizes. Compressing all goldens in place (golden_gz.py) was rejected: the PC
copy must stay plain for the tests that read goldens directly.
Symlinks and junctions inside a golden dir are skipped, never followed; the default source is the main checkout's
`oracle/golden` even when run from a worktree (whose `oracle/golden` is a junction).

**Evidence.** `python -I tools/scripts/test_backup_goldens.py`: 12 tests (junction and gzip listing, mirror idempotence,
change detection, dry run writes nothing, restore round trip, newer-file refusal, corrupt backup detected, unsafe manifest
names refused, the VM tar stream takes only wanted and size-matching members, differing() by name and size). Dry runs on
the real data only (no writes): PC mirror lists 2372 files (26.55 GB) to copy; `--vm gcp --dry-run` lists 342 VM files,
40 differing (307.5 MB).

**Open.** Not run yet, as the brief asked: the full PC mirror (26.5 GB to D:), the VM pulls, and a restore on the real
data. The oracle VM dry run is not done.

## D245: a scene pins the render ticks from the start (the `nv_day` flake was the torch flicker, not the layer)

**What.** `main.rs` calls `Game::pin_render_ticks(s.anim)` right after `Game::new` for a `--scene` run (before the first
tick), not only in each rendered frame. `pin_render_ticks` sets `anim_pinned`, which `tick_light_map` (torch flicker),
the atlas animation tick and the table-book tick respect.

**Why.** PERF.md 13.4 saw `nv_day` with the performance layer at 0.061 % / 1.240 % (blue channel off by one) in 2-3 of 8
renders. The cause is not a worker thread and not the layer: the scene's meshes are bit-identical in every run (hash of
every section's vertex data over 16 runs, bad runs included). What differs is the lightmap. A scene pinned its render
ticks (`anim_pinned`) only inside the first rendered frame, but the timer can run ticks before that frame (after a slow
load it catches up, up to 10 per frame). `Game::tick_light_map` steps the torch flicker with `Math.random()` while
`anim_pinned` is false (`DBG` trace: 2-9 flicker steps before the first frame, flicker up to +-0.4), and the pinned frame
then uses that flicker (`flicker * 0.1 + 1.5` in `light_map`): a one-level change in a few pixels (blue first, near a
rounding boundary). The layer only changes the odds (threads competing for the CPU during load make a long first frame
more likely): the layer build with `MC_PERF_LAYER=0` also failed (4 of 16) under CPU load. The default build was 10/10
clean only because an idle machine runs no tick before the first frame.

**Alternatives.** Resetting the flicker to 0 when pinning (hides the ticks that already ran: the atlas animation and
table books would still have ticked); removing the pre-frame ticks (a timer change for every run).

**Evidence.** With 12 busy-loop processes on 32 threads: before, 12-20 of 30 layer renders bad (flicker steps in every
bad run, none in the clean ones except tiny flickers); after, layer 30/30, `MC_PERF_LAYER=0` 20/20, layer without load
12/12 at 0.000 %. Mesh digests identical in all runs before the fix.

## D246: held and dropped items sample the stitched atlas (the last three scene pixels)

**What.** `ents_invisible`, `hand_bow_pull2` and `hand_pickaxe` each differed from the original by one pixel
(max channel difference 38 / 47 / 50; `screens.py` printed `0.000 %` before it failed on any pixel). Pre-existing: the
same three pixels at aeec7ca (rendered in a scratch worktree), so not a regression. The pixel is a stair of the
sprite's alpha-tested front face: an opaque texel in one picture, a transparent one (the extruded slab behind it shows)
in the other.

**Why.** The port bound every item sprite as a texture of its own (16 x 16, coordinates pulled in by `0.01 / 16`),
the original samples the stitched 512 x 256 items atlas (`uMin = x / 512 + 0.01 / 512` ...). The two agree to ~3e-5
texel, but a pixel centre that lies that close to a texel edge flips with the rounding of the interpolated coordinate.
The sampled texel depends on the exact floats the GPU interpolates, so only the same texture size and the same
coordinates reproduce it.

**Fix.** `Ctx::bind_atlas_sprite(atlas, name)` binds the stitched atlas (blocks: the world's `Atlas::stitch`; items:
new `Atlas::stitch_items` over `item_atlas_table::ITEM_ATLAS_SPRITES`, 206 names + `missingno`, 512 x 256) and returns
`[uMin, uMax, vMin, vMax]` from `TextureAtlasSprite.init`. Used by the extruded held item (`item_in_hand`: the hand and
every mob / player), the dropped item (fancy extrusion and the flat billboard). The compass and clock frames are
patched into the atlas image and `tick_special_sprites` updates their region with `glTexSubImage2D`.
Other `bind_sprite` users (GUI items, particles, vehicles, projectiles) keep the sprite textures; they have no pixel
difference in the 140 scenes, but the same tie can occur there (list: `item_render.rs` GUI items, `particles/mod.rs`,
`vehicle_render.rs`, `entity_render.rs` potion / fireball).

**Evidence.** The three scenes exact (`max 0`); `screens.py all` = `SCREENS OK 140/140`;
`atlas::tests::items_layout_matches_captured_atlas` checks the stitched layout and frame counts against the original's
`atlas_items.txt`. `SceneShot.java` now also writes `atlas_items.txt`; the capture of `hand_pickaxe` was redone and its
`vanilla.png` is byte-identical to the old golden (deterministic).

**Alternatives.** Loosen the gate (`--tol`): refused. Perturb the sprite UVs until the pixel matches: a special case.

## D247: server.properties and level.dat as vanilla; region storage that cannot lose a region (review 3.2, 3.3)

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

## D248: The fishing rod (346) and its bobber, server side (a Sonnet; verified on the oracle)
**What.** `FishingRodItem.startUsing` (`World::player_use_fishing_rod`) and `FishingBobberEntity` (`Entity::Bobber(BobberEntity)`,
`world/fishing.rs`): the cast (`random.bow` from the static Item.random, the thrower's constructor at `y + 1.62 - eyeHeight`, 0.16 back and
0.1 down, `thrown(.., 1.5F, 1.0F)` with the bobber's own Random), the tick (thrower gone / dead / not holding a rod / more than 32 blocks
away: removed; hooked entity: copies its place and returns; in-ground; ray trace and the nearest entity box grown by 0.3 - the thrower is
passed by for 5 ticks -, `takeDamage(thrown, 0)` hooks what takes the hit; `Entity.move` with its step distance, the swim sound and the
block's step sound (`makesSteps()` is true for a bobber); the five water slices, the bite roll `nextInt(500)` / `300` in rain, the splash
sound and the particles' draws, the drag), `retrieve()` (wear 3 for a hooked entity, which gets `0.1 * d + sqrt(d) * 0.08` as velocity; wear 1
and a raw fish flying to the thrower, the fish-caught statistic 2025 and an orb `nextInt(6) + 1` at the thrower when `fishTravelTimer > 0`;
wear 2 when in the ground), `swingArm` (new `EntityEvent::Swing`: the trackers only, not the player), the AddEntity packet (type 90, data
the thrower's network id, so the velocity goes along) and the tracker entry (64, 5, velocity). `thrown_damage_entity` now returns
`takeDamage`'s result. `Entity::Bobber` is not saved (not in `Entities`), has no collision, and is listed with the lightning's `markDamaged` kinds.
**Vanilla quirks kept (all seen on the oracle).** A bobber that hits a block sets `inGround` but never `blockX / Y / Z` / `block` (-1 / -1 / -1 / 0):
the next ticks read the block at (-1, -1, -1) (air, equal to `block` 0), so it hangs in the air where it was for exactly 1200 ticks and removes
itself (`remove()` clears the thrower's field). A bite needs the fish timer: the line reeled in the tick after a dip gives a fish, `fishTravelTimer`
counts down only in water. An entity hit replaces a block hit (`HitResult(entity)`), and a player can never be hooked (`takeDamage(.., 0)` is false): a bobber cast
straight up falls back through its thrower's box (grown by 0.3, after 5 air ticks) without hooking or stopping, and lands in the ground below.
`liquid.splash` of the bobber entering water is sent (the throwables' port draws the same floats but sends no sound: see open).
**Oracle.** `ScenarioFishing` / `worldfishing` (400 ticks, a stage with a pond; Item.random and the bobbers' `nextInt(500)` / `(300)` pinned with
`PinRandom`): cast + bite + reel (fish, orb, stat, wear 1), reel without a bite, onto the stone (wear 2), a cow hooked and pulled (wear 3), slot
change and 40 blocks of walking (bobber removed by its own tick), rain (bound 300), straight up through the thrower, the thrower's 5-tick
exemption against a wall (the player steps into the path before the 4th / the 5th air tick: the wall is hit / the entity hit overrules it), the
distance rule on a bobber in the ground (squared distance 1023.9 kept, 1024.5 removed), a rod that breaks (the second player hears it), creative.
`ScenarioFishing2` / `worldfishing2` (1300 ticks, rain, lava, no animals): a bobber burning in lava, 1200 ticks in the ground, a new cast after that,
the player's death. `oracle_fishing`: 12969 packets in 400 ticks identical (13 casts, 10 reeled in, 3 removed by the bobber's own checks, 2 fish,
2 orbs, hooked, in the ground); `oracle_fishing2`: 1300 ticks identical; both connections and every entity's state. The two goldens are
byte-identical on Windows and on the GCP VM (sha256 dce44130... / 43ef7c63...). Regression on GCP: mc-server + mc-core release 448 passed, 0 failed.
**Mutants** (by hand, 22, each killed by `oracle_fishing` / `oracle_fishing2`): drag, water factor, bite dip / timer / sound volume, rain bound,
the 1200 ticks, the 32-block rule (1023 and 1025), the thrower exemption (4 and 6), the held-item check, wear 2 / 3, the pull velocities, the
orb value and place, the hooked entity's y, the swim sound volume, the cast's sound and 0.16 offset, the in-ground block comparison. Three
survived at first (the exemption 4 and 6, the distance 1025): scenario K was added for them.
**Alternatives rejected.** Setting `blockX / Y / Z` on the hit (a "fix"); folding the bobber into `ThrownEntity` (different tick, base tick and
retrieval; a separate kind keeps the throwables' tests untouched).
**Open.** The client draws neither the bobber nor its line (the client port ignores spawn type 90); the `random.fizz` path of a burning bobber put
out by rain/water is ported but not reached (a bobber in lava is under the rain's precipitation height); a bobber in a nether portal or changing
dimension panics; `ThrownEntity` still sends no `liquid.splash` when entering water (vanilla does: `Entity.checkWaterCollisions`), found while porting.

## D249: leaf shimmer report - the terrain filtering was right, the camera angles were not lerped

**Report**: distant leaves look more shimmery in motion and less resolved in the Rust client than in 1.6.4.

**Checked, vanilla = port (no change)**
- Terrain atlas filtering: 1.6.4 has no mipmaps, no anisotropic filtering and no LOD bias. `TextureUtil.upload` sets
  `GL_TEXTURE_MIN_FILTER` / `MAG_FILTER` to `GL_NEAREST` (`blur` false) and the atlas is one level; the port's
  `Texture::upload` and `apply_mcmeta` do the same (`grep MIPMAP|ANISOTROPY|GenerateMipmap crates/client` finds nothing, and
  vanilla has nothing to port). The only `GL_LINEAR` uses are the lightmap, the title panorama and `blur` mcmeta textures.
- Window / pixel format: the client asks for a 24-bit depth, 8-bit alpha config, no MSAA, no sRGB framebuffer, physical
  pixel sizes (`PhysicalSize`), so no DPI upscaling. Hardening: the config picker now takes the one with the fewest samples
  (it took `configs.next()`: a driver listing an MSAA config first would have smoothed edges that vanilla leaves hard).
- Oracle scenes at the user's window size (2000x1125, a swamp's leaves out to 128 blocks): `leaves_big` and `leaves_big_step`
  (0.35 degrees turn) are pixel-exact: the static render, fog and leaf alpha test are not the cause.

**Found and fixed (motion only; every old scene pins last == current, so none could see it)**
- `GameRenderer.transformCamera` draws the first-person view at `lastYaw + (yaw - lastYaw) * tickDelta` and the same for
  pitch (also the sleeper's view); the port rotated by the current `yaw` / `pitch`. Now lerped (`game/hand.rs`).
- `WorldRenderer.render` re-sorts the chunks (when the camera moved 4 blocks) and orders them by `camera.x/y/z`, not by the
  interpolated position; the port used the interpolated one (`render_world.rs`, `render_pass(cam, pos, ..)`).
- Scenes can now pin the previous tick: `lastx lasty lastz lastyaw lastpitch` (SceneShot sets `lastX` and the world
  renderer's `prevX`, which vanilla keeps apart; the port's `prev`, `last_yaw`, `last_pitch`). Scenes `leaves_big_lerp` (all
  five + partial 0.37) and `leaves_big_yaw` (yaw only, partial 0.5) are exact; with the old rotation `leaves_big_yaw`
  differs in 60 % of the pixels (negative control).

**Open**: `leaves_far.pending` = the same camera at view distance 0 (far plane 512): 0.012 % of the pixels differ by <= 3
levels, only on the fog-attenuated far rim (hill and tree silhouettes at ~250 blocks); view distance 1 and a 854x480 window
at distance 0 (max 2) show the same kind, so it is the far range, not the size. Not chased: invisible, and not a filter.
Scripted demo / play-test setups that assign `self.yaw` directly now sweep the lerp for one tick (`last_yaw` catches up at the
next tick); cosmetic.
Alternatives rejected: adding mipmaps (not in 1.6.4; would make the port differ from the oracle).

## D250: Different trees / ponds between the original single-player and the sandbox = chunk LOAD ORDER (not a population bug)

**Report (play-test 2026-10-15).** Seed 570934497, spot 895 / -255 (chunk 55,-16, Forest), the original 1.6.4 single-player
(MultiMC "Vanillia 1.6.4", save `seed test`) vs the Rust sandbox (`run/sandbox/saves/seed test`): same terrain, other trees,
slightly other ponds, "more apparent in oak forests".

**Saves compared** (copied read-only; both level.dat seed 570934497; biome arrays identical in all 365 compared chunks).
614 chunks populated in both worlds, block for block: tree blocks (log / leaves) 26 715 differ (window 50..60 x -20..-12:
5 230), ground / ore veins 41 244, ponds and lakes (water / ice) 4 457, plants 1 539, lava flow state 16 981 and snow
layers 7 863 (those two partly just the time of the saves: 15 985 vs 5 460 ticks), mineshaft blocks 371. Tree trunks mostly
agree (1 270 of 1 428 / 1 395 trunk bases), the leaf shapes and a tenth of the trees do not; chunk 55,-16 itself has 187 other
blocks, its neighbours 50-400 each. 195 chunks the original populated at its fringe the sandbox did not (different view set).

**Cause: order.** `populateChunk` seeds from the chunk position, so a chunk's own features are order independent, but they
spill into the +x / +z neighbour, see what is already there (trees refuse spots and take their leaves from air only), and
the big oak generator keeps per-biome state for the JVM's life (D31). So WHICH chunk is loaded when decides.
- Test 1 (GCP, original server, suites `worldpopvan` / `worldpopring`, `ServerProbe` mode `popworld`, `PopOrderProbe.java`):
  seed 570934497, spawn area, then a player at chunk (42,-16) moving to (56,-16), view 8, chunks loaded (a) in `ChunkMap`
  order, (b) in the sandbox's old ring order. The port loading the same lists: **1152 / 1152 saved chunks byte-identical
  in both orders** (`oracle_population_order`). The ORIGINAL's two worlds differ from each other: 293 of 1152 chunks,
  178 327 blocks (leaves -> air 65 921, air -> leaves 41 912, logs 4 815 / 4 576 ...; chunk 55,-16: 187). So the port
  populates right; the order alone makes the other trees.
- Test 2: the integrated server loads through `ChunkMap` (whole view square x outer / z inner on `addPlayer`, the entering
  chunks the same way in `movePlayer` after 8 blocks of drift), view distance 10 (the original's F3 shows 441 = 21 x 21;
  the sandbox: 17 x 17). The sandbox loaded Chebyshev rings nearest first, view 8: another order and another set.

**Fix (small, order only).** `mc_core::view_order::ViewTracker` (= `addPlayer` / `movePlayer` without the world; test
`view_tracker_is_the_vanilla_order` proves it yields the golden's vanilla list); the sandbox's `simulate_world` queues what it
returns and loads two per tick (six while the area is empty) in that order, view radius 10 in every dimension; the camera's
own chunk jumps the queue after a teleport (deviation: vanilla loads the entering area within the tick).
**Left (not vanilla yet):** no chunk unloading / reload (vanilla drops chunks outside the view, which changes when a
fringe chunk's neighbours "exist"), `world_load.rs` preloads rings for a saved world, vanilla loads the spawn area
every session, other loads (mob / fluid / entity code touching unloaded chunks) are not modelled, and big oak state across
worlds in one JVM (vanilla single-player keeps it from earlier worlds of the session; the sandbox starts fresh per process).
The real fix is the planned integrated-server slice. Existing saves keep the trees they already have.

## D251: the fishing bobber and its line on the client; throwables splash when they enter water (a Sonnet; verified on the oracle)
**What (client).** `handleAddEntity` type 90 (`Entities::add_object`): a bobber of a player the client knows (the local player, or a table player;
a stranger's makes no entity) becomes that player's `fishingBobber` (`Entities::own_hook` for the local player, copied to `body.fish_hook` after
the net tick; `PlayerEntity.fish_hook` of a table player); `remove()` clears the field unconditionally, as vanilla's does. The velocity packet is
`lerpVelocity` (kept apart: `BobberEntity.lerp_velocity`), a position packet `lerpPositionAndAngles` (3 steps). `World::bobber_client_tick`
(`fishing.rs`, dispatched from `client_tick_projectile`): `Entity.tick`'s water, the lerp branch, then the server's flight without the server-only
parts (no thrower / hooked-entity checks, entities from the client's table, `takeDamage` hooks nothing); the bite's bubbles / splash are returned
as particles (the server's `bobber_after_move` is the same code with the draws only). A bobber that removed itself (1200 ticks in the "ground",
the void) leaves the table. `FishingBobberRenderer` (`entity_render::render_bobber`): the particle sheet's cell (1, 2) billboarded, then the
line as a 16-segment `GL_LINE_STRIP` (colour 0, lighting and texture off) from the rod's tip (first person: `Vec3d(-0.5, 0.03, 0.8)` turned by the
thrower's pitch, yaw and swing) or the model's hand (`bodyYaw`, `eyeHeight` 1.82 of a remote player; any third person view). `View` got
`perspective` and `thrower` (a `BobberThrower`: last / current place, angles, body yaw, attack progress, eye height). A player with a bobber out
holds a stick in the model (`player_equip`, `PlayerRenderer.renderSpecials`); the first person hand shows `fishing_rod_cast`
(`PlayerEntity.getItemSprite`). Client use (`FishingRodItem.startUsing` with `isMultiplayer`): the cast plays `random.bow` and swings the arm,
a retrieve (`retrieve()` returns 0 at once) only swings; the server's packets make and remove the bobber. The sandbox casts through
`World::player_use_fishing_rod` (the stale `the_fishing_rod_is_not_ported` test is replaced).
**Oracle.** Six screenshot scenes against the original client (`SceneShot` builds `FishingBobberEntity(world, x, y, z, thrower)`, `thrower=me` the
camera's player or `thrower=<N>` another scene player; the new `pond` world): `fish_cast_fp`, `fish_cast_fp_swing` (yaw 345, swing, partial 0.6:
found the `lastYaw` pin), `fish_cast_tp` / `fish_cast_tp_front` (views 1 and 2: the stick, the arm's swing, the body yaw), `fish_other` (two
other players, attack progress wrapping 0.9 -> 0.1, body yaw between ticks), `fish_bobber_close` (the sprite): all 0.000 %, `max 0`.
The client's tick and spawn handling are not an oracle matter (no packets): unit tests `a_bobber_is_the_fishing_bobber_of_its_player`,
`a_bobber_floats_in_a_pond_and_eases_towards_the_packets`, `a_bobber_in_the_ground_removes_itself_after_1200_ticks`, `the_fishing_rod_casts_and_reels_in`.
**Server (Part B).** `Entity.checkWaterCollisions` of a throwable (and, through `arrow_base_tick`, of an arrow; and of a firework rocket) sends
`liquid.splash` (volume `sqrt(vx^2 * 0.2 + vy^2 + vz^2 * 0.2) * 0.2` capped at 1, pitch `1 + (nextFloat - nextFloat) * 0.4` from the entity's Random)
to every listener; the port drew the two floats and sent nothing. The bubbles / splash particles are no-ops on a server (draws only, already there).
New scenario `ScenarioThrowwater` / `worldthrowwater` (a pond corridor; snowballs at pitch -20 / 60 / -5, an egg, an xp bottle, a splash potion,
an ender pearl) and `oracle_throwwater`. A client-ticked projectile (`remote_mob_move` on for the tick) collects its sounds instead of sending them.
**Alternatives rejected.** Drawing the line with immediate-mode GL (the original goes through the Tesselator's vertex arrays: same bytes);
a bobber of the table with the thrower as a pointer (an id lookup in `View.thrower` keeps the renderer free of the tables).
**Open.** The client plays none of its own sounds for ticked projectiles / bobbers (the splash of entering water, `random.splash` of a bite,
the step sounds: collected and dropped, as for the arrows); a bobber hooking a client boat is not modelled (`hookedEntity` is read only on a server);
`FishingBobberEntity` in a nether portal on the client only flags.

## D252: kill pass for the D228-D240 mutation survivors (D241 files)

**What.** The survivors of `docs/MUTANTS_VM.md` (D227-D240 backlog) that were worrying are killed or explained; details per mutant in that file's last section.
New tests: `world::dimension::tests` (queue_end_portal_change / queue_dimension_change: direction and `dimension` field), `world::storage::chunk_tick_tests`
(`chunk_ticks` from the buckets and from the index against the plain filter), the client test `a_dragons_wings_follow_its_climb_on_the_client`, and the oracle
`cartdet2` (`ScenarioCartdet2`, suite `worldcartdet2`, `oracle_cartdet2`): a detector rail released with `setBlockMetadata` under a chest cart, read by a comparator.
Mutants: `tests/mutants/D241_*.py` (subsets of the D228-D240 files plus hand-written direction swaps).

**Why.** Several survivors were artefacts of the run (the D234 squid, D233 abilities, D239 bucket key, and all 17 D240 mc-core sites were killed by tests the run did not
include); three were real gaps (D228 dimension assignment, D230 detector rail unpressed, D239 `chunk_ticks` buckets, client dragon wings).

**Found on the way.**
- `World.setBlockWithMetadata` with the same id and another metadata still calls `onRemoved` and `onAdded` (WorldChunk.setBlockWithMetadataAt), so a detector rail "released"
  that way presses itself again at once if a cart is on it. Probes that need a silent metadata change use `setBlockMetadata` (new record `cartmeta`).
- The stage driver replays `putlate` records before the minecart records of the tick; a scenario that needs two block edits in a given order uses `cartmeta` / `cartput`
  (replayed in file order by `stage/carts.rs`).
- `mutate.py --testpar` always refused its baseline (the summary line contains `failed; build`): fixed.

**Alternatives.** A pure-Rust model test of the comparator instead of the oracle: rejected (no oracle behind it). Deleting the `dimension` assignment as dead code:
rejected (vanilla sets it; `transfer_from_end` documents that the NBT copy depends on it).

**Evidence.** `D241_dimension` 5/5, `D241_cartdet` 2/2 (+ `28 => 29` by oracle_cartdet), `D241_jvm_core` 4/4, `D241_jvm_server` 12/12, `D241_jvm_client` 1/1,
`D241_squid` 1/1, `D241_abilities` 1/1; `D239_pendingticks` 16 killed incl. the bucket key and `storage.rs:227`. Regression (Oracle VM): mc-server + mc-core 451 passed, 0 failed.

**Open.** The GCP VM disk was full (242 GB, other agents' targets), so everything ran on the Oracle VM; its goldens for `worldcartdet2` and 148 other suites were captured there
(the GCP VM's `worldcartdet2` golden is from an earlier version of the scenario: recapture it before testing there). `worldnight` is non-deterministic on the Oracle VM. The client test
`game::usage::tests::a_sandbox_throw_follows_the_original` fails on the Linux VM (not examined).

## D253: per-tick entity NBT hash (`enbt`) and the comparisons that stopped growing

**What.** The probe records, after every `estate` line, `enbt i:tick i:networkId l:hash` (`nenbt` Nether, `xenbt` End): FNV-1a 64 of `Entity.writeNbt` (NbtIo bytes) of every non-player entity in `world.entities` order, UUIDs zeroed at every depth, each `Modifiers` list sorted by (Operation, Name, Amount) - the original's order is a HashSet over random UUIDs and differs from run to run (the first capture was NON-DETERMINISTIC without it) -, leash knots and unsaved entities skipped (`EnbtProbe.java`). `ORACLE_ENBTFULL=<from>-<to>` also records the bytes of those ticks (`enbtfull`); `ORACLE_NOENBT=1` switches it off; `Scenario.enbt()` opts a scenario out. Rust: `compare_enbt` in `tests/common/mod.rs` (called by `compare_estates[_op]`, which now takes `&mut World`), from `entity_nbt::write_entity_riding` (+ `zero_uuids`, `canonical_modifiers`); active only when the golden has `enbt` lines; on a difference it prints the key-by-key diff (with `enbtfull`) and the port's NBT.

**The probe is not free.** `writeNbt` renames the live stacks' tags ("tag": the next equipment sync resends them - `World::touch_listed_tags` replays it, like `touch_saved_tags`), takes the equipment's modifiers off the attributes and puts them on again (the saved list lacks them: `entity_nbt::without_held`), and shifts the identity-hash sequence, so the course of a long scenario is re-rolled (ticking-chunk order, spawns). Every `enbt` golden therefore differs from its older capture everywhere. Course-dependent guards moved: `Survival2` (14 lives; the first never ended: opted out with `enbt() false`), `Silverfish` (opted out: its NBT round trip needs the silverfish alive at 360), `worldleader` (d172_nbt min 2 -> 1), `farmland` (the cow's pit is no longer asserted: the packets compare it).

**Fixed (the stronger comparison / recapture exposed them).** Thrown / dispensed potion keeps its stack's size (`potion_count`; the player's later changes to the shared stack are NOT followed). Arrow or thrown item hitting a primed TNT / falling block: `Entity.takeDamage` marks it damaged (velocity packet). A transferred entity keeps the portal cooldown it was just given (`portal_step`: the copy is made before the decrement). Saved Attributes lack the held tool's modifier. Wolf begging off-and-on in one tick is dirty (`begging_version`). A new tracker sees an item's / rocket's stack as it is now (merge). Reinforcements cannot spawn on the attacking player (taken out of the map in packet handling). An arrow hitting its own shooter finds him (`own`). Natural skeleton's bow goes through `mob_set_equipment` (only the projectile goal stays; the melee goal was kept, speed 1.2).
`oracle_fly` x4: all 400 ticks, packet 38 included, estate + enbt (horse jump hashes via `horsehash`); `oracle_lightstream`: all packets, estate, enbt.

**Mutants.** `tests/mutants/enbt_d203_survivors.py` (the D203 survivors): 10 killed (arrow fire 100, flame, fire resistance ...), 10 survive: the bolt's own `baseTick` (lightning.rs:156-170, a global entity with no NBT: equivalent), combat.rs:574 (the victim is a player; players have no per-tick record), fireworks %20, dragon part, fireball. Follow-up: a per-tick player NBT hash (`pnbt`).

**Not ported / open.** The potion's aliasing of the player's stack; the save's modifier remove / re-add order effect on equal buckets; walk (`oracle_walk`) still compares only the player; `oracle_enddragon` ignore (D225) untouched.
