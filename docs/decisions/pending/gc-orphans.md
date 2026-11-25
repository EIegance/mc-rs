# gc-orphans: remote.py gc also removes dead per-agent dirs (2026-11-25)

Problem: `remote.py gc --vm ovh` said "no idle agent dir to remove" while ~/mcwt held finished agents' `target-s-agent-<id>`
dirs (~30 GB each) and many `cross-out-s-agent-<id>-x*` dirs. Cause: gc_plan only took agents WITHOUT a PC worktree (their
worktrees stay for good) or, second tier, target dirs of lease-aware worktrees idle 45 min; `cross-out-*` was never listed.

Change (tools/scripts/remote.py, pure selection `gc_orphans` + tier in `gc_plan`, tests in test_vm_disk.py `GcLeases`):
- LIST_DIRS lists `*s-agent-*` real dirs (symlinks never); orphan = `target-s-agent-<id>*` with no `s-agent-<id>*` snapshot dir
  it belongs to, or any `<kind>-s-agent-<id>*` (cross-out-, atm6-scene-); not leased (any lease of the id keeps ALL its dirs),
  no process, not a protected overlay, untouched 120 min. Oldest first.
- `remote.py gc` (force) takes all orphans; the automatic pre-job GC only until the target is free.
- MERGED_REMOVE_SH: names must contain `s-agent-` and never `s-Minecraft_Rewrite`, symlinks kept, `rm -rf --one-file-system`.
- Never touched: s-Minecraft_Rewrite*, target-s-Minecraft_Rewrite*, target-verify/clippy, jobs, reports, goldens, leased ids.
- Decision: no `aware` (lease-capable worktree) requirement for orphans: 120 min idle + no process + no lease is the guard.

`remote.py gc --vm ovh --dry-run` (2026-11-25, 164.4 GB free, target 220): the 30 GB target dirs were already gone by then;
what is left is 34 dirs, 2.5 GB in all (leased, kept: s-agent-ac35b3f8a9a0c15bb + its targets):
s-agent-adf8722008e7e1e10 0.1, s-agent-adf8722008e7e1e10-lint 0.1 (first tier, existing rule); then orphans, oldest first, each
0.0-0.2 GB: cross-out-s-agent- a71f0d2fd7c395e8e-x-ragdollv2, afee6ddaec6e67f95-x-lmbase/-lmnew/-mpbase/-mpnew, a6bba0b0ba22e2590-x,
a1eb665e4e84a16aa-x, acd69f06c44bbe24c-x, ad8be0827f9f1a3ba-x-summon, a92f513956df17ced-x, af5db426556c6398e-x-wdA2/-wdB2,
ae1179e493deae311-x, a7e516304e319f5d2-x-lodfixd-main/-new, aa8575456455edecf-x (0.2), a329c424ca60be9ea-x-lodvh,
a3718d48a346f8d38-x-lodskya/-lodskyb, a7c06648ad04e6ebe-x, af186792aac79abdb-x, abeec841e704c6bb4-x-v27, ac59bd5a8cbcaf3e5-x,
aeaaa1dd135354886-x-lodstretch-base/-after, abe5a697d382de213-x (0.2), a8a13d91781d2d93b-x-lbm-main/-lbm-5a, a6711665eae02698f-x,
ae8aaa0710f351e3a-x-lv25, a68e0c13615401c54-x-v25b; atm6-scene-s-agent-a92f513956df17ced.
Not run for real (brief).
