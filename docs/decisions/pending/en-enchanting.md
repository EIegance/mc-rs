## D-pending: Enchanting end to end (EN): server matches, client glint / book / tooltip fixed

What: the whole enchanting feature checked against the original (user: "work on enchanting"). The server side was already pixel-for-packet
identical (D126, `oracle_enchant`); the client had four gaps, all fixed and pixel-checked where the original is deterministic.

| Checked item | Result |
|---|---|
| Offered levels for 0 / 8 / 15 / 32 bookshelves (`onContentsChanged`, the menu's own Random, the air-gap rule, the cap at 15) | matches: `oracle_enchant` (worldenchant, ScenarioEnchant, `enbt` + `estate` every tick) re-run 2026-10-16: 1 passed |
| `enchantItem` (`buildEnchantmentList`, the level cost, `onContentsChanged` again, book -> enchanted book with one stored enchantment) | matches (same test: sword, pickaxe, book, bow, armour, hoe at each button) |
| Window properties (105 x 3, sent twice on open), packet 108 / type 4 custom names | matches (same test) |
| Client: three buttons, level text, too-dear state, galactic phrases from the menu's `seed` | matches: `ench_gui_15` 0.000 % (costs 5 / 15 / 30, level 20, mouse on button 2) |
| Client: the book model in the open screen (viewport, `gluPerspective`, page flip, turning speed) | was not drawn -> fixed (`BookState`, `EnchantingTableScreen.tickEnchantingScreen` + the render); `ench_gui_0` (closed book) and `ench_gui_15` (open, mid-flip) 0.000 % |
| Glint on armour of players / zombies | was not drawn -> fixed (`LivingEntityRenderer` glint passes, scrolled by `ticks + partial`); `ents_glint` 0.000 % |
| Glint decision for GUI / hand / third person / dropped item | was a static table lookup (only books, bottles, golden apples): an enchanted sword never glinted -> `has_enchantment_glint` (`Item.hasEnchantmentGlint`: the `ench` tag, except the overriding items); dropped fancy-graphics items now draw the glint too (255 x 255 quads). Not pixel-checked: these scroll with `Minecraft.getTime()` (real clock); unit test `glint_follows_the_item` |
| Tooltip / name colour of an enchanted stack | lines "Sharpness II" and the aqua `RARE` name were missing -> fixed (`enchantment_lines`, `rarity`); unit test `enchanted_items_show_their_enchantments` |
| Live check against `mc_serve` / the integrated server (survival click, level 30 -> 23) | already done by playtest 2 (D-pending playtest2-recheck); not repeated |

How: new scene keys `enchgui=<mx>:<my>`, `enchcosts=a:b:c`, `enchseed`, `enchitem`, `enchlevel`, `enchbook=pageAngle:nextPageAngle:turn:nextTurn` (the
oracle's `PinnedEnchant` screen pins the menu and the screen's animation after every tick: the screen's `Random` is unseeded) and the entity key
`ench=<level>` (Protection on every worn stack); the Rust scene opens `Game::open_scene_enchant` (no `World` in a viewed scene: no validity check).
Scenes `ench_gui_0`, `ench_gui_15`, `ents_glint`. Mutants `tests/mutants/en_enchanting.py` (the unit-testable rules; renders are screen-checked).

Left: the held / GUI / dropped glint scroll cannot be pixel-compared (real clock); the dyed / lore lines of a tooltip are still not ported.
Alternatives: pinning `Minecraft.getTime` in the oracle (a static method: would need bytecode patching), rejected for the time.

Regression (oracle VM; GCP had 0 GB free): `-p mc-server -p mc-core -p client --no-doc`: 869 passed, 53 failed = 52 "cannot read golden file" (the oracle VM lacks those goldens) + `oracle_survival2` (tick 1702, packets differ from #13; this slice changes no mc-core / mc-server code, so not caused by it; check on a VM with the goldens). `oracle_enchant` passed on both VMs. Clippy -D warnings clean; mutants `en_enchanting.py` 17 of 17 killed (`remote.py mutate --vm oracle -n 2`); screens: 15 of 15 scenes 0.000 % incl. the three new ones.
