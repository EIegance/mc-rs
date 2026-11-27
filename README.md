# Minecraft 1.6.4 RS: a Rust rewrite of Minecraft Java 1.6.4, grown into its own game

A Rust rewrite of Minecraft Java Edition 1.6.4 (server, client, launcher, installer, server manager, world editor)
that began as a bug-for-bug port and is now developed as the owner's own version of the game.

**Not affiliated with Mojang AB or Microsoft.** Minecraft is a trademark of its owners.
Built with Claude agents (Anthropic) under human direction. The repository is private.

## What it is

- **Phase 1 (2026-10-09 to 2026-10-26): the port.** The Rust code reproduces the original 1.6.4 game exactly, bugs
  included. The original jars are run headlessly as an *oracle*; their behaviour (ticks, packets, world generation, NBT
  bytes, Java `Random` and `HashMap` order, float rounding) is recorded into golden files and the Rust code must match
  them. A screenshot oracle compares rendered frames with the original client (422 scenes).
- **Phase 2 (since 2026-10-26): the owner's game.** On top of the vanilla base, **extensions** add gameplay (villager
  overhaul, guards, enchanting rework, modern backports, voice chat ...), quality of life (inventory sorting, zoom,
  modern F3 ...), graphics (a Vulkan renderer, LOD distant terrain, HDR ...) and performance. Every extension sits behind
  its own setting; with all of them off the game is vanilla 1.6.4.
- **The programs:** `mc-client` (the game, Vulkan or OpenGL), `mc_serve` (dedicated server; single player runs the same
  server in process), `mc-launcher`, `mc-installer` (signed suite and updates), `mc-server-manager` (Windows GUI; also
  drives servers on Linux machines through the `mc-agent` daemon), and `mc-world-studio` (world generation editor).
- **Accounts:** offline only. There is no Mojang or Microsoft login.

## Where to read next

Start with **[docs/handbook/README.md](docs/handbook/README.md)**: what the project is, its rules, the crate map, how to
build, run and test it, the process, and the list of open work. For end users:
`docs/guides/PLAYER-GUIDE.md`, `docs/guides/SERVER-GUIDE.md` and `docs/guides/LINUX-SERVER.md`. The always-on rules for
working on the code are in `CLAUDE.md`; the current state and queue are `docs/PROGRESS.md` and `docs/QUEUE.md`.

## You need your own game files

The repository contains no Mojang jars, assets or decompiled source. Several Rust modules transcribe the logic of the
original game, so this is not an independent reimplementation. At run time the game reads the textures and sounds of a
legally obtained Minecraft Java Edition 1.6.4 `client.jar`; the oracle and the parity tests also need `server.jar` and a
JDK 8. `python -I tools/scripts/setup_reference.py fetch` downloads the jars to `vendor-private/1.6.4/`. `vendor-private/`,
`reference/` and `oracle/golden/` are git-ignored and must never be committed.

## Build and run (short)

Windows 11 is where the game is played; the normal build is a cross build on a Linux machine, and cargo is not run on
the owner's PC. Full instructions, including one Linux box plus one Windows PC without cloud VMs, are in
[docs/handbook/BUILD-AND-RUN.md](docs/handbook/BUILD-AND-RUN.md). Typical commands (Python is always `python -I`; the Rust
toolchain is pinned in `rust-toolchain.toml`):

```
python -I tools/scripts/remote.py test --summary -- --profile release -k <test filter>   # tests on a build VM
python -I tools/scripts/package_personal.py                                              # a player build (the personal zip)
target\release\mc_serve.exe --world DIR --port 25565 --seed 1                            # dedicated server (--host 0.0.0.0 for LAN)
```

All commands: `docs/ref/COMMANDS.md`; how work is organised and landed: `docs/ref/WORKFLOW.md` and
[docs/handbook/PROCESS.md](docs/handbook/PROCESS.md).

## Layout

- `crates/` the Rust workspace (26 crates): `mc-jvm` Java semantics, `mc-core` game logic, `mc-net` / `mc-server`
  protocol and server, `client` / `render-vk` / `render-gl` client and renderers, `mc-settings` the settings registry,
  `mc-host` / `mc-remote` / `mc-agent` / `server-manager` hosting, plus the launcher, installer, updater, voice, LOD and
  World Studio crates (map: handbook section 3).
- `oracle/` probes and scenario suites that drive the original jars; `tools/` scripts (land, preland, remote, oracle,
  screenshots, packaging); `tests/` mutation lists and cross-program tests.
- `docs/` handbook, guides, extension designs and the owner's decisions (`docs/extensions/`, `docs/decisions/`),
  playtest checklists (`docs/playtest/`), the queue and progress index.

## Licence

The code in this repository is released under the Zero-Clause BSD licence ([LICENSE](LICENSE)): anyone may use, copy,
modify and distribute it for any purpose, with or without fee, and no attribution is required. Credit is appreciated
but not needed.

The licence covers this project's own code only. Minecraft is a trademark of Mojang / Microsoft; this project is not
affiliated with them, and their game files (client jar, textures, sounds) are not included and are not covered; you
need your own copy (see above).
