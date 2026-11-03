# HZW-5: nightly full gate on the Azure VM (decisions made by the builder)

Branch `worktree-agent-aa1d5513f2c893a2d`. Tools: `tools/scripts/nightly.py` (driver, runs on the VM),
`nightly_install.py` (PC side, copies the driver and sets the crontab), `remote.py nightly` (shows the newest report).

1. "origin/main" is the main the PC last synced to the VM (`refs/pc/branch-main`, set by `remote.py sync main --vm azure`).
   The VM cannot reach GitHub: the repo is private, there is no credential and no `origin` remote in `~/mc-rs`. So the
   night tests whatever the PC synced last. The report prints the commit age and warns after 36 h. The coordinator
   should sync main before 09:00 UTC when it has landed work.
2. The night runs `verify.py HEAD --perf-layer --export --release-only` (the land's `--full` verify, no screenshot pass)
   in its own work dir `~/mcwt/nightly-wt`, so its target dirs never collide with a land's verify on the VM.
3. Target dirs are deleted after every night (the brief's rule), so each night is a cold build of the verify targets.
   Cost: about one build of time per night, on the VM only. The snapshots are kept (small).
4. Skip: under 100 GB free on the VM the night is written as SKIPPED with the reason. No compare, no bisect.
5. Compare: the previous real night (OK or FAILED; SKIPPED nights are passed over). Duration change = at least x1.5 and at
   least 10 s, the 10 biggest listed. Tests are keyed "<label> | <name>", label = profile, or profile+perf-layer for the
   second pass, so the two passes never merge.
6. Bisect: `land.auto_bisect_note` imported from the tested snapshot, with a hook that reruns only the new failures on each
   probe commit (testpar `-k`, doc tests by cargo, verify steps by their functions). Verify steps (np-triage, clippy,
   clippy-perf, export) count as items, so a clippy break is bisected too. Needs a last green night
   (`last-green-full.txt`, written only by an OK night); the first failing night gets "no last green" and no culprit.
7. Cron, not a systemd timer: the VM has cron active, the user has no linger, and the VM clock is UTC (install checks it).
8. Overlapping runs are refused by a flock on `nightly.lock` (exit 3).
