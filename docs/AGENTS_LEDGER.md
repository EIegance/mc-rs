# Agent ledger

The coordinator's list of every agent slice: what it is doing, its branch, and its state. Update it whenever an agent starts, reports or merges. The batching rules are below.

## Merge batching (from 2026-10-14)
- **Merge each report straight away**, in the foreground. Then:
  - Check that `git diff --name-only --diff-filter=U` is empty.
  - Run a quick `cargo clippy --release -p <touched crates> --all-targets -- -D warnings`.
  - Run the slice's own new tests.
  - Record it here as `merged, unverified`.
- **Run one `verify.py HEAD` per batch**, when two or three merges have built up, after about 45 minutes, or before a window reset. If it passes, push and mark the batch `verified + pushed`. If it fails, bisect inside the batch: `verify.py <merge commit>` on each one.
- **Remove a worktree** only after running `cmd //c rmdir` on every `worktree.py` LINKS junction (oracle/golden, vendor-private, reference, tools/rust, tools/jdk, tools/bin) and checking that none are left.
- **Never drop a slice.** A WIP or parked branch stays listed until it is merged or abandoned (with a reason).

## PAUSE REQUESTED (user, 2026-10-14 ~16:30 UTC)
Start NO new slices or agents. Let the agents in flight finish (D203, D204, performance round 4; no rush), merge and verify them, write the promised round 4 report with a Sonnet (user: cheaper; the one allowed new agent), then stop at a clean pause point so the user can test and restart the PC. Resume only when the user says so.

## In flight
| slice | agent | branch | state |
|---|---|---|---|
| Performance round 4: lessons from Lithium / C2ME / FerriteCore / ImmediatelyFast / Krypton / Dynamic FPS / BetterBlockEntities; parity-safe adoptions; background FPS cap as a launcher option (user request) | Opus | (new worktree) | running, no deadline (user: worth taking time on) |

## Parked
| slice | branch | note |
|---|---|---|
| (old) | worktree-agent-ae47bed5d6ae1385e (962685f) | check what it is before removing it |

## Merged, waiting for a batch verify
| slice | merge commit |
|---|---|
| D188 mc_serve save with a player online | verified + pushed |
| D189 heavy-run slots + sccache | verified + pushed (904 passed) |
| D178 particles | verified + pushed |
| D183 PvP | verified + pushed |
| D190 performance study (2 core fixes, PERF.md) | verified + pushed |
| D192 soak 6000 ticks | verified + pushed |
| D187 block use / mining / enchanted tools | verified + pushed |
| D179 part 3 multiplayer vs original | verified + pushed (17f6513) |
| D192 part 2 soak 24000 ticks | verified + pushed (6b868c4) |
| D184 dye / leads / explosions | verified + pushed |
| D193b performance round 2 (core + perf-layer + client) | verified + pushed (9a60323), screens 85/85 0.000% |
| D193 placement gaps + dead-player body | verified + pushed (ebd0440) |
| D194 creative mining / use, helmets, cart NBT | verified + pushed (3fe5828) |
| NOT_PORTED.md refresh (338 -> 298 sites) | pushed (docs only) |
| D196 farmland / beds / beacon / named / thorns / containers | verified + pushed (c70d3f7) |
| D195 client multiplayer gaps | verified + pushed (a37722c) |
| D198 performance round 3 (+ ChunkLookup soundness fix) | verified + pushed (a396ae5) |
| D192 part 3 soak: 300000 ticks identical, streaming, 0.13 GB | verified + pushed (e06054e) |
| D199 cargo oracles for D195 + login vehicle fix | verified + pushed |
| D197 protection enchantments / thorns / named stacks / nether star / End bed | verified + pushed (80fd33f) |
| D201 boat fall passes damage to the rider | verified + pushed |
| D200 thunderstorms + lightning | verified + pushed (02d62d6) |
| D202 animated textures + enchanting book | verified + pushed (9d73067), screens 94/94 |
| D203 enchanted bows / lightning on all entities / mob thorns (+ fizz follow-up) | merged, verify running |
| D204 TNT craters (vanilla shape; remote ghost-crater + live seeding fixed) | merged, unverified |

## Follow-ups promised to the user
- PROMISED (user asked 2026-10-14): when performance round 4 (Opus, no deadline) is fully done and merged, have a Sonnet write an easy-to-read report of its findings. Cover the lessons from Lithium / C2ME / FerriteCore / ImmediatelyFast / Krypton / Dynamic FPS / BetterBlockEntities, what was adopted and its proof, the numbers, and the background FPS option. Include rounds 2-3 for context. Publish it as an artifact and send the link.
- DONE 16:15 UTC: overnight report https://claude.ai/artifact/Q6qz7LA4QC7wkHC2gNH1be ; test build from 02d62d6 (release mc-client / mc-launcher / mc_serve). Rebuild after D202 and D203 merge and tell the user.
- DONE: performance breakdown published, https://claude.ai/artifact/16eipUp9LWJkx3My6grYfR

## Queue (next slices, from docs/NOT_PORTED.md REACHABLE)
- Live play: the item-scatter pins (pin_after_notify, item branch) make drops scatter the same way every session (D204)
- D203 open: the mob damage tracker (getInitialAttacker), explosions breaking boats / minecarts, arrows vs endermen, arrows vs plates / tripwire / buttons (panic), a mob riding a struck boat / minecart (panic), primed TNT fizz (needs its own Random), an oracle test of the boat / falling block / rocket fizz; NOT_PORTED rows to drop (listed in the D203 report)
- Client: item-frame / map compass and clock; enchanting tables sharing RANDOM in creation order; clean up block entities created at compile time on chunk unload (D202)
- The burn-timer lead at tick 340 (D197)
- Housekeeping: delete oracle/golden/worldsoak.golden (1.31 GB plain) once D197 / D199 (branched before the gz soak) are merged
- worldstormsoak capture non-determinism (identity-hash order diverges at tick 479 / 566 between captures; like D161) - Opus
- Adventure-mode placement (beds.rs:94, hanging.rs:184)
- Container stacks with tags scattering (block_entities.rs:132), skull owner tag (:204), nested double chest (chests.rs:210)
- Items entering the End (items.rs:46), liquid neighborChanged for the other blocks (liquid.rs:172)
- Armour with tags (mining.rs:234)
- Minecart variants other than 0 / 1 on save
- D195 follow-ups: scoreboard / teams in the player list; mc_serve `give` throws; far-away dig.grass events on mc_serve (check against the original)
- Performance round 4: zlib (40 % of fly; same bytes means patching the vendored C or an exact Rust deflate), tick buckets by id, NBT key allocation, SIMD noise, region writes off the tick thread, per-connection encryption
- D172 survivors: spawner `Weight` default, the MinecartChest arm
