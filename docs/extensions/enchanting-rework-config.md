# Enchanting rework: configuration reference (ENCH-7)

The enchanting rework is an extension of this port (not vanilla 1.6.4). Design and the numbers behind the defaults:
`docs/extensions/enchanting-rework-design.md` (section 7 is the design's version of this table). The playtest list:
`docs/extensions/enchanting-rework-playtest.md`.

## Turning it on

| Where | What to do | Notes |
|---|---|---|
| Dedicated server (`mc_serve`, server manager) | `server.properties`: `enchanting-rework=true` | Default `false`, written with its default. Server manager: the Properties tab, or the Extensions tab ("Enchanting rework"). Restart the server. |
| Single player (launcher) | Launcher, Extensions page, "Enchanting rework" | Off by default. Takes effect at the next world load. In game: Options > Extensions carries the same row. |
| Parameters | `enchanting-rework.properties` next to `server.properties` (dedicated), or in the game folder (single player) | Written on first start with every key and its default, in sections, each key under a comment that explains it. Read only while the extension is on. Server manager: Extensions tab > "Enchanting Rework" page, a control and a hover explanation for every key, ranges checked, Defaults, Save keeps the comments. The explanations are written once in `crates/mc-settings/src/ext_ench.rs`; `crates/mc-server/tests/ext_schema.rs` pins that table to the loader. |

Off means vanilla: no `RustEnch` tag is written, no `MCRS|Ench` packet is sent, the table has one slot for every client.
Turning it off later is harmless: items keep their `RustEnch` tag, which vanilla rules ignore.

Parameter file syntax: flat `key=value`, one per line, Java-properties style (`#` / `!` comments; the last of a repeated
key wins). A missing key takes its default and is appended on start. An unknown key is reported on the console and
ignored. An invalid value refuses to start and names the file line. Booleans are `true` / `false`.

## Types and ranges

- int: whole number in the range shown (inclusive).
- float: finite decimal number in the range shown.
- Enchantment names: `protection, fire_protection, feather_falling, blast_protection, projectile_protection, respiration,
  aqua_affinity, thorns, sharpness, smite, bane_of_arthropods, knockback, fire_aspect, looting, efficiency, silk_touch,
  unbreaking, fortune, power, punch, flame, infinity`.
- Materials (for `repair.m0.`): `diamond, iron_ingot, gold_ingot, leather, planks, cobblestone`.

Cross-field rules (checked on start): `table.cost.min` <= `table.cost.max`; `bias.full-level` > `bias.start-level`;
`bonus.plus1` + `bonus.plus2` <= 10000; every item class (helmet, chestplate, leggings, boots, weapon, digger, bow) keeps
a positive weight total; `repair.material.growth-base` and `repair.xp.growth-base` above 1.0.

## Keys

"Slice" = the ENCH slice that reads the key (ENCH-2 `ench_ext::{table,power}`, ENCH-3 `ench_ext::repair`,
ENCH-4 table server, ENCH-5 `ench_ext::anvil` and the anvil branch, ENCH-6 Rust client).

### Table (section 2.1, 4.1 - 4.3)

| Key | Default | Unit | Range | Meaning | Slice |
|---|---|---|---|---|---|
| `table.cost.min` | 1 | levels | 0..1000 | cost of the lowest offer level (4.1: `cost(L)` = 1 at L = 1) | ENCH-2 |
| `table.cost.max` | 10 | levels | 0..1000 | cost at the top of the scale (4.1: `cost(L)` = 10 at L = 30) | ENCH-2 |
| `table.cost.offer-cap` | 30 | offer level L | 2..1000 | the offer level at which the cost reaches `table.cost.max` (4.1 clamps L to 1..30) | ENCH-2 |
| `table.lapis.1` / `.2` / `.3` | 1 / 2 / 3 | lapis per option | 0..64 | lapis taken by the option in that position | ENCH-4 |
| `table.unbreaking-any` | true | bool | - | true: Unbreaking can roll at the table on every damageable item (swords, armour, bows, tools), as in modern; false: tools only, as in 1.6.4 (user 2026-11-02; default on 2026-11-10) | ENCH |
| `table.books` | false | bool | - | true: books are accepted at the table again (vanilla route) | ENCH-4 |
| `table.vanilla-clients` | inventory-lapis | enum | inventory-lapis, refuse, vanilla | what a vanilla client gets: lapis from its inventory (default), no table (`refuse`, one chat line), or the vanilla table with the cost as its number (`vanilla`) | ENCH-4 |
| `weight.<enchantment>` | vanilla weight (Protection 10, ...) | weight | 0..1000000 | selection weight at the extended table only (mobs and villagers keep vanilla) | ENCH-2 |
| `bias.candidates` | 3 | draws K | 1..16 | candidates drawn per option; 1 = vanilla generator | ENCH-2 |
| `bias.beta-max` | 2.0 | float | 0..1000 | strength of the quality bias at the top of the bias ramp | ENCH-2 |
| `bias.start-level` | 8 | levels | 0..1000 | bias ramp starts (no bias below) | ENCH-2 |
| `bias.full-level` | 30 | levels | 0..1000 | bias ramp reaches `beta-max` (must be above start) | ENCH-2 |
| `bias.exponent` | 2 | int | 1..8 | shape of the bias ramp | ENCH-2 |
| `quality.level-exponent` | 2 | int | 1..8 | exponent of the level term in the quality score | ENCH-2 |
| `quality.extra-bonus` | 0.0 | float | -1000000..1000000 | constant added to the quality score (0 = none) | ENCH-2 |
| `quality.value.<enchantment>` | design 4.2 list | float | 0..1000000 | identity value of each enchantment in the quality score | ENCH-2 |
| `bonus.plus1` | 100 | out of 10 000 rolls (1.0 %) | 0..10000 | chance of +1 level above the vanilla maximum, drawn after the +2 band (4.3) | ENCH-2 |
| `bonus.plus2` | 10 | out of 10 000 rolls (0.1 %) | 0..10000 | chance of +2 levels above the vanilla maximum, drawn first (4.3); `plus1 + plus2 <= 10000` | ENCH-2 |
| `bonus.eligible` | protection,feather_falling,sharpness,knockback,efficiency,unbreaking,power,punch | enchantment list | names | enchantments that may roll the bonus | ENCH-2 |

### Power and repair cost (sections 4.4 - 4.6)

| Key | Default | Unit | Range | Meaning | Slice |
|---|---|---|---|---|---|
| `power.weight.<enchantment>` | 1.0 | factor | 0..1000000 | weight of each enchantment in the power score (drives exceptional status and the repair curve) | ENCH-2 / ENCH-3 |
| `power.k` | 2.0 | constant | >0..1000000 | softness of the power score: `P = S / (S + power.k)` | ENCH-2 / ENCH-3 |
| `repair.m0.<material>` | 4.0 each | material units per full bar | >0..1000000 | material units that restore one full durability bar at the base (vanilla: 25 % per unit) | ENCH-3 |
| `repair.x0` | 2.0 | levels per full bar | >0..1000000 | XP levels per full bar at the base | ENCH-3 |
| `repair.material.base-slope` | 1.0 | float | 0..1000 | slope of the material cost with power (`k = M0 (1 + slope P)`) | ENCH-3 |
| `repair.material.growth-base` | 1.08 | growth per bar | >1.0..10 | growth of the material cost per bar (`g = base + slope (1 - P)`) | ENCH-3 |
| `repair.material.growth-slope` | 0.50 | float | 0..10 | slope of the growth with power | ENCH-3 |
| `repair.xp.base-slope` | 1.0 | float | 0..1000 | the same three for the XP cost | ENCH-3 |
| `repair.xp.growth-base` | 1.04 | growth per bar | >1.0..10 | as above | ENCH-3 |
| `repair.xp.growth-slope` | 0.25 | float | 0..10 | as above | ENCH-3 |

### Merge debt (sections 4.5, 4.8)

| Key | Default | Unit | Range | Meaning | Slice |
|---|---|---|---|---|---|
| `merge.debt` | 1.0 | bars per merge | 0..1000 | repair debt added per enchantment merge (`MergeDebt`) | ENCH-3 / ENCH-5 |
| `merge.material-growth` | 0.04 | per merge | 0..10 | growth added to the material curve per merge | ENCH-3 |
| `merge.material-growth-max` | 0.24 | cap | 0..10 | cap of that growth | ENCH-3 |
| `merge.xp-growth` | 0.02 | per merge | 0..10 | growth added to the XP curve per merge | ENCH-3 |
| `merge.xp-growth-max` | 0.12 | cap | 0..10 | cap of that growth | ENCH-3 |

### Anvil policy (section 5)

| Key | Default | Meaning | Slice |
|---|---|---|---|
| `policy.book-to-book` | true | combining two enchanted books (row 6) | ENCH-5 |
| `policy.book-to-item` | true | applying a book to an item (row 5) | ENCH-5 |
| `policy.material-repair` | true | repair with the repair material (row 2) | ENCH-5 |
| `policy.item-durability-repair` | true | repair with an identical item (row 3) | ENCH-5 |
| `policy.item-enchant-merge` | true | enchantment merge of two items (row 4) | ENCH-5 |
| `anvil.vanilla-chat-quotes` | true | vanilla clients get one chat line per changed quote (2.3) | ENCH-5 / ENCH-6 |

A switched-off policy makes its operation a "no result" for everyone (the vanilla anvil does not offer it either).

### Anvil cost (section 5)

| Key | Default | Meaning | Slice |
|---|---|---|---|
| `anvil.rename-cost` | 1 | levels of a name change (0..1000). A rename alone costs exactly this; a name change in a repair, merge or book operation adds exactly this. Never scaled by the item, its enchantments or its history, and a rename adds no prior work or debt. | ENCH-5 |

### Display

| Key | Default | Meaning | Slice |
|---|---|---|---|
| `display.lore-marker` | false | design 2.2: a lore line `Exceptional` for bonus items. **Not implemented yet**: the key is read and written back, but no code writes the lore line, so the value has no effect. | - (ENCH-6 left it out) |

The purple above-vanilla levels in the tooltip (2.2) are not a key: they are always on when the extension is on.

### Messages and hints (user 2026-10-23: the text is vanilla unless you ask)

| Key | Default | Meaning | Slice |
|---|---|---|---|
| `messages.hints` | false | The server's own words: the chat lines to vanilla clients (the quote of an anvil repair, the "Too Expensive" note, the table's lapis explanation, the `table.vanilla-clients=refuse` line) and the refusal texts ("Not enough experience levels ...", "Not enough lapis lazuli ...", the exceptional-item refusals), for a vanilla client as a chat line and for a Rust client as a Notice packet. Off: none of them is sent; a refused click just does nothing, as in vanilla. The cost in window property 0 and the result slot are still sent. `anvil.vanilla-chat-quotes` only matters while this is on. | hints |

The Rust client has the matching switch for what its screens draw: Options > Extensions > Gameplay > **Enchanting Hints**
(`enchanting_hints` in `rust-extensions.txt`, launcher Extensions page "Enchanting hints"; off by default, applies at once). Off: the
table shows only the offer levels and the glyphs (an unaffordable option stays dark), the anvil shows only vanilla's green / red
"Enchantment Cost: N" (never "Too Expensive!"), no quote panel, no refusal text and no extra tooltip lines. On: the cost and lapis
tooltips, the anvil's material / XP quote, the refusal texts and the result's tooltip lines (ENCH-6). The purple above-vanilla
levels stay either way. The two switches are independent.

## Files and reference values

- Design defaults and the simulation that produced them: `tools/scripts/ench_sim.py` (`python -I tools/scripts/ench_sim.py all`;
  `DEFAULTS` at the top is the same table as above).
- Code: `crates/mc-core/src/ench_ext/config.rs` (`EnchConfig`, `Default`, `set`, `validate`), file handling in
  `crates/mc-server/src/ench_config_file.rs`.
- Not built yet: a per-world override (`rustext.properties` in the world folder, design 1.2) - the one file is global.

## Vanilla export (what changes in a world exported to vanilla)

Decision (design 3): export keeps the data. Nothing is stripped, so a player cannot launder repair debt through an
export and re-import; the data is inert in vanilla.

- `RustEnch` item tags (repair debt, merge debt, merge count) are kept. Vanilla 1.6.4 keeps unknown tag keys through every
  operation and ignores them.
- Enchantment levels above the vanilla maximum are kept. Vanilla plays them as they are (Efficiency VII digs faster,
  Unbreaking V lasts longer).
- The report lines (rule 3, the user is told what changed): "N items carry enchantment levels above vanilla maximums
  (vanilla plays them as they are); M items carry RustEnch repair data (ignored by vanilla)."

**Not built yet**: the export pipeline itself (PROJECT_BRIEF Phase 6) and so the report. The count lines have no caller;
the export check (`tools/scripts/check_world_export.py`) has not been run on a world with tagged items.
