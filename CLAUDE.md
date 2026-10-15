# CLAUDE.md - Minecraft Java 1.6.4 Remake

## Mission
Our own source-code version of Minecraft Java Edition 1.6.4, behaviourally identical to the original (bugs included),
then extensible: mod loader, swappable Vulkan renderer (OpenGL stays default), vanilla 1.6.4 file compatibility,
multiplayer (offline accounts only), a Windows launcher.

## Hard rules (never break these)
1. The original 1.6.4 jar is the oracle; bug-for-bug. Never "fix" vanilla in core behaviour (fixes belong in mods).
2. Nothing is "done" without a passing differential test against golden data from `oracle/`. Show test output.
3. Vanilla export must load in the original client/server; mod-only content is stripped or refused, and the user is
   told exactly what was dropped.
4. Offline accounts only. No Mojang/Microsoft login, never touch online-mode authentication.
5. Record, don't guess: non-obvious decisions go to `docs/decisions/pending/<slug>.md`; when unsure about vanilla,
   ask the original jar with a test.
6. End of session: update `docs/PROGRESS.md` (an index, under 50 lines) and `docs/QUEUE.md`.

## Session start
Read only `docs/PROGRESS.md` (the index) and the top of `docs/QUEUE.md`; follow the `/pace` skill for usage. Open other files when a task needs them;
the index lists one detail file per area. Never read `docs/DECISIONS.md`, `docs/NOT_PORTED.md` or the history files
whole - grep them.

## Git
Commit after each logical unit, conventional messages (`feat:`, `fix:`, `docs:` ...). Never commit `vendor-private/`,
`reference/`, `oracle/golden/`, `oracle/build/`, jars, class files, `.mca` or game assets.

## Working
Keep going slice after slice; work around blockers (bind test servers to 127.0.0.1). Heavy jobs run on the GCP VM
(`tools/scripts/remote.py`), not on the user's PC. Coordinator sessions: `docs/ref/WORKFLOW.md`. Commands:
`docs/ref/COMMANDS.md`. Python is always `python -I`; the game runs on `tools/jdk/zulu8`.
