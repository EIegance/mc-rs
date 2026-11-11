# Parity: client fixes from the reading audit (parity-read-client.md), 2026-11-11

Fixed (every one behind no setting: vanilla behaviour, extensions off):
1 dyed leather: `item_render::color_tint(stack, pass)` (GUI, hand, dropped item, third-person hand, worn layers already) + "Dyed" / `Color: #HEX`.
2 firework rocket / star hover text, star overlay colour (average of `Explosion.Colors`, 9079434 without).
3 enchanted book with several stored enchantments: all lines, UNCOMMON (yellow).
4 rider: `WalkClient::rider_tick` runs the item-use timer (bites, bow pull), sprint / double-tap timers and the portal / nausea timer while riding.
5 F1 / F5 only with no screen open. 8 chat Hidden: T and / open nothing.
6 F3 + H / F / P / A (vanilla, no chat line; H and A stay with `bp_modern_f3` when it is on). 7 F8 cinematic camera (`smooth_camera.rs`).
9 Lore before the attribute modifiers. 10 "Map #n". 11 `§r` after a custom name, advanced `Durability: x / y`.

Evidence: scenes parity_dye / parity_star / parity_rocket / parity_book2 are pixel-identical with the original (0.000 %); the scenes
take `invdye=`, `invfw=`, `invstored=` (SceneShot.java + worlds.rs / main.rs).

Not done (left):
- F3 + B (hitbox rendering, `EntityRenderDispatcher.renderHitboxes`): needs line drawing in both renderers.
- Advanced-tooltip map lines (`Unknown map`, `Scaling at 1:x`, `(Level n/4)`): the tooltip has no world access.
- Item 12 (furnace `totalFuelTime`, sneaking while sleeping): no visible effect.
- Hotbar number keys select a slot even with a screen open in Java (`Minecraft.tick` after the screen branch): not in the audit, not checked here.

Decisions: F8 is not saved (as in vanilla, `smoothCamera` is not in options.txt). F3 + F steps through `Opt::RenderDistance` like the button (vanilla_menus rules unchanged).
The smooth camera and the F3 combinations have unit tests only (pure functions); not compared against the oracle (needs scripted mouse input).
