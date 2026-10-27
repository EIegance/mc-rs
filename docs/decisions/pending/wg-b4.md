# WG-B4: tweak pages wired to the previews - decisions

`world-studio` (new `tweak.rs`; changes in `gen3d.rs`, `mesh.rs`, `view3d.rs`, `map_ui.rs`, `ui_pages.rs`, `main.rs`) and
one mc-core refactor (`overworld.rs`: `generate_base` + free fn `carve_chunk`; `generate_stages` calls both, behaviour identical,
oracle_terrain passes).

1. **Wiring table** `Page::wiring()` (`tweak.rs`): tab, 3D mode, what the map / 3D view remake, the hint text. The test tweaks
   every editable value of the config and checks the real keys (`MapEngine::set_inputs`, `gen3d::Keys`) against the page.
   Surface-layer values share the Terrain page but do not change the map (map = terrain stage); stated in the hint.
2. **Follow the page** (checkbox, default on): opening a page switches tab + 3D mode once (Biomes -> map; Caves -> 3D caves
   x-ray; Ores -> 3D ore view; Lakes / Decoration / Structures -> 3D surface; Terrain / Sea level keep the tab). The user's own
   choices stay until the next page change. 3D does not run while the map tab shows (B3 choice kept): it remakes on the switch.
3. **Cave edits = caves + population only.** New third cache key (`carvers`): the chunk before the carvers is kept
   (`generate_base`), a cave edit reruns `carve_chunk` on it. Far chunks use the same base cache.
4. **Late resend (exactness fix).** A population can still change a sent chunk (water from a spring of a ring chunk flowed into a
   cave of chunk 1,1 with sea level 70: 9 blocks). Every chunk is now compared at the end with what was sent and re-sent if
   changed, so the end state equals the server path's world (test `tweaked_configs_match_the_server`, 7 configs, from scratch
   and as an edit of the default).
5. **Ore view emphasis.** `MeshOptions.ore_focus`: the focused block glows, other ores keep their hue but are shaded (no glow);
   a block that is not an ore (gravel, dirt ...) is picked out when focused. Focus = the ore last edited / "Show in 3D" button /
   newly added; applies on the Ores page only. Ores are global in `GenConfig` (no per-biome ores), so no biome selector there.
6. **Decorators:** biome combo (changed biomes marked `*`) instead of one header per biome, plus "Apply to all biomes" (a control
   edit sets the field in every row, one undo step per field; Reset still resets the shown biome only; `kind` is never copied).
7. **Progress line** under the tabs: bar + "Remaking <what>: <stage> n/total" for the active tab, "up to date" otherwise.
8. **Vanilla quirk surfaced:** patch sizes above ~8 (sand / clay / gravel) or many extra trees can make a population reach a not
   yet loaded chunk: "RuntimeException: Already decorating" (the original does the same). The 3D view shows it as "The generator
   refused this config"; the three size tooltips warn. A validator limit would be a change in `mc-worldgen-config`: not done.

Left: structure markers on the 2D map (structure placement needs a `World`; not cheap); per-ore y-range overlay on the 3D
side view; 3D follows the document while the map tab is shown (costs CPU on every drag).
