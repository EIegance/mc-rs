# Work queue (ranked)

One row per item: status (`todo` / `running <agent>` / `landed <sha>`), size, model, one-line brief. Details for an item
live in the file it names; write a full brief from `.claude/skills/slice/brief.md` when starting it.

## Running
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| R1 | Entity NBT hash per tick (`enbt`) + widen `oracle_fly` to 400 ticks; fix what it exposes (REVIEW 2.2, 2.3) | M | Sonnet | running |
| R2 | Kill D228-D240 mutation survivors (docs/MUTANTS_VM.md newest section) | M | Sonnet | running |
| R3 | `tools/scripts/land.py` (docs/ref/WORKFLOW.md "Landing") | S | Sonnet | running |

## Next
| # | Item | Size | Model | Brief |
|---|---|---|---|---|
| 1 | Single-player through the real server (vanilla's integrated server on its own thread); also removes the sandbox's own load order (decisions pending/tree-population.md) | L | Opus spec, then Sonnet | REVIEW_2026-10-15 item 7 |
| 2 | Renderer seam (backend trait) before Vulkan | L | Opus design, Sonnet | REVIEW item 9 |
| 3 | Mod-loader seams: named ids, height constant, entity extension point | L | Opus | REVIEW item 10 |
| 4 | Reachable panics left: `MC|AdvCdm` command block, zombie / skeleton horse menu (now kick only) | S | Sonnet | REVIEW 3.1 items 5-6 |
| 5 | Item sprites from the atlas for GUI items, particles, vehicles, potions, fireballs | S | Sonnet | decisions pending/scene-pixels.md |
| 6 | Client sounds for ticked projectiles / bobbers; bobber hooking a client boat | S | Sonnet | pending/fishing-client.md |
| 7 | `ents_end` scene flaky under GPU load; `leaves_far` (view distance 0) rim 0.012 % | S | Sonnet | pending/leaf-filtering.md |
| 8 | Client mob ticks: enderman teleport, snow golem trail, horse animations, spider climbing, cart blocks, minecart sounds | M | Sonnet | D237 |
| 9 | `/spreadplayers`; throwables / burning arrows on dragon parts (D238); fishing bobber portal / dragon part | S | Sonnet | NOT_PORTED.md |
| 10 | DECISIONS.md gaps: missing D146, D154, D168, D173-D175, D181, D188, D218; duplicate D58, D193; D240 placeholder | S | Haiku | `grep -n "^## D" docs/DECISIONS.md` |
| 12 | Per-worktree goldens: a capture in a worktree writes to its own golden dir (overlay over the shared junction), so one agent's recapture cannot wipe or change another's goldens mid-run (today: worldfishing* wiped, 4 tests failing on the PC) | S | Sonnet | tools/scripts/worktree.py, oracle.py, mc-golden lookup |
| 11 | Mutation runs for slices landed since D240 | S | Haiku (VM) | tools/scripts/mutgen.py, remote.py mutate |
