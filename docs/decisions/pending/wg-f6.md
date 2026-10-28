# WG-F6: cave builder and deep layer editor (decisions the spec left open)

Code: `mc-worldgen-config/src/caves.rs` (types, presets), `validate.rs` (`cave_builder`), `document.rs` (hash strips), `mc-core/src/overworld/extra_carvers.rs`, `overworld.rs`
(`carve_chunk_inner`, `carve_chunk_deep`, `carve_chunk_mixed`), `deep_gen.rs` (`stone_mix`), `world-studio/src/caves_ui.rs`, `schema.rs`. Tests: `mc-core/tests/wg_f6_caves.rs`,
`mc-worldgen-config/tests/f6_caves.rs`, `blend_gen::extra_carvers_belong_to_the_new_config_*`, `caves_ui::tests`, the exactness fuzz (cases with F6 fields + deep rows), frozen rows
`cavebuilder-*` / `deep-cavebuilder`. Perf: `cargo run --release -p mc-core --example cave_bench`. Screenshots: `docs/extensions/worldgen/img/f6_*.png`.

1. **What existed**: caves (count / rarity / start heights / room chance), ravines, `lava_level`, `max_y`, and the whole D8 deep config (ceiling depth 0-3, floor thickness, deep carvers, ores, lava lakes).
   Added: `size` (width factor 0.25-3) on caves and ravines, `liquid` (lava / water / air below the lava level), `carvers.extra`, `deep.carvers.extra`, `deep.stone_mix`.
2. **Hash / format**: all new keys are left out of the content hash at their defaults (lava, no extras, size 1, no mix): vanilla stays `15e51225ee32624c`, every older document hashes as before (`f6_caves` tests,
   frozen rows unchanged; 18 rows appended). The format stays 1 and the engine stays v1 (new keys, no existing output changed). Files always hold the keys.
3. **Extra carvers** (max 8 per list): *caverns* (ellipsoid, flat floor, noisy wall, `frequency` = per chunk, `size` = mean radius 3-40), *noise caves* (|noise A| and |noise B| below a threshold, `frequency` =
   tunnels per 48 blocks, `size` = radius), *shafts* (leaning vertical cylinders, radius breathes). Pure per (seed, list index, start chunk) and clipped to the chunk; noise caves are a function of position.
   Height fields are rows of the carver's block array (world y on the surface, `y + 128` in the deep band, as every deep height).
4. **Cells**: only stone, dirt, grass are carved; a cell under water is left alone unless it is filled with water. A fill (air / water / lava) applies below `fill_level`. Extras run after the vanilla carvers.
5. **Flooded vanilla caves**: with `liquid = water` the vanilla "water in the box stops the carving" check ignores water below the lava level, or the first ellipsoid would block the rest of the tunnel.
6. **Per-biome list**: surface carvers only (column biome); the deep band has no column biome, so its list is ignored (the Studio hides it there). Ids follow pack imports (`remap_biome_ids`).
7. **Blending (C3)**: starts (caverns, shafts) belong to one config by the old rule (old config within its band); noise caves are the new config's, so a noise tunnel can end at an old chunk's border (accepted). User 2026-10-28: caves and the deep layer need no blending with old chunks (PLAN.md section 12).
8. **Presets** (8: vanilla, sparse, swiss cheese, big caverns, long tunnels, flooded, vertical shafts, solid): a preset replaces caves, ravines, liquid, lava level and extras with its own numbers (reach kept), for
   the surface or the deep numbers; the dropdown shows "Custom" once any number differs. No new "Create World" presets.
9. **Stone mix**: noise blotches (sampled every 4 blocks, interpolated) turn stone into any placeable block in a y range, after the carvers and before lakes / ores. `fraction` is approximate (logistic
   mapping; tests accept 12-40 % for 25 %). The user's "stone / andesite-like" is gravel / dirt / obsidian etc. (1.6.4 blocks only).
10. **Caves-only view**: the existing caves x-ray (`Mode::Caves`, air pockets + their walls, also with "Deep layer") already is it; no renderer change.
11. **Perf** (PC, release, 1 thread, ms per chunk): vanilla carvers 0.087 -> 0.088 (A/B on d72e9bf6, 4 interleaved rounds, noise +-5 %); heavy surface config (4 extras: 2 caverns, noise caves, shafts) 0.39;
    deep column 0.46 default, 0.90 for 4 extras + 3 mixes (budget 1.5).
12. **Left**: extras do not use the biome list in the deep band; shafts may open to the surface (no "stop below grass" rule); per-start preview markers; world presets for Create World.
