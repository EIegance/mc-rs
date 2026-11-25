# VM disk: the budget, the leases, the lean targets

Why: on 2026-11-16/17, with 8-13 builders, the build VMs hit 0 bytes free about six times in 24 h (ENOSPC, linker bus
errors, dead flake gates), and one target was deleted by hand in the middle of a preland. Code: `tools/scripts/vm_disk.py`
(pure parts), `remote.py` (admission, GC, job bodies), `preland.py` (its lease). Tests: `test_vm_disk.py`, `test_remote.py`.

## What was wrong

| # | Hole | Effect |
|---|---|---|
| 1 | A target dir holds 747 test binaries (one per `crates/*/tests/*.rs`), each linking the workspace statically with `debug = 1`, plus the rlibs with the same debug info | 100-180 GB per agent |
| 2 | A job that reuses its target dir needed 10 GB free, whatever the other dirs were about to do; only a NEW dir was booked (70 GB, 10 min) | 8-13 dirs grew from 70 to 180 GB with nothing booked |
| 3 | A job that did not fit was refused (or forced through with `--force-disk`); nothing waited | agents retried, or started anyway |
| 4 | The GC skipped every agent that still has a PC worktree, and worktrees are never deleted by agents | the GC found nothing; the coordinator deleted by hand |
| 5 | "In use" meant "a VM process names the dir". A preland between two steps, or a job waiting on the PC, holds no VM process | a target deleted mid-preland |
| 6 | One target dir collects the artifacts of every profile setting and `-p` selection it ever saw; nothing shrinks it, and partial deletes corrupt it (E0463 / E0460) | dirs only grow |

## What changed

1. **Lean targets** (hole 1). `remote.start_job` exports, for `test` / `verify` / `mutate` jobs (clippy is a `test` job):
   `CARGO_PROFILE_{RELEASE,CHECKED,DEV,TEST}_DEBUG=0`, `CARGO_INCREMENTAL=0`, and `CARGO_PROFILE_DIST_DEBUG=1` as a pin.
   Cargo.toml is not touched: the PC builds, `cross_build.py` (kind `cross`) and the player builds keep `debug = 1` and
   their crash-report line tables. With no debug info in the graph cargo also strips the std's. What a test loses: line
   numbers and inlined frames in backtraces. Panic messages keep `file:line` (compiled in), and the frame names
   `chaos_play` / `packet_fuzz` print come from the symbol table, which stays. `MCR_VM_DEBUG=1` on the PC turns it off for
   one job (its target dir is then rebuilt, see 2).
2. **Stamp and recycle, whole dirs only** (hole 6). Each job runs `mcr_target_prep` on its own target dirs before cargo:
   the dir carries `.mcr-profile` (a hash of the profile exports). Another stamp, no stamp, or a dir over
   `RECYCLE_GB` = 90 (`MCR_TARGET_RECYCLE_GB`, 0 = off): the job wipes the WHOLE dir and rebuilds from sccache, unless a
   running process uses it. Under a per-dir flock. So the switch to lean targets needs no hand wipe of agent dirs, and no
   agent dir can pass the cap for longer than one job.
3. **Leases** (holes 4, 5). A PC process that owns dirs on a VM keeps a file in `U:/mcwt/leases/`
   (`<snapshot>~<what>~<pid>.json`), touched every 30 s by a daemon thread; stale after 180 s when the process died.
   `remote.py test` holds one from its VM choice to its end (with the VM), `remote.py clippy` and `preland.py` one
   without a VM (preland: its whole run, the gaps between steps included).
   - The GC never removes a leased checkout's dirs. `remote.py clean-agent` removes nothing while a job of the same
     checkout holds a lease.
   - GC order when a VM is under 150 GB free: (a) idle dirs of agents with no PC worktree, as before; (b) new: the target
     dirs (not the snapshot) of agents that still have a worktree, when no lease holds them, 45 min idle, and the worktree
     has `vm_disk.py` (a checkout from before this change cannot take leases and keeps the old protection).
   - (a2) orphans (gc_orphans): between (a) and (b), the dead `target-s-agent-<id>*` dirs (no `s-agent-<id>*` workspace left) and every
     `cross-out-s-agent-<id>*` / other `<kind>-s-agent-<id>*` dir of an agent id with NO lease, whatever its PC worktree, 120 min idle,
     no process, no unpromoted overlay. `remote.py gc` (manual) takes all of them, the automatic GC only until the target is free.
     `s-Minecraft_Rewrite*`, `target-s-Minecraft_Rewrite*`, jobs, reports, goldens and symlinks are never touched (`rm -rf --one-file-system`).
   - `remote.py gc --vm X [--dry-run] [--target-gb N]` runs this GC by hand and lists the leases. **Use it instead of
     `rm -rf` over ssh.**
4. **Admission** (holes 2, 3). Before a job is let onto a VM, off its free disk go: the VM's floor (`VMS[vm]["floor_gb"]`:
   gcp 40, ibm 40, oracle 25), the growth of every other checkout with a running test job there (lease with that VM:
   full size - what the dir holds; full size = 1.3 x the biggest agent dir on that VM, as before), and the bookings of
   new dirs. A job that reuses its dir needs its 10 GB or the dir's growth up to 30 GB. A job that does not fit **waits**
   (`MCR_DISK_WAIT_S`, default 2 h, asks again every 150 s; each try probes and runs the GC), then is refused as before.
   A waiting job holds nothing back. A negative "GB free" in the choice notes means the VM is over-committed by that much.

## GB per agent

| | test dir | clippy-perf dir | per agent | source |
|---|---|---|---|---|
| before | 100-180 | 7-40 | 100-180+ | the coordinator's du, 2026-11-16 |
| after, expected | 25-45 | 5-10 | 30-55 | ESTIMATE: the 2026-11-11 measurement gave debug 0 = 9.8 GB when a dir was 31-70 GB (3-7x); not measured again |
| after, ceiling | 90 (recycle cap) | - | ~100 | enforced by the job |

Room for agent dirs = disk - goldens (52) - sccache (40) - floor: gcp ~620 GB, oracle ~75 GB (ibm ~415 GB until its retirement on 2026-11-19). At 140 GB a
dir that is 4 + 3 + 0 agents; at 40 GB about 15 + 10 + 1-2. Whatever the real size turns out to be, admission makes the
jobs wait instead of filling the disk.

## The coordinator, once

1. Land `disk-plan` (scripts and docs only). The land's own check is the first full test run with debug 0: a test that
   needs debug info fails there (none found by grep). Fallback for one job: `MCR_VM_DEBUG=1`.
2. Nothing to wipe by hand: agent dirs and the verify dirs (`target-verify*`, `target-clippy*`: by the stamp only, no
   size cap) wipe themselves at their next job. sccache needs nothing (it refills). The first build of each dir after
   the land is cold (15-30 min); the first `land.py --full` too.
3. Running agents on an older base keep working as before (no leases, debug 1, no second-tier GC). They shrink when
   they finish. New agents branch from the landed main.
4. After the first two lean prelands: read the dir sizes (`remote.py status`), then set `vm_disk.RECYCLE_GB` to about
   2 x the measured dir, `remote.NEW_TARGET_GB["test"]` to 1.3 x, put the number in the table above, and update the
   memory note `vm-disk-limits`. If a dir is under ~40 GB, oracle can go back into `AUTO_VMS` for one agent.
5. From now on: `remote.py gc --vm X --dry-run`, then without `--dry-run`. No hand deletes.

## Not done (next, by gain)

- Merged test binaries (747 -> a few per crate): the remaining bulk, and a build-time win. Needs cargo runs; its own slice.
- `-p` selections and feature sets unify dependencies differently, so one dir can hold several copies of a crate. The
  recycle cap bounds it; a fixed selection per target dir would remove it.
- `land.py` takes no lease: its dirs are not agent dirs, the GC never touches them. `remote.py clean --days N` (by age,
  days) does not read the leases either: keep N >= 1.
- Mutation dirs (`target<N>`) build lean but carry no stamp; they are short-lived.
- The agent prompt (`.claude/agents/builder.md`) still says "books ~70 GB"; no change is needed for the tools to work.
