# Handbook status

Part of the project handbook (`docs/handbook/README.md`). Updated after every slice; last update 2026-11-27 (DOCS-REFRESH pass).

| Slice | File(s) | State |
|---|---|---|
| 1 | README.md | done |
| 2 | BUILD-AND-RUN.md | done, fact-checked |
| 3 | ARCHITECTURE.md, crates/*.md (9 files) | done, fact-checked (the crate files were written by survey agents reading the code, then each claim-checked by a second agent: ~1 500 claims, ~45 fixes) |
| 4 | EXTENSIONS.md | done, fact-checked (every key and default against `docs/ref/SETTINGS.md`) |
| 5 | PARITY.md | done, fact-checked |
| 6 | PROCESS.md | done, fact-checked in the DOCS-REFRESH pass |
| 7 | ROADMAP-AND-OPEN-WORK.md | done (a snapshot of 2026-11-27, refreshed at `b2b1c6d3b`) |
| 8 | GLOSSARY.md | done, fact-checked in the DOCS-REFRESH pass |
| 9 | DOCS-REFRESH (2026-11-27) | README.md, PROCESS.md, ROADMAP, GLOSSARY claim-checked; EXTENSIONS.md and five crate files got the work landed after `ed83f181a`; `crates/hosting-and-remote.md` rewritten where it said the Linux guide was ahead of the code |

Every file names the commit it was checked against (`ed83f181a`, 2026-11-27); the DOCS-REFRESH pass used `b2b1c6d3b`. The crate files carry a "Changes after this file was written" section where later work was added instead of rewriting the text around it.

## How to keep it current
- After a land that changes a version constant (`COMPAT`, a format or channel `VERSION`), a setting default, a file
  layout or a command flag, update the matching row: ARCHITECTURE.md section 8 (versions), EXTENSIONS.md (keys,
  defaults, state), BUILD-AND-RUN.md (commands), the crate file of the area.
- New extension: one row in EXTENSIONS.md (what, keys, code, doc, state); regenerate `docs/ref/SETTINGS.md`.
- New crate: a row in README.md section 4 and in ARCHITECTURE.md sections 1-2, and a section in the crate-group file.
- ROADMAP-AND-OPEN-WORK.md is a snapshot: refresh it from `docs/QUEUE.md` and `git log` when it is more than a few weeks
  old, or delete section 2 ("in flight").
- When you check a file against newer code, change its "Verified against the code at commit ..." line.

## What a next session could add
1. Deep-dive files for the biggest subsystems: the villager overhaul (`crates/mc-core/src/world/vox/`, `vox_ext/`; the
   design set in `docs/extensions/villagers/`), the render-vk shader map (`crates/render-vk/shaders/`, which pass uses
   which WGSL file and uniform block), the mc-server command list, the World Studio page map.
2. A worked tutorial: adding one small toggle end to end with the real diff of a past slice (for example a `bp_*`
   backport or `f3_day_counter`), including its tests and preland.
3. The stale documents left in ROADMAP-AND-OPEN-WORK.md section 5: the QUEUE rows that lag behind git (the coordinator owns that file) and a
   few code comments (listed there). The root `README.md`, `COMMANDS.md`, `WORKFLOW.md`, `HOSTING.md` section 2, `CLOUD.md` and the Linux guide
   were fixed on 2026-11-27.

## Rules for whoever continues
Facts come from the code and docs, with file paths; mark what you could not check "(unverified)". Never copy decompiled
code or anything from `vendor-private/` / `reference/`; never print keys or credentials. Commit each slice on its own
(`docs(handbook): <slice>`).
