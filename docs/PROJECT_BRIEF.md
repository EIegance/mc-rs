# PROJECT BRIEF — Minecraft Java 1.6.4 Remake

Put this file at `docs/PROJECT_BRIEF.md`. `CLAUDE.md` holds the short, always-on rules; this document holds the full goals, architecture, and roadmap.

> **Status (2026-10-11):** the human chose the Rust port directly (`crates/`), so Gate R is passed and the Java-side
> phases 2-3 (cleaning the decompiled source, a Java `engine/`) are superseded: the decompiled reference stays a
> read-only oracle aid. The goals (§1), the fidelity watch list (§3), the oracle-first loop and the definition of done
> (§8) still apply unchanged. Current state and next steps live in `docs/PROGRESS.md` / `docs/PROGRESS.md`.

---

## 1. Goals

Decompile minecraft 1.6.4, rewrite the source code into a modern programming language such as rust with 1-1 fidelity with the orignal version.

### MUST
- **G1. Own source version of Minecraft Java 1.6.4**, built from a decompiled/deobfuscated baseline and then restructured into our own codebase.
- **G2. Bug-for-bug fidelity.** All game logic, quirks, glitches, and flaws of vanilla 1.6.4 are preserved. Differences are allowed only when a mod is loaded.
- **G3. Vanilla file compatibility, both directions.** Worlds, player data, skins, resource packs, server files, and jars can be imported and used, and exported back into a form the original 1.6.4 can open. Mod-only content must be flagged clearly as absent from vanilla exports.
- **G4. Swappable renderer.** Original-style OpenGL renderer is the default. A modern Vulkan renderer can be selected instead.
- **G5. Mod loader with deep reach.** Mods can fundamentally change client and server, e.g. raising world height from 256 to 320, which vanilla 1.6.4 code makes impractical.
- **G6. Simple Windows launcher** that manages instances and mods.
- **G7. Multiplayer and servers like the original.** Offline accounts only for now (chosen username is the identity; this matches vanilla offline-mode servers).

### SHOULD (later)
- Mojang/Microsoft account linking (explicitly out of scope until the human says so).

### Non-goals for now
- Any version other than 1.6.4.
- Realms, online-mode authentication, skin servers, commercial distribution.

---a 
## 2. Technical background (verify each item early; record results in `docs/DECISIONS.md`)
- 1.6.4 is Java bytecode (obfuscated). Decompilation is a solved problem; the hard work is **naming, structure, verification, and refactoring**, not binary reverse engineering.
- Runtime: Java 8, LWJGL 2.9.x, fixed-function OpenGL, immediate mode and display lists.
- Network protocol version **78**. Chunk packets use a 16-bit section bitmask, so extra world height needs a **protocol extension** negotiated between modded endpoints; vanilla clients cannot join extended-height worlds.
- World format: Anvil regions (`.mca`) with NBT; `level.dat`; per-player data. Vanilla chunk sections are indexed 0-15 (16 sections of 16 blocks = 256 high). Verify what vanilla does when it meets a section outside that range; do not assume.
- Skins are 64x32 PNGs.
- Available tooling and prior art to study (do not copy blindly; check licenses):
  - **RetroMCP-Java** (MCPHackers): downloads the jar and libs from version JSONs, decompiles, remaps, can reobfuscate, creates IDE projects. Needs JDK 8.
  - Mapping sets for 1.6.4: MCP-era mappings (via RetroMCP), MCPHackers "OfficialMappings", and cleanroom community mappings used by Ornithe/Legacy Fabric ("feather"). Compare quality; mappings with restrictive licenses must not be mixed into other mapping sets.
  - **Ornithe / Legacy Fabric** run Fabric-style mod loading on 1.6.4 (Mixin-based). Study their design for the mod loader; they prove the approach works on this version.
  - **Forge 1.6.4**, LiteLoader, ModLoader: historical designs.
  - **legacy-lwjgl3** (MCPHackers): bridge from the LWJGL2 API to LWJGL3, useful for running the original on a modern windowing/GL stack and as a stepping stone to Vulkan via LWJGL3.

---

## 3. Fidelity: what makes bug-for-bug hard (watch list)
Maintain `docs/FIDELITY.md` listing each hazard, how we handle it, and its test.
1. **`java.util.Random`**: port the exact 48-bit LCG, `nextInt(bound)` rejection logic, `nextGaussian` caching, and every seeding formula (chunk-coordinate-derived seeds, structure seeds, etc.).
2. **Math**: vanilla uses its own sine table (`MathHelper`) in many places and `Math.*`/`StrictMath` in others. Any port must match results bit-for-bit; transcendental functions are a known divergence risk between languages.
3. **Integer/float semantics**: Java int overflow wrap, integer division/modulo sign rules, `(int)` casts of floats/doubles (saturating), shift masking, float vs double promotion order, `float` literals.
4. **Collection iteration order**: `HashMap`/`HashSet` ordering, `TreeSet` scheduled ticks, list removal-during-iteration quirks. Where order affects game state, replicate the container behavior exactly.
5. **Update ordering**: tick order of entities, tile entities, scheduled block ticks, random block ticks, lighting updates, chunk load/unload timing.
6. **Threading and timing**: integrated server runs on its own thread; chunk IO is asynchronous; tick catch-up depends on wall-clock time. The oracle harness must make runs deterministic (fixed seed, scripted input, controlled clock where possible) and record when determinism cannot be forced.
7. **Entity ID counters, UUID/name-based offline identity, static state** that persists across a session.
8. **Packet ordering and exact field encodings**, including quirks in the 1.6.4 protocol.

---

## 4. Architecture decision (decision gates, not a leap of faith)

**Recommended path: Java-first, then port.**
- **Stage J (Phases 0-8):** Keep the engine in Java. Fidelity is then near-trivial to establish because the code is the original logic, cleaned and named. Add the renderer abstraction, world-height abstraction, mod loader, Vulkan backend (via LWJGL3), format tooling, launcher, and offline multiplayer around it.
- **Gate R (before Phase 9):** Decide whether to port to Rust. Criteria: (a) the Java version passes the full differential suite, (b) the human still wants Rust for performance/safety/ecosystem reasons, (c) the oracle suite is strong enough to catch port regressions. If yes, port **subsystem by subsystem** behind the same tests, starting with the headless server core (world gen, tick, protocol), because it is checkable bit-for-bit. If no, stay in Java.
- A big-bang Rust rewrite from scratch is the highest-risk option for G2 and is **not** the default. If the human insists, require the oracle suite and the Java reference to be finished first so the Java build becomes the test oracle.

Record the final choice and reasoning in `docs/DECISIONS.md`.

---

## 5. Roadmap with acceptance criteria

### Phase 0 — Environment and reference build
- Install/verify toolchain (see human's setup checklist). Place the user's own `1.6.4` client jar + version JSON and `minecraft_server.1.6.4.jar` in `vendor-private/`.
- Use RetroMCP-Java (JDK 8) to set up 1.6.4, decompile with names, and produce a buildable project in `reference/`.
- **Done when:** the deobfuscated reference project compiles and launches a client and a dedicated server, and you can join your own server with the stock client.

### Phase 1 — Oracle and golden-data harness
- Build `oracle/`: a headless harness that drives the ORIGINAL (unmodified) server jar and, where possible, the client, recording outputs.
- Capture at minimum: terrain/chunk bytes for a set of seeds and coordinates; structure placement (villages, strongholds, mineshafts, temples, Nether fortress); biome maps; N-tick world evolution from scripted setups (redstone, fluids, fire, crops, sand/gravel, pistons, lighting); entity AI/physics traces from scripted scenarios; full packet transcripts for scripted sessions; save-file outputs.
- **Done when:** golden data can be regenerated from scratch with one command, and reruns of the oracle against itself produce identical output (proves determinism, or documents exactly where it fails).

### Phase 2 — Clean source baseline
- Improve names and structure of the decompiled code in `reference/` without changing behavior. Work package by package. After each batch: compile, run oracle comparison on affected areas, reviewer-subagent pass.
- Resolve decompiler artifacts (bad control flow, synthetic accessors, enum/switch-map classes) carefully; any change that is not mechanically obvious needs a test.
- **Done when:** the cleaned project passes the entire golden suite (output identical to the original jar).

### Phase 3 — Create our own engine with clean seams
- Move cleaned code into `engine/` with clear module boundaries: world, chunk storage, block/item/entity registries, tick loop, networking, IO, rendering interface.
- Introduce seams **without changing default behavior**:
  - `WorldHeight` provider per dimension (default 256; everything that hardcodes 256/16/section counts/heightmap sizes/lighting loops reads it).
  - Registries for blocks, items, entities, tile entities, biomes, recipes, world generators, with vanilla IDs frozen.
  - Renderer interface (see Phase 5) and platform/IO abstraction.
- **Done when:** the golden suite still passes with the seams in place.

### Phase 4 — Mod loader
Requirements:
- Mods can alter client and server: add/replace blocks, items, entities, world generation, rendering, GUI, networking, and core constants such as world height.
- Layered approach: (1) stable public API with events and registries; (2) override points via service interfaces; (3) bytecode transformation escape hatch (study Mixin/ASM as used by Ornithe/Legacy Fabric) for things the API does not cover.
- Mod discovery from an instance's `mods/` folder; metadata file with id, version, dependencies, side (client/server/both); clear errors on conflicts.
- **Vanilla-purity switch:** with no mods loaded, behavior must be identical to vanilla (the full golden suite runs in this mode).
- **Reference mod to prove the loader:** `tallworld` raising height to 320 on both sides. This needs: dynamic chunk section arrays, heightmap and lighting changes, a world-generation policy for the extra space, a negotiated protocol extension (custom payload channel) for chunk data, and a save-format extension. Vanilla clients must be refused cleanly from extended worlds with a clear message.
- Mod-added blocks/entities stored under namespaced data; vanilla export strips them and reports what was removed.

### Phase 5 — Renderer abstraction and Vulkan
- Define a backend-neutral rendering interface that captures what the game asks for (chunk meshes, entity/model draws, GUI, particles, sky, fog, lighting/lightmap, screenshots) rather than raw GL calls.
- `render-gl/`: preserves the original look, including fixed-function behavior, smooth lighting, fog, and lightmap math. Default backend.
- `render-vk/`: Vulkan backend (via LWJGL3 bindings if Java; `ash`/`wgpu` if Rust). Must be selectable at runtime from settings/launcher.
- **Acceptance:** screenshot-diff tests on fixed scenes (seed, position, time of day, weather). GL backend must match the original's pixels within a documented tolerance; Vulkan backend must match the same scene closely at default settings, then may add optional enhancements (never on by default).

### Phase 6 — Format compatibility (import/export)
- Import: vanilla worlds (Anvil; also whatever 1.6.4 itself upgrades from older formats), player data, level.dat, resource packs, skins (64x32), server folders and properties.
- Export: write files that the original 1.6.4 opens without errors, and verify by loading them in the original client/server in tests.
- Round-trip tests: vanilla → ours → vanilla must be byte-identical or semantically identical with a documented allowance (e.g., timestamps).
- Mod-content handling: export dialog/report listing every mod-added element dropped or converted.
- Document everything in `docs/FORMATS.md`.

### Phase 7 — Windows launcher
- Simple, fast, minimal UI: create/delete/duplicate instances; per-instance game version of ours, renderer choice (GL/Vulkan), Java runtime, memory, mods folder; mod list with enable/disable; offline profile (username); import/export world and server folders; launch client; start/stop a local dedicated server.
- Launcher never needs network access to play; it must not require Mojang login.
- Technology choice is open (propose in `docs/DECISIONS.md`; Tauri or a native .NET UI are reasonable), but keep it small and dependency-light.

### Phase 8 — Multiplayer and offline accounts
- Server (dedicated and integrated/LAN) behaves like vanilla 1.6.4, including protocol 78 handshake/ping behavior with `online-mode=false`.
- Offline identity: username chosen in the launcher; server treats it as the account.
- **Acceptance:** original 1.6.4 client ↔ our server, our client ↔ original server, and our client ↔ our server all work for scripted sessions; packet transcripts match the oracle.
- Mod-extended connections negotiate extensions explicitly and refuse cleanly when a side lacks them.

### Phase 9 — Optional Rust port (only after Gate R)
- Port one subsystem at a time, in this order unless evidence says otherwise: NBT/Anvil IO → protocol codec → `Random`/math primitives → world generation → block/fluid/redstone updates → entities → lighting → full server tick → client.
- Each port must pass the existing golden suite via an FFI or process boundary before the Java version of that subsystem is retired.
- Decide the mod ABI for a Rust core (e.g., WASM vs native plugins) at this point and write it in `docs/DECISIONS.md`.

---

## 7. How to use agents on this project
- **Main agent** implements one slice at a time following the working loop in `CLAUDE.md`.
- **Reviewer subagents (adversarial)** are launched after each slice with the instruction "find a way this differs from vanilla"; they check the watch list in section 4.
- **Oracle-first:** write the capture before the implementation. Tests are the referee, not code reading.
- Parallelize only across independent subsystems (e.g., format IO vs. launcher vs. renderer interface). Never let two agents edit the same module.
- Keep sessions focused; end each with `docs/PROGRESS.md` updated so the next session can resume cold.
- Prefer scripts and reproducible commands over manual steps; record them in `CLAUDE.md` under Commands.

## 8. Definition of done (project-level)
1. With no mods, full golden suite passes (world gen, tick behavior, packets, saves).
2. Vanilla worlds import and export losslessly; original 1.6.4 opens exports.
3. Original client ↔ our server and our client ↔ original server both work.
4. GL renderer is default and matches; Vulkan renderer is selectable and works.
5. `tallworld` mod (320 height) works client + server, and exports to vanilla with an explicit report of what was dropped.
6. Launcher manages instances, mods, offline profile, and launches client/server.

## 9. Open questions for the human (ask when relevant, do not guess)
- Final language decision at Gate R (stay Java vs. port to Rust).
- Launcher technology preference.
- Whether this will ever be published, and in what form (affects legal posture).
- Priority order if phases compete for time (default: 0 → 1 → 2 → 3, then 4/5/6/7 in parallel, then 8).
