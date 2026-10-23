## D-pending: enchanting rework ENCH-7 - docs, export report and per-world override left open

What: ENCH-7 ships the configuration reference (`docs/extensions/enchanting-rework-config.md`) and the playtest checklist
(`docs/extensions/enchanting-rework-playtest.md`), plus the PROGRESS / QUEUE rows. Three ENCH-7 items were NOT built:

1. Vanilla-export report lines (design 3). The port has no user-facing world export yet (PROJECT_BRIEF Phase 6); the
   count lines would have no caller. The documented behaviour is in the config reference ("Vanilla export").
2. Per-world override (`rustext.properties` in the world folder, design 1.2). Left for later: one global file per server
   or game folder, as ENCH-1 implemented it.
3. Tuning pass. It needs the user's playtest first. Two design 4.8 suggestions are not keys yet
   (`bias.beta-scale.armor`, `power.above-max-factor`); they are listed as new-key work for ENCH-8.

Found while writing the reference: `display.lore-marker` is read and written back by `EnchConfig`, but nothing writes the
lore line. The reference says so. Either build it (design 2.2) or drop the key in ENCH-8.

Why: the export report and the per-world override each need a new code path (a world walker for the export, a second
file lookup for the override). They are not docs and not "small wiring" as the ENCH-7 row says; a half-built report would
violate rule 3 more than a missing one.

Alternatives: build the report as a pure function over item stacks now (count tagged items and above-max levels) with
tests, and wire it when the export exists. Not done: the function would be untested against any real export.

Evidence: `grep` of `crates/` for `export` finds only the end / nether export tests and the client particle code; no
export report or pipeline exists. `display_lore_marker` has no reader outside `config.rs`.
