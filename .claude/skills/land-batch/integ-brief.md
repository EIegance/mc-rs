# INTEG brief (Haiku; fill in the branches in landing order)

Worktree: `python -I tools/scripts/worktree.py link`, then `git reset --hard origin/main`. Merge in this order, one `git merge
--no-edit` each: <branch A>, <branch B>, ...
On conflicts keep BOTH sides: union the lists that every option branch edits: registry rows (`crates/mc-settings/src/registry.rs`),
`gfx_options` file order, `ext_options` KEYS, launcher `NOT_IN_LAUNCHER_JSON`, sample files, the server manager row count, the
one-sentence hint test. Never drop a branch's rows to make a test pass.
Then: `python -I tools/scripts/remote.py test --summary -- --profile release -k registry -k ext_store -k settings_model` (minutes), fix
list mismatches, commit, then ONE `python -I tools/scripts/preland.py --quick --vm auto`. Report: branch, sha, the PRELAND OK line, the
cross-branch issues you fixed (one line each). No game-logic changes.
