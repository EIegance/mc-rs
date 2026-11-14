# STRUCTURES-1: built-in ruins (decisions taken by the builder, 2026-11-12)

1. **Two settings, both default on** (`surface_ruins`, `deep_ruins`; World Rules page; server rows `surface-ruins`, `deep-ruins`).
   The user asked for the structures, so on; off is vanilla (no built-in structure joins the world's custom set, no deep stage).
2. **Deep ruins are baked into a new world's worldgen config** (`deep.ruins: true` written at creation when the setting is on and the
   world is Deep & Tall). The deep band is a pure function of (seed, config): a setting read live would change untouched deep sections
   when toggled. Existing deep worlds get none unless `deep.ruins` is set in a new config version (the Studio / a pack can).
3. **Surface ruins are live** (read when the world opens, like `deep-hunt`): they are ordinary standalone custom structures, so toggling
   only affects chunks generated afterwards; saved starts stay.
4. **Rarity**: surface ruins on vanilla's temple grid (spacing 48 chunks, separation 16, 50-70 % of regions; the well 40 / 12 / 70 %),
   in grassy biomes only; deep ruins by a per-chunk chance (sum 0.9 %: one ruin per ~110 chunks, ~1 per 170 x 170 blocks). Knobs are
   the `standalone` numbers of `crates/mc-core/src/structure/ruins/data/*.json`.
5. **Deep ruin heights** count from the band's bottom (`y_min` / `y_max` as rows, like the deep carvers), kept 8 rows off the floor and
   6 off the ceiling; bedrock is never replaced.
6. **Loot** reuses vanilla tables (dungeon, mineshaft, stronghold library). One spawner at most (the crypt: skeleton).
7. **The void block** of the ruins' schematics is id 36 (the piston extension, never part of a ruin): "clear to air" with `air: keep`.
8. Data changes to a ruin change the untouched deep sections of worlds that have `deep.ruins` (not `ENGINE_VERSION`: no preset carries
   the flag); worth a note in the doc rather than a version bump while the feature is new.
9. `/locate` does not know the ruins yet (listed as open work): the doc gives seed + coordinates and the site-printing test.
