# wg-beta-0: Beta 1.7.3 reference (PRESETS-2 slice 4)

Decided by the agent (spec silent); the user may overrule. Details: `docs/extensions/worldgen/BETA173.md`.

1. **Client jar only.** Mojang's version manifest has no server jar for b1.7.3; the client jar contains the same `World` / generator code,
   so the harness runs it headless (`World(EmptyWorldStorage, Dimension 0, seed)`).
2. **Mappings: Ornithe feather b1.7.3-client+build.26** (CC0-1.0), the same family as the 1.6.4 reference. Decompiled on Azure + Oracle;
   sources also copied to the PC's git-ignored `reference/beta173/src` for reading. Nothing committed (`reference/`, `*.jar`, `oracle/golden/`).
3. **`World.random` is seeded by the harness (`setSeed(seed)`)**. b1.7.3 leaves it unseeded; the flowing-lava tick of the lava springs in
   populate draws from it, so the real game (and an unseeded harness) differs from run to run in a few lava blocks. The Rust port must draw the same
   stream (fizz = 2 `nextFloat`, lava flow `nextInt(4)`) to match the populated goldens.
4. **No light-update processing** during generation in the reference (the queue is processed only by `World.tick`). Real play interleaves ticks, so
   lake grass / flowers / mushrooms depend on timing there. The golden defines "queue never processed": sky light = column fill + direct sets; block light 0.
5. **Dump window** x, z in [-4, 3] (64 chunks/seed, negative coordinates included) from a 10 x 10 load (x outer, z inner, ascending). Seeds 42, 8675309,
   -4172144997902289642.
6. Golden location `oracle/golden/beta173/` (own `MANIFEST.sha256`, not added to the shared `MANIFEST.sha256`); the harness is not wired into `oracle.py`.
   Cross-check: Azure and Oracle produced identical hashes.
7. Pop file keeps only tile entities (chests / spawners) as NBT; the entity list is empty by construction in b1.7.3 population.

Open for slice 8: whether the port reproduces the sky-light model and `World.random` stream exactly (needed for byte-equal populated chunks), or accepts
a documented tolerance on lava springs / lake grass / mushrooms.
