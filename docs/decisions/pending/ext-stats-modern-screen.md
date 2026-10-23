## D-pending: EXT-STATS, the modern-style statistics screen (client extension, off by default)

**What.** `crates/client/src/modern_stats.rs`: a statistics screen in the style of modern Minecraft with tabs General, Items and Mobs, opened
by the game menu's Statistics button when the option `modern_stats_screen` is on. Off (default) = vanilla's `StatsScreen`, byte for byte as before.
The option is a key of `rust-extensions.txt` (`ext_options.rs`, with `--modern-stats-screen` / `MC_MODERN_STATS_SCREEN`), a toggle in Options >
Extensions > Gameplay (applies live: the next time the screen opens), and a checkbox on the launcher's Extensions page (`ext_file.rs`,
`extensions_tab.rs`, the env variable and flag in `game.rs`). `stats_screens::open(tab)` is the one place that picks the screen; the parity mode
`vanilla_menus` always gets vanilla's.

**Data.** The same `PlayerStats` the vanilla screen reads (`Minecraft.stats`; with `stats_per_world` the world's own record). General: all 23
`Stats.GENERAL` rows in the statistic's own formatter (km / m / cm, y / d / h / m / s, tenths for damage). Items: vanilla's Blocks list and Items
list in one table (ids from `mined_list` and `used_list`, a row when any counter is above 0); columns Mined / Broken / Crafted / Used with the
same `stats_icons.png` icons as vanilla's headers, "-" where 1.6.4 has no such counter for the item. Mobs: see below.

**What 1.6.4 does not have, and so the screen does not show.** No "picked up" or "dropped" per item (one `drop` counter in General); no kills or
deaths per mob type (`killEntity.*` / `entityKilledBy.*` arrived in 1.7; no `Stats` entry in the 1.6.4 reference). The Mobs tab therefore has
three rows from counters that exist: mobs killed (`mobKills`), players killed (`playerKills`), deaths (`deaths`, any cause), with a note saying so.
Mob names per type would need new server-side counters (not vanilla data): left as a possible mod / later extension.

**Behaviour choices.** Sorting follows vanilla's cycle (first click: most first, names A to Z; second: the other way; third: default order by id;
rows without a counter last whatever the direction; ties by id). The Items table's Mined column shows the entry's own statistic, so a block
merged into another (grass into dirt) has no row, as in vanilla's Blocks list; vanilla's list sorts by the merged array while showing the own
statistic, an inconsistency not copied. Wheel: one row per notch; keys Up / Down / PageUp / PageDown / Home / End; the scrollbar thumb drags.

**Alternatives.** Reusing `ListWidget` (fixed 220 px wide rows, header scrolls with the rows): rejected, the table needs five columns and a fixed
header. Per-mob tracking in the integrated server: rejected here (changes the stats packet content, not a client slice).

**Evidence.** 11 unit tests (formats, rows, sorting, scroll arithmetic, layout at five window sizes) in `modern_stats.rs`; the options plumbing in
`ext_options` / `ext_rows` / launcher tests; scenes `xui_stats_modern_general|items|mobs` (Rust-only, screenshots in `.gib/stats/`);
`stats_general_modern_parity` (modern on + `vanilla_menus=1`) is 0.000 % against the original, as `stats_general`, `stats_items`, `stats_blocks`
(option off) still are.
