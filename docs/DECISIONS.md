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
