# Parity reading audit: client GUI / HUD / hand / input (2026-11-11, read-only)

Scope: the client areas with the least screenshot / oracle cover. Already well covered (gui_hud_*, hand_*, sign_*, gui_book_*,
gui_chat_*, ench_gui_*, chest_*, inv_*) and read here without findings: `InventoryMenuScreen` click / drag / double-click /
hotbar-key / drop-key logic and tooltip frame (container.rs:286-870), `GameGui.renderStatusBars` incl. Random draw order
(game.rs:4812), Furnace / Brewing / Hopper / Chest / Horse / Beacon / Villager screens, creative scroll, `ItemInHandRenderer.tick`
(map_render.rs:163), double-tap sprint / fly (walk.rs:177), `getArmSwingDuration`, StatsScreen header click sound, key repeat gating.

Ranked suspected mismatches (all with every extension off). Java = `reference/src/client/net/minecraft/...`, Rust = `crates/client/src/...`.

1. **Dyed leather armour is drawn brown in the GUI / hotbar / first-person hand; no "Dyed" tooltip line.** Java
   `item/ArmorItem.getColorTint` returns `display.color` (layer 0); `ItemStack.getTooltip` adds `ITALIC item.dyed` (advanced:
   `Color: #HEX`). Rust `item_render.rs:1292,1330` and `game/hand.rs:428` take the tint from the per-(id, meta) table (always
   0xa06540); `item_render::tooltip` (item_render.rs:255) has no `display.color` branch. Confidence: high.
   Probe: scene with a dyed tunic (NBT color 0x3366CC) in the hotbar + held + hovered in the inventory.
2. **Firework rocket / star: no NBT tooltip, star overlay never coloured.** Java `FireworksItem.addHoverText` (Flight
   Duration + explosion lines), `FireworksChargeItem.addHoverText` / `getColorTint` (layer 1 = average of `Explosion.Colors`,
   else 9079434). Rust: no `Fireworks` / `Explosion` handling in item_render.rs (tint + tooltip from the table). Confidence: high
   (survival-craftable). Probe: inventory scene hovering a crafted star (2 colours) and a rocket (Flight 2).
3. **Enchanted book with 2+ stored enchantments (anvil-combined) shows only "Enchanted Book", white.** Java
   `EnchantedBookItem.addHoverText` lists every stored enchantment, `getRarity` UNCOMMON (yellow) when any. Rust
   `book_enchantment` (item_render.rs:34-48) returns None unless exactly one, so `gui()` falls back to the bare (403, 0) row.
   Confidence: high. Probe: tooltip scene of a Sharpness III + Unbreaking II book.
4. **Riding freezes the client's item-use timer and the portal / nausea timer.** Java: a rider still runs `tick` ->
   `tickMovement` -> `mobTick` (`Entity.rideTick`), so `PlayerEntity.tick` counts `itemUseTimer` (bow pull frames, eat bites:
   sound + particles every 4 ticks) and `portalTime` follows nausea. Rust `game/remote.rs:1970` returns from the tick before
   `walk.tick` (remote.rs:1985), the only place `item_use_timer` (mc-core players.rs:233) and `portal_tick` (walk.rs:268) run;
   `third_person` re-does swing / bob only. Confidence: medium-high. Probe: ride a boat, hold right-click with a bow 20 ticks
   (hand_bow_pull scene on a vehicle); eat bread on a pig (sound log: `random.eat` count).
5. **F1 and F5 act while a screen is open.** Java `Minecraft.tick` 1263/1272: F1/F5 only in the `screen == null` branch (a
   screen's `handleInputs` already took the events). Rust `main.rs:1889` calls `hotkeys::key_pressed` (hotkeys.rs:24-38) before
   the screen dispatch. Confidence: high. Probe: open inventory, press F5, close: perspective must stay 0.
6. **Vanilla F3 combos missing: F3+H, F3+B (hitboxes not drawn at all), F3+F (render distance, Shift = back), F3+P
   (pauseOnUnfocus, saved), F3+A (reload renderer).** Java `Minecraft.tick` 1240-1261. Rust has F3+S/T only (main.rs:1950);
   H / A exist only behind `bp_modern_f3` with modern chat lines (modern_f3.rs:224); no `renderHitboxes`. Archive 2026-10 notes
   "F3+D, F3+B, F3+P, F3+F not done". Confidence: high. Probe: scene F3+B near a cow (white box + blue eye line).
7. **F8 smooth (cinematic) camera missing.** Java `GameRenderer.tick` 124 / `render` 694 (`SmoothUtil`, `options.smoothCamera`).
   Rust: no code. Confidence: high. Probe: scripted mouse delta with F8 on, yaw per frame vs oracle.
8. **Chat "Hidden" still opens chat with T and /.** Java `Minecraft.tick` 1319/1323 (`chatVisibility != 2`). Rust main.rs:2002-2003
   and the `Action::OpenChat` handler (main.rs:1326) do not check. Confidence: high. Probe: options chatVisibility=2, press T, no screen.
9. **Lore lines after the attribute modifiers.** Java `ItemStack.getTooltip`: enchantments, colour, Lore, then "" + modifiers.
   Rust item_render.rs:286-292 pushes Lore at the end (after the table's modifier lines). Confidence: high (needs NBT-lored
   sword). Probe: tooltip scene of a diamond sword with Lore.
10. **Filled map tooltip "Map" instead of "Map #N".** Java `getTooltip` appends `" #" + metadata` (no custom name); the table row
    (358, 0) came from the dump's `getHoverName` fallback (`FilledMapItem.addHoverText` NPE'd with a null player). Advanced:
    `Scaling at 1:x` / `(Level n/4)` / `Unknown map` also missing. Confidence: high. Probe: hover map #3 in the inventory.
11. **Advanced tooltip gaps:** no `Durability: x / y` line for damaged items (Java getTooltip 499-501); a custom name lacks
    `§r` (item_render.rs:283 `§o{name}` vs Java `ITALIC + name + RESET`), so the ` (#0276)` suffix is italic and rarity-coloured
    instead of plain white. Confidence: high / medium. Probe: options advancedItemTooltips=true, hover a damaged named sword.
12. Low: `FurnaceScreen` - Java `getLitProgress` writes `totalFuelTime = 200` into the client block entity, Rust keeps it local
    (container_screens/furnace.rs:27); only differs if property 2 never arrives later. walk.rs sneaking uses the key, Java
    `isSneaking() = input.sneaking && !sleeping` (no visible effect). Confidence: low.

Not checked (time): GuiAnvil vanilla text field, enchanting table book model, achievements screen, resource packs screen,
step / dig sound pitch tables (sound_course covers them), boss bar text.
