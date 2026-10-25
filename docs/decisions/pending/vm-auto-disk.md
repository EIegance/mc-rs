## D-pending: `--vm auto` for test and clippy, agent target cleanup, disk floor for new targets

**What.** `remote.py test` and `remote.py clippy` default to `--vm auto`: `choose_vm` picks among aws and oracle from a
probe (free disk, golden count, whether this checkout's target dir is already there, bookings). Order: the VM that holds
the checkout's target dir; for a job that reads no golden file, Oracle; otherwise the most free space among the VMs
in `GOLDENS_VMS`. A new agent target dir needs `NEW_TARGET_MIN_GB` (25) free on its VM, else the VM is out (explicit
`--vm` refuses with the same message; `--force-disk` overrides). A job that creates its target dir books
`NEW_TARGET_RESERVE_GB` (30) on its VM for 30 min, so choices made within the probe window see the room taken.
`preland.py` splits its test crates: those whose sources mention a golden run with the goldens (AWS), the rest with
`--no-goldens` (auto, Oracle first); clippy is auto. After the run it runs `remote.py clean-agent` on each VM its jobs
used (`target-<snapshot>` and `target-<snapshot>-*`, skipped when a process uses them); `--keep` leaves them.

**Why.** Agent target dirs are 25-55 GB; AWS (290 GB) took 3-4 agents plus the shared verify targets and hit 100 %,
so verify failed in the linker. Agents forgot to delete their dirs. Oracle (193 GB) has the spare room, but it does not
hold every golden.

**Evidence (2026-10-25, live probe).** aws: 666 golden entries, 13 GB, all suites (some gz). oracle: 544 entries, 41 GB,
542 of aws's 666 suites ignoring the `.gz` suffix. 124 are missing on oracle (worldbonus*, worldcov3*, worldattrmod*, ...),
so the oracle_* tests of mc-server would fail there. Hence `GOLDENS_VMS = ("aws",)`, not a count. Free disk at the time:
aws 28-43 GB of 290, oracle 57-58 GB of 193.

**Alternatives.** A count threshold for "has the goldens" (rejected: oracle passes it with 124 suites missing). Splitting
test binaries by `oracle_*` name instead of by crate (rejected: cargo runs whole test binaries; crates are the unit testpar
takes). Cleaning every agent's dirs on a timer (rejected: a running job would lose its target; preland knows when its jobs
end). Keeping AWS as the only test VM (rejected: that is what filled it).

**Caveats.** The probe file (`U:/mcwt/vm-probe-cache.json`) is shared by the checkouts on the PC, so the 60 s cache and the
bookings are the only coordination between concurrent choices; a race inside one minute is covered by the bookings only
after the first choice writes them. `reads_goldens` is a text match, so a crate that reads goldens only through a helper
of another crate, without the word `golden` in its own sources, would run `--no-goldens`. `land.py` still calls the VMs
with an explicit `--vm aws` and is unchanged. `docs/CLOUD.md` still says "--vm aws is the default" (not updated here).
