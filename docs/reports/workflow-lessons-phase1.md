# Coordinator lessons, phase 1 (moved from docs/ref/WORKFLOW.md on 2026-10-26)

Archaeology only: the current rules are in docs/ref/WORKFLOW.md.

- 2026-10-17: goldens an agent captured only on the Oracle VM fail the GCP land verify ("cannot read golden"): briefs say
  "capture on GCP too"; fix with `remote.py capture <suites>` (default VM: aws) from main, then `land.py` (no branch).
- 2026-10-17: stopped agents can leave live tests running for hours on a VM (16 h, 42 GB held): check
  `ps -eo etimes,args` for old `deps/` binaries at each heartbeat; never `pkill -f` a pattern that matches your own ssh
  command line (use `[s]-agent...`).
- 2026-10-17: agents must never run `remote.py verify` (one shared ~/mcwt/verify dir: a concurrent run corrupted the
  coordinator's land verify); they lint with `remote.py clippy` (default VM: aws). verify.py prints only the tail of clippy's
  output: when it shows only "could not compile", run clippy on the VM with `--message-format short`.
- 2026-10-17: a land that fails at verify skips the VM cleanup: delete those agents' `~/mcwt/target-s-agent-*` by hand;
  mutation targets (`target1..4`) piled up on the Oracle VM too. Check both VMs' disk at every heartbeat.
- 2026-10-17: the vanilla CLIENT plays no sound through `World.playSound(entity, ...)` / the 6-arg `playSound`
  (`WorldRenderer.playSound` is empty): only the 7-arg ClientWorld.playSound and the local player's override make noise.
- Logs of the coordinator's background commands go to `U:/mcwt/reports/coord-<name>.txt`, never `%TEMP%`
  (Windows cleaned Temp mid-run and the land logs vanished; `land.py`'s own log is in `U:/mcwt/reports/land-*.log`).
- The coordinator never `cd`s into an agent worktree (it moves the session's working directory): use `git -C <path>`
  or run a script by its path from the main checkout.
- GCP disk (250 GB) filled three times: agents' `~/mcwt/target-s-agent-<id>` (~22 GB each) and mutate workers `target<N>`
  (15-20 GB each) next to a full capture. Briefs say: `remote.py status` 30+ GB free before a job, `mutate -n 2`, delete
  your `target-s-agent-<id>` when done. After landing, delete landed agents' dirs on the VMs. Run worldsoak captures alone.
- Goldens: `worldsoak` and `worldnaturaljockey` vary run to run on GCP (known; one variant kept); all 253 suites were
  deterministic on the Oracle VM. A test that reads its golden through its own record filter must list `enbt` / `pnbt`.
- Agents that capture write their branch's golden overlay; `land.py` promotes it (fixed 2026-10-16: the VM promote ran a
  /tmp copy of golden_paths.py). If a promote still fails, `remote.py promote agent-<id> --vm aws`, then `land.py` again.
- Usage (20x plan): a Sonnet ~1.2 %/h, an Opus review ~3 Sonnets, a Haiku on a debugging-heavy item costs nearly a
  Sonnet (250-300k tokens): use Haikus for items with an exact vanilla reference and an existing test. The coordinator at
  300k+ context costs ~1 %/h by itself: keep its turns short, hand off at ~250k.
- `start_session` needs the user's own words; when the user is away, the coordinator keeps going in its session
  (hourly usage cron, morning report cron) and hands off when they return.

- 2026-10-18: a branch merged by hand (conflict) and then `land.py` with no branch skips the VM cleanup of that agent: delete
  `~/mcwt/s-agent-<id>` and `target-s-agent-<id>*` on both VMs yourself (GCP fell to 1.4 GB). Never amend a commit an agent
  may already have merged (it conflicts at land).
- 2026-10-18 (user): several agents may use the PC GPU at the same time if their instances do not conflict (own processes,
  ports, output dirs; kill only their own). Benches interleave A/B rounds in one session and state what else ran on the GPU.
- 2026-10-20: the AWS VM (m7g.4xlarge, aarch64) replaced GCP as the default heavy VM (`remote.py`, `land.py`, `coverage.py`
  default `--vm aws`); briefs say "capture on AWS too" where they said GCP. GCP is only a name in old notes.
- 2026-10-19: mutation runs fill GCP (each `-n` worker target is 15-30 GB, more with `--testpar` over several crates):
  agents run `remote.py mutate` on the **Oracle VM** by default (`--vm oracle`, `-n 1`), with only the tests that can kill
  the mutants, and delete their mutation targets after. `land.py`'s clean-merged step does not touch `target0..4`.
- 2026-10-19: a land's worktree cleanup deleted an agent worktree created seconds earlier (not yet locked, no commits:
  looked merged). `clean_worktrees.py` now keeps a worktree < 3 h old whose branch tip is on main's first-parent line.
- 2026-10-19: read the land's result line BEFORE committing / pushing on top of it: a coordinator push after a failed verify
  publishes the unverified merge (T8: harmless, a 600 s testpar timeout under VM load; re-verified OK afterwards).
