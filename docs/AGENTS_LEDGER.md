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
| D183 PvP | Sonnet | worktree-agent-af069b7817379d8af (from a0aba71c WIP c507bef) | running (relaunched) |
| D184 dye / leads / explosions hurting mobs | Sonnet | worktree-agent-abc7a07cda5e5b327 (from a8bcd600 WIP 753e3f6) | running (relaunched) |
| D187 block use / mining / enchanted tools / drops | Sonnet | worktree-agent-a5a91bb9f41f58404 (from a6835e98 WIP 6055401) | running (relaunched) |
| D178 particles (finishing the WIP from acb114bc) | Sonnet | worktree-agent-abb2ba1706cfbd004 (from a2092d77 WIP 77e67ec) | running (relaunched) |
| D179 part 3: multiplayer vs the original server, containers, attack, riding | Sonnet | worktree-agent-aa16b235288276309 (from a2964cac WIP edab93e) | running (relaunched) |
| Soak test: long natural-world divergence hunt | Fable | worktree-agent-ab6995e7d8bcd1523 (WIP 2327ab0) | to relaunch at the 06:00 UTC window start |
| Performance study (docs/PERF.md; server: chunks, generation, lighting, threading; Pumpkin / FerrumC prior art; parity first) | Opus | worktree-agent-a5dd2bf99194713c3 | running |

## Parked
| slice | branch | note |
|---|---|---|
| D178 particles WIP | worktree-agent-acb114bcb44a303db (613dfb4) | being finished by the D178 Sonnet above; remove it once that merges |
| (old) | worktree-agent-ae47bed5d6ae1385e (962685f) | check what it is before removing it |

## Merged, waiting for a batch verify
| slice | merge commit |
|---|---|
| D188 mc_serve save with a player online | verified + pushed |
| D189 heavy-run slots + sccache | verified + pushed (904 passed) |

## Follow-ups promised to the user
- When the performance study (Opus) is fully done and merged, have a Sonnet write the user an easy-to-digest breakdown: what it learned, what it implemented, the numbers, Pumpkin / FerrumC takeaways, and anything else interesting. Publish it as an artifact page and send the link.

## Queue (next slices, from docs/NOT_PORTED.md REACHABLE)
- Farmland trampling (hazards.rs:312, mobs.rs:1064)
- Beds outside the overworld / while riding (beds.rs:196, 225, 226)
- Beacon jump boost (beacon.rs:100)
- Adventure-mode placement (beds.rs:94, hanging.rs:184)
- Container stacks with tags scattering (block_entities.rs:132), skull owner tag (:204), nested double chest (chests.rs:210)
- Items entering the End (items.rs:46), liquid neighborChanged for the other blocks (liquid.rs:172)
- Armour with tags (mining.rs:234)
- Minecart variants other than 0 / 1 on save
- D172 survivors: spawner `Weight` default, the MinecartChest arm
