# Project handbook: Minecraft 1.6.4 RS

This handbook is the entry point for anyone (a person or an AI agent) who has to understand, run, change or extend this
project without other help. It was written on 2026-11-27 from the code and the docs at commit `ed83f181a` and later
(each file says what it was checked against). Where a statement could not be checked it says "(unverified)".

The repository's own `README.md` at the root is a short intro that points here (it was rewritten on 2026-11-27; before that it was
a phase-1 text). This handbook is the detailed reference.

## 1. What this is

A Rust rewrite of **Minecraft Java Edition 1.6.4** (released 2013, network protocol 78), grown into the owner's own game.

- **Phase 1 (2026-10-09 .. 2026-10-26): the port.** The server, the client and a launcher were rewritten in Rust so that
  they behave exactly like the original jars, bugs included. "Exactly" is measured: the original jars are run headlessly
  as an **oracle** and their behaviour is recorded into **golden** files (ticks, packets, world generation, NBT bytes,
  Java `Random` and `HashMap` order, float rounding); the Rust code must reproduce them byte for byte. A screenshot
  oracle compares rendered frames with the original client. Mutation testing checked that the tests catch small changes.
- **Phase 2 (since 2026-10-26): the owner's game.** On top of that vanilla base the project adds **extensions**:
  gameplay (villager overhaul, guards, ragdolls, enchanting rework, dynamic mob difficulty, modern backports, custom art,
  voice chat ...), quality of life (inventory sorting, mouse tweaks, zoom, modern F3 and stats ...), graphics (a Vulkan
  renderer with many options, LOD distant terrain, shine, HDR, connected textures ...) and performance (a lossless perf
  layer, server tick work). Every extension sits behind its own setting; with all of them off the game is vanilla 1.6.4.
- **The suite around the game:** a Windows launcher, an installer and update system ("Minecraft 1.6.4 RS"), a Windows
  Server Manager GUI that can also drive servers on Linux machines through a paired agent, and **World Studio**, a world
  generation editor that is becoming the project's modding tool.

Size (2026-11-27): 26 crates, about 890 000 lines of Rust including tests (src: mc-core ~243k, client ~219k, render-vk ~58k, world-studio ~57k,
mc-server ~56k), about 337 Python tool scripts, ~9 000 commits, the build version 0.7.24 being prepared (0.7.23 shipped), `COMPAT` 56.

## 2. Philosophy and hard rules

These rules come from the owner (`CLAUDE.md` at the repo root, and the owner's standing preferences summarised in
[PROCESS.md](PROCESS.md)). They are not suggestions: most of the project's structure exists to keep them.

1. **Vanilla 1.6.4 is the base layer.** The ported vanilla behaviour stays in the code base and is what you get with an
   extension off. Do not "fix" a vanilla bug in the base layer. If the Rust game differs from the original with every
   extension off, that is a *parity bug* and it is fixed against the oracle ([PARITY.md](PARITY.md)), never by guessing.
2. **Every change of behaviour is behind a setting.** An extension is a row in the settings registry
   (`crates/mc-settings/src/registry.rs`) with a key, a page, a default and a rule for when a change applies. The owner
   decides each default. Server-side extensions also get a single-player switch with the same default. Extensions are
   in-game settings as well as launcher settings, and graphics options apply live without a restart.
3. **Offline accounts only.** The chosen username is the identity (like a vanilla `online-mode=false` server). Never add
   Mojang or Microsoft login, never touch online-mode authentication.
4. **The repository stays private, and Mojang material is never committed.** Never commit `vendor-private/` (the jars,
   libraries, assets, keys, PGO profiles), `reference/` (the decompiled source), `oracle/golden/`, `oracle/build/`, any
   `*.jar`, `*.class`, `*.mca`, `*.ogg`, game assets, `*.key` / `*.pem` files, or the owner's art in `.gib/`.
   `.gitignore` enforces most of it; reviewers enforce the rest. Decompiler-derived names in the Rust code are kept.
5. **Our version only.** Since 2026-10-26 no compatibility with the original 1.6.4 client, server or world files is
   required for *new* work ("It's just our version now"). Formats and packets may change freely, but they are versioned
   so the project's own older worlds still load. Vanilla clients can still join a server with every extension off.
6. **No version kick.** A client is never refused on join because its build differs from the server's; it only loses
   the features it cannot handle (fallback blocks, items and mobs are substituted). See `COMPAT` in
   [ARCHITECTURE.md](ARCHITECTURE.md).
7. **Graphics rules.** Graphics work targets Vulkan (the OpenGL path is the vanilla-parity reference and fallback).
   Features that change the look default OFF; lossless performance options default ON. The look must be preserved; weak
   integrated GPUs are a target (measured in GPU milliseconds). No DLSS, FSR 2, XeSS or Reflex (vendor SDK paths; the simple FSR 1 upscaler exists as an option). The
   void dust and fog of "the Deep" (below y 0) are wanted and must not be removed by audits.
8. **Record decisions.** Anything not obvious goes into `docs/decisions/pending/<slug>.md`; the owner's feature decisions
   go into the extension's design doc under `docs/extensions/`.

What you can freely do: add an extension behind a setting, change our own formats with a version bump and a migration,
refactor code as long as the vanilla tests (goldens, screenshots) stay identical.

## 3. How the pieces fit

```
                         the owner's Minecraft 1.6.4 client.jar (assets, read at run time; never in the repo)
                                              |
   +------------------ Windows PC ------------v---------------------------------------------+
   |                                                                                        |
   |  mc-installer --installs--> mc-launcher --starts--> mc-client (Vulkan or GL)           |
   |      (signed suite)          (profiles, settings     |  main thread: Game, GUI, net    |
   |                               rust-extensions.txt)   |  render thread (Vulkan emu)     |
   |                                                      |  mesh / LOD / voice workers     |
   |                                                      |                                 |
   |                                    single player:    |  in-memory pipe                 |
   |                                    integrated server <+  (same Host + Net as mc_serve) |
   |                                                      |                                 |
   |  mc-world-studio (worldgen editor, packs) --admin link--+                              |
   |  mc-server-manager (GUI) --child process--> mc_serve (dedicated server)                |
   |        |                                                                               |
   +--------|-------------------------------------------------------------------------------+
            | Noise-encrypted TCP 25590 (paired)                 TCP 25565 game port (protocol 78
            v                                                    + MCRS|* plugin channels, update
   +---- Linux box ---------------------------+                  download, voice over UDP)
   |  mc-agent (daemon) --supervises--> mc_serve  <----------------- other players' mc-client
   +------------------------------------------+

 Crates under the programs (data flows upward):
   mc-jvm (Java semantics) -> mc-core (World, blocks, entities, worldgen, NBT, saves)
        -> mc-net (packets, MCRS channels) -> mc-server (Host, Net, tick loop, services)
        -> client (+ render-vk / render-gl / mc-model)
   shared leaf crates: mc-settings (registry), mc-update (COMPAT, signed updates), mc-worldgen-config,
        mc-lod, mc-voice, mc-content, mc-backports, art-image, disc-audio, mc-host, mc-remote, portable-import
   test only: mc-golden (reads oracle goldens)
```

The details, threads and versions are in [ARCHITECTURE.md](ARCHITECTURE.md); one file per crate group is in
[crates/](crates/).

## 4. The handbook files

| File | What it gives you |
|---|---|
| [README.md](README.md) | This entry point: what, why, rules, map, reading order. |
| [BUILD-AND-RUN.md](BUILD-AND-RUN.md) | Toolchains, building on Linux and Windows, running every program, tests, packaging a build, the VMs, and how to do it all with one Linux box and one Windows PC. |
| [ARCHITECTURE.md](ARCHITECTURE.md) | The whole system: crate graph, threads, the tick and the frame, versions (`COMPAT`, formats), save layout, plugin channels. |
| [crates/](crates/) | One deep file per crate group (see the table below). |
| [EXTENSIONS.md](EXTENSIONS.md) | Every extension: what it does, its keys and defaults, where it lives, its design doc, status. How to add one end to end. |
| [PARITY.md](PARITY.md) | How vanilla behaviour is verified (oracle, goldens, screenshots) and what is not ported. |
| [PROCESS.md](PROCESS.md) | How the work was organised: agents, queue, decisions, lands, audits, soak tests, and the owner's preferences. |
| [ROADMAP-AND-OPEN-WORK.md](ROADMAP-AND-OPEN-WORK.md) | Open queue items, parked ideas, known bugs and where their notes are. |
| [GLOSSARY.md](GLOSSARY.md) | The project's own words (COMPAT, INTEG, preland, stamp, golden, porter, seam, the Deep, VOX, RM ...). |
| [HANDBOOK-STATUS.md](HANDBOOK-STATUS.md) | Which parts of this handbook are done and what to continue. |

Crate files:

| File | Crates |
|---|---|
| [crates/mc-core.md](crates/mc-core.md) | `mc-core` (game logic), `mc-jvm`, `mc-golden` |
| [crates/server-and-net.md](crates/server-and-net.md) | `mc-server` (`mc_serve`, integrated server), `mc-net` (protocol, channels) |
| [crates/client-and-render.md](crates/client-and-render.md) | `client` (`mc-client`), `render-vk`, `render-gl`, `mc-model` |
| [crates/lod.md](crates/lod.md) | `mc-lod` and the LOD paths in the client, render-vk and the server |
| [crates/media-and-content.md](crates/media-and-content.md) | `mc-voice`, `art-image`, `disc-audio`, `mc-content`, `mc-backports`, fallbacks |
| [crates/hosting-and-remote.md](crates/hosting-and-remote.md) | `server-manager`, `mc-host`, `mc-remote`, `mc-agent` |
| [crates/launcher-installer-update.md](crates/launcher-installer-update.md) | `launcher`, `installer`, `portable-import`, `mc-update`, packaging |
| [crates/worldgen-and-studio.md](crates/worldgen-and-studio.md) | `mc-worldgen-config`, worldgen in `mc-core`, `world-studio` |
| [crates/tooling-and-oracle.md](crates/tooling-and-oracle.md) | `oracle/`, `tools/scripts/` (land, preland, remote, screens, generators), `tests/` |

## 5. Reading order

### For a person new to the project
1. This file, then [GLOSSARY.md](GLOSSARY.md) once quickly.
2. [ARCHITECTURE.md](ARCHITECTURE.md) for the big picture.
3. [BUILD-AND-RUN.md](BUILD-AND-RUN.md): get a client and a server running.
4. The player and server guides the owner's friends use: `docs/guides/PLAYER-GUIDE.md`, `docs/guides/SERVER-GUIDE.md`,
   `docs/guides/LINUX-SERVER.md` (what the product looks like from outside).
5. [EXTENSIONS.md](EXTENSIONS.md), then the crate file of the area you want to work on.
6. Before changing anything vanilla: [PARITY.md](PARITY.md). Before landing: [PROCESS.md](PROCESS.md).

### For an AI agent starting a session
1. `CLAUDE.md` (the always-on rules), `docs/PROGRESS.md` (a < 50-line index of the current state) and the top of
   `docs/QUEUE.md` (open work, ranked). This is how every coordinator session started.
2. This file's section 2 (the rules) and the crate file of the area of your task. Do not read big docs whole:
   `docs/DECISIONS.md` (550 KB), `docs/NOT_PORTED.md` and `docs/history/*` are grep-only.
3. If you implement a feature: `.claude/agents/builder.md` is the builder's primer; [EXTENSIONS.md](EXTENSIONS.md)
   section "Adding an extension". If you fix a vanilla mismatch: `.claude/agents/porter.md` and `docs/ref/PARITY.md`.
4. Heavy work (cargo test, clippy, builds) runs on Linux VMs through `tools/scripts/remote.py`; the owner's PC is for
   editing, GPU screenshots and benches. Python is always run as `python -I`. If the VMs are gone, see
   [BUILD-AND-RUN.md](BUILD-AND-RUN.md) "One Linux box and one Windows PC".
5. Record what you decided in `docs/decisions/pending/<slug>.md`; update `docs/PROGRESS.md` and `docs/QUEUE.md` at the
   end of a session.

## 6. Where things are

| Path | What |
|---|---|
| `crates/` | All Rust code (Cargo workspace, `members = ["crates/*"]`). |
| `tools/scripts/` | Python tooling: build, test, land, VMs, oracle, screenshots, benches, table generators. |
| `tools/screens/` | Screenshot oracle scenes. `tools/jdk/` (gitignored): the JDK 8 the original game needs. |
| `oracle/` | Java probes and scenario suites that drive the original jars; `oracle/golden/` (gitignored) holds the recordings. |
| `tests/mutants/` | Mutation lists from phase 1. |
| `docs/PROGRESS.md`, `docs/QUEUE.md` | Current state index and the ranked open work. |
| `docs/ref/` | Reference: commands, workflow, parity, oracle, conventions, generated settings table (`SETTINGS.md`). |
| `docs/extensions/` | Design docs and the owner's decisions, one folder or file per extension. |
| `docs/decisions/` | `pending/` (recent decision notes), `archive/` (older ones by month); `docs/DECISIONS.md` (frozen D-numbered log, grep only). |
| `docs/playtest/`, `docs/BUILDS.md` | The owner's playtest notes and checklists per build; the list of builds. |
| `docs/guides/` | Player, server and Linux server guides (end-user docs). |
| `docs/history/` | Archived progress logs and closed queue rows (grep only). |
| `docs/research/`, `docs/perf/`, `docs/reports/` | Research notes, perf baselines and history, reports. |
| `.claude/agents/`, `.claude/skills/` | The agent primers (builder, porter, architect, reviewer, triage) and the workflow skills (slice, land-batch, pace ...). |
| `vendor-private/`, `reference/` | Gitignored, local only: the owner's jars, assets, libraries, keys; the decompiled source. Never commit, never copy from. |

## 7. Status in one paragraph (2026-11-27)

The port is complete enough to play: survival and creative single player, multiplayer on `mc_serve`, the Nether and
the End, all common mobs; rarer paths that were never ported panic with a "not ported" message instead of guessing
(`docs/NOT_PORTED.md`). Build 0.7.23 shipped on 2026-11-27 (UTC) with the remote Linux manager alpha and DH-style LOD columns.
Build 0.7.24 (not yet shipped) adds, on top of it: the finished remote Linux manager (restore, resumable downloads, remote Content tab, LAN-only
agent, hardened install), Pause When Empty for dedicated servers, mouse-button key bindings, world-tiled LOD water, GPU-reset relaunch and
many audit fixes (save safety, villagers, multiplayer sync, render robustness, voice / sound, installer, settings, long-running server).
Its checklist is `docs/playtest/PLAYTEST-0.7.24.md`. Open work and parked ideas: [ROADMAP-AND-OPEN-WORK.md](ROADMAP-AND-OPEN-WORK.md).
