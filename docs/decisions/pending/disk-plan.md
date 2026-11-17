# disk-plan: VM disk budget (2026-11-17)

Full plan: docs/ref/VM-DISK.md. Decisions made without the user:

1. Debug info off through job environment on the VMs (`CARGO_PROFILE_*_DEBUG=0` in `remote.start_job`), not in
   Cargo.toml: PC builds, cross builds and player builds keep `debug = 1`. Cost: VM test backtraces lose line numbers
   (`MCR_VM_DEBUG=1` restores them for one job).
2. Whole-dir wipes only (profile stamp, 90 GB recycle cap), done by the job itself before cargo. No fingerprint-age
   pruning: partial deletes corrupted targets before (E0463 / E0460).
3. Leases are PC-side heartbeat files (`U:/mcwt/leases`), not VM-side: the hole was a PC job between two VM steps.
4. A job that does not fit waits up to 2 h, then is refused. `--force-disk` still overrides.
5. The GC may now remove the idle (45 min), unleased target dir of an agent that still has a worktree, but only for
   worktrees that have `vm_disk.py`. Cost when it hits: one cold build for that agent.
6. Floors: gcp 40 GB, ibm 40 GB, oracle 25 GB. oracle stays out of `AUTO_VMS` until a lean dir is measured.

Not verified here (no cargo, no ssh): the real size of a lean target dir (the 30-55 GB per agent is an estimate from
the 2026-11-11 figure), and that every test passes without debug info (grep found only symbol-name uses). The land's
check is the first real run. Open: merged test binaries, the biggest remaining cut.
