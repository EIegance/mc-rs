# Backports: modern Minecraft features in our 1.6.4 - plan (2026-10-28)

User request (2026-10-28): 29 modern features (list in section 5, in the user's words). Plan only, no feature code. Rules: CLAUDE.md
(each feature behind its own setting in `crates/mc-settings`, our client + server only, offline, Mojang files never committed).
Pace: a side lane, one slice at a time beside World Studio.

User answers already given (binding): assets come per item from whichever modern version fits, extracted from the user's own jars,
packed only into personal packages; behaviour mostly 1.20.1-like; **every default ON**; most switches live in the launcher only.

## 1. The design in one paragraph

A new data-only crate **`crates/mc-backports`** holds three tables that the game, the server, the launcher and the tools all read:
the **ids** the backports add (fixed, in a reserved range above 1.6.4's), the **asset manifest** (each needed modern file with the
jar version, the path inside it, its sha1 and a vanilla fallback), and the **flag bits** a server announces to clients. The game
code lives in `crates/mc-core/src/bp_ext/` (one file per feature, like `dmd_ext` / `ench_ext`) and `crates/client/src/backport/`.
Each feature is one `bp_*` setting (default on), under a launcher-only **Backports** page with a master switch. `mc-core`'s own
`Backports::default()` is **all off**, so the oracle tests and the faithful core see vanilla 1.6.4.
The modern behaviour comes from a decompiled **1.21.7** client jar with Mojang's mappings under `reference/modern/` (never
committed), the way the 1.6.4 reference is used now. Tests are unit tests of the formulas and constants, each citing a reference line.

## 2. Shared pieces

### 2.1 Ids (`mc-backports/src/ids.rs`)
1.6.4 blocks end at 173 and `block_table::INDEX` covers ids 0..=255, so new blocks below 256 need no `Add` nibble in chunks
(`chunk.rs:87`) and no protocol change (the chunk packet already carries any id < 4096). The ids are **fixed** (built-in content,
one table, not per world). The mod system's per-world allocator (M5, `docs/decisions/pending/item3-mod-system.md` 2.2) must skip
the reserved ranges. That is a one-line rule to add to M5's brief.

| Kind | Range reserved | Used now |
|---|---|---|
| Blocks (block item = same id) | 200..=231 | 200 stonecutter, 201 stained glass (meta = colour), 202 stained glass pane (meta = colour), 203 observer (meta: facing 0-5, bit 8 powered), 204 wither rose, 205 inverted daylight detector (meta = power) |
| Items (non-block) | 2300..=2399 | none yet |
| Enchantments | 61, 62 (1.7's own ids) | Luck of the Sea, Lure (only if question 5 says yes) |
| Window type (packet 100) | 12 | stonecutter menu |
| Statistic ids (packet 200) | `0x0B00_0000 + n` blocks of 4096 | picked up, dropped, killed, killed by, custom counters (BP-4) |
| Sub-ids of existing blocks | - | sponge 19:1 = wet sponge; huge mushroom items 99:14 / 100:14 (cap), 99:15 (stem); dirt 3:1 = coarse dirt (BP-15, `bp_coarse_dirt`; packed ice is block 219, `bp_packed_ice`) |

- **Block properties**: `mc-core::block::by_id` and the static arrays (`OPACITY_BYTES`, `LIGHT_BYTES`, the bit sets, `block.rs:150-194`)
  answer from a second table `bp_ext::blocks::BLOCKS` for ids 200..=231. The vanilla table (`block_table.rs`, generated) is untouched.
  The client gets the same rows in its `block_render_table` (render type, render pass, sprite names), plus a creative tab entry and
  an English name in `lang_names.rs`.
- **World stamp**: the first time a world stores a backport id or sub-id, it writes `<world>/mcrs/backports.json`
  (`{"format":1,"blocks":{"stonecutter":200,...},"enchantments":{...}}`). This lets a later renumbering (the mod system) remap ids.
  It also feeds the vanilla export's strip routine: each block has a fallback (column "Strip to" in section 5).
- **Setting off in a world that already has the content** (recommended, question 12): placed blocks stay and keep working
  (an observer still pulses, stained glass still renders). The switch removes the ways to get more: recipes, creative entries, natural
  sources (wither kills, sponge absorbing). Behaviour switches (fishing, boats, ...) go back to vanilla at once. Items with a backport
  sub-id lose only their look (a wet sponge 19:1 draws as a dry one). Enchantments 61/62 show as "Unknown enchantment" in tooltips.
  The client must guard the vanilla `Enchantment.byId[id] == null` paths.

### 2.2 Settings (`crates/mc-settings`)
- Launcher-only rows do not exist yet: `Shown` has `Everywhere`, `FileOnly` and `With` (`mc-settings/src/lib.rs`). The game and the
  launcher both list `page_settings(id)` (`client/src/settings_model.rs:127`, `launcher/src/extensions_tab.rs:72`).
  **Add `Shown::Launcher`**. `has_button()` stays `Everywhere`-only, so the game hides the row. Add a new `launcher_page_settings(id)`
  that lists `Everywhere | Launcher`, and the launcher calls it. The game already hides a page with no visible rows
  (`page_visible`), so a launcher-only page disappears from the in-game hub without more code. Add tests: no `Launcher` row in the
  game model, every `Launcher` row in the launcher tab, and labels that fit `BUTTON_TEXT_WIDTH`.
- **Pages**: a top page **Backports** (master toggle `backports`, every row `.needs("backports")`) with four "..." pages of at
  most 12 rows: **Fixes**, **Building**, **Gameplay**, **New Blocks** (section 5 says where each item goes).
- **Sides**: most rows are `.integrated("bp-<name>")`: the single-player server reads the client file, and the dedicated server reads
  `server.properties`, shown by the Server Manager's Extensions tab as today. Client-only rows (witch sounds, modern F3) are `Side::Client`.
- **In game too** (`Shown::Everywhere`): only **Modern Debug Screen** (`bp_modern_f3`, Quality of Life, Live) and the existing
  **Modern Stats Screen** (`modern_stats_screen`, whose default flips to on). Everything else is launcher-only, Apply = NextWorld.
- **The client follows the server**: the existing `MCRS|Ext` channel (`mc-net/src/ext_channel.rs`, one flags byte today) gets
  VERSION 2 = `[2][u32 flags]`, one bit per backport that the client predicts or draws: pane posts, floor buttons, post mounts, cart
  stacking, pick NBT, hoe / axe speeds (dig prediction), boats, fishing, leads, more stats, sponge, mushrooms, and each new block
  (creative entries). A client predicts vanilla for every bit its server does not set, so a vanilla or older server stays safe.

### 2.3 Assets: manifest, extraction, packaging
- **Manifest** `crates/mc-backports/assets.tsv` (committed; TSV, so both Rust and stdlib Python read it with no dependencies), one row
  per file:
  `dest  source  version  path  sha1  fallback  setting`
  - `dest`: the path under `vendor-private/backports/`, already in 1.6.4's layout, for example `textures/blocks/bp_glass_red.png`,
    `textures/gui/bp_stonecutter.png`, or `sound/mob/witch/idle1.ogg` (the 1.6.4 sound key `mob.witch.idle`).
  - `source`: `jar` (inside `versions/<v>/<v>.jar`), `index` (a sound: the object named in `assets/indexes/<idx>.json`, read from
    `assets/objects/<hh>/<hash>`), or `file` (a local download such as bedrock-samples, question 2).
  - `sha1`: the source file's sha1. It is filled in by `--pin` once the version is installed; a mismatch is refused.
  - `fallback`: a vanilla 1.6.4 sprite or sound key (or `tint:<colour>` of a vanilla sprite) used when the file is absent, so a
    package without modern files still works (stained glass becomes tinted glass, ender chest sounds become `random.chestopen`).
  - `setting`: the key that needs the file.
- **Tool** `tools/scripts/backport_assets.py` (`python -I`, stdlib only):
  - It finds `%APPDATA%\.minecraft`, copies exactly the manifest's files into `vendor-private/backports/` (renaming them to `dest`),
    checks each sha1, and writes `vendor-private/backports/extracted.json` (dest, sha1, version).
  - `--check` lists the versions that are missing. `--pin` fills in the sha1 column (that is a slice's commit).
  - It never downloads (unless question 4 says so), never reads paths outside the manifest, and writes nothing into the repo
    except with `--pin`.
- **Client loading**: `vendor-private/backports/` is a resource root below the user's resource packs (so a pack can override a
  backport texture by its name). Atlas sprites are added only while their setting is on, which keeps the vanilla atlas identical with
  backports off. This is the rule EXT-CTM already follows (`client/src/ctm.rs`). Each backport sound key maps to its files, or else to its fallback key.
- **Packaging**: `package_personal.py` adds exactly the files listed in `extracted.json`, under `MC-RS/vendor-private/backports/`.
  `package_friend.py` never does, and a test in `test_package_friend.py` asserts it. Never commit `vendor-private/`, as today.
- **The launcher** shows a status line on the Backports page ("Backport assets: 61 of 64 found; missing: 1.12.2 - start it once in the
  official launcher"). Extracting from the launcher on another PC is a later option, not a slice here.

**Versions the user installs with the official launcher** (start each once so the launcher downloads the jar and sounds. Today the
1.21.5, 1.21.7 and 26.1.2 folders hold only the `.json`; the jars present are 1.6.4, 24w14potato and 25w15a, and the asset indexes
present are 15, 25 and legacy):

| Version | Why | Instead of |
|---|---|---|
| **1.21.7** (start once) | Behaviour reference for everything, including 1.21.6's leads. Also every texture and sound newer than 1.14 (wither rose, stonecutter GUI and sprites, lead sounds) and asset index 26 (ender chest, witch, stonecutter cut, sponge absorb, bobber sounds). | 1.20.1: no install needed. 1.21.7 matches 1.20.1 for these items except where noted per item. |
| **1.12.2** (start once) | Textures from before the 1.14 texture update: stained glass and panes (`textures/blocks/glass_<colour>.png`, `glass_pane_top_<colour>.png`, light grey = `silver`), plus `sponge_wet.png`, the observer and the inverted detector top if question 3 says pre-1.14 | 1.13.2 also has them; 1.12.2 is the classic |
| Bedrock samples zip (question 2) | The classic full-block stonecutter (`stonecutter_top/side/other_side/bottom.png`) exists only in Bedrock's pack, never in a Java jar | - |

Checked on 25w15a (1.21.6 snapshot) today: `assets/minecraft/textures/block/{observer_*,wither_rose,wet_sponge,daylight_detector_inverted_top}.png`,
`textures/gui/container/stonecutter.png` + `textures/gui/sprites/container/stonecutter/{recipe,recipe_highlighted,recipe_selected,scroller,scroller_disabled}.png`,
`textures/entity/lead_knot.png`; sounds `block/enderchest/{open,close}.ogg`, `entity/witch/{ambient1-5,hurt1-3,death1-3}.ogg`,
`ui/stonecutter/cut1-2.ogg`, `block/sponge/absorb1-3.ogg`, `entity/bobber/{castfast,retrieve1-3}.ogg`. The 1.12.2 names are to be
confirmed by `--pin`.

### 2.4 Reading modern behaviour: `reference/modern/1.21.7/`
- `tools/scripts/modern_ref.py --version 1.21.7` does these steps:
  1. Reads the launcher's `versions/1.21.7/1.21.7.json`.
  2. Takes the client jar the launcher downloaded. The client jar contains the integrated server, so no server jar is needed.
  3. Fetches `client_mappings` from the URL in that json, checked against its sha1. This is Mojang's published ProGuard file, no
     login; the official launcher never downloads it.
  4. Converts the ProGuard file to Tiny v2 (a small Python step), remaps with Fabric's tiny-remapper, and decompiles with Vineflower.
  5. Writes everything under `reference/modern/1.21.7/{src,mappings,jar}`, gitignored like `reference/`.
- It needs a JDK 21 at `tools/jdk/zulu21`, set up once like zulu8.
- Fallback: 26.1.2 is not obfuscated (its json has no mappings), so Vineflower alone works there. Its behaviour is further from
  1.20.1, so use it only to look things up.
- **Briefs** cite reference lines (`ref 1.21.7 FishingHook.java:412`). The builder copies constants and formulas into
  `bp_ext/<feature>.rs` with the same cite in a comment, and writes **unit tests of those formulas and constants** (inputs → outputs
  computed by hand from the reference).
- No oracle captures from modern jars: a 1.21.7 headless probe is not cheap. The vanilla side is protected by the existing oracle
  suite: every backport is off in `mc-core` defaults, so the goldens stay identical, and the `land.py --full` before each user build
  proves it.
- **Builder tests** for each feature: the feature on (behaviour as the reference says), the feature off (vanilla code path and
  Random draws unchanged, by comparing against a vanilla run of the same fixture), and the flag unset on the client (vanilla prediction).

## 3. Slices (order = priority; S < 1 day, M 1-3 days, L more)

| # | Slice | Items | Size | Needs |
|---|---|---|---|---|
| BP-0 | Foundation: `mc-backports` (ids, manifest, flags), `Shown::Launcher` + Backports pages + master key, `MCRS\|Ext` v2, world stamp, `backport_assets.py` + personal packaging, client resource root + sound fallback, `modern_ref.py` | - | M | user installs 1.21.7, 1.12.2 |
| BP-1 | Fixes | ghast aim, mushroom silk touch, ender chest sounds, witch sounds, hoe speeds, axe on ladders, pet death messages | M | BP-0 |
| BP-2 | Placement | floor/ceiling buttons, buttons and levers on posts, pane/bar posts, minecart stacking, spawn egg on spawner, re-dye wool | M | BP-0 |
| BP-3 | Creative and info | ctrl-pick NBT, modern F3 | M | BP-0 |
| BP-4 | Statistics | more counters + modern screen columns | M-L | BP-0 |
| BP-5 | Mobs and combat | animals follow food, arrow momentum, rod pulls players, explosions drop all | M | BP-0 |
| BP-6 | Sponge | absorb, wet sponge, furnace, nether drying | M | BP-0 |
| BP-7 | Fishing | modern bobber, loot categories, open water, customizable table (+ enchantments if question 5 says yes) | L | BP-0 |
| BP-8 | Leads | 1.21.6 leads, leads on boats | M-L | BP-0 |
| BP-9 | Boats | modern speed, durability, controls, 1.6.4 look | L | BP-0 |
| BP-10 | New-block base + inverted daylight detector | `bp_ext::blocks`, render rows, creative, lang, strip, first id 205 | M | BP-0 |
| BP-11 | Stained glass + panes (+ beacon tint) | ids 201, 202 | M-L | BP-10, BP-2 (pane posts) |
| BP-12 | Wither roses | id 204 | M | BP-10 |
| BP-13 | Observers | id 203 | M-L | BP-10 |
| BP-14 | Stonecutter | id 200, menu, screen | L | BP-10 |

One builder at a time (Sonnet; Opus spec for BP-0, BP-7, BP-9, BP-13), `preland.py --quick`, fast land. Each slice also adds a
section to `docs/extensions/backports/` for the user's decisions about its items.

## 4. What the client must know, per protocol
- No new packets for blocks: ids 200-205 travel in chunk and block-change packets, and item stacks (with NBT) in the vanilla slot packets.
- `MCRS|Ext` v2 flags (2.2).
- `MCRS|Pick` (client → server): `[1][x i32][y i32][z i32][flags u8]` for ctrl-pick with data (BP-3).
- Window type 12 + packet 108 (`button_click`, `mc-core/src/menu.rs:727`) as the "recipe chosen" message (BP-14).
- `MCRS|Vehicle` (client → server): the boat's position and yaw while the client drives it (BP-9, if client authority is kept).
- Packet 39 (attach entity, leash = 1) with a boat as the leashed entity (BP-8). Packet 28 (velocity) to a hooked player (BP-5).
- Packet 200 statistics with the new id ranges (BP-4).

## 5. Items

Columns of each table: **1.6.4 now** (with our code) / **Modern** (reference version) / **Design** / **Assets** / **Setting** (key,
page; launcher-only unless stated) / **Risk** / **Size**. "Strip to" = the vanilla export fallback.

### Fixes (BP-1)

**1. Ghast fireball aim**
| | |
|---|---|
| 1.6.4 now | Aims at `target.minY + height/2 - (ghast.y + height/2)` and spawns at `ghast.y + height/2 + 0.5`, so the shot passes about 0.5 above the target's centre (`mc-core/src/world/nether_mobs.rs:220,239`; ref `GhastEntity.java:110,126`) |
| Modern (1.21.7) | `GhastShootFireballGoal`: `dy = target.getY(0.5) - (0.5 + ghast.getY(0.5))`, the same spawn point |
| Design | Server only: subtract the 0.5 when on. Same Random draws |
| Assets / Setting | none / `bp_ghast_aim` "Ghast Aim Fix", Fixes |
| Risk / Size | Low / S |

**2. Mushroom blocks with silk touch**
| | |
|---|---|
| 1.6.4 now | Silk touch gives item 99/100 with damage 0: `MushroomBlock`'s item has no subtypes (`mining.rs:569` `silk_touch_drop`, default arm), so the placed block is meta 0, pores on every side |
| Modern (1.20.1/1.21.7) | Silk touch gives the cap block (skin on every side) or the stem block. A placed block shows pores where it touches another mushroom block |
| Design | Silk touch drops 99/100 with damage 14 (cap) or 15 (from meta 10/15: stem). With the switch on, the item has subtypes, so placement uses the item damage and the item renders with its meta. Modern per-face pores need six booleans that 1.6.4's metadata cannot hold, so no neighbour pores (noted as a known difference) |
| Assets / Setting | none / `bp_mushroom_silk` "Silk Touch Mushrooms", Fixes |
| Risk / Size | Low / S |

**3. Ender chest sounds**
| | |
|---|---|
| 1.6.4 now | `random.chestopen` / `random.chestclosed`, volume 0.5, pitch `rand*0.1+0.9` (`world/chests.rs:382`; ref `EnderChestBlockEntity.java:24,43`) |
| Modern (1.21.7) | `block.ender_chest.open` / `.close`, same volume and pitch draw |
| Design | Server sends the keys `bp.enderchest.open` / `.close` when on (same Random draws). The client maps them to the files, with fallback `random.chestopen` / `random.chestclosed` |
| Assets / Setting | `index`: `block/enderchest/open.ogg`, `close.ogg` (1.21.7) / `bp_ender_chest_sound` "Ender Chest Sounds", Fixes |
| Risk / Size | Low / S |

**4. Witch sounds**
| | |
|---|---|
| 1.6.4 now | The witch plays `mob.witch.idle` / `.hurt` / `.death` (`world/witch.rs`; ref `WitchEntity.java:53-64`), but 1.6.4's assets have no such files (checked in the legacy index), so witches are silent |
| Modern (1.21.7) | `entity/witch/ambient1-5`, `hurt1-3`, `death1-3` |
| Design | Client only: with the switch on, the sound engine also scans `vendor-private/backports/sound/mob/witch/{idle1-5,hurt1-3,death1-3}.ogg`. No server change |
| Assets / Setting | 11 `index` files (1.21.7) / `bp_witch_sounds` "Witch Sounds", Fixes, `Side::Client`, Live |
| Risk / Size | None / S |

**5. Hoes mine nature blocks fast**
| | |
|---|---|
| 1.6.4 now | `HoeItem` is not a tool: speed 1 on every block, no wear from mining (`mc-core/src/tool_table.rs:719` `tool_for`; `world/tools.rs:237` only tills) |
| Modern (1.21.7) | `mineable/hoe`: leaves, hay, sponge, wet sponge (+ blocks 1.6.4 lacks). Speed by tier: wood 2, stone 4, iron 6, diamond 8, gold 12; 1 durability per block with hardness > 0; Efficiency applies |
| Design | A second `tool_for` table consulted when on, shared by the server and the client's dig prediction (so it needs the client flag, since 1.6.4's server refuses a dig the client finished too early) |
| Assets / Setting | none / `bp_hoe_speed` "Hoe Speeds", Fixes |
| Risk / Size | Low (client/server agreement) / S |

**6. Axe breaks ladders faster**
| | |
|---|---|
| 1.6.4 now | Ladder (65) is `Material.circuits`, not in the axe's list, so speed 1 (`tool_table.rs:719`) |
| Modern (1.21.7) | Ladders are `mineable/axe`: the tier speed |
| Design | Same table as item 5; the client flag again |
| Assets / Setting | none / `bp_axe_ladder` "Axe on Ladders", Fixes |
| Risk / Size | Low / S |

**7. Named pets announce death**
| | |
|---|---|
| 1.6.4 now | Only players get death messages (`mc-core/src/world.rs:336`, keys `world/hazards.rs:46`) |
| Modern (1.20.1/1.21.7) | `TamableAnimal.die`: when `showDeathMessages` is on, the owner (if online) gets the pet's combat-tracker death message, named or not. Named untamed mobs are only logged |
| Design | Server: when a tamed wolf or ocelot dies, the owner gets `death.attack.*` with the pet's name (custom name or "Wolf"). Horses are not `TamableAnimal`s (question 13: include tamed horses?) |
| Assets / Setting | none / `bp_pet_death` "Pet Death Messages", Fixes |
| Risk / Size | Low / S |

### Building (BP-2)

**8. Buttons on top of (and under) blocks**
| | |
|---|---|
| 1.6.4 now | Buttons only on the 4 sides (`world/mining.rs:915` `can_be_placed`, meta from `placement_metadata` `:1182`); meta 1-4 facing + bit 8 pressed |
| Modern (1.13+, 1.21.7) | `face = floor/ceiling/wall`, floor/ceiling buttons turned to the player's facing |
| Design | The unused metas 5, 6 = floor (N-S, E-W axis) and 7, 0 = ceiling (the lever's own scheme). Placement, support check, drop when the support goes, bounding box (`world/redstone_io.rs:150` `button_box`, which arrows also use), strong power into the block below or above, client render bounds |
| Assets / Setting | none / `bp_floor_buttons` "Floor Buttons", Building |
| Risk / Size | Medium (meta 0 is used by vanilla worlds? check that old worlds hold no 0/5-7 buttons; vanilla treats them as unattached) / M |

**9. Buttons and levers on tops of signs and fences**
| | |
|---|---|
| 1.6.4 now | Floor levers need `has_solid_top` (`mining.rs:906`); fences, walls and sign posts have none. Torches already go on fences |
| Modern | Not in Java (the post's top face is not "sturdy"); this is the user's own wish |
| Design | When on, the support check also accepts the top of fences (85, 113), cobblestone walls (139) and sign posts (63); this applies to floor levers and floor buttons (item 8). Breaking the post drops them |
| Assets / Setting | none / `bp_post_mounts` "Buttons on Posts", Building |
| Risk / Size | Low / S |

**10. Glass panes and iron bars: single centre piece**
| | |
|---|---|
| 1.6.4 now | A pane or bar with no neighbours is a full cross, both drawn and solid (`client/src/block_renderer/special.rs:309`, collision `world/entities.rs:1978`) |
| Modern (1.9+, 1.21.7) | A lone pane is a 2 x 2 pixel post, drawn and solid |
| Design | When on and nothing connects: the post (7/16..9/16) for render, collision and ray box, on both client and server, through the client flag. Half panes stay as in 1.6.4 |
| Assets / Setting | none / `bp_pane_post` "Pane Posts", Building (or Fixes) |
| Risk / Size | Low; EXT-CTM pane tiles must still match / S |

**11. Placing minecarts inside each other on a rail**
| | |
|---|---|
| 1.6.4 now | `minecart_item_use_on` places on any rail with no entity check (`world/vehicles.rs:1399`), but the crosshair hits the cart already there, so a click rides the cart instead of placing a new one |
| Modern | The same place code; the clicked cart also catches the ray (question 7: what fails for you?) |
| Design (recommended) | When on, a player holding a minecart item who clicks a cart standing on a rail places a new cart on that rail (the client sends a use-on-block for the rail under the cart) |
| Assets / Setting | none / `bp_cart_stacking` "Minecart Stacking", Building |
| Risk / Size | Low / S |

**12. Spawn egg on a spawner switches its mob**
| | |
|---|---|
| 1.6.4 now | The egg spawns the mob in front of the spawner (`world/spawn_eggs.rs:27` `spawn_egg_item_use_on`) |
| Modern (1.20.1) | Clicking a spawner sets its entity type, sends the block entity update, takes one egg in survival, and spawns nothing |
| Design | Server: set the spawner's `EntityId`, reset `SpawnData`, send packet 132. Check against 1.21.7 whether survival is allowed (question 11) |
| Assets / Setting | none / `bp_egg_spawner` "Spawner Eggs", Building |
| Risk / Size | Low / S |

**13. Dye coloured wool**
| | |
|---|---|
| 1.6.4 now | Recipes dye only **white** wool (`dye + wool:0`, generated `recipe_table.rs`); sheep can already be dyed in the world |
| Modern (1.20) | Any wool (and carpet) + a dye gives that colour |
| Design (if question 1 confirms) | Backport recipes after the vanilla list (`bp_ext/recipes.rs`): any coloured wool + dye, any carpet + dye. 1.6.4 matches the first recipe in list order and the vanilla recipes take white only, so nothing is shadowed |
| Assets / Setting | none / `bp_dye_wool` "Re-dye Wool", Building |
| Risk / Size | None / S |

### Creative and info (BP-3)

**14. Creative ctrl + pick block keeps NBT**
| | |
|---|---|
| 1.6.4 now | Pick gives the plain item (`client/src/pick_block.rs:128`); the client does not even know a chest's contents |
| Modern (1.21.4+, 1.21.7) | Pick is handled by the server (`ServerboundPickItemFromBlockPacket`, `includeData`): with Ctrl in creative the stack carries the block entity's data and a "+NBT" line, and placing it restores the data. Some block types (spawner, command block) restore it only for operators |
| Design | When the server flag is set, the client sends `MCRS\|Pick`. The server builds the stack with `BlockEntityTag` (the block entity's NBT minus x/y/z/id) and lore "(+NBT)", then puts it in the hotbar by the vanilla creative slot rules. `block_item_use_on` (`mining.rs:1693`) applies the tag in creative; command blocks need op |
| Assets / Setting | none / `bp_pick_nbt` "Pick Block Data", Building |
| Risk / Size | Medium (NBT size; a chest full of shulker-like nesting is impossible in 1.6.4) / M |

**15. Modern F3**
| | |
|---|---|
| 1.6.4 now | 1.6.4's debug text (`client/src/debug_info.rs`) |
| Modern (1.21.7 `DebugScreenOverlay`; not 26.x, which reworked it) | Left: version / fps / server tick ms / chunk and entity counts / dimension / XYZ, Block, Chunk / Facing / light / heightmaps / biome / local difficulty / day. Right: Java, memory, CPU, display, GPU, targeted block (name, meta as properties), targeted entity. F3+G chunk borders |
| Design | Client: a second layout behind the switch, filled from data the client already has (1.6.4 block names, meta as `meta=n`); the vanilla layout stays the default with the switch off |
| Assets / Setting | none / `bp_modern_f3` "Modern Debug Screen", **in game too** (Quality of Life), `Side::Client`, Live |
| Risk / Size | None / M |

### Statistics (BP-4)

**16. Modern statistics page and functions**
| | |
|---|---|
| 1.6.4 now | Stats: mined / crafted / used / broken per item, general counters (`mc-core/src/stats.rs`); EXT-STATS screen (`client/src/modern_stats.rs`, `modern_stats_screen`, default on; the user kept it on, 2026-11-25) with no picked-up / dropped / per-mob columns |
| Modern (1.21.7) | Items: mined, broken, crafted, used, picked up, dropped; mobs: killed, killed by; custom: interactions (crafting table, furnace, brewing stand, beacon, dispenser, dropper, hopper), chests / ender chests / trapped chests opened, note blocks played / tuned, flowers potted, records played, items enchanted, cauldron filled / used, bed slept, villager talked / traded, time since death / rest, sneak time, damage dealt / taken / blocked / absorbed, distance per mode |
| Design | The server counts the new statistics and sends them in packet 200 with ids in the new range (2.1). The client stores them as the existing ones (`stats_store.rs`, per world with `stats_per_world`). The screen gets the Picked Up / Dropped columns and a Mobs table; the General tab lists the custom counters with modern wording. `modern_stats_screen` defaults to on |
| Assets / Setting | none / `bp_more_stats` "More Statistics", Gameplay; screen: existing in-game row |
| Risk / Size | Medium (hooks in many places, one counter each) / M-L |

### Mobs and combat (BP-5)

**17. Animals following food better**
| | |
|---|---|
| 1.6.4 now | `TemptGoal`: nearest player within 10 holding the item, path again every tick, stop at 2.5, 100-tick delay after the goal ends (`world/mobs.rs:3443`; oracle test `oracle_tempt.rs`). Foods: cow / sheep / mooshroom wheat; pig carrot + carrot on a stick; chicken wheat seeds only; horses none |
| Modern (1.20.1/1.21.7) | The same range, stop distance and delay. Wider food lists: chicken all seeds (in 1.6.4: wheat, melon, pumpkin); pig carrot, potato (beetroot n/a); horses golden carrot, golden apple; also a better pathfinder |
| Design | Food lists from the reference. The goal's numbers come from the reference read; the pathfinder stays 1.6.4's (question 6: what bothers you in game?) |
| Assets / Setting | none / `bp_tempt` "Animals Follow Food", Gameplay |
| Risk / Size | Low / S-M |

**18. Velocity-based arrow damage**
| | |
|---|---|
| 1.6.4 now | Already: damage = `ceil(speed * damage)` (`world/projectiles.rs:636`). What is missing: the arrow ignores the shooter's own motion (`new_shot_arrow` `:1109`) |
| Modern (1.9+, 1.21.7) | `shootFromRotation` adds the shooter's motion (x, z; y only when airborne), so shooting while running or falling hits harder |
| Design | When on, add the player's per-tick movement as the server sees it (position delta) to the new arrow (question 8: arrows only, or every thrown projectile?) |
| Assets / Setting | none / `bp_arrow_momentum` "Arrow Momentum", Gameplay |
| Risk / Size | Low / S |

**19. Fishing rod pulls players and animals**
| | |
|---|---|
| 1.6.4 now | Reeling adds `d*0.1` (+ lift `sqrt(dist)*0.08`) to the hooked entity (`world/fishing.rs:580`). Animals move; a hooked player's velocity changes only on the server, which never sends it (no `velocityChanged`), so players stay put |
| Modern (1.21.7) | `pullEntity`: `(owner - hook) * 0.1` added. Java players are probably not pulled either (to verify in the reference); Bedrock pulls them |
| Design | When on, use the modern formula and send packet 28 to a hooked player, so the pull reaches them |
| Assets / Setting | none / `bp_rod_pull` "Rod Pulls Players", Gameplay |
| Risk / Size | Low / S |

**20. TNT and creepers drop all blocks**
| | |
|---|---|
| 1.6.4 now | Each destroyed block drops with chance `1 / power` (`world/explosion.rs:535`) |
| Modern (1.21.7) | Game rules `tntExplosionDropDecay` (false: TNT drops all) and `mobExplosionDropDecay` (true: creepers decay); the user wants both to drop all |
| Design | Chance 1.0 for TNT, TNT minecarts and creepers when on (question 9: other explosions too?). The `nextFloat` per drop is still drawn, so the Random stream is unchanged |
| Assets / Setting | none / `bp_explosion_drops` "Explosions Drop All", Gameplay |
| Risk / Size | Item entity count in big blasts (perf layer's item merge helps) / S |

### Sponge (BP-6)

**21. Modern sponge**
| | |
|---|---|
| 1.6.4 now | `SpongeBlock` does nothing (ref `SpongeBlock.java`) |
| Modern (1.20.1/1.21.7) | On placement or a neighbour update: removes water (source + flowing) breadth-first up to distance 6, at most 64 blocks, then becomes a wet sponge (sound `block.sponge.absorb`). A wet sponge dries in a furnace (gives a sponge) and at once when placed in the Nether |
| Design | 19:1 = wet sponge (sponge item gets subtypes when on). Absorb on `onBlockAdded` / neighbour change, a furnace recipe 19:1 → 19:0, Nether drying with `random.fizz` + smoke particles. The wet sprite is a backport sprite with fallback `sponge` |
| Assets / Setting | `sponge_wet.png` (1.12.2, matches 1.6.4's sponge; question 3), `block/sponge/absorb1-3.ogg` (1.21.7) / `bp_sponge` "Modern Sponges", Building |
| Risk / Size | Liquid tick interplay (`world/liquid.rs`) / M |

### Fishing (BP-7)

**22. Modern fishing**
| | |
|---|---|
| 1.6.4 now | Bobber physics, bite chance per tick (better in rain), always one raw fish (`world/fishing.rs:28-600`; ref `FishingBobberEntity.java`) |
| Modern (1.21.7 `FishingHook`) | States flying / hooked / bobbing; buoyancy and bobbing; `timeUntilLured` 100-600 ticks (minus Lure × 100), then the fish's approach with particles, a nibble window, rain and sky modifiers; open-water check (5 x 4 x 5) for treasure; loot fish 85 / junk 10 / treasure 5 with quality × luck; XP 1-6 on a catch |
| Design | Port the modern hook behind the switch: server simulation + the client's bobber prediction (`bobber_client_tick`, via the flag). **Loot**: fish = raw fish (349) only ("no new fish drops"). Junk: modern entries that exist in 1.6.4 (question 5). Treasure: bow, rod (enchanted, 30 levels incl. treasure), enchanted book, name tag, saddle (no nautilus shell). Open water for treasure as modern. **User-customizable chances**: the table is a loot table in `mc-content`'s format (`loot/fishing.json`: category weights + entries), default built in, overridable in `<world>/content` packs and edited by the Studio's Loot page (Studio plan 2.5 already names the fishing hook); until then a `fishing.json` beside `server.properties` |
| Assets / Setting | `entity/bobber/castfast.ogg`, `retrieve1-3.ogg` (1.21.7; fallback `random.bow`) / `bp_fishing` "Modern Fishing", Gameplay |
| Risk / Size | Many Random draws (no vanilla parity needed when on; off must stay vanilla); Luck of the Sea / Lure would add enchantments 61/62 + a "fishing rod" enchant target (and enchanting-rework weights) / L |

### Leads (BP-8)

**23. Modern lead strength and functionality**
| | |
|---|---|
| 1.6.4 now | Leash breaks beyond 10, pulls beyond 6, leash knots on fences, living mobs only (`world/leash.rs:82-316`) |
| Modern (1.21.6/1.21.7) | To read in the reference: elastic pull physics; break distance 12; leads on boats (and between leashed entities); shears cut a lead; sounds `item.lead.tied` / `untied` / `break` |
| Design | Leash state on boats (`BoatEntity` NBT `Leash`, packet 39 with a boat), the new pull and break numbers, shears cutting, the client's leash render from or to a boat. Happy ghast parts are skipped |
| Assets / Setting | lead sounds (1.21.7 index 26; fallback none), `lead_knot.png` only if the user wants the new knot (question 10) / `bp_leads` "Modern Leads", Gameplay |
| Risk / Size | Medium (boats are not `LivingBase`; leash code is living-only) / M-L |

### Boats (BP-9)

**24. Modern boats (speed, durability, controls; 1.6.4 look, no paddles)**
| | |
|---|---|
| 1.6.4 now | The server simulates and the client predicts (`world/boats.rs:115,292`). W goes where the rider looks; the boat breaks into planks + sticks on a fast collision (`boat_take_damage` `:558` and the collision path) |
| Modern (1.21.7 `AbstractBoat`) | A / D turn the boat, W / S forward / back (0.04 / 0.005); water / ice / land friction (ice fast); no break on collision; a punch drops the boat item; a fall > 3 blocks onto land breaks it; the client drives the boat and the server checks the moves |
| Design | Port the modern movement into `bp_ext/boats.rs` for both sides (the client flag). The client drives the boat and sends `MCRS\|Vehicle`; the server accepts within modern's "moved too quickly" bounds. Keep the 1.6.4 model, texture and one passenger (question 10) |
| Assets / Setting | none / `bp_boats` "Modern Boats", Gameplay |
| Risk / Size | High (vehicle authority, interpolation, lag) / L |

### New blocks (BP-10 .. BP-14)

**25. Inverted daylight detectors (BP-10, the pilot for new ids)**
| | |
|---|---|
| 1.6.4 now | Block 151, meta = power, block entity ticks every 20 ticks (`world/redstone_io.rs:502-511`) |
| Modern (1.8+, 1.21.7) | Right-click toggles inverted; inverted output = `15 - (sky light - darkening)` without the sun-angle curve |
| Design | Id 205 (meta = power, same block entity). Right-click swaps 151 ↔ 205 and keeps the block entity; it drops item 151. Client: the detector render with the inverted top sprite. Strip to 151 |
| Assets / Setting | `daylight_detector_inverted_top.png` (1.12.2 or 1.21.7, question 3; fallback a tint of `daylight_detector_top`) / `bp_inverted_detector` "Inverted Detectors", New Blocks |
| Risk / Size | Low; it proves the id pipeline / M with the base |

**26. Stained glass and panes, pre-1.14 textures (BP-11)**
| | |
|---|---|
| 1.6.4 now | None (95 is the locked chest, so 1.7's ids are not free) |
| Modern (1.7; textures 1.12.2) | 16 colours, translucent, drops nothing without silk touch; 8 glass + dye → 8, 6 → 16 panes; panes connect to glass and panes; beacon beam tinted by the glass above |
| Design | Ids 201 / 202, meta = colour, render pass 1 (translucent: chunk mesher's water layer), pane renderer and collision (`PaneBlock` rules + item 10's posts), silk-touch drops (`silk_touch_drop` "PaneBlock" arm already keeps meta), recipes, creative, the client beacon beam colour (1.7 segments). Strip to glass 20 / pane 102. EXT-CTM for stained glass is a follow-up |
| Assets / Setting | 32 textures (1.12.2: `glass_<colour>.png`, `glass_pane_top_<colour>.png`; fallback `tint:<colour>` of `glass` / `glass_pane_top`) / `bp_stained_glass` "Stained Glass", New Blocks |
| Risk / Size | Translucent sorting (1.6.4 sorts no quads; overlapping coloured panes may draw in the wrong order, as water does) / M-L |

**27. Wither roses (BP-12)**
| | |
|---|---|
| 1.6.4 now | None (wither kills drop the mob's loot only, `world/wither.rs`) |
| Modern (1.14+, 1.21.7) | A mob killed by the wither places a wither rose (mob griefing on, air, valid ground) or drops it. Touching one gives Wither (40 ticks; not in creative or peaceful). Plantable on grass, dirt, farmland, netherrack, soul sand; makes black dye |
| Design | Id 204, flower render (cross), entity-inside effect (potion 20), placement rule, drop hook in the death path, recipe → ink sac (351:0), creative. Strip to rose 38 |
| Assets / Setting | `wither_rose.png` (1.21.7) / `bp_wither_rose` "Wither Roses", New Blocks |
| Risk / Size | Low / M |

**28. Observers (BP-13)**
| | |
|---|---|
| 1.6.4 now | None |
| Modern (1.11+; 1.21.7 numbers; 1.12's detection model) | Faces the clicked direction; when the observed block changes it schedules a tick in 2 game ticks, emits strong power 15 out of its back for 2 ticks, and updates the blocks behind it. Recipe 6 cobblestone, 2 redstone, 1 quartz. Pushable |
| Design | Id 203 (meta facing 0-5, bit 8 powered). Detection = any id / meta change at the observed position through the world's block-change notification (like 1.12's `updateObservingBlocksAt`; 1.6.4 has no shape updates and for 1.6.4 blocks the result is the same). Scheduled ticks via `pending_ticks.rs`, redstone source rules (`world/redstone.rs`), piston move, client render by facing. Strip to stone 1 |
| Assets / Setting | `observer_front/back/back_on(lit)/side/top.png` (1.12.2 or 1.21.7, question 3) / `bp_observer` "Observers", New Blocks |
| Risk / Size | Update loops (observer clocks are expected); the notification hook sits on the hottest path (cost check with the perf bench) / M-L |

**29. Stonecutter: classic Bedrock full block, modern UI (BP-14)**
| | |
|---|---|
| 1.6.4 now | None |
| Modern (1.14+ menu, 1.21.7; look: Pocket Edition's full block) | Input slot, a scrollable grid of results (4 x 3 visible), result slot; one input → one result (slabs give 2); `ui.stonecutter.take_result` sound |
| Design | Id 200 (full cube, top / bottom / side / other side textures, no facing). Menu type 12 (input 0, result 1, inventory 2-37, modern shift-click). Recipe chosen by packet 108. Recipe table in code (`bp_ext/stonecutter.rs`, 1.6.4 blocks only): stone → stone bricks, chiseled, stone slab ×2, brick slab ×2, brick stairs; stone bricks → stairs, slab ×2, chiseled; cobblestone → stairs, slab ×2, wall; mossy cobblestone → mossy wall; sandstone → chiseled, smooth, slab ×2, stairs; bricks → stairs, slab ×2; nether brick → stairs, slab ×2; quartz → chiseled, pillar, stairs, slab ×2. Client screen with modern sprites. Crafting recipe: question 2. Strip to stone 1 |
| Assets / Setting | 4 block textures (Bedrock samples, question 2; fallback the vanilla `stone` / `furnace_top`), `gui/container/stonecutter.png` + 5 sprites, `ui/stonecutter/cut1-2.ogg` (1.21.7) / `bp_stonecutter` "Stonecutter", New Blocks |
| Risk / Size | Low (a new menu and screen, both patterns exist) / L |

## 6. Questions for the user (recommendation first)
1. **"Dye coloured wool"**: 1.6.4 already dyes *white* wool with a dye and dyes sheep in the world. Recommended: modern 1.20's rule,
   any coloured wool or carpet + a dye gives that colour. Other options: right-click placed wool with a dye (in-world dyeing, in no
   Java version); 8 wool + 1 dye → 8.
2. **Stonecutter look and recipe**: the classic full-block textures exist only in Bedrock's pack. Recommended: download Mojang's
   official `bedrock-samples` zip once; the tool takes the four textures from it, sha1-checked. Alternatives: the modern Java texture
   on a full block, or our own drawing. Recipe: modern Java's (iron ingot over 3 stone) recommended, or Bedrock's classic 2 x 2 cobblestone.
3. **Pre-1.14 or modern textures** for the observer, the wet sponge and the inverted detector top: recommended **1.12.2** (it matches 1.6.4's art and is installed for stained glass anyway).
4. **Getting the jars**: recommended: start 1.21.7 and 1.12.2 once in the official launcher (it downloads the jars and sounds).
   Alternative: the tool downloads them from the URLs in the launcher's version files (no login). Either way, `modern_ref.py`
   fetches 1.21.7's published mapping file.
5. **Fishing extras**: recommended yes to modern junk (1.6.4 items only) and XP orbs, and yes to Luck of the Sea and Lure (enchantment
   ids 61/62, as 1.7 numbered them), as a second half of BP-7.
6. **Animals following food**: what bothers you in game? Recommended: modern food lists + modern goal numbers; a pathfinder change only if you see them give up on slopes.
7. **Minecart stacking**: 1.6.4 already lets carts share a rail block, but the cart in front catches the click. Recommended: holding
   a minecart, clicking a cart on a rail places a new one there (riding then needs another item in hand).
8. **Arrow damage**: 1.6.4 already scales damage with arrow speed; modern's difference is that the shooter's own motion is added.
   Recommended: that, for arrows only. Alternative: every thrown projectile, as modern.
9. **Explosion drops**: recommended TNT, TNT minecarts and creepers only (as asked). Alternative: every explosion (ghast fireballs, the wither, beds in the Nether).
10. **Boats and leads**: recommended one passenger (as 1.6.4) and the 1.6.4 lead knot texture. Alternatives: two passengers; the new knot.
11. **Spawn egg on a spawner in survival**: recommended allowed (it uses up the egg), as 1.20.1 (to confirm in the reference).
12. **Switch off in a world that already has the blocks**: recommended: they stay and keep working; the switch only stops new ones
    (section 2.1). Alternative: they turn into their vanilla fallback when loaded with the switch off.
13. **Pet death messages for tamed horses** too (modern Java does not): recommended no.
14. **Buttons and levers on signs**: recommended on top of standing signs only. Alternative: also on the sign's face.

## 7. Decision record
The non-obvious choices (fixed ids 200..=231 / 2300..=2399, `Shown::Launcher`, `MCRS|Ext` v2, the asset manifest, 1.21.7 as the
reference, all-off `mc-core` defaults) are in `docs/decisions/pending/backports-plan.md`. The user's answers to section 6 go here, in a
section 8.

## User answers (2026-10-28)

1. Dye wool: like 1.20, crafting only - any coloured wool or carpet + a dye gives that colour; placed wool is not dyed in the world.
2. Stonecutter: `bedrock-samples` full-block textures; recipe iron ingot over 3 stone - as recommended.
3. Observer: 1.13 textures (user 2026-10-29); wet sponge and inverted detector top: 1.12.2.
4. Jars: the asset tool downloads the needed version jars (1.21.7, 1.12.2) from Mojang itself (user-approved; never committed; only the listed files are copied out).
5. Fishing: junk catches, XP orbs, Luck of the Sea and Lure - all yes.
6. Animals following food: they "often just randomly stop following you and don't start refollowing you for a while", lose you easily - match modern's tempt behaviour exactly.
7. Minecarts: the problem is that a second cart can't be placed on a rail where one already stands - allow it like modern.
8. Momentum damage: arrows only.
9. Explosion drops: TNT, TNT minecarts and creepers only.
10. Boats: still only ONE rider - a player OR an animal (mobs can ride boats, as in modern); the old lead knot.
11. Spawn egg on a spawner: allowed in survival, uses up the egg.
12. Switch off in a world that already has the blocks: they stay and keep working; the switch only stops new ones.
13. Pet death messages: tamed horses too, when they are named (named tamed wolves, cats and horses).
14. Buttons and levers on signs: tops only.

## User playtest of v0.6.22 (2026-10-29)

v0.6.22 had BP-0/BP-1 only; the switches of later slices showed in the launcher with no feature behind them yet.
Works: witch + ender chest sounds, hoe speeds, axe on ladders. Notes that bind the later slices:
- **Boats:** must move smoothly and quickly like modern and must NOT break on collision; **keep the 1.6.4 seating
  position** (the player sits oddly at the back today - fix to 1.6.4's seat). **No ice gliding** (user does not want it).
- **Fishing:** add the modern water-particle trail that runs to the bobber before a bite; Luck of the Sea and Lure
  books/enchantments must be obtainable (enchanting table + creative inventory). Hooked-entity bobber rendering must stay
  glued to the entity (incl. mobs bobbing in water); primed TNT can be hooked and pulled (both moved into BP-5).
- **New blocks:** stained glass and the stonecutter must be craftable AND in the creative inventory; the daylight
  sensor inverts on right-click.
- Panes, floor/fence buttons and levers, re-dye wool: in BP-2 (landed after v0.6.22).
