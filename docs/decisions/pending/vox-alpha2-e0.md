# VOX alpha 2, E0 skeleton (branch worktree-agent-a7c86d8dfcb83c271)

- **Channel kinds:** ALPHA2.md said 6/7/8, but 6 is alpha 1's Inspect. Guards = 7, PatrolEdit = 8, Title = 9. Guards also carries coverage, tier and the patrol rows.
- **COMPAT 31** (one bump for alpha 2; channel kinds, metadata 17 bits / index 18, `Vox` V2, `mcrs_villages.dat` V2, Prof 16).
- **127 new keys** chosen by E0 from the numbers in ALPHA2.md (names in `mc_settings::ext_vox`); `morale.dawn-loss` stays 15 (the review's -10 is E1's call), the alpha-1 `gear.*` ingot keys stay unused.
- **Happiness unified** on WP-A's `vox_ext::happiness` (guard half entries count 0.5 for the mourning penalty); WP-C's `HappyIn` / `rules::happiness` removed.
- **Review leftovers:** #7 done (WORKED joins `flags_prev`, cleared every dawn), #10 done (a villager without 1.6.4 offers is free; the family-limit test sets offers), #11 done (no bed: Space, Decor, Freedom are not applicable), #12 done (a guard not allowed out loses no morale), **#13 not done** (the Nether/End never hold villages; every save already writes the file).
- **Coordinator fixes:** master off keeps the `Vox` compound raw (`VillagerState.vox_raw`, written back untouched, test); `chest_tick` reads the block only for an entity whose `chest_type` is unknown (a chest after its first tick costs no extra lookup). Not done: a villager killed by a zombie while off still loses its raw record (the zombie path is vanilla).
- **Alpha-1 code moved, not changed:** gear + barracks check -> `gear.rs` / `barracks.rs`; pens + moving -> `pens.rs` / `moving.rs`.
- `activity` is runtime (not saved); event activities 6..=11 are cleared by their owners.
