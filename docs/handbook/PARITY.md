# Parity: how vanilla behaviour is verified

Part of the project handbook (`docs/handbook/README.md`). Checked at commit `ed83f181a` (2026-11-27). This is a summary;
the binding procedure is `docs/ref/PARITY.md`, the oracle rules are `docs/ref/ORACLE.md`, the porting conventions are
`docs/ref/CONVENTIONS.md`, the per-subsystem verification table is `docs/FIDELITY.md`, and the tooling is described in
[crates/tooling-and-oracle.md](crates/tooling-and-oracle.md).

## 1. The idea

The original Minecraft 1.6.4 jars are the **oracle**. When the Rust game and the original disagree with every
extension off, the Rust game is wrong. Nothing about vanilla is decided by reading code or by memory of how Minecraft
behaves; the original is asked, its answer is recorded, and the port must reproduce the recording exactly. "Exactly"
means the same bytes: chunk arrays, NBT, region files, packet streams per tick, entity state every tick, the state of
`java.util.Random` after a generator ran, `HashMap` iteration order, float bits including NaN payloads where they matter.

This was the whole of phase 1 (2026-10-09 .. 2026-10-26; `docs/DECISIONS.md` holds 255 D-numbered entries, D1..D253). In phase 2 the same
machinery protects the base layer: extensions are tested by their own tests, and the oracle tests prove that the vanilla
path is unchanged with the switches off.

## 2. The pieces

| Piece | Where | What it does |
|---|---|---|
| Reference build | `tools/scripts/setup_reference.py` -> `reference/` (gitignored) | Downloads the owner's jars, remaps with Ornithe "feather" mappings, decompiles, recompiles and verifies the recompiled bytecode against Mojang's (`verify`: instruction-identical round trip; accepted differences baselined in `vendor-private/verify-baseline/`). Porters *read* this source; nothing from it is committed or copied into docs. |
| Probes | `oracle/java/src` (client-side suites in one JVM), `oracle/java/server-src` (dedicated-server suites), `oracle/java/common` (`oracle.Names` etc.), `oracle/java/boot*` | Java code compiled against the remapped "named" jars, then remapped back to Mojang's obfuscated names with tiny-remapper and run against the **original, unmodified** jars (decision D30; running the named jars once produced a false "vanilla" finding, D28). Every reflective name goes through `oracle.Names`. |
| Suites | `WORLDS` in `tools/scripts/oracle.py` (~79 inline) + `oracle/suites/world<name>.json` (~570 files holding ~600 suites, one file per slice so parallel work never conflicts) | A world suite starts the real dedicated server in a temp dir (offline, loopback, port 0), generates and populates a spawn area, then runs a mode: `light`, `features`, `structures`, `ticks N`, `players <ticks> <scenario>`, `entitynbt`, ... and records hashes or full dumps. |
| Capture | `python -I tools/scripts/oracle.py [-j N] [suite ...]`; on a VM `remote.py capture SUITE` | Runs each suite **twice**; the two outputs must be byte-identical (else `NON-DETERMINISTIC`). Known nondeterminism in the original (entity UUIDs, unseeded `World.random`, JIT-dependent `Math.sin`, identity hashes) is designed around in the probe. |
| Goldens | `oracle/golden/<suite>.golden[.gz]` + `MANIFEST.sha256` (gitignored; ~1 165 files, ~52 GB; full sets on the Linux VMs) | The recordings. A worktree writes captures to its own `oracle/golden-overlay/`; `land.py` promotes them into the shared dir after the merge. Readers check the overlay first. |
| Golden reader | `crates/mc-golden` | `mc_golden::load` / `Lines` / `path` used by the differential tests. |
| Differential tests | `crates/mc-core/tests/oracle_*.rs`, `crates/mc-server/tests/oracle_*.rs` (several hundred binaries), plus tests in `mc-net`, `mc-jvm`, `client` | Load the same inputs, replay the same operations, compare every record. Template: `crates/mc-server/tests/oracle_breed.rs`. Both connections (vanilla client wire and our own) are checked where packets are involved. |
| Screenshot oracle | `tools/scripts/screens.py`, `tools/screens/` (999 scene files, 422 compared by default) | The original client renders a scene (seed, camera, time, weather, pinned animation counters) -> `oracle/golden/screens/<scene>/vanilla.png`; the Rust client renders the same saved world with look extensions off; pixels must match exactly (`--tol 0`). Look extensions that are ON by default are compared outside masked boxes (`lookmask=1`). Needs a GPU: runs on the Windows PC. |
| Vanilla export check | `tools/scripts/check_world_export.py` (and `check_nether_export.py`, `check_end_export.py`, `check_leveldat_export.py` ...) | The original server loads a world the Rust server saved and re-saves it unchanged. A phase-1 requirement (no longer required for new work), still run by `land.py --full` (`verify.py --export`). |
| Mutation testing | `tools/scripts/mutgen.py`, `mutate.py`, `remote.py mutate`, `tests/mutants/` | Deliberate small changes to the Rust code; the oracle test must fail for each. Survivors are explained (equivalent mutant or a branch the data never reached, then the scenario is strengthened). Optional in phase 2. |
| Not-ported list | `docs/NOT_PORTED.md` (generated by `python -I tools/scripts/np_triage.py --write-not-ported`; allowlist `tools/scripts/np_kept.txt`) | Every `panic!` / `expect` / `todo!` whose message says "not ported". `np_triage.py --check` (run by `verify.py` and `preland.py`) fails on an unlisted one. |
| Cross-platform determinism | `tools/scripts/det_check.py` | Worldgen digests of a Linux build vs a cross-built Windows build. Goldens must be captured on x86_64 (aarch64 captures of the original differ). |

## 3. Rules for porting (from `docs/ref/CONVENTIONS.md`)

- Port statement by statement. Keep Java's evaluation order, `float` vs `double` promotion points (`int + float` is
  float), left-to-right association, truncating `/`, short-circuit order (it decides how many `Random` calls happen).
- Integer arithmetic that can overflow uses `wrapping_*` explicitly; the `dev` and `checked` profiles run with overflow
  checks on so an accidental plain `+` is caught.
- Java semantics come from `crates/mc-jvm` (`JavaRandom`, `strict_math`, `java_frem` / `java_drem`, `JavaHashMap`,
  modified UTF-8). Never use the platform libm in a path that must match Java or must match across operating systems.
- **Never guess. Panic instead.** Behaviour that is not verified panics with "... not ported" (that is how phase 1
  discovered vanilla quirks such as sugar cane overwriting leaves). `REMOVABLE` / `PLACEABLE` in mc-core list block ids
  whose callbacks are verified.
- **Keep vanilla bugs**, documented in a doc comment and a decision entry. A bug fix the owner wants is an extension
  with a setting, never a change to the base layer.
- Literal ports may trip clippy: add a module-level `#![allow(...)]` with a one-line reason rather than restructuring.
- Coverage is part of the job: print counts of what the data exercised, assert they are non-zero, mutate to prove a
  branch is covered.

Accepted deviations (each in `docs/DECISIONS.md`; grep the D-number): NaN sign for infinite / NaN noise inputs (D16);
vanilla's cross-thread IntCache race not reproduced (D22); `Math.sin` / `cos` JIT variance, fdlibm used (D29); per-biome
big-oak state modelled as a stateful feature (D31; QUEUE row BIG-OAK-STATE is the remaining work); probe limits for two
block-entity cases (D57). The one known rendering difference: a sunset scene differing by 116 pixels off by 1 (D155 step 6; current status unverified).

## 4. What is verified

`docs/FIDELITY.md` has a row per subsystem with its suite and status. In short: Java semantics, NBT / GZIP / zlib /
region files / level.dat byte-identical; world generation (biomes, terrain, caves, ravines, ores, vegetation, trees,
lakes, villages, strongholds, mineshafts, temples, Nether and fortresses, the End); light engine, scheduled and random
ticks, redstone, pistons, hoppers, dispensers, rails, fire, explosions, liquids; mobs and players (movement physics bit
identical every tick, combat, AI, spawning, villagers and trading, golems, sieges, horses, pets, the dragon); items,
enchanting, brewing, anvils, beacons, maps; the protocol and packet streams per tick on both connections; the client's
world rendering, HUD and screens by screenshot. Where only a unit test or "by eye" check exists, FIDELITY says so.

## 5. What is not ported

`docs/NOT_PORTED.md` counts (2026-11-27): **136 game-path sites, 9 open, 127 kept** ("D (kept)": the panic stays on
purpose because no play input reaches it or vanilla throws there too; the reason and proving note are in the table).
The 9 open ones are guards on rare inputs (non-ASCII digits in `Integer.parseInt` for flat-world presets, hex double
literals, structure pieces without a class in NBT, ...). Grep it, never read it whole:
`grep -n "open" docs/NOT_PORTED.md | head`. Detail with effort guesses: `docs/reports/np-triage.md`.

Known parity items still queued (`docs/QUEUE.md`): BIG-OAK-STATE (big-oak per-process state), VANILLA-PACKET-DROP
(vanilla's packet-drop behaviour in the tracker), MOB-PARITY-PROBES (4 rare suspected mob mismatches; the QUEUE row names
`docs/decisions/pending/parity-read-mobs.md`, which has since been archived or renamed: grep `docs/decisions/archive/`
for "Parity read"; to be probed first). The parity reading audits of 2026-11-11..13 (read-only reviews of client GUI,
population, network output, animals, fishing / XP, redstone, weather) are in `docs/decisions/archive/2026-11.md`. The owner's rule "regular play first" deferred deep
edge cases not seen in normal play.

## 6. Fixing a parity bug (the parity lane)

1. Confirm it is vanilla-relevant: reproduce with **every extension off**. A playtest glitch goes to `docs/QUEUE.md`
   first; a suspected vanilla glitch is confirmed with an oracle probe, never hand-coded.
2. Write or extend the probe and its suite (`Scenario<Name>.java`, `oracle/suites/world<name>.json`), capture it
   (`remote.py capture world<name>` on a VM with the reference jars), check determinism.
3. Port the fix statement by statement in mc-core / mc-server; add or extend `tests/oracle_<name>.rs` reading the golden;
   the comparison must be identical every tick.
4. Optional: mutants for logic that is easy to get subtly wrong (`mutgen.py` + `remote.py mutate`).
5. Land with `python -I tools/scripts/land.py --full <branch>` (whole verify incl. the export check and the
   screenshot gate). The `porter` agent (`.claude/agents/porter.md`) is the primer for this lane; `architect` for
   ordering-heavy specs or a divergence a porter could not fix.

## 7. Where the evidence lives

- Decision log: `docs/DECISIONS.md` (551 KB, frozen; `grep -n "^## D<n>" docs/DECISIONS.md` and read the range), newer
  notes in `docs/decisions/pending/` and `docs/decisions/archive/YYYY-MM.md`.
- Mutation results: `docs/MUTANTS_VM.md`; coverage: `docs/COVERAGE_MEASURED.md`, `docs/COVERAGE_GAPS*.md`.
- Phase-1 workflow lessons: `docs/reports/workflow-lessons-phase1.md`; the original brief: `docs/PROJECT_BRIEF.md`.
