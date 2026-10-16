## D-pending: Per-worktree golden overlays (oracle/golden-overlay), promoted by land.py

Problem: every worktree and VM snapshot linked `oracle/golden` to one shared dir, so a recapture with a changed probe changed
the goldens under every other agent (the `pnbt` lines in 10 goldens broke main's `oracle_enchant` / `oracle_armortag`).

Decision:
- A capture from a worktree writes `<worktree>/oracle/golden-overlay/` (gitignored, own MANIFEST.sha256); readers look there
  first, then in the shared dir (`tools/scripts/golden_paths.py`, `crates/mc-golden`). The overlay is "in use" when
  `oracle/golden` is a link / junction (a linked worktree) or `MCR_GOLDEN_OVERLAY=1`; `remote.py` exports `MCR_GOLDEN_OVERLAY=0`
  for jobs started from the main checkout, so those still write the shared dir.
- `land.py` promotes the overlay of each landed branch's worktree into the main checkout's `oracle/golden` right after the
  merge (a promotion that fails stops the land) and, in a `promote-vm` step, `~/mcwt/s-<worktree>/oracle/golden-overlay` ->
  `~/mc-rs/oracle/golden` on each VM (unreachable VM / busy snapshot: reported, overlay kept; retry with `remote.py promote`).
  A name in the overlay replaces the same name in the shared dir and removes its `.gz` / plain twin; MANIFEST entries merge.
- Nothing deletes a snapshot / worktree whose overlay still holds files (`remote.py clean`, land's vm-disk cleanup, the guard's
  deletable list, `clean_worktrees.py`).
- Disk: a worktree capture's guard estimate adds the overlay copy of each captured suite's shared golden (a `.golden.gz` counts
  GZ_RATIO = 8 times its size: a guess, plain recapture of a compressed golden); `remote.py status` lists overlays and sizes.

Not done: `.claude/settings.json` still denies `Read(./oracle/golden/**)` only (add `./oracle/golden-overlay/**` by hand);
`crates/client/src/atlas.rs` tests read the shared `oracle/golden/screens/...` directly (no overlay lookup); the VM scripts
(promote, status, clean guard) are exercised under a local bash on temp dirs, not on a real VM.
