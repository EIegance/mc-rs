## D-pending: EXT-SORT-6 - the inventory layout editor screens (client)

**What.** Options > Extensions > Quality of Life > Sorting > `Edit Layouts...` opens the layout editor. `crates/client/src/inv_sort_screen.rs`
(the editor), `inv_sort_pickers.rs` (item picker, tool / category / preset lists, layouts list), `inv_sort/edit.rs` (the model: selection, rules,
fallbacks, Keep Empty / Locked / Kept, presets, layouts, "Used Here", commit; 14 unit tests), `inv_sort/store.rs` (the file wrapper: atomic write,
`save_player` merges one player into the file on disk, newer format never written; the current scope). mc-settings gets
`Control::Editor(&str)` (a button that opens a screen; no value, never in the file, Defaults skips it; the launcher shows a greyed `Edit in game`)
and the row `inv_sort_editor` on the Sorting page.

**Choices.**
- The picture is the lower 176 x 96 of `generic_54.png` with the slots at the chest screen's places (main rows at y 15, hotbar at 73). A slot shows
  its primary rule as the grey ghost of the rule's icon item (Item: the item; Category: the table's icon; Tool: the diamond tool; Food: bread; Block:
  cobblestone), a 3 x 3 class mark (white Item, light blue Item Type, green Category, gold Tool / Special), the rule count `2` / `3` when fallbacks
  follow, a dark square for Keep Empty, dark + grey frame for Locked, a small padlock for Kept. The hover tooltip lists the slot's rules.
- Click selects, Shift-click copies the selected slot onto the clicked one, right-click clears it (rules, state and Kept), Q clears the selected
  rule row. Rule rows 0..2 (primary + two fallbacks); the row after the last rule is "add a fallback"; a full slot replaces the selected row.
- Keep Empty and Locked replace the rules and each other; Kept is independent. A preset replaces the rules and **keeps the Kept marks** (presets
  know nothing about deposits); Reset Layout clears both.
- The item picker is the creative search tab (`creative::search_items` factored out of `do_search`, same pixels): `Match: This Variant` makes an
  Item rule, `Any Variant` an Item Type rule. The category list shows the block groups first (building, wood, colourful blocks, light, redstone),
  subgroups under a `+` / `-` at the row's right end.
- Done and Escape both save (Escape closes the screens, as Escape does in the settings tree; a save that fails keeps the editor open with a red line).
  Done writes only the player's entry into the file as it is on disk now. A scene or test editor (`ext:sorteditor:..`) never touches the file.
- Narrow window (320 x 240): the panel is 132 px, buttons take the first of their text variants that fits (`Prefer: Silk Touch` / `Silk Touch`), the
  Category button reads `Group`. The layout is a pure function (`geo`, `rects`) tested at six window sizes for fit and overlap.
- Layout names: 20 characters, no quote; New / Rename / Copy / Delete (confirm) on the `...` button; a player keeps at least one.
- R uses the stored layout: `trigger::press_with` hands the sort `store::active_layout` (the player's layout for the current scope, read at the press).
  A layout with a rule, Keep Empty or Locked makes the player part a `resolve` of the 36 inventory slots (design 5.2: Keep for free hotbar slots, the
  chest order for the rest); Locked slots are left out of the planned section, so the planner never merges into them. Without rules (Standard, no file) the
  main inventory is tidied like a chest and the hotbar stays, as in EXT-SORT-3. A stack on the cursor makes a layout sort refuse ("put the item down
  first"). Not drawn: a Locked slot does not show the item in it (the menus have no player).

**Evidence.** Unit tests (`inv_sort::edit`, `inv_sort::store`, `inv_sort_screen_tests`, `inv_sort_pickers`), scenes `xui_sort_editor`,
`xui_sort_editor_narrow`, `xui_sort_items`, `xui_sort_categories`, `xui_sort_tools`, `xui_ext_sorting` (Rust only, `.gib/new-screens/sort6/`), live test `a_saved_layout_is_what_the_sort_key_produces_on_the_integrated_server`.
