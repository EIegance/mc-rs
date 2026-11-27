# Process: how the work was done

Part of the project handbook (`docs/handbook/README.md`). Written 2026-11-27 from `docs/ref/WORKFLOW.md`, `.claude/agents/`,
`.claude/skills/`, the land scripts and the owner's standing preferences. A human working alone can ignore the AI-agent
machinery (sections 2-4) and keep sections 5-7: they are the project's quality rules, independent of who writes the code.

## 1. Who did what

The project was built by Claude agents under the direction of one owner (the "user" in all docs). The owner decided
what to build, every default and every look question, played each build and wrote playtest notes. A **coordinator**
session (Opus) turned the owner's requests into queue rows and briefs, started agents, reviewed their short reports,
landed their branches and made the builds. It did not implement anything longer than a few tool calls itself. Agents
worked in parallel, each in its own git worktree, and heavy compiling and testing ran on rented Linux VMs, never on the
owner's PC (which was kept free for playing and for GPU work: screenshots and benchmarks).

## 2. The agents (`.claude/agents/`)

| Agent | Model | Job | Primer |
|---|---|---|---|
| `builder` | Sonnet (Haiku for small, exactly specified items) | One extension feature or one slice of a big one: implementation behind its setting, tests of its own behaviour, `preland.py --quick`, one commit, a report | `.claude/agents/builder.md` (where things are, how to build, commands, rules, reading budget, report format) |
| `porter` | Sonnet | Parity lane: port one vanilla slice bug for bug with its oracle probe, golden and differential test | `.claude/agents/porter.md` |
| `architect` | Opus | Specs for subtle slices (tick / iteration order, identity hash, float, Random draw order), diagnosing divergences, reviewing subtle diffs, feature plans, bug-class audits | `.claude/agents/architect.md` |
| `reviewer` | Fable | Read-only reviews of workflow, token usage, tooling and plans; one report under `docs/decisions/pending/` | `.claude/agents/reviewer.md` |
| `triage` | Haiku | Mechanical chores: mutant lists, log summaries, use-site sweeps, doc table rows | `.claude/agents/triage.md` |

Allocation rule: the cheapest model that can do the job. An architect costs about three Sonnets and runs instead of
other agents, not on top. Fable was used rarely and only for highly complex, bounded problems.

## 3. Skills (`.claude/skills/`)

| Skill | What it encodes |
|---|---|
| `slice` | One work item end to end: pick the top `todo` row of `docs/QUEUE.md` (grep `git log` for its id first: rows go stale), brief a builder (`feature-brief.md`) or a porter (`brief.md`), check the report against the done checklist, land. |
| `land-batch` | Several ready branches in one `land.py A B C`; conflicts go to one Haiku **INTEG** branch (`integ-brief.md`: merge in order, union the lists every settings branch edits, one preland). |
| `alpha` | Code-first alpha of a big feature: questionnaire rounds, one plan with disjoint work packages, parallel builders with light tests, one INTEG, a test checklist for the owner (first used for the villagers). |
| `ask` | Put feature decisions to the owner as clickable questionnaire rounds (recommendation first), record answers in the design doc. |
| `audit` | A bug-class audit: one class, grep every site into a table, verify each by file:line, ranked findings, fix packages with disjoint files ready to paste as builder briefs. Read-only. |
| `capture`, `mutate`, `full-verify` | Oracle captures, mutation runs, a full verify on a VM (coordinator only). |
| `pace` | Usage pacing for the AI subscription (weekly limit; `tools/scripts/pace.py` prints GO / HOLD). |
| `handoff` | Close a coordinator session: land, update `docs/PROGRESS.md` and `docs/QUEUE.md`, start a fresh session. |

## 4. The documents that carry state

| File | Role | Rule |
|---|---|---|
| `CLAUDE.md` | Always-on rules (mission, hard rules, lanes, session start) | Short; read at every session start |
| `docs/PROGRESS.md` | Index of the current state | Under 50 lines; updated at the end of every session |
| `docs/QUEUE.md` | Ranked open work, one row per item (`todo` / `running <agent>` / `landed <sha>`), details in the file the row names | Open rows only; `python -I tools/scripts/queue_archive.py` moves closed rows to `docs/history/queue-YYYY-MM.md`. **Only the coordinator edits it** (agent edits conflicted at every land). Rows can lag behind git: check `git log --grep <ID>` |
| `docs/decisions/pending/<slug>.md` | Every non-obvious decision an agent made (<= 30-40 lines) | `land.py` renames `worktree-agent-*.md` to a slug; files older than 7 days and <= 8 KB are archived into `docs/decisions/archive/YYYY-MM.md` |
| `docs/DECISIONS.md` | The frozen phase-1 decision log (D1..D253, 551 KB) | Grep only (`grep -n "^## D123"`) |
| `docs/extensions/<feature>/` | Design docs and the owner's answers | The owner's decisions live here, not in code comments |
| `docs/BUILDS.md`, `VERSION` | Every build handed to the owner and what it contained | Written by the packager |
| `docs/playtest/PLAYTEST-<v>.md`, `NOTES-<v>.md` | The checklist the owner plays through for a build; the owner's notes | Notes become QUEUE rows first |
| `docs/AGENTS_LEDGER.md` | Phase-1 ledger of agent slices | History |
| `U:/mcwt/reports/` (on the PC, not in git) | Agents' full reports (`agent-<id>.md`), land logs, preland stamps, VM job logs, coordinator notes | Local working state |

## 5. Lanes and gates

| Lane | When | Checks | Land |
|---|---|---|---|
| **Feature** (default) | an extension, QoL, graphics or perf option, a fix inside an extension | the feature's own tests; `preland.py --quick` on a VM | `land.py <branch>` (fast, 15-25 min; skipped check when the branch has a stamp) |
| **Build gate** | before every build for the owner, or once a day when lands piled up | `land.py --full`: verify of the shipped build on a VM (release + perf layer + vanilla export + clippy) and one screenshot pass on the PC GPU (~70 min); auto-bisect to the first bad commit on failure | then `package_personal.py` |
| **Parity** | the game differs from 1.6.4 with every extension off | oracle test identical; `preland.py` | `land.py --full <branch>` ([PARITY.md](PARITY.md)) |

Why the split: phase 1 checked every change against the original (goldens, mutation runs, two screenshot passes, both
test profiles), about 3 hours per item. An extension is new behaviour behind a setting: with the setting off the existing
tests already prove the vanilla path is unchanged, so the feature only needs its own tests, and the heavy regression gate
runs once per build instead of once per item.

**Done checklist for a feature** (a report missing one is sent back): (1) the feature's tests pass, (2) `PRELAND OK`,
(3) one conventional commit in the worktree, (4) a screenshot path for a visual feature / A/B numbers (GPU ms) for a perf
option, (5) decisions recorded in `docs/decisions/pending/<slug>.md`.

**Landing rules learned the hard way:**
- One land at a time (pid lock `U:/mcwt/reports/land.lock`). Never push on top of a failed land. Never spawn agents
  while a land is merged but unpushed: worktrees branch from main's HEAD and inherit its failing commits.
- Run `git diff --stat origin/main <branch>` before landing: an agent once committed an old-base tree that would have
  reverted 3 000 lines.
- A branch pre-landed on the current `origin/main` lands instantly alone (the **stamp** path); land stamped branches one
  at a time; batch branches are trial-merged (`git merge-tree`), checked once, and bisected by halves on failure.
- Settings branches collide on key lists (registry rows, `ext_options` KEYS, page counts): three or more ready option
  branches go through one INTEG merge + preland, then one land.
- Docs-only branches (every path `*.md` or under `docs/`) are merge + push only.
- Coordinator doc commits go on main only between lands.
- Experiments that measure slower or gain nothing stay shelved on their branch, never landed "off".
- Run `--full` before every owner build: the fast land tests the release profile only, so debug-assertion failures only
  show in `--full`.

**Conventional commits:** `feat(<area>): ...`, `fix(<area>): ...`, `docs: ...`, `perf: ...`, `test: ...`, `tune: ...`;
merges are `Merge <branch>: <subject>`. Commit after each logical unit.

## 6. The owner's durable preferences

These came up again and again and shaped many decisions. They are the owner's taste and rules, not technical
necessities; a successor should keep them unless the owner says otherwise.

**Product rules**
- Vanilla is the base layer; everything new behind a setting; the owner picks each default. Every extension is also an
  in-game setting; graphics options apply live; server-side extensions get a single-player switch with the same default.
- Offline accounts only; the repo stays private; decompiler-derived names stay.
- "It's just our version now": no compatibility with original clients / servers / worlds needed for new work; formats
  versioned so our own older worlds load.
- No version kick: never kick a client on join for a `COMPAT` mismatch; it only fails on features it cannot handle.
- Extensions keep vanilla text; extra hint text is an off-by-default option.
- Priority order (2026-10-22): bug-class audits, then their bugs, then optimisation, then features. Regular play first:
  deep edge cases never seen in normal play are queued low.
- Code-first alphas for big features: the owner prefers to play an alpha and report bugs over waiting for polish.
- Intermittent bugs the owner sees are real even when static tests pass: fuzz, audit, use the flight recorder.

**Graphics**
- Vulkan only for graphics work (GL = parity reference / fallback). Look-changing features OFF by default, lossless perf
  ON (on the Advanced Performance pages). Preserve the look. Weak integrated GPUs are a target, measured in GPU ms with
  micro-benchmarks; no DLSS / FSR 2 / XeSS / Reflex ("anyone who has an nvidia gpu doesn't require upscaling"; an FSR 1 upscaler option exists, `upscaler=fsr`).
- Connected textures: one on/off switch, default on, everything connects.
- LOD: built client-side by each client from the seed, even on servers (server-built LOD is opt-in for weak systems);
  standard LOD targets discrete GPUs; the look target is Distant Horizons / Voxy (no tiled textures on big voxels, subtle
  noise only, a disk cache that keeps detail).
- The Deep's void dust (every air cell below y 0) and fog particles are wanted; audits must not remove or thin them
  (an audit once removed them and it was reverted).
- No "Downloading terrain" screen on any dimension change (option, default on).

**Villagers (VOX)**
- Villagers show what they are doing only through visible behaviour, never text or GUI.
- Occasional dynamic moments (guards holding walls, situational bows) are favoured over fixed roles.
- Every visual change of the village update gets screenshots the builder reviews and the coordinator sends to the owner.

**Machines and workflow**
- The owner's PC is for GPU tasks only: no cargo on it. Heavy work runs on VMs. Test windows never take focus, keyboard or
  mouse. PC game sessions are capped (3 at once, half the cores, low power by default); benchmarks run alone. The PC
  once overheated with too many sessions.
- Big temporary files go to `D:/mc-offload/scratch`, never the C drive; the agents' worktrees are `.claude/worktrees/agent-<id>` in the repo and
  `worktree.py` scratch worktrees live under `U:/mcwt` (which also holds reports, preland stamps and leases).
- Server perf A/Bs are judged by tick-thread instruction counts (cloud wall time drifts 30 % with load); client perf
  benches at render distance 12 / 16 / 24 / 32 with before / after tables.
- Before deleting any worktree, remove its junctions: a forced remove once wiped the goldens, reference and JDK.
- Commit verified slices without asking; keep going slice after slice; work around blockers (bind test servers to
  127.0.0.1 so no firewall prompt appears).
- "Build in dist" means `package_personal.py` (the owner's personal build with their own game files), not the friend zip.
  Builds are `0.MINOR.PATCH`; 1.0 = parity + the first mod system.
- Questions to the owner go into a clickable questionnaire with the recommendation first, not a text list. Opus plans only
  for owner decisions, correctness proofs or shared contracts.
- Unattended nights: decide alone, never stop, report in the morning; PC GPU jobs at night, builds after the morning report.

## 7. Quality practices

- **Audits** (`audit` skill): one bug class at a time (save/load, containers, sounds, movement, interactions, packets,
  LOD service, ragdolls, villager places ...), every site in a table, ranked findings, fix packages. Reports in
  `docs/decisions/pending/*-audit*.md` and the archive. Audit findings rank above new features. The audit wave of 2026-11-27 (remote
  manager security, save safety, villagers, multiplayer sync, render robustness, voice / sound, install / update, settings, the code new in
  0.7.23, the long-running server) produced fix packages that landed the same night (`rm-fix-a..e`, `save-fix-d`, `voxa-fix`, `mps-fix`,
  `render-fix-*`, `sound-cap`, `install-fix-a..d`, `settings-audit-fix`, `audit-0723-*`).
- **Parity reading audits**: read-only comparisons of a subsystem with the vanilla source, then oracle probes for the
  suspected mismatches (2026-11-11..13; `docs/decisions/archive/2026-11.md`).
- **Soak tests**: `tools/scripts/soak_serve.py`, `soak_night.py` (long nightly runs with bots: `mc_bot --bots N --fuzz
  --churn`), `soak_integrated.py`; results `docs/SOAK_SERVE.md`. `agent_soak` for the Linux agent.
- **Stress suite**: `tools/scripts/stress.py` (client: flyover RD 32, dense forest, 420-mob hall, redstone wall, TNT chain,
  LOD 256; server: busy survey, crowd, mob farm) with a baseline and `docs/perf/STRESS-HISTORY.md`.
- **Flake gate**: every new or changed test runs 3 times in preland; known-flaky tests are listed with a reason in
  `tools/flaky_tests.txt`. Preland also runs `gen_settings_doc.py --check` (step `settings-doc`): a branch that changes the settings
  registry must regenerate `docs/ref/SETTINGS.md`.
- **Nightly gate** on a VM (`nightly.py`, 09:00 UTC) verifies the main the PC last synced.
- **Playtests**: each build ships with `docs/playtest/PLAYTEST-<v>.md`; the owner's notes (`NOTES-<v>.md`) become queue
  rows; vanilla glitches are confirmed with oracle probes before anything is changed.
- **Flight recorder** in the client (F3+R, or on a panic / stall): rings of ticks, packets, events and frame stages saved to
  `<game dir>/flight-recorder/` (`docs/ref/FLIGHT_RECORDER.md`): the main tool for the owner's intermittent bugs.

## 8. Working without the AI pipeline

A person continuing alone needs only: the rules in [README.md](README.md) section 2, the lanes and gates in section 5
(feature tests + a preland-equivalent `cargo clippy` / `cargo test` of the touched crates; `land.py --full` or
`verify.py` + `screens.py all` before a build), [BUILD-AND-RUN.md](BUILD-AND-RUN.md), and the habit of writing decisions
down (`docs/decisions/pending/`). `land.py` assumes a main checkout on the PC with `origin` as the remote and works fine
for one person; the agent-specific parts (reports, stamps, pace) are harmless when unused.
