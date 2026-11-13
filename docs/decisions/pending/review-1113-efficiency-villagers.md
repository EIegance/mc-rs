# Review 2026-11-13: workflow / VM efficiency and the villager overhaul (Fable, read-only)

Sources: `tools/scripts/{remote,preland,testpar}.py`, builder.md / porter.md, `U:/mcwt/reports/coord-night-notes-1111.md` (11-12 and 11-13),
the two villager reviews, `vox-alpha2-integration.md`, ALPHA2.md and the log of `worktree-agent-a6b2033b963c6a423`. Nothing was run on a VM:
the gains below are estimates from the code and the ledger, not measurements.

## Part A - why agents wait hours (causes read from the code)

- **Every test job takes one of 2 heavy slots per VM, `-k` runs included** (`testpar.py:493`, `heavy_slot(cls=cls)`). The class only orders
  the queue; it never frees a slot. A `-k` job waits until a full run (1-2 h) ends: the 30-60 min waits. Only the land has its own lane.
- **Each slot runs `-j cpu_count-2` = 14 test workers** (`testpar.py:467`) plus 8 cargo jobs; 2 slots + the land lane + one clippy = 40-50
  runnable on 16 vCPU. That is the load 50-66. It buys no throughput and causes the load timeouts (ledger 02:00: "5 preland failures =
  VM-load timeouts in unrelated benches") that start rerun loops.
- **A preland deletes its target dirs when it ends, pass or fail** (`preland.py:779`). The second preland after one lint or test fix
  rebuilds ~70 GB from sccache at best. This is most of the "ran preland twice = 5 h".
- **One preland = 3-5 VM jobs started together** (clippy, tests, tests-plain, flake). A clippy failure, the most common first failure,
  still pays for the whole test run.
- **Queued jobs outlive their agent.** The 4 h watchdog (`remote.py:352`) stops only the follower; `clean-agent` kills nothing. Ledger
  11-12 13:15 and after the restart: stale queued jobs of finished agents built targets, GCP fell to 9.8 GB, then 4.8 MB.
- **Demand is 3x the capacity.** 4 heavy slots (gcp + ibm) serve 10-14 agents; the stated cap of 8 is not enforced anywhere.
- Oracle (20 cores) is idle: 67 GB goldens + ~100 GB left by one perf agent's target on a 193 GB disk.

### Ranked actions

| # | action | expected gain | cost | file |
|---|---|---|---|---|
| A1 | A short lane for class 1 (`-k`) jobs: 2 own locks (`k-0`, `k-1`) like `land-0`, capped at `-j 4`; they never wait for a heavy slot | targeted runs start in < 1 min instead of 30-60 min; this is what unblocks "fix one test, rerun it" | S (about 30 lines + doctest) | `testpar.py` `heavy_slot`, `main` |
| A2 | Keep the target dirs when a preland FAILS (delete only on PRELAND OK or at `clean-agent`) | second preland incremental: about 2.5 h -> 30-40 min | S (one condition); disk: a failed agent holds 70 GB until it reports | `preland.py:779` |
| A3 | Workers per slot = cores / slots: pass `-j 8` (a `"test_j"` field in the VMS row) | load 50-66 -> about 25; fewer timeout failures and reruns; same throughput | S | `remote.py` `cmd_test`, VMS |
| A4 | Stage the preland: clippy (touched crates) and the flake gate of the changed tests first; start the full test jobs only when both pass (`--no-stage` for the land) | a lint or own-test failure costs 5-15 min, not a full run; about a third fewer full runs in the queue | M | `preland.py` main (lines 683-700) |
| A5 | Kill on exit: `clean-agent` kills this checkout's queued and running jobs (pid files in the job dir) and removes its tickets; the watchdog does the same when it fires | no ghost builds, no surprise ENOSPC, slots freed at once | S-M | `remote.py` `cmd_clean_agent`, `follow` |
| A6 | Oracle back as a narrow lane: clean the stale ~100 GB, then `AUTO_VMS` per kind: clippy and `--no-goldens` `-k` jobs may pick oracle (clippy target 7 GB) | 20 idle cores take every clippy pass off gcp / ibm (clippy holds 8 jobs under one flock per VM) | S | `remote.py:112`, `resolve_vm` |
| A7 | Make the E1-E6 rule the default for parallel packages and parity porters: own-file clippy + `-k` tests, no preland; ONE preland on the integration branch. Porter.md still asks for the full two-profile preland per porter | removes 60-80 % of full runs; the night's own evidence: E1-E6 took 1-1.5 h each with no preland, the porters with prelands 6-10 h | S (docs) | `porter.md:28`, `builder.md:57`, WORKFLOW.md |
| A8 | Enforce the cap where jobs start: `resolve_vm` refuses a class 3 job when `queue_pressure` > 2 on every VM and prints the wait; briefs say "at 2 failed reruns, stop and report" | ends silent 6-10 h loops; the coordinator sees the problem after 1 h | S | `remote.py` `resolve_vm`, builder.md, porter.md |
| A9 | Check sccache: `remote.py sccache` hit rate; the cap is 40 GB for 10+ checkouts x 2 profiles x feature sets. GCP has 755 GB: try 150 GB | unknown until measured; a cold workspace build is the largest fixed cost of every job | S | `testpar.py:96`, `remote.py:1618` |

Order: A1, A2, A3 are one small tools branch (one builder, python tests only) and fix most of the waiting. A4 and A5 next.
When usage must be burned, read-only Opus reads are the right filler (no VM): the night did this and it worked.

## Part B - villager overhaul alpha 2

**Status: on track for the code-first model.** E0 (contracts, stubs, file map) then E1-E6 in parallel, then one integration: 47 commits,
84 files, +8970 lines, seven merges **without conflicts**, about 6 h wall from the E0 result to the integrated branch. The integration
note lists the wiring and the stubs honestly. The review found 1 HIGH, 5 MED, 10 LOW; the fix builder already has
`95422256d` (H1, M1-M5, L1-L10) on `worktree-agent-acb1816b06c9dc44a`.

**Did E0-E6 work? Yes, with two lessons.**
- The file map held: no merge pain. The cost moved to the seams, as in alpha 1 (three village identities there; here three packages
  each needing an edit in `eval.rs`, and hooks nobody called until the integration). The integration pass and the review caught them.
- The HIGH was not a seam: a guard's melee hit panics in **alpha 1 too** (build 0.7.10 the user has). The alpha-1 review said "no panic
  path found"; unit tests never let a guard reach a zombie. Reviews that read diffs miss panics in old code reached by new callers.

**Risks before the user tests**
1. The fix commit is 16 fixes in one commit, 364 lines, 206 of them in `hostile.rs` (conquest count, saved hostile flag), with no review
   and no new test file in the stat. It also changes the Guards message (`vox_channel.rs`): fine inside COMPAT 31, but check the decode.
2. No soak test exists (no `soak` / `smoke` in the vox tests). The cheapest net for a code-first alpha: one headless test, a kit village
   plus one hostile village, every VOX switch on, zombies summoned at the guards, a player dummy beside a bandit, 3 in-game days, one
   save and reload in the middle; assert "no panic". It would have caught H1 in alpha 1 and M3.
3. Build 0.7.10 crashes the server on the first guard hit. Tell the user before more alpha-1 testing; do not ship a 0.7.10 fix, go
   straight to the alpha-2 build.
4. Alpha 2 lands inside batch 4 with 10 other branches. If batch 4 stalls, the alpha stalls. Land the villager branch on its own if
   batch 4 is not PRELAND OK within one run.
5. Balance was not played by anyone: fisherman `1 + level`, slaughter rate, 50 % spawn refusal in patrol bands, bandit strength.
   That is the user's part of the model; the checklist should say which numbers are config keys.

**Stubbed (in the ALPHA2.md checklist):** Centurion target hand-out, 12-block leash, path caps, dark-spot morale rule, 2 guards at the
vault, bell sound (`note.pling`), E6 without a screenshot or `assets.tsv` row. Open spec choices from E3: sheep slaughter drop, instant
slaughter, baked potato count.

**Alpha 3**
- Keep the same shape: E0 contracts + file map, parallel packages with no preland, one integration, one read-only review, one fix pass.
- Add to E0: a named owner for each shared dispatcher (`eval.rs`, `mobs.rs` hooks) so packages register through a table and do not edit
  it; and the soak test above as the integration's exit check.
- Brief the review to follow new callers into old code (every `assert!` / `expect` reachable from a villager with a target or a weapon).
- First fill the alpha-2 stubs the user notices (leash, target hand-out), then the planned alpha-3 items (repairs, chronicle, weddings,
  raids, user schematics), after the user's alpha-2 checklist answers.
