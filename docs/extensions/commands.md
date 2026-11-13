# COMMANDS: the modern command set (extension `modern_commands`)

User roadmap 2026-11-03: "Back port major modern commands such as /summon /locate, and some others. And add the ability to do /give /effect /enchant
etc using the name and not just the id."

- Setting: `modern_commands` (Gameplay / World Rules, default ON, applies with the next world). Server property `modern-commands` (default true, never
  added to the file). Core default (`Net::modern_commands`) is off, so every existing test is the vanilla command set.
- **Off = vanilla.** `/locate`, `/setblock`, `/fill`, `/clone` answer "Unknown command", `/give tester diamond_sword` answers "not a valid number",
  `/summon` is the content-pack form only, `/time query`, `/kill <target>`, `/tp ... yaw pitch`, `/gamerule list` and the new tab completions do not exist.
- No wire change: the commands travel in the chat packet (3), the completions in packet 203. Op levels: 2 for every new command (a command block can run
  them: level <= 2). `/kill` alone stays level 0 (suicide); with a target it needs level 2.
- Code: `crates/mc-server/src/commands/{names,snbt,modern,summon}.rs`, `crates/mc-core/src/world/{summon,locate}.rs`,
  `StructureFeature::locate_start_chunk` (`structure/mod.rs`).

## Names for ids

A name is case insensitive, `minecraft:` is optional, `-` and a space count as `_`. A number keeps meaning the id (tried first).

| Command | Takes a name for | Notes |
|---|---|---|
| `/give <p> <item> [n] [damage]` | item or block | 1.6.4 display names in snake case (`diamond_sword`, `cocoa_beans` = dye:3), modern spellings (`oak_planks`, `cooked_beef`, `leather_helmet`, `red_terracotta`, `iron_block` ...), our backport blocks (`stonecutter`, `observer`, `wither_rose`, `inverted_daylight_detector`, `<colour>_stained_glass[_pane]`, `wet_sponge`) and the custom art items (`easel`, `disc_lathe`, `custom_painting`, `blank_disc`, `custom_disc`). `name:damage` (`wool:14`, `5:2`); the damage argument wins. |
| `/effect <p> <effect> [s] [amp]` | potion effect | modern names (`speed`, `instant_health`, `jump_boost` ...) and the 1.6.4 key words (`movespeed`). Also the modern forms `/effect give <p> <effect> ...` and `/effect clear <p> [effect]`. |
| `/enchant <p> <ench> [level]` | enchantment | the English name in snake case (`sharpness`, `fire_aspect`, `luck_of_the_sea`, `illumination` while its switch is on). |
| `/summon <entity> ...` | entity | see below. |
| `/locate biome <name>` | biome | `plains`, `extreme_hills` (also `mountains`), `swampland` (also `swamp`), `mushroom_island` ... |
| `/setblock`, `/fill`, `/clone` | block | an item name that has a block form maps to it (`oak_door`, `redstone`, `sign`); an item that is no block is refused. |

Tab completion (packet 203) offers the names for: `/give` (arg 2), `/effect` (2), `/enchant` (2), `/summon` (1), `/locate` (1, and 2 after `biome`),
`/setblock` (4), `/fill` (7), `/kill` (1), `/time query` (2); the typed `minecraft:` is kept. The new command names join the first-word completion.

## /summon

`/summon <entity> [x y z] [nbt]`. Entity: `creeper skeleton spider zombie slime ghast zombie_pigman enderman cave_spider silverfish blaze magma_cube
ender_dragon wither bat witch pig sheep cow chicken squid wolf mooshroom snow_golem ocelot iron_golem horse villager item xp_orb tnt falling_block arrow
snowball ender_pearl experience_bottle ender_crystal boat minecart chest_minecart furnace_minecart tnt_minecart spawner_minecart hopper_minecart`
(1.6.4 save ids such as `PigZombie` work too). Coordinates: `~` relative to the sender, an integer is the middle of its block (as `/tp`). Default: the sender.

- Without NBT a mob is made like a spawn egg's (initialized: a skeleton's bow, a sheep's colour, a spider jockey).
- With NBT (`{CustomName:"Bob",Health:30,Riding:{id:horse},Passengers:[{id:skeleton}],Item:{id:"diamond",Count:3}}`; keys bare or quoted, strings
  quoted, suffixes `b s l f d`, `true`/`false` = bytes, lists, `[I;1,2]`): the entity is built, written to NBT, the tags are merged over its own (a
  number of another type is converted: `Health:5` into the short/float the mob has), and read back. No `initialize` then, as in modern Minecraft.
  `Health` also sets `HealF`. `Item.id` may be a name. `Riding` makes a new vehicle at the same spot and mounts the entity; `Passengers` mounts new ones on it.
- Not supported: `NoAI` (1.6.4 has no such flag), `Silent`, `NoGravity` (kept as unknown tags, no effect), lightning bolts, paintings, item frames.
- A name with a `pack:` that is no entity goes to the content-pack variants (ST-5) as before.

## /locate

`/locate <structure>`, `/locate structure <name>`, `/locate biome <name>`. Structures: `village stronghold mineshaft fortress temple desert_pyramid
jungle_temple witch_hut` (`temple` = any of the three). Prints `The nearest village is at [X, ~, Z] (N blocks away). Teleport: /tp @s X ~ Z`
(1.6.4 chat has no click events; the stronghold has its y). Search: structures 100 chunks (1600 blocks) from the sender, found from the seed by the
generator's start-chunk rule without generating chunks (a world whose generator changed answers where the generator would put it now); the stronghold
is vanilla's `findNearestPosition` (eye of ender). Fortresses are found in the Nether only, the others in the overworld. Biomes: 2048 blocks, 4 x 4
cells, nearest first. The world's Random is left untouched. Not found: "Could not find a village within 1600 blocks". Structures of content packs
(ST-4) have no locator yet.

## Other commands

| Command | What |
|---|---|
| `/setblock <x y z> <block> [data] [replace\|destroy\|keep]` | `~` relative; `destroy` = `replace` (no drops). Refuses unloaded spots and spots outside the world's height. |
| `/fill <x1 y1 z1> <x2 y2 z2> <block> [data] [replace [filter [data]]\|destroy\|keep\|hollow\|outline]` | at most 32768 blocks per call. |
| `/clone <x1 y1 z1> <x2 y2 z2> <x y z> [replace\|masked] [normal\|force\|move]` | at most 32768 blocks; block entities (chest contents, signs) are copied; overlap needs `force` or `move`; `filtered` is not there. |
| `/kill [target]` | target: a player name, `@a @p @r`, `@s`, `@e[type=,r=,rm=,c=,name=,x=,y=,z=]` (`!` negates `type` and `name`; `c<0` takes the farthest; without `type` the players are skipped). Mobs die as with out-of-world damage (drops, animation), other entities are removed. |
| `/time query <daytime\|gametime\|day>`, `/time set noon\|midnight` | `day` and `night` keep 1.6.4's values (0 and 12500). |
| `/gamerule list` | every rule with its value (`/gamerule` alone lists the names, as in 1.6.4). |
| `/tp [target] x y z yaw pitch`, `/tp [target] x y z facing x y z\|<player>` | `~` relative angles; pitch clamped to -90..90. |

Already in 1.6.4 and so unchanged: `/weather <clear\|rain\|thunder> [seconds]`. `/help` lists the vanilla commands only.

## CMD-SUGGEST: the suggestion popup (client option `command_suggestions`, QoL / Controls, default on, live)

User 2026-11-06: "Modern command suggestions: while typing a command, a popup lists the matching commands / arguments (players, coordinates,
block / item ids, options), Tab completes - like modern Minecraft". While the chat line starts with `/` a popup above the input lists the candidates
for the word before the cursor and a grey usage line of the rest of the command. Up / Down select, Tab inserts the selected one (Tab again cycles),
Escape closes the popup before the screen. Plain chat keeps vanilla's player-name Tab; the option off is vanilla's Tab everywhere.

- Wire: channel `MCRS|Sugg` (`mc_net::suggest_channel`; COMPAT 25): the client lists it in REGISTER, the server says Hello and answers each request
  (seq, the line up to the cursor, the looked-at block) with the start of the word, the usage and the candidates (kind + text + detail). A server
  without it gets packet 203's plain list and a text-only popup.
- Server (`commands/suggest.rs`): the argument forms of each command; only commands the player may run; extension commands only while on; names for
  ids only with `modern_commands`. Packet 203's answers are unchanged.
- Client: `chat_suggest.rs` (the state machine and the drawing), `chat.rs` (keys). Requests are debounced (one tick) and only the newest answer counts.
- Modern look (user 2026-11-12, "it should have that full preview setup"): the answer also carries the line's *marks* (appended to the `MCRS|Sugg`
  answer, COMPAT 29; a server without them leaves the line plain): the colour class of each word, the first invalid word and the error text. The
  client colours the arguments (aqua, yellow, green, light purple, gold) and the invalid word and the rest red, greys the selected candidate's
  remainder after the cursor, shows the red error ("Unknown command", "Expected integer", "Unknown item") above the input when nothing is to
  suggest, the usage in a box above the list, a dashed edge when the list scrolls, and takes the mouse (hover selects, click inserts, wheel
  scrolls). The server validates words against the same form table and the command registry (a command the player may not run, or whose
  extension is off, is "Unknown command").
- Decisions and details: `docs/decisions/pending/cmd-suggest.md`.
