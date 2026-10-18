## D-pending: the mod system (item 3) - statically linked Rust mods, per-session activation, namespaced everything

Design only (architect, 2026-10-18; brief `item3-mod-system-brief.md`). Nothing was built for this note. Facts about
vanilla are cited by file and line; facts about the port by file. Estimates are marked as estimates.

### 0. Decision in one paragraph

A mod is a **Rust crate plus a `mod.toml` manifest**, compiled **into** the game: the launcher generates a small
assembly crate for the installed mods and builds a client and a server binary from it with the bundled toolchain. The
base binaries (`mc-client`, `mc_serve`) never contain a mod. A built game contains the installed mods, but a mod does
**nothing until a session activates it**. A session is a world load, a join or a server start. Rust has no code that runs
before `main`, so a mod acts only through the `Registrar` its `init` receives. The tables `init` fills are values owned
by the session, and dropping the session drops them. Inactive mods are therefore absent, not just disabled, and that is
proven by a byte-level differential test (section 2.6). Every mod-owned name carries the mod's namespace: block, item and entity ids,
NBT keys, network sub-channels, files, assets, options. Because of that, one uniform rule detects conflicts, strips a world
for vanilla export and removes a mod from a world. Join compatibility is classified **from what a mod registers**, not from what its author claims.
It is negotiated through two fields that vanilla ignores: the handshake's host string and the server list ping's trailing
fields. After that, one custom-payload channel, `MCRS|Mod`, carries the rest. Vanilla clients and servers see vanilla bytes.

Why not something cleverer at run time (WASM, dylibs)? The requirement is "unlimited potential", tallworld included:
height 320 means new section arrays, lighting, the protocol and the save format. Only code that is compiled with the
core can reach that deep. Static linking also needs no ABI, costs nothing at run time and gives the strongest "no residue"
guarantee. Its price is a build step (section 1.3). The escape hatch for systems without a seam is a **build-scoped
source patch** (section 2.5), not a runtime hack.

### 1. Goals, non-goals, options

#### 1.1 Goals (from the brief)
G1 additions and reworks of any client, server or launcher system. G2 the launcher first: a mod list, enable / disable,
mod sets. G3 conflicts detected statically (from manifests) and dynamically (at registration), resolved automatically
where that is safe, and explained otherwise. G4 no residue: a disabled or removed mod leaves nothing in the code, the
data or the behaviour; worlds follow hard rule 3. G5 join compatibility: classification, negotiation, clear notices,
vanilla-safe. G6 zero mods active = bit-identical vanilla: every oracle passes, screens stay 0.000 %, the GL trace is
unchanged.

#### 1.2 Non-goals
Sandboxing untrusted mods: mods are native code from people the user trusts, like Forge or Fabric jars. Hot reload in
a running session. Binary compatibility across base versions: a mod is rebuilt against the base it runs on. Loading
Forge, Fabric or Java mods. A mod store or download service (offline project, rule 4). Changing vanilla behaviour in the
core: changes live in mods (rule 1).

#### 1.3 Options considered

| | power | safety | no-residue guarantee | conflict detection | run-time cost | cross-platform | writing a mod |
|---|---|---|---|---|---|---|---|
| **A. Native dylibs, stable C ABI** (`abi_stable`, `libloading`) | medium: only what the FFI surface exposes, no generics or shared types; height / protocol out of reach | low (native code) | weak: unloading native code is unsafe (TLS destructors, leaked fn pointers), so in practice a restart | manifest only | native, plus an FFI hop per call | one DLL per OS and per base version | hard: FFI wrappers, `repr(C)` mirrors of core types |
| **B. WASM modules + host API** (wasmtime, WIT) | low-medium: only the host API; a system rework re-implements the system through thousands of host calls per tick; height and protocol unreachable | high (sandbox) | excellent (drop the instance) | manifest + host registration | a host call plus marshalling per hook (estimate 50-200 ns); slow for per-block / per-entity hooks | excellent: one `.wasm` | medium; the host API is a second product to design and keep stable; wasmtime adds ~10 MB and build time |
| **C. Data packs + a script layer** (JSON, Lua / Rhai) | low: content with existing behaviours, light logic | high | good | good (data) | interpreted | excellent | easiest for simple content, a dead end for reworks |
| **D. Compile-time Rust mods, statically linked** | highest: the whole language, every `pub` item of the core, seams; plus patches for anything else | low (native code, as A) | **strongest**: the base binary never has the mod; inside a built game, activation is per session from values the session owns | manifest + registration + the type checker (an API mismatch is a compile error, not a crash) | zero: seams are a bool test when empty | rebuild per OS (the toolchain does it) | Rust plus the port's own code (the best documentation of any system is the port itself); no FFI |
| **E. Hybrid: D + declarative data packs later + build-scoped patches; WASM only if untrusted mods ever matter** | D's | D's | D's | D's + patch hunks | D's | D's | D's; data packs lower the floor later |

The cost of D, said plainly:
- Building needs the Rust toolchain and the base sources on the PC (`tools/rust`, the repo's `crates/`).
- The first build of a mod collection compiles the base once per base version. A new mod set then compiles the mods,
  the assembly crate and the link. Both are estimates, to be measured in M3: about 3-6 min for the first build, about
  20-60 s for a new set.
- Switching **which** installed mods are active is free: no rebuild (section 2.4).
- A PC without the toolchain (the friend's portable build) imports a **prebuilt mod collection**: the binaries plus
  `modset.lock`, checked by hash.

**Recommendation: E, built as D first.** Reasons:
- D is the only option that meets G1 (tallworld) and G6 together with no run-time cost.
- It turns most conflict classes into compile errors or namespace impossibilities.
- Removing a mod is not undoing something: the session never had it.
- Trust is a non-goal in this project (offline, friends, private repo), so B's safety buys nothing and costs G1.

Data packs come later, as a built-in mod that reads JSON (M12). A WASM tier stays an option with the same manifest and
registrar vocabulary (M14).

### 2. The model

#### 2.1 What a mod is
A folder `mods/<id>/` with `mod.toml`, and for code mods a Cargo crate (`Cargo.toml`, `src/lib.rs`). The crate exports
`pub static MOD: ModDef = ModDef { manifest: include_str!("../mod.toml"), init };`. A data-only mod has no crate.
`assets/<id>/...` holds textures, sounds and lang in the 1.6 resource-domain layout: 1.6.4 `ResourceLocation` already
has domains, which is how Forge 1.6 mods shipped assets.

```toml
id = "marble"                 # [a-z][a-z0-9_]{1,31}; the namespace. Reserved: minecraft, core, mcrs, client, server, launcher
version = "1.2.0"             # semver; must equal Cargo.toml's version (checked by the build)
name = "Marble"
description = "Marble stone in mountains, with slabs and stairs."
authors = ["gib"]
api = "0.1"                   # mc-modapi semver the mod was written for
side = "both"                 # client | server | both - checked against what init registers (2.3)
internals = false             # true: uses mc_modapi::internals (unstable, re-checked on every base update)
permissions = []              # declared, shown, NOT enforced: "network", "files", "process", "unsafe"
[depends]                     # id = semver requirement; "core" is the base API
core = ">=0.1"
stonelib = "^1.0"
[optional]                    # ordering only when installed
betterlight = "*"
[conflicts]                   # id = requirement, with the reason shown to the user
oldmarble = { version = "*", reason = "same blocks under another id" }
[order]
after = ["stonelib"]          # soft ordering; dependencies are always before
before = []
[systems]                     # what the mod takes over: needed BEFORE building, for the static check
overrides = ["core:worldgen.overworld.ores"]   # exclusive slots
wraps = ["core:mob_spawner"]                    # stackable wrappers
params = { world_height = { min = 256 } }       # core parameters (2.2.4)
patches = []                  # build-scoped source patches (2.5); non-empty makes the mod build-scoped
[[options]]                   # launcher-side settings (section 6): no launcher code in mods
key = "veins"
kind = { int = { min = 0, max = 32 } }
default = 8
label = "Veins per chunk"
sync = true                   # the server's value wins on join (sent in the session tables)
```

What `mod.toml` does not list, the registrar records: events, registered ids, assets. The launcher shows both lists. A
registration that the manifest should have declared, such as an override or a param that is not listed, fails the
session start with a precise error. So a manifest cannot lie, and the static check can rely on it.

#### 2.2 How it plugs in: five kinds of seam

All seams are reached through the session's `ModRuntime`. In the port it appears as `World.mods: Arc<CoreMods>`,
`Server.mods: Arc<ServerMods>` and the client's `ClientMods`. Each table is frozen once `init` has run. An empty
runtime is a shared static.

1. **Registries (content).** Blocks, items, entities, biomes, dimensions, recipes, loot, commands, network
   sub-channels, sounds, lang, textures, render types, entity renderers, screens, HUD layers, key bindings, options.
   Names are `modid:name`. A mod can register only in its own namespace: a foreign or vanilla name is refused at
   registration.
   - Numeric ids (blocks, items, entity types, biomes) are **allocated per world, never chosen**. This removes Forge 1.6's
     main conflict class, two mods wanting id 2300.
   - The allocator takes the lowest id that is free in both the block and the item space. The ranges come from the
     generated tables: vanilla blocks end at 173, items at 2267, and item ids below 4096 are block items.
   - Allocations persist in the world (section 5) and are sent to modded clients (section 4).
   - Vanilla ids stay fixed and unnamed. Mods refer to them through generated constants (`vanilla::block::STONE`), which
     is the named-id refactor of REVIEW 3.6 / item 10.
2. **Events (observe, add, cancel).** Fixed points in vanilla order, such as server tick start / end, player join /
   leave, chat, command, block placed / broken, entity spawned / died, chunk generated / populated / loaded / saved, and
   the client's frame / HUD / screen open.
   - Handlers run synchronously on the thread that reaches the point, in load order.
   - Each handler sees the previous handler's changes.
   - A cancellable event has one documented "cancelled" path. For example, a cancelled chat message is not broadcast, but
     the spam counter has already counted it, as vanilla had done by then.
   - Events never conflict. Two mods that cancel or rewrite the same event get a warning ("both change chat; order: A,
     then B").
3. **Overrides (take over a system).** Named slots: `core:worldgen.<dim>` (the terrain source; the perf layer's
   `TerrainSource` trait is already this seam), `core:worldgen.<dim>.populate`, `core:mob_spawner`,
   `core:block.<id>.<method>`, `core:item.<id>.<method>`, `core:entity.<kind>.<method>`, `core:command.<name>`,
   `core:physics.player` (client-predicted), `client:sky`, `client:hud`, `client:screen.<name>`, ...
   - `override` is **exclusive**: one owner per slot.
   - `wrap(slot, |next, args| ...)` stacks wrappers in load order, each calling `next`; the bottom is the vanilla code or
     the one override.
   - The slot catalogue lives in `mc_modapi::slots`, with each slot's side and whether the client predicts it.
4. **Parameters (core constants made runtime).** First `world_height` (256 in vanilla; tallworld sets 320), later
   `sea_level` and the dimension list.
   - Each parameter has a merge rule. For `world_height`, the maximum of the mods' `min` is taken; an `exact` value
     must agree with every other mod.
   - A parameter is per world and is stamped into the world.
   - The core reads it as a field (`World.shape.height`), never as a constant, once M9 has replaced the literals
     (REVIEW 3.6: 240 occurrences of 255 / 256 in mc-core, 342 in the client, and `[Option<Box<Section>>; 16]` in
     `chunk.rs:237`).
5. **Patches (escape hatch).** Unified diffs against the base sources, applied at build time (section 2.5).

**Behaviour of mod content.** The trait defaults **are vanilla's base-class methods**. For example, `BlockBehavior` defaults
to `Block.tick` (empty), `Block.getDropId` (itself, one item), `Block.onUse` (false), and so on. A mod block therefore behaves
like a plain vanilla `Block` until it overrides something, which is Forge's mental model. The port dispatches by `match id`
(for example `random_tick_block` in `world/random_ticks.rs:79-158`), and the seam goes **in the fallback arm only**: `_ =>
mods::block(id).random_tick(..)` where vanilla had `_ => return false` or `panic!("not ported")`. The vanilla arms are untouched.
`BlockDef::like(vanilla::STONE)` copies the props. `copy_behavior_of(vanilla::WHEAT)` reuses a vanilla arm with the mod id.
This has a documented limit: vanilla code that compares literals (`get_block(x, y - 1, z) == FARMLAND`) does not recognise a
"like farmland" mod block. A mod that needs that wraps the crop's `can_survive` slot.

**Mod state.** All of it lives in the session or is namespaced:
- per world: `World.mod_data` (a map by mod id; saved to `mcrs/data/<id>.dat`);
- per entity: `EntityBase.ext: Option<Box<ModExt>>` (None for every vanilla entity);
- per chunk: `Chunk.ext` (the same);
- per item stack: tag keys containing `:` (`"thirst:level"`). Vanilla tag names never contain `:`, so the stripper
  removes them by that rule alone.

A mod gets its own `ModRandom` (seeded from the world seed and its id), so a mod that only observes never draws from
`World.random`, an entity's `Random` or `Math.random()`. A mod that wants vanilla-like draws uses the entity's own
Random, as vanilla code does.

**Free functions without a context** (`block::by_id`, `block::opacity`, ...) keep their static vanilla path. Only an id
that is **not** in the vanilla table consults the thread's session registry, so vanilla lookups never touch it. A
`SessionGuard` installs the registry on every thread that runs game code: the tick thread, the client's main thread
and the perf-layer workers (each job carries an `Arc`). Tests that never enter a session see the empty registry. A
session leaks its frozen prop tables (a few KB, so that `by_id` can keep returning `&'static BlockProps`); sessions
with no mods leak nothing.

**Crash attribution.** Every call into a mod sets a thread-local "current mod / seam". `mc_serve`'s crash report and
the client's panic message then say "in mod marble, hook block.random_tick at 12 64 -3".

#### 2.3 Classification is derived from registrations
Every registrar entry point has a fixed side:

| registration | side | why |
|---|---|---|
| blocks, items, entity types, biomes, new packets / sub-channels, `world_height`, dimensions | **both** | the client must know the ids / bytes |
| overrides of client-predicted systems: `core:physics.player`, block hardness / break speed, placement rules, item use timing, menu click logic, movement-affecting potion effects | **both** | 1.6.4 clients predict these; a vanilla client would desync ("moved wrongly", ghost blocks) |
| worldgen with vanilla blocks, mob AI, spawner, loot, commands, chat, server events, recipes | **server** | server-authoritative. Recipes show a cosmetic flicker on vanilla clients: the client fills its own result slot and the server's `SetSlot` corrects it |
| render types, renderers, screens, HUD, sounds-only, key bindings, client options | **client** | local only |

A mod's effective side is the union of its registrations. A **client-required** mod is a mod with at least one *both*
entry. Later (M13), a *both* block or item may declare a `vanilla_fallback = (id, meta)` (marble shows as stone). A
server that masks for vanilla clients can then admit them with reduced fidelity. Until M13, *both* means "required".
A mod whose declared `side` does not cover its registrations fails to load and the error names the entry.

#### 2.4 The session lifecycle (activation without rebuild)
- `client::main_with(&Loader)` and `mc_server::serve::main_with(&Loader)`: the base bins pass `NoMods`, the assembly
  crate passes `Loader::new(&[&marble::MOD, ...])`.
- The launcher passes the enabled set: `--mods marble,stonelib` and `--mod-opt marble.veins=8`.
- A session starts as follows:
  - **single-player**: the integrated server activates the set, filtered by the world's stamp (section 5);
  - **dedicated server**: the server activates its set;
  - **join**: the client activates the server's client-required mods plus its own client-only mods (section 4);
  - **joining a vanilla server**: client-only mods only.
- `freeze()` runs `init` for the active mods in load order and checks the declarations. It builds `CoreMods`,
  `ServerMods` and `ClientMods`, then allocates ids against the world's map.
- Ending the session drops the runtime, the atlas of mod sprites and the mod sounds.

So **enable / disable never rebuilds**. Only installing or removing a code mod changes the collection and rebuilds,
and so does a patch mod (section 2.5).

#### 2.5 Patches (build-scoped)
- `patches/*.diff` against the base commit named in the manifest (`base = "<commit>"`).
- The build copies the base sources into `build/<hash>/base/` and applies the enabled patch mods in load order.
- Static checks before the build:
  - hunks of two mods that overlap in one file are a **conflict**;
  - hunks inside the same `fn` (from a span index of the base, computed with `syn`) are a **warning** naming the function;
  - a patch that does not apply means "rebase the mod onto this base", with the failing file.
- The patched game is a separate build, one per enabled patch-mod combination.
- Guidance in the guide:
  - a patch should **add a seam** (a hook call), not rewrite logic, so that patches compose;
  - a seam two mods need is moved into the base by the project, and the patches disappear.

This is how "rework any system" holds where no seam exists yet. It stays honest about fragility: a patch is tied to a base
commit.

#### 2.6 Zero mods = vanilla, proven
- The base build runs the full verify as today: oracles in default and perf-layer passes, screens, GL trace (item 2
  S0), the export check. The seams are present with an empty runtime.
- Every seam slice also runs `perf_ab.py` against its parent. A seam on a hot path has to be within noise.
- **Linked but inactive = absent.** `crates/mc-game` (in the workspace) links the example mods. A test drives one
  scripted session (login, chat, an unknown command, `/help`, 200 ticks, save) on two servers: one with `NoMods` and
  one with the example mods linked but not enabled. It compares the outboxes byte for byte and the region files with
  `regcmp`.
- **Mod tests against the oracles.** With `MC_ORACLE_MODS=<ids>` the oracle harness activates mods:
  - the suites a mod declares as changed (`[test] changes = ["worldgen*"]`) are reported;
  - every other suite must stay identical. A mod that claims "ores only" but moves a mob's AI fails here.
  - The harness links mods as dev-dependencies of mc-server's integration tests. Cargo allows that dev-dependency cycle,
    as tokio does with tokio-test, and integration tests share the one lib build. M2 confirms it with a compile check; the
    fallback is a `mc-testkit` crate.

### 3. Conflicts, load order, versions

**Static, from manifests.** Done by `mc-modmeta`, in the launcher before building and in the game before a session:

| problem | detection | automatic resolution (reported as such) | otherwise |
|---|---|---|---|
| missing dependency | `[depends]` vs installed | installed and conflict-free: **enable it** ("enabled stonelib 1.0: marble needs it") | error: "install stonelib ^1.0" |
| version mismatch | semver requirement | none (one installed version per id) | error with both versions |
| API mismatch | `api` vs base `mc-modapi` | none | error: "written for API 0.1, this game is 0.3" (and a compile error if built anyway) |
| declared incompatible pair | `[conflicts]` on either side | none | error with the reason text; buttons: disable A / disable B |
| exclusive slot taken twice | `[systems] overrides` | none | error naming the slot and the two mods |
| wrappers on one slot | `[systems] wraps` | stacked in load order | info line with the order |
| parameter clash | merge rule | `min`s merge to their maximum | error when `exact`s disagree |
| patch hunks overlap | hunk ranges | none | error with file and lines; same-`fn` warning |
| ordering cycle | `after` / `before` / deps | none | error naming the cycle |
| client-only mod in a server build | `side` | left out of the server binary | info |

**Dynamic, at registration.** A foreign namespace, a duplicate name inside a mod, an undeclared override, param or
patch, a side mismatch, an event-rewrite overlap (warning) and a numeric-id map that cannot be satisfied. The last one
means a stamped world names an id that this mod version no longer registers, and that is handled as a missing mod
(section 5).

**Load order.** Topological sort: dependencies first, then `after` / `before`, ties by id (alphabetical) so the order
is deterministic and the same on every PC. It decides event order, wrapper order, the first id allocation and patch
order. The resolver prints it, and the launcher shows it with the reason for each edge.

**Versions.** The game API (`mc-modapi`) follows semver: `0.x` until the seams settle, with every breaking change
listed in the API changelog. A mod that sets `internals = true` reaches the core's `pub` items directly. It is told to
rebuild and retest on every base update: the build is the check.

### 4. Networking and join compatibility

**Facts used:**
- 1.6.4's server reads the handshake's `address` (`readString(input, 255)`, `HandshakePacket.java:28`) and never uses
  it (`ServerLoginNetworkHandler.handleHandshake`, lines 77-100).
- The client's server list reads only fields 0-5 of the ping answer (`MultiplayerScreen.java:289-296`). The answer
  must stay within `readString(256)` (Q22).
- `PacketHandler.handleCustomPayload` is empty by default (`PacketHandler.java:324`).
- Channel names are at most 20 characters (`CustomPayloadPacket.java:29`).
- `REGISTER` is already the convention (K1).

**Markers.**
- The Rust client appends `\0MCRS\0<proto>` to the host string of its **handshake** and of its **`MC|PingHost`**,
  keeping 255 characters at most.
- Vanilla servers ignore it. A live test against the original jar proves that, in the same way as Q22's
  `server_ping::live`.
- An unmarked connection is treated as vanilla, and that includes older Rust builds.

**Server list.**
- A server with mods answers a **marked** ping with extra trailing fields: `\0mcrs1\0<n client-required>\0<digest8>\0<id@ver,...>`,
  the list truncated so that the whole answer stays within 256 characters.
- Unmarked pings get the vanilla answer, byte-identical.
- The Rust client's server list shows a line under the MOTD: "Mods: marble 1.2, tallworld 0.3 - you have them" /
  "missing: tallworld". The Join button warns before connecting. With no extra fields, it draws exactly the vanilla
  entry, so the screens stay identical.

**Login negotiation** (server with at least one client-required mod; servers without one behave as vanilla for everyone):

1. *Unmarked client* (vanilla 1.6.4, a plain Rust build): it is kicked in `handleHandshake`, where vanilla already kicks
   with "Outdated client!" (packet 255, at most 256 characters). The kick comes before any world data: "This server needs
   mods: marble 1.2, tallworld 0.3. Join with the Rust client and these mods."
2. *Marked client*: encryption as vanilla. After the client's `ClientStatus(0)` and before `Login` (packet 1), the server
   sends `MCRS|Mod` *hello*: each mod's id, version, side and **registry digest**, the hash of its sorted registered names
   and synced options.
3. The client answers with its own list. The server compares **digests**, not version strings. Equal digests mean
   compatible; anything else gives a kick with the exact difference ("missing: tallworld 0.3; marble: you have 1.1,
   server 1.2").
4. If they are compatible, the server sends the session **tables**: numeric id maps (blocks, items, entity types,
   biomes), the sub-channel table, parameters (`world_height`) and synced option values. Then vanilla's join sequence
   continues unchanged. The client activates exactly the server's client-required mods plus its client-only mods and
   builds identical numeric ids.
5. *Rust client with mods → vanilla or unmodded server*: no hello arrives, packet 1 does, and the client activates only
   its client-only mods. A modded client is vanilla-safe automatically.

Server-only mods need none of this: unmarked clients join normally.

**Transport.**
- One channel, `MCRS|Mod`, registered with `REGISTER` and sent only to clients that registered it, as K1 does.
- Payload: `[version u8][sub-channel varint][fragment flags][bytes]`, so messages are not bound by packet 250's 32 KB.
- Sub-channel 0 is the negotiation; the others come from the table (`modid:name`).
- Mod entity spawns use the vanilla spawn packets, with type bytes from the session's entity map in unused values.
  When those run out, `MCRS|Mod` spawn messages take over (M7).

**What goes to whom**

| | server: no client-required mods | server: client-required mods |
|---|---|---|
| vanilla 1.6.4 client | vanilla bytes, joins | kicked at handshake with the list (masking, M13: admitted with fallbacks) |
| Rust client, no mods / old build | vanilla bytes, joins | kicked at handshake |
| Rust client, matching mods | joins; its client-required mods stay off | hello / reply / tables, joins |
| Rust client, wrong versions | joins; mods off | kicked with the exact difference |

LAN: the host's integrated server uses the same code. Single-player needs no negotiation, because the session is one
process.

### 5. Saves

- **The stamp.** `<world>/mcrs/mods.json`: format version, base version, the mods that **persist** content (they
  registered ids or world data), with versions, the numeric id maps and the parameters. Mods that only change
  behaviour are listed as `"seen"`, for information ("chunks generated partly with BetterCaves 1.0").
  - Vanilla worlds have no `mcrs/`. Vanilla never touches unknown files in a world folder, and `level.dat` stays
    vanilla.
  - Mod data: `mcrs/data/<id>.dat`. Mod entities and block entities in chunks are saved with `"id": "modid:name"`.
    Vanilla 1.6.4 skips those on load ("Skipping Entity with id", `Entities.java:123` / `BlockEntity.java:82`).
- **Opening a world without a stamped mod.** A dialog in the launcher and the game, and a refusal with the list on
  `mc_serve`:
  - **[Enable marble]** (when it is installed);
  - **[Remove marble's content - makes a copy]** (strip to a new folder, with a report);
  - **[Cancel]**.

  "Keep inert" is rejected. The bug-for-bug core treats unknown block ids as vanilla does, with null-object paths that
  diverge or crash, so foreign ids must never reach it. "Seen"-only mods never block opening. The dialog warns that new
  chunks will generate differently at the borders.
- **Stripping** is one routine used for both "remove mod X" and "vanilla export":
  - blocks of the namespace: the declared `vanilla_fallback`, otherwise air;
  - items: the fallback, otherwise removed, in inventories, chests, item frames and dropped items;
  - entities and block entities with namespaced ids: removed;
  - NBT keys containing `:`: removed;
  - `mcrs/data/<id>.dat`: dropped;
  - for tallworld, sections with `Y >= 16` are cut, because vanilla's `AnvilChunkStorage` indexes a 16-slot array by
    `Y` (`AnvilChunkStorage.java:261-267`) and would throw.

  The **report** lists counts per mod and per kind ("marble: 1,204 blocks → stone, 17 item stacks removed, 3 entities
  removed; tallworld: 88,310 blocks above y 255 removed"). The source is never modified, as the launcher's import rule
  already says (`worlds.rs`).
- **Vanilla export** = strip every non-vanilla namespace into a new folder, plus the existing export check
  (`check_world_export.py`: the original server loads and re-saves it). A world with no stamp is already vanilla
  (rule 3 holds today), so export is a plain copy.
- Options, stats and key bindings of mods go to sidecars (`<gameDir>/mcrs/options/<id>.txt`). Vanilla's
  `GameOptions.load` matches only its own keys and `save` writes only those (`GameOptions.java:442-650`), so a mod key
  in `options.txt` would be lost the first time vanilla saves. The file stays vanilla.

### 6. Launcher UX

- **Mods tab** (new):
  - the installed mods with name, version, a side badge (Client / Server / Both, from the manifest; the badge
    turns into "Both (required on servers)" once the game has seen the registrations), dependencies, permissions and
    description;
  - a checkbox per mod for the selected **mod set**;
  - "Install mod..." (folder or zip, copied into `run/mods/`, as packs are) and "Remove";
  - a "Build" status line: "Built", "Needs a build (~1 min)", or the failing mod with the first compiler errors.
- **Mod sets.** `run/modsets.json`: named sets plus the built-in, read-only **Vanilla** set. The Play tab gets a set
  selector next to the profile. Sets apply to the client, to the local dedicated server and to single-player.
- **Problems panel.** Problems are grouped by severity: red errors block Play, amber warnings, grey automatic actions.
  Each has the fix buttons (disable A / disable B / enable the dependency / open the mod's folder) and shows the load
  order with the reason for each edge. The same report appears in the game when a session refuses to start.
- **Worlds tab.** Each world's stamp (the mods it needs, the "seen" ones), "Export to vanilla..." with the report, and
  "Remove a mod's content..." (a copy).
- **Join warnings** are in the game (the server list line and the pre-join warning in section 4). The launcher has no
  server list.
- **Mod options.** The manifest's `[[options]]` are drawn as typed controls, stored per mod set and passed with
  `--mod-opt`. The dedicated server reads them from `mods.properties`. This is the whole "launcher extension" surface
  for now, declarative, so no mod code runs in the launcher (open question Q4).
- **In-game management (later, M13).** A Mods screen from the title screen shows the active set and options. It is a
  Rust-client addition: it is drawn only when the build contains mods, so the vanilla title screen scene stays
  identical.

### 7. Implementation plan

| # | slice | size | model | depends |
|---|---|---|---|---|
| **M1** | `mc-modmeta` (manifest, resolver: all section 3 static checks) + launcher Mods tab and mod sets (read-only effect: the game ignores sets until M3) | S-M | Sonnet | - |
| **M2** | `mc-modapi` + server runtime + session + server events (tick, join, leave, chat) + mod commands + `mc_serve` `main_with` + `crates/mc-game` + example mod `hello` + the "linked inactive = absent" differential test | M | Sonnet (Opus review) | M1 |
| M3 | client becomes lib + bin (`main_with`), integrated-server sessions, launcher builds (generated assembly crate in `run/build/`, shared target dir, `modset.lock`, prebuilt import), `--mods` / `--mod-opt`; measure build times | M | Sonnet | M2 |
| M4 | join negotiation: handshake / ping markers, `MCRS|Mod` (fragmenting), hello / reply / tables, kicks, client activation, server list line; live test against the original jar (marked client joins it) | M | Sonnet | M2 |
| M5 | content ids: `vanilla::` generated constants, blocks + items registries, per-world allocation, `by_id` layering + `SessionGuard`, behaviour fallback arms (inventory of every `match id` dispatch), world stamp, open dialog, strip routine + vanilla export with report | L | Sonnet (Opus spec of the dispatch inventory) | M3, M4 |
| M6 | client content: asset domains in `resources.rs`, a **separate mod atlas** (vanilla's stitched layout must not move: adding sprites to it would shift vanilla UVs), mod render layer, lang, sounds, render types, item rendering - through `rd::` | L | Sonnet | M5, item 2 S1 |
| M7 | entities: `Entity::Modded(Box<dyn ModEntity>)` (one variant; vanilla never builds it), type registry, NBT, tracker ranges, spawn ids, client entity + renderer registry, `EntityBase.ext` | L | Sonnet (Opus spec) | M5, M6 |
| M8 | override slots + wrappers: worldgen per dimension (`TerrainSource`, prefetchable only when the mod's source is `Send` and pure), populate, spawner, vanilla block / item / entity methods, commands | M-L | Sonnet | M5 |
| M9 | world shape: the height literal refactor (mechanical, scripted, oracle-proven), dynamic section arrays, then the **tallworld** reference mod (chunk packet extension on `MCRS|Mod`, save extension, export cut) | XL | Opus spec + Sonnet | M4, M5 |
| M10 | dimension registry (the server has exactly three worlds today) | M | Sonnet | M8 |
| M11 | patch mods: build-scoped builds, hunk / `fn` overlap checks, `base` commit pinning | M | Sonnet | M3 |
| M12 | data packs: a built-in mod that reads JSON content (blocks like X, recipes, loot, lang), no build needed | M | Sonnet | M5 |
| M13 | in-game Mods screen; vanilla-client masking with fallbacks (per-connection chunk / item / entity translation) | L | Sonnet | M5-M7 |
| M14 | optional: WASM tier with the same manifest and registrar vocabulary | L | Opus | when needed |

Every seam slice also lands its doc comments and a section in `docs/modding/`. The named-id and height refactors (M5,
M9) should come before the next large gameplay wave, because each slice adds literals (REVIEW item 10).

---

#### Brief M1

First read `.claude/agents/porter.md` and follow it: it is your role definition.
You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; never
edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice M1: mod manifests, the resolver and the launcher's Mods tab (mod system, item 3)

## What exists
No mod code. Design: `docs/decisions/pending/item3-mod-system.md` (read sections 2.1, 3 and 6 only). The launcher
(`crates/launcher`) has the tabs Play / Profiles / Worlds / NBT (`main.rs` `enum Tab`). Profiles and packs are copied
into the data folder (`profiles.rs`, `packs.rs`), and settings are JSON (`game.rs` `Settings`, `profiles.json`). The
style to copy is `packs.rs` (scan a folder, validate, copy in) and `profiles_tab.rs` (an egui tab).

## Behaviour to build (instead of vanilla to port)
1. New crate `crates/mc-modmeta` (no game dependencies: `serde`, `toml` 0.8, `semver` 1). It holds `Manifest` (every
   field of the design's 2.1 example), `parse(text) -> Result<Manifest, Vec<ManifestError>>` and the validation rules:
   - the id rule and the reserved ids;
   - semver versions and requirements;
   - `side` in client / server / both;
   - known param names (`world_height`: `min` or `exact`, multiples of 16 in 256..=512);
   - option kinds (bool, int with min / max, choice, text) with defaults inside their range;
   - slot names `core:` / `client:` followed by a dotted path.
2. `resolve(installed: &[Manifest], enabled: &[&str], api: &semver::Version) -> Resolution { order, problems,
   auto }`, with every row of the design's section 3 static table:
   - missing dependency, auto-enabled when installed and conflict-free;
   - version mismatch, API mismatch;
   - declared conflict from either side;
   - an exclusive slot taken twice;
   - wrappers stacked, with an info line;
   - the param merge (the maximum of the `min`s; `exact`s must agree and be at least every `min`);
   - an ordering cycle, named;
   - client-only mods left out of a server set (info).

   The order is a topological sort (dependencies, `after` / `before`, optional deps only when present), ties by id. It
   is deterministic, and each edge has its reason.
3. A `run/mods/<id>/mod.toml` scan (folders only: a zip is extracted on install). An invalid manifest is listed with
   its errors and cannot be enabled.
4. Launcher:
   - a **Mods** tab (list, side badge, version, dependencies, permissions, description; a checkbox for the selected
     set; Install from a folder or zip, Remove);
   - the problems panel (red / amber / grey, fix buttons, the load order with reasons);
   - `run/modsets.json` (named sets plus the read-only Vanilla set, the selected set);
   - a set selector on the Play tab with the note "Mods take effect from M3".

   Nothing is passed to the game yet.

## Test
- Unit tests in `mc-modmeta`: one per problem kind, one per automatic resolution, order determinism (the same input
  permuted gives the same order), parse errors with line numbers (from `toml`), and a round trip of the 2.1 example.
- Launcher tests (`tempfile`): the scan, install / remove, and the `modsets.json` round trip, including the Vanilla set
  being read-only.
- Run them: `python -I tools/scripts/remote.py test --vm gcp -- --profile release -p mc-modmeta -p launcher`.

## May panic as not ported
Nothing: there is no game code in this slice.

## Where to run
GCP for tests and clippy (`remote.py test|clippy --vm gcp`); the PC only for editing and `cargo check -p launcher`.
Leave GPU screenshots of the tab to the coordinator.

## Files you own
`crates/mc-modmeta/**` (new; add it to the workspace), `crates/launcher/src/mods_tab.rs` and `crates/launcher/src/mods.rs` (new),
and small edits to `crates/launcher/src/main.rs` / `game.rs` (tab, set selector, settings field). Do not touch
mc-core / mc-server / client. The decision note goes to `docs/decisions/pending/m1-mod-manifests.md`.

Scope: stay within the brief.

## Done (all required)
1. `remote.py test --vm gcp -- --profile release -p mc-modmeta -p launcher`: N passed, 0 failed.
2. `python -I tools/scripts/remote.py clippy --vm gcp` prints `CLIPPY OK`.
3. One commit `feat(mods): M1 manifests, resolver, launcher Mods tab`.
4. The pending decision note (the manifest format as built, deviations from the design).
5. No helper processes left.
6. Mutants: `mutgen.py HEAD -o tests/mutants/m1_modmeta.py --max 30`, `remote.py mutate ... --test mc-modmeta/<test> -n 8 --vm gcp`;
   kill every survivor or explain it.
7. Report of 200 words at most.

---

#### Brief M2

First read `.claude/agents/porter.md` and follow it: it is your role definition.
You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; never
edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice M2: the mod runtime, server events, mod commands and the first example mod (mod system, item 3)

## What exists
`mc-modmeta` (M1: manifest + resolver). Design: `docs/decisions/pending/item3-mod-system.md` sections 2.2, 2.4, 2.6.
Server: `crates/mc-server/src/lib.rs`:
- `Server::tick` (line ~1424);
- `on_login` (~637; sends `MC|Brand` at ~668);
- the disconnect path;
- chat in `handler.rs` (packet 3);
- commands in `commands/mod.rs` (`run_command` ~340, `exec` ~416 `match name`, the "not found" path).

`mc_serve` is `src/bin/mc_serve.rs` (`fn main` at line 30). `world.rs:319` has a trait already called `ServerHooks`,
so do not reuse that name.

## Behaviour to build
1. `mc_server::modding`:
   - `ServerMods` (frozen tables: `tick_start`, `tick_end`, `player_join`, `player_leave`, `chat` (cancellable /
     replace) and `commands` (name → `ModCommand { level, usage, run }`));
   - `ServerMods::EMPTY` (a static, the default in `Server::new`);
   - the `ModLoader` trait (`fn build(&self, spec: &SessionSpec) -> Result<Session, LoadReport>`), with `NoMods`.
2. New crate `crates/mc-modapi`, depending on mc-core, mc-server and mc-modmeta:
   - `ModDef { manifest: &'static str, init: fn(&mut Registrar) }`;
   - the `Registrar` (server events, commands, `option(key)`; namespace checks; it records every registration with
     its side);
   - `Loader::new(&'static [&'static ModDef])`, which implements `ModLoader`: parse the manifests, resolve the enabled
     set, run `init` in load order, check the declarations (side, undeclared overrides), freeze;
   - `prelude`.
3. Seams, each a no-op when empty and each in vanilla order:
   - tick start / end around the vanilla body of `Server::tick`;
   - `player_join` after `on_login`'s vanilla packets are queued;
   - `player_leave` after vanilla's leave message;
   - `chat` after vanilla's validation and spam count, before the broadcast;
   - commands: a vanilla name always wins; an unknown name looks in `ServerMods.commands` before vanilla's "not found",
     the permission level is checked as `CmdDef.level` is, and mod commands are not listed in `/help` (note it).

   Every call into a mod sets the thread-local "current mod / seam" that `crash.rs` prints.
4. `mc_server::serve::main_with(&dyn ModLoader)` (the old `main`'s body). `mc_serve` calls it with `NoMods`.
   `--mods a,b` and `--mod-opt k=v` are accepted only when the loader has mods; otherwise `mc_serve`'s arguments are
   unchanged.
5. `mods/examples/hello/` (`mod.toml` side = server; `/hello` answers "Hello, <name>!"; a join message to the joining
   player; a chat filter that cancels messages equal to "!quiet"). Add `mods/examples/*` to the workspace members.
6. `crates/mc-game`: bin `mc-game-serve` = `main_with(&Loader::new(&[&hello::MOD]))`. No client yet (M3).

## Test
- `crates/mc-game/tests/inactive.rs`: the same scripted session on a `NoMods` server and on a `Loader` server with
  `hello` linked but **not enabled**. The script is login of 2 players, chat, "!quiet", `/hello`, `/help`, `/nosuch`,
  200 ticks, `save-all`, logout. **Every outbox must be byte-identical and the region files equal**.
- `crates/mc-game/tests/hello.rs`: with `hello` enabled, `/hello` and the join message arrive; "!quiet" is not
  broadcast but is counted by the spam counter as vanilla counts it; `/hello` from a player without the level is refused
  as a vanilla command is.
- Unit tests for the registrar's refusals (foreign namespace, undeclared override, side mismatch).
- Confirm the dev-dependency route of design 2.6, with mc-server's integration tests able to link `hello`: a compile
  check only. Report whether it works; do not wire `MC_ORACLE_MODS` yet.
- `python -I tools/scripts/remote.py test --vm gcp -- --profile release -p mc-game -p mc-modapi -p mc-server` (the
  last for regressions).

## May panic as not ported
Nothing new. Seams other than the five above are out of scope.

## Where to run
GCP (`remote.py test|clippy --vm gcp`); never `remote.py verify` (the coordinator lands with a full verify, which is
the zero-mod proof).

## Files you own
`crates/mc-modapi/**`, `crates/mc-game/**`, `mods/examples/hello/**`, `crates/mc-server/src/modding.rs` and
`crates/mc-server/src/serve.rs` (new); minimal edits to `mc-server/src/lib.rs`, `handler.rs`, `commands/mod.rs`,
`crash.rs`, `bin/mc_serve.rs` and the root `Cargo.toml`. The decision note goes to `docs/decisions/pending/m2-mod-runtime.md`.

Scope: stay within the brief.

## Done (all required)
1. The test command's pass line (`inactive`: outboxes identical; `hello`: passed).
2. `remote.py clippy --vm gcp` prints `CLIPPY OK`.
3. One commit `feat(mods): M2 mod runtime, server events, hello example`.
4. The pending decision note.
5. No helper processes left.
6. Mutants on the commit (`mutgen.py HEAD -o tests/mutants/m2_runtime.py --max 30`, `--test mc-game/inactive -n 8 --vm gcp`);
   kill or explain every survivor.
7. Report of 200 words at most.

### 8. Risks and open questions

**Risks.**
- **Build friction.** The toolchain and sources on the PC, and minutes per first build. Mitigations: per-collection
  builds with a shared target dir, enable / disable without rebuild, prebuilt collection import, and build times
  measured in M3.
- **Seam drift.** The port keeps changing, which breaks `internals` and patch mods. That is accepted: they are rebuilt and
  the build is the check.
- **Performance of seams on hot paths.** Seams go only in fallback arms or behind one bool, and every seam slice runs
  `perf_ab.py`.
- **TLS discipline.** A thread that runs game code without a `SessionGuard` would not see mod ids. Debug builds assert it
  on the first non-vanilla id.
- **Proxies.** A third-party proxy that rewrites the handshake host (none in 1.6.4's era is in scope) would drop the
  marker, and the client would then be treated as vanilla: safe, just refused.
- **Determinism of mod hooks.** Mods may iterate `HashMap`s; mods that need order use the core's `JavaHashMap`.
  Documented in the guide.

**Open questions for the user.**
- **Q1.** Building mod sets needs the bundled Rust toolchain plus the sources on that PC (an estimated 1.5-2 GB). Is
  that fine for your PC, with **prebuilt mod collections** (zip: binaries + lock) for your second PC?
- **Q2.** Opening a world that lacks a stamped mod: the design refuses and offers "enable it" or "strip into a copy",
  never "keep inert". OK?
- **Q3.** Vanilla clients on a server with client-required mods: the design kicks them at the handshake with the list.
  Do you also want masking (vanilla clients admitted, mod blocks shown as their fallbacks: M13, L)? And should the
  server list show such a server to vanilla clients as incompatible? A ping protocol other than 78 disables Join in
  1.6.4's list, but its tooltip would wrongly say "out of date". It is off by default.
- **Q4.** Launcher extensions: the design keeps them declarative (typed options, no mod code in the launcher). Are
  code-level launcher extensions (custom tabs) needed? They would need the launcher to rebuild and restart itself.
- **Q5.** Should `permissions` stay informational, or should mods that declare none be built with
  `-F unsafe_code` and a lint against `std::net` / `std::process` (a build check, not a sandbox)?

## User answers (2026-10-18)
1. **Client-side mods on a vanilla server stay ON.** The "a modded Rust client on a vanilla server switches its mods
   off" rule applies only to mods that need the server (content / protocol). Purely client-side mods (rendering, HUD,
   culling, input, sounds, UI) keep running on any server, vanilla included.
2. **Toolchain / second PC: prebuilt mod sets are perfect** - as long as a mod (set) can be built once, packaged into a
   single file and imported into another PC's launcher easily (no toolchain needed there). Design the package format
   and the launcher "Import mod" flow for that (M-slice to add if not already planned).
3. **Worlds missing a mod: open a STRIPPED COPY** (never keep inert mod data; the original world untouched; tell the
   user exactly what was stripped, as for vanilla export).
4. **In-game mod manager is required**, at least to change mod settings while playing (the launcher manages
   install / enable / profiles; the in-game manager edits each active mod's settings, applied live where the mod
   allows, otherwise on the next session). Mod code in the launcher itself: still open - the coordinator's reading is
   that declarative settings (a schema the launcher and the in-game manager both render) are enough; no mod code
   needs to run inside the launcher.
5. **Masking for vanilla clients: YES**, when the server's mods contain nothing a vanilla client cannot handle once
   masked (e.g. server-only logic, worldgen); content a vanilla client cannot represent (new blocks / mobs / items
   with new ids, textures, sounds) still blocks the join with the list of required mods.
6. **Permissions: INFORMATIONAL** (user, 2026-10-18). The manifest's permissions are shown before install / enable,
   with a clear warning for sensitive ones (network, files outside the mod folder, save changes); nothing is enforced
   (compiled-in Rust mods cannot be sandboxed). All design questions are answered: the design is ready for M1.
