# ST-1 (World Studio UI refresh) - decisions and open items (2026-10-28)

Screenshots: `docs/extensions/studio/img/st1_page.png`, `st1_tooltip.png`, `st1_search.png`, `st1_big_preview.png`.

## Decisions (nothing in the spec settled them)
- **Page names**: "Structures" is now "Structure spacing" (the name is free for the content page of ST-4), "Vertical biomes" is
  "Vertical bands". `MC_STUDIO_PAGE` still accepts the old names.
- **Sidebar groups**: World gen (10 pages), Biome builder (the Surface biomes page; no per-biome entries yet), Content
  (Entities, Spawns, Structures, Loot, Textures: placeholders "coming"), Pack (placeholder). Ctrl+1..4 jump to a group.
- **Units** are derived from the label and kind (`schema::unit_for`), not a second table; a bare number shows no unit text but the
  tooltip names it. Slider when the range is small (whole numbers up to 300 wide, decimals up to 8 / 100 wide), else a drag box.
- **Row tooltip** = the field's tip + vanilla value, range, unit + the first sentence of the page's preview wiring ("Shown in the
  seed map ... "). List editors (extra carvers, bands, surface biomes) got the unit and range in their tooltips, not the reset arrow.
- **Preview dock**: default 40 % of the window, drag the line to size it (double-click resets), Maximize / Ctrl+P. Not persisted
  except the width chosen by hand. The 3D "View options" are a collapsible block; the viewport got ~50 px more height.
- **Stats** moved to the status bar behind "Stats" (3D tab: chunks, faces, draw calls, timings); other tabs show the seed only.
- **3D look** (ST-2's ViewLook toggles) moved to View > 3D look; look, dark / light, dock width, filters are saved with eframe's
  persistence (`studio-ui-state`); screenshots (`MC_STUDIO_SHOT`) start from the defaults.
- `MC_STUDIO_SIZE` fix: eframe restored the last window size over it; with the variable set (or a screenshot) the window is not
  persisted. Also accepts `X` and `,` as the separator.
- Checked-profile tests: three egui tests dropped a `TexturesDelta`; they use `ui_pages::test_frame`.

## Open / not done
- F5 "redo preview" is not wired (the engines restart on a changed hash; there is no force hook yet).
- A search hit flashes its row but does not open a collapsed section; list fields (ores ...) flash every entry.
- The "Changed only" filter hides rows of the generated pages and ore entries; the list editors (bands, surface biomes, extra carvers)
  are not filtered.
- Header shows the pixel logo of the other apps (shared theme) at its fixed size; a smaller wordmark needs a theme change.
