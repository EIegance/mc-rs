# Minecraft Java 1.6.4, rewritten in Rust

A bug-for-bug Rust rewrite of Minecraft Java Edition 1.6.4: server, client and launcher. The original jars are the
oracle. Their behaviour is recorded headlessly into golden files, and the Rust code must reproduce those recordings
exactly (ticks, packets, world generation, NBT bytes, Java `Random` and `HashMap` order, float rounding). If the port
and the original disagree, the port is wrong. Mutation testing checks that the tests catch small deliberate changes,
and a screenshot oracle compares rendered frames with the original client.

**Not affiliated with Mojang AB or Microsoft.** Minecraft is a trademark of its owners.
Built with Claude agents (Anthropic) under human direction.

## You need your own game files

This repository does not contain Mojang's jars, game assets or decompiled source. Several Rust modules transcribe the
logic of the original game, and some generated tables hold values read from the jars, so this is not an independent
reimplementation. You need a legally obtained Minecraft Java Edition 1.6.4 `client.jar` and `server.jar`:

- `python -I tools/scripts/setup_reference.py fetch` downloads them to `vendor-private/1.6.4/` (the files the official
  launcher downloads from Mojang), or copy your own jars there.
- `vendor-private/`, `reference/` and the oracle golden data (`oracle/golden/`, generated from your jars) are git-ignored.

## Status

Verified against the original jars (differential tests unless noted):

- **Java semantics:** `java.util.Random`, `StrictMath`, float `%`, `HashMap` iteration order, modified UTF-8.
- **Data formats:** NBT, GZIP / zlib (byte-identical), region files, `level.dat`, Anvil chunk NBT.
- **World generation:** biomes, terrain, caves, ravines, ores, vegetation, trees, villages, strongholds, Nether fortresses.
- **World simulation:** block updates, light engine, scheduled ticks, redstone, mining, explosions.
- **Mobs and players:** zombies, skeletons, creepers, wolves, horses, golems, pigmen, ghasts, blazes and more; spawning,
  combat, potions, enchanting, anvils, brewing, the Nether and the End.
- **Rendering:** scenes match the original client pixel for pixel in most captured scenes (`docs/DECISIONS.md` D155;
  one sunset scene differs by 116 pixels).
- **Server:** `mc_serve` speaks the 1.6.4 protocol; the original client can join it on localhost.
- **Client (preview):** title screen, world view with lighting, sky and weather, survival mining, inventories, a sandbox.
- **Launcher (Windows):** instances, offline accounts, world import with a 1.6.4 compatibility report.

Not done: the Vulkan renderer (only OpenGL exists), the mod loader and mods, online accounts, many rarer mobs and
blocks. `docs/NOT_PORTED.md` lists the gaps; unported paths panic rather than guess.

## Build and run

Requirements: Windows 11 (where the project is developed and tested), Rust stable (`rustup`), Python 3.10+.
A JDK 8 in `tools/jdk/zulu8` and Java 17+ on `PATH` are needed only for the reference build and the oracle.

```
cargo build --release -p mc-server     # target/release/mc_serve.exe
cargo build --release -p client        # target/release/mc-client.exe
cargo build --release -p launcher      # target/release/mc-launcher.exe
```

```
target\release\mc_serve.exe --world DIR --port 25565 --seed 1      # loopback; --host 0.0.0.0 for LAN
target\release\mc-client.exe --jar vendor-private\1.6.4\client.jar
```

## Tests

The differential tests read golden data, so record it first (needs your jars and JDK 8):

```
python -I tools/scripts/oracle.py -j 8 <suite>
python -I tools/scripts/testpar.py --profile release -p mc-server -p mc-core --no-doc
```

`tools/scripts/verify.py` runs both profiles and clippy on a snapshot worktree; `tools/scripts/mutate.py` runs the
mutation checks.

## Layout

- `crates/mc-jvm` Java semantics; `crates/mc-core` world, entities, mobs, structures, game rules.
- `crates/mc-net`, `crates/mc-server` protocol and server; `crates/client`, `crates/render-gl` client and renderer.
- `crates/launcher` Windows launcher; `oracle/` probes and scenario suites; `tools/` setup, capture and generators.
- `docs/` project brief, decision log (`DECISIONS.md`), fidelity notes, handoff and progress logs.

## Licence

The code in this repository is released under the Zero-Clause BSD licence ([LICENSE](LICENSE)): anyone may use, copy,
modify and distribute it for any purpose, with or without fee, and no attribution is required. Credit is appreciated
but not needed.

The licence covers this project's own code only. Minecraft is a trademark of Mojang / Microsoft; this project is not
affiliated with them, and their game files (client jar, textures, sounds) are not included and are not covered - you
need your own copy (see above).
