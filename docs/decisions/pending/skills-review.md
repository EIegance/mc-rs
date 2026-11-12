# Skills and agent definitions review (2026-11-11, reviewer, read-only)

Scope: `.claude/skills/*` (capture, handoff, mutate, pace, slice + 2 brief templates, verify) and `.claude/agents/*` (builder, porter,
architect, triage; reviewer), checked against `docs/ref/WORKFLOW.md`, `COMMANDS.md`, `PARITY.md`, `remote.py` / `preland.py` / `land.py`
/ `pace.py` / `mutate.py` and the memory notes. Nothing was run. Token figures are bytes / 4. Ranked by time / tokens saved.

## 1. Worktree base: templates still say `git merge --ff-only main` (cost on 2026-11-11: every land of a night)
- `slice/feature-brief.md:4`, `slice/brief.md:5`, `builder.md:39`, `porter.md:57-58` ("local `main` has the newest work").
- Memory `no-spawn-during-land`: 8 builders took the in-flight Deep land's commits from local main, and every later land failed.
  The coordinator now types "FIRST `git reset --hard origin/main`" into each brief by hand.
- Edit all four: "`worktree.py link`, then `git reset --hard origin/main` (a fresh worktree has nothing to lose) [then `git merge
  <branch>` when the brief names an unlanded base]". Delete the "local main has the newest work" sentence.
- `slice/SKILL.md:12` add: "Before spawning: `git status -sb` on main shows no `ahead` and `U:/mcwt/reports/land.lock` is free."

## 2. The preland stamp is rarely read, but builders pay a second preland for it (~1 VM-hour per fixed branch)
- `builder.md:55-58`: "A fix after the preland: rerun only the failing part, then ONE final `preland.py --quick` for the stamp."
- `land.py:731-739` (`check_tree`): the stamp counts only for ONE branch whose tree equals the merged tree. Several branches give `None`,
  and so does a branch whose base is behind main. With batch / INTEG lands (17 integ commits since 11-08) it is almost never read.
- Edit `builder.md:57`: "After a fix rerun only the failing part and report its line. Run the whole preland again only when the brief
  says `lands alone`." Add that flag to `feature-brief.md`.
- `feature-brief.md:26-27` lists the decision note after the preland; `preland.py:441-448` hashes HEAD's tree, so any later commit (even
  a doc) voids the stamp. Edit the Done line: "commit code AND the decision note, then the one preland; no commit after it."
- Tooling option (S): key the stamp on the tree without `docs/**` and `*.md`, so doc commits on either side keep it valid.

## 3. Missing skill `land-batch` (the rules are prose in WORKFLOW.md:65-112 plus three memory notes)
Outline (`.claude/skills/land-batch/SKILL.md` <= 20 lines, + `integ-brief.md`):
1. Preconditions: main not ahead of origin, no land lock, no agent being spawned, `remote.py status` disk ok.
2. `land.py A B C ...` in ONE background call (trial merge, one check, halves on failure). Docs branches ride along.
3. `NOT LANDED n: ... conflicts` -> one Haiku INTEG brief: reset to origin/main, merge in the given order, union the key lists (registry
   rows, `gfx_options` file order, `ext_options` KEYS, launcher `NOT_IN_LAUNCHER_JSON`, sample files, server manager row count, the
   one-sentence hint test). Run the list tests first (`remote.py test --summary -- --profile release -k registry -k ext_store -k
   settings_model`, minutes), then the one `preland.py --quick`.
4. `LAND FAILED`: `git reset --hard origin/main` at once, then ONE fixer brief with the failing lines (never retry blind).
5. After `LANDED`: `queue_archive.py`, QUEUE rows, doc commits (only now), `remote.py clean-merged`.
Evidence for step 3: `PROGRESS.md:12` (integ-1111b "failed once on 6 cross-branch issues"); fixes d5edb7414 (row count), ac054108c (hint).

## 4. Missing skill `alpha` (code-first alpha, memory `code-first-alpha`; first use: villagers)
- Nothing in `.claude/` or WORKFLOW.md mentions it (grep `alpha|code.first`: 0 hits). `builder.md:30-31` still demands edge-case tests.
- Outline: (1) questionnaire rounds (section 9), answers appended to `docs/extensions/<f>/ANSWERS.md`; (2) ONE Opus plan: user decisions,
  numbers, work packages with disjoint files, the shared contract; (3) builders from `slice/alpha-brief.md`, all spawned in one message;
  (4) one INTEG branch and ONE preland on it (packages do not preland); (5) a Haiku writes `TEST-PLAN.md` from the package reports
  (in-game steps + expected result, grouped by setting); (6) after the playtest: fix rows, then a test per fixed bug.
- `alpha-brief.md` Done: "compiles (`remote.py clippy --summary --one-pass -p <crate>`), <= 3 smoke tests via `-k`, off = vanilla early
  return, commit, report. No preland, no edge-case matrix, no screenshot, no bench." One line in `builder.md`: "A brief marked ALPHA
  overrides the Tests bullet and the preland rule."
- `WORKFLOW.md:41` caps plans at 150 lines; `villagers/PLAN.md` is 478 and `TEST-PLAN.md` 448. Write the alpha exception (plan = decisions
  + packages in <= 150 lines, numbers in a file builders read by section) or drop the cap for alpha plans.

## 5. Missing skill `audit` (20 audit commits since 11-04; first in memory `priority-order`)
Outline (`.claude/skills/audit/SKILL.md` + `audit-brief.md`); read-only and zero VM load, so it runs beside VM-bound builders:
- Brief: ONE bug class, the scope dirs, the symptom or threat model, a do-not-touch list (memory `deep-look-keep`: DEEP-AUDIT removed the
  void dust, reverted in 391d7bf5f), agent `architect` or `reviewer`. Method: grep every site into a table, verify each by file:line.
- Report `docs/decisions/pending/<class>-audit.md`, <= 120 lines (today 27 to 190): findings ranked with Where / Impact / Repro / Fix /
  size, then "Fix packages": groups with disjoint files, each ready to paste as a builder brief with its table test.
- Follow-up: one fixer builder per package; the coordinator reads only the package list, never the whole audit again.

## 6. porter.md, brief.md, PARITY.md: stale VMs and PC-local cargo (a porter following them hangs or loads the PC)
- `slice/brief.md:37,46,47,52`: `--vm aws` / "the AWS VM" (shut down 2026-10-28; the dead host is still `remote.py:88`), and Done 2 asks
  for whole-workspace clippy. Edit: "`--vm auto`, never name a VM"; Done 2 = the `PRELAND OK` line (it already contains clippy).
- `brief.md:38`, `porter.md:40`: "the PC is for editing, `cargo check`, one final clippy" contradicts builder.md:40 (GPU only). Delete.
- `porter.md:27`: local `testpar.py` -> `remote.py test --summary -- --profile release -k <oracle_x>`.
- `porter.md:29,36,37`: "runs on the Oracle VM", "Oracle is the only VM", "ORACLE VM (the `remote.py` default)". The default is gcp
  (`remote.py:94`), and lines 84 and 86 of the same file say "never name one". Keep `--vm oracle` only for mutate and perf.
- `porter.md:86` 75 GB vs builder.md:108 70 GB; `porter.md:87` hand `rm` of target dirs -> `remote.py clean-agent`; `porter.md:59`
  hard-codes "Claude Opus 5.5" as the trailer of a Sonnet agent. `PARITY.md:19`: "captured on the AWS VM" -> "on a VM".

## 7. Skills verify, mutate, capture: the primary command is the PC-local one
- `verify/SKILL.md:9-16`: `verify.py` in `U:/mcwt/verify` builds the whole workspace in two profiles on the user's PC, and the description
  triggers on "after committing a slice". Risk (not observed): the Bash tool's built-in note says to run `/verify` before a commit, and
  this skill answers to that name. Edit: rename to `full-verify`; body = `remote.py verify REV` / `land.py --full` / `remote.py nightly`;
  first line "Coordinator only; agents never run this".
- `mutate/SKILL.md:12-18`: local `mutate.py ... -n 4`, which `mutate.py:177-179` refuses on Windows -> `remote.py mutate ... --vm oracle -n 1`.
- `capture/SKILL.md:9`: local `oracle.py -j 8` (8 JVMs x 2 GB on the PC) -> `remote.py capture <suite...> -j 8`.
- Cheaper: delete mutate and capture as skills (parity lane only), one line each in `PARITY.md`: two descriptions fewer in every session.

## 8. pace skill and pace.py
- Reset weekday (verify on the usage page): `pace.py:26-28` computes Tuesday 03:00 UTC. The dated new-week events in memory
  `usage-normal-247` (2026-10-21 03:05, 10-28 ~03:00, 11-04 03:00, "11-18 03:00") are all Wednesdays UTC (Tuesday evening for the user).
  If the dates are right, the line is 14.3 points too high all week and drops to about 0 for the last 24 h. Fix: `(2 - d.weekday()) % 7`,
  and "Wed 03:00 UTC" in the docstring, `pace/SKILL.md:3,7`, WORKFLOW.md:121 and MEMORY.md.
- `pace/SKILL.md:12` and `pace.py:9` say "up to three Sonnets"; `SKILL.md:15`, WORKFLOW.md:122 and memory `pace-two-agents` say 2.
- No override path: this week memory `usage-burn-2026-11-11` (100 % early, max agents) contradicts every `HOLD` the script prints. Add
  `--target P --by ISO` to `pace.py` and one skill line: "a dated override in memory wins; pass it as `--target/--by`". That note also
  says "Thursday night (Nov 13)"; Nov 13 2026 is a Friday.

## 9. Missing skill `ask` (questionnaire; memory `ask-via-questionnaire`), about 8 lines
Rounds of up to 4 `AskUserQuestion` questions, recommendation first and marked "(Recommended)"; only choices that change what the user
sees; append each answer to the design doc at once; one summary line in chat; user away (memory `unattended-nights`): ask nothing, take
the recommendation, list it for the morning report. Used by `alpha` step 1 and by plan rule (a).

## 10. Primers loaded twice; builder.md repeats itself
- `feature-brief.md:3`, `brief.md:3`, WORKFLOW.md:47: "Read `.claude/agents/builder.md` first". An agent started as `subagent_type:
  builder` already has that file as its system prompt: +11.5 KB (~2.9k tokens, carried on every later turn); porter 10.4 KB. Edit:
  "[only when not started as the `builder` agent type]".
- `builder.md:94-116` restates earlier lines (95-97 = 73; 98 = 86; 99 = 55-58; 100-104 = 80-81; 107-110 = 41-42 and 66-68; 113-115 =
  66-67). Fold the section into Commands / Rules: about 20 lines (~2 KB) less for every builder.

## 11. architect.md is still the phase-1 primer (left open in `workflow-review-2-applied.md:19`)
- `architect.md:7-9` sends every job to `porter.md` (10 KB, partly stale); WORKFLOW.md:24 uses the agent for feature plans, reviews, perf.
  Edit: porter.md only for jobs 1-3; add job 4 "Plan a feature" (plan rule WORKFLOW.md:35-43: decisions for the user, slices with files,
  no IMPL doc) and job 5 "Audit a bug class" (section 5). `architect.md:21`: local `testpar.py` -> `remote.py test --summary ...`.

## 12. Smaller
- `handoff/SKILL.md:3`: "Use at ~250k tokens of coordinator context" contradicts WORKFLOW.md:131 ("only when the user asks") and memory
  `token-efficiency` (no auto hand-off). Cut it from the description.
- `.claude/agents/reviewer.md` is untracked (main checkout only; `git log --all` has no commit of it) and 2 lines long, so each brief
  repeats the rules. Commit it with: reset to origin/main, read earlier `*-review*-applied.md` first, report <= 100 lines in
  `docs/decisions/pending/<slug>.md`, `docs:` commit, final message <= 12 lines.
- `triage.md:20`: "for cargo in bash run `. tools/env.sh`" invites PC cargo: delete. Add the Haiku jobs WORKFLOW.md:123 names (INTEG
  merge per `integ-brief.md`, queue archiving, TEST-PLAN drafting).
- Parallel steps: a builder can start its `-k` test job and `clippy --one-pass -p` as two background jobs in one message (if they use
  separate target dirs; not checked) and write its report file while the one preland runs. `slice/SKILL.md`: "brief independent items
  in ONE message". Audits, reviews, plans and PC GPU checks need no VM slot: start them when both VMs' slots are taken.

Not checked: how the coordinator starts agents (agent type vs general-purpose), live VM state, the true weekly reset time.
