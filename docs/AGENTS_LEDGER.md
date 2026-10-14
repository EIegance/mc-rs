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

## In flight
| slice | agent | branch | state |
|---|---|---|---|
| D184 dye / leads / explosions hurting mobs | Sonnet | worktree-agent-aaaa521937ab44b71 (from abc7a07c WIP 4ca080d) | running |
| D193 placement gaps (creative, adventure, named containers, armour with tags) + tracker panic (dead player not respawned) | Sonnet | (new worktree) | running |
| Performance round 2: core hasher / chunk window, deterministic multithreaded + async generation and loading (feature flag), client optimizations with pixel parity | Opus | worktree-agent-ae624f1a211523380 | running |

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
| D192 part 2 soak 24000 ticks | merged, unverified |

## Follow-ups promised to the user
- **About 16:10 UTC on 2026-10-14 (8.5 h after 07:40 UTC; 09:10 Pacific):** have the overnight report ready as an artifact page: everything merged, verified, found and open since the user went to bed, with links. After that, prepare a fresh client build for the user to test (release mc-client / mc-launcher / mc_serve, a short "what to try" list, and known issues).
- DONE: performance breakdown published, https://claude.ai/artifact/16eipUp9LWJkx3My6grYfR

## Queue (next slices, from docs/NOT_PORTED.md REACHABLE)
- Oracle check for helmets blocking daylight burning, and fire protection (D192p2, ported unverified); a chest minecart NBT round-trip test
- Soak: stream the probe output and read the golden lazily, then go past 24000 ticks
- Client: the body ticks in empty chunks like vanilla (D179p3); player list; horse and trade windows over the network; mc_serve packet 27 dismount
- Farmland trampling (hazards.rs:312, mobs.rs:1064)
- Beds outside the overworld / while riding (beds.rs:196, 225, 226)
- Beacon jump boost (beacon.rs:100)
- Adventure-mode placement (beds.rs:94, hanging.rs:184)
- Container stacks with tags scattering (block_entities.rs:132), skull owner tag (:204), nested double chest (chests.rs:210)
- Items entering the End (items.rs:46), liquid neighborChanged for the other blocks (liquid.rs:172)
- Armour with tags (mining.rs:234)
- Minecart variants other than 0 / 1 on save
- D190 next core perf: fast deterministic chunk-map hasher (2.3x generation; needs the screens check)
- Named weapon / thorns on a player (D183)
- D172 survivors: spawner `Weight` default, the MinecartChest arm
