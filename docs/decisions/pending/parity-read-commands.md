# Parity reading audit: server commands and chat (2026-11-11, read-only)

Scope: `crates/mc-server/src/commands/` (registry, parsers, selector, every 1.6.4 command), `chat.rs` (packet 3), the command-block
run path and packet 203 completion, against `reference/src/server/net/minecraft/server/command/**`, `CommandManager`,
`CommandRegistry`, `TargetSelector`, `PlayerManager.getMatching`, `ServerPlayNetworkHandler.handleChatMessage`. Every extension OFF.
No cargo, no oracle run; every row needs a probe before any fix (parity lane, `docs/ref/PARITY.md`).

Note: `/summon` and `/setblock` do not exist in 1.6.4 (no `SummonCommand` in the jar; both arrived in 1.7.2) and `/give` takes no NBT
(a 5th argument is ignored), so "bad NBT" has no vanilla path: the only NBT the commands read is an item's `ench` list (row 7).

## Coverage found (oracle suites, `oracle/java/server-src/oracle/Scenario*.java`)
- Well covered: `cmds`..`cmds7`, `cov3ccmd` (every vanilla command with good and bad arguments: usage, num.invalid / tooSmall /
  tooBig, unknown players, selectors `@p @a @r @e @f` with `x y z r rm l lm m c name team score_` and `!`, `c=-1/0/2`), `cmdblock`
  1-2 (command blocks, success count, output rule), `sboard` 1-4 + `leftscore` (scoreboard), `spread` + `np7spread`
  (spreadplayers), `portal2pcmd`, `tpfar` (teleports 500-1500 blocks), `nbtfuzz`.
- Thin or none: commands whose names are not vanilla (row 1); RCON / console with nobody online; Unicode digits, hex floats and
  non-ASCII names; extreme coordinates (y has no range in `/tp` and `/playsound`; `/spreadplayers` max range up to `Double.MAX_VALUE`).

## Suspected mismatches (crash class first)

| # | Rust | Java | What differs | How a player notices | Conf. | Probe |
|---|------|------|--------------|----------------------|-------|-------|
| 1 | `commands/mod.rs:208` (`Registry::get` falls back to `EXTENSION_COMMANDS`; only `MODERN_ONLY` is filtered at `:409`), `player.rs:457 cmd_setworldspawn`, `summon.rs:41-72`, `dmd.rs:39`, `worldgen.rs:17`, `art.rs:10`, `mod.rs:428` (`/art mine` skips the permission check) | `CommandRegistry.run`: `commandsByName.get(name) == null` -> `CommandNotFoundException`, success 0; `HelpCommand.run` -> notFound | With every extension off, `/setworldspawn` fully works (moves the overworld spawn, packet 6 to all, save), `/summon X` answers a literal usage / "no variant" line, `/mobdifficulty`, `/worldgen`, `/art` answer "... is off"; all return Ok, so the success count is 1. Non-ops get `commands.generic.permission` (or the `/art mine` answer) instead of "Unknown command"; `/help summon` prints a usage key. Breaks hard rule 3 for `/setworldspawn` (PT3, decided before phase 2, no setting). | A command block holding a 1.7-style `/summon Pig ~ ~1 ~` or `/setworldspawn` lights its comparator (vanilla: 0); `/setworldspawn` in a block moves the world spawn. | high | `cmdblock3`: blocks with `/summon Pig`, `/summon Pig ~ ~1 ~`, `/setworldspawn`, `/art mine`, `/mobdifficulty`, `/worldgen status` + comparator each; chat the same lines as op and non-op; `/help summon`, `/help setworldspawn`. |
| 2 | `selector.rs:236-241` (`@r`: `list?` and `count < 0` -> None), `mod.rs:434` (`select(..).unwrap_or_default()` in the selector loop), `mod.rs:640-645` (`parse_player`), `mod.rs:658-661` (`parse_text`) | `TargetSelector.select`: `Collections.shuffle(null)` (nobody online) is an NPE, `subList(0, c<0)` an `IllegalArgumentException`; `@f[c=2]` passes `matchesMultiple` and `select` returns null -> NPE in the `for` loop; all end as `commands.generic.exception` | Rust is silent (selector loop) or says `commands.generic.player.notFound` (`/say`, `/tell`, `parsePlayer`). | Console/RCON/op chat: `/say @r[c=-1]`, `/tell @r[c=-1] hi`, `/tell @f[c=2] hi`, `/gamemode 1 @r[c=-1]`, and `/say @r` from the console with nobody online show "An unknown error occurred..." in vanilla, "That player cannot be found" or nothing in Rust. Success counts are 0 on both. | high | Extend `cmds`: the five lines above as a player (players online), plus RCON `say @r` before anyone joins. |
| 3 | `jv.rs:86 double_to_string` (shortest round-trip digits) | `Double.toString` of Java 8 (FloatingDecimal, JDK-4511638: not always shortest) | Printed doubles can differ: `Double.MIN_VALUE` is "4.9E-324" in Java, "5.0E-324" in Rust; some large values get extra digits in Java (`2.82879384806159008E17`). Used by `commands.tp.success.coordinates`, every `double.tooSmall/tooBig`, `parseCoordinate` errors, spreadplayers texts. | Only with odd numbers typed by hand (`/tp probe 2.82879384806159E17 64 0` -> tooBig text). | medium | `/tp probe 2.82879384806159E17 64 0`, `/tp probe 8.41E21 64 0`, `/tp probe 0.5 4.9E-324 0.5`, `/playsound random.pop probe 0 0 0 3.4028235E39`; compare the chat JSON. |
| 4 | `jv.rs:62 parse_int` (`str::parse`, ASCII digits only; the comment admits it) | `Integer.parseInt` uses `Character.digit`: fullwidth, Arabic-Indic, Devanagari ... digits count | `/time set １０００`, `/xp ５ probe`, `/give probe ２６４` work in vanilla, are `commands.generic.num.invalid` in Rust (chat allows these characters). Selector values cannot carry them (the pattern is ASCII `\w`). | IME users (CJK fullwidth digits). | high | The three lines above plus `/effect probe １ ５`. |
| 5 | `jv.rs:68-83 parse_double` (character filter rejects `x`, `p`) | `Double.parseDouble` accepts hex floating literals (`0x1p8`, `0x1.8p1d`) | `/tp probe 0x1p8 64 0` teleports in vanilla (x = 256, no +0.5: no '.'), "Invalid number" in Rust. | Practically never. | high | `/tp probe 0x1p8 64 0`, `/tp probe 0x1.8p1 64 0`, `/spreadplayers 0x1p8 0 5 20 false probe`. |
| 6 | `mod.rs:325 find_player`, `selector.rs:292/299` (`name=` / `team=`), `basic.rs:95-106/171-178` (mode and difficulty words), scoreboard `eq_ignore_ascii_case` | `String.equalsIgnoreCase` (per UTF-16 char, `Character.toUpperCase/toLowerCase`) | Non-ASCII case pairs: a player "Émile" is found by `/tell émile hi` in vanilla, not in Rust; `/gamemode ſurvival` (long s) and the Kelvin sign also fold in Java. `weather` uses `to_lowercase` (multi-char folds differ, e.g. U+0130). | Servers with non-ASCII offline names (if the login accepts them: check `handleLogin`'s name rule). | medium | Log in "Émile" and "ÄBC"; `/tell émile hi`, `/gamemode 1 äbc`, `/say @a[name=ÉMILE]`, `/gamemode ſurvival`. |
| 7 | `player.rs:391-406` (enchant: a non-list `ench`, a non-short `id`, an id < 0 or > 255 are skipped / read as 0) | `EnchantCommand.run`: `getList` / `getShort` throw `CrashException` (ClassCastException) and `Enchantment.BY_ID[id]` throws AIOOBE -> `commands.generic.exception`, nothing enchanted | Rust enchants the item anyway (or reports `cantCombine` against Protection for a non-short id 0). | Only items with crafted NBT (creative inventory packet 107, edited worlds). | high | Creative probe sends a sword with `ench:[{id:-1s,lvl:1s}]`, one with `{id:5,lvl:1}` (int id), one with `ench:"x"`; then `/enchant probe 16`. |
| 8 | `admin.rs:545, 596, 651` (`chars().count() > 1`) | `KickCommand` / `BanIpCommand` / `PardonIpCommand`: `args[0].length() > 1` (UTF-16 units) | A single supplementary character (an emoji) is 2 units in Java: vanilla goes on (player not found / `banip.invalid`), Rust prints the usage. | Never in play. | high | `/kick 😀`, `/ban-ip 😀`, `/pardon-ip 😀`. |
| 9 | `selector.rs:306-308` (`pos.0 - bx` etc. plain `i32` subtraction) | `Vec3i.squaredDistanceTo`: int subtraction wraps | `@a[x=2147483647,r=1]` with a player at negative x overflows: wraps in release/dist (`overflow-checks = false`, same as Java) but panics under the `checked` and dev profiles (tests, fuzzers). Fix idea: `wrapping_sub`. | Test runs only. | high | Unit test or `cmds` line `/say @a[x=2147483647,y=0,z=0,r=1]` with probe at x < 0. |
| 10 | `player.rs:226-240` (`/tp` y via `parse_coordinate(.., 0, 0)`: no range), `player.rs:533` (playsound y), `spread.rs` (max range up to `Double.MAX_VALUE`, piles at x = +-1e308) | Java survives: `MathHelper.floor` and `(int)` saturate, `World.getBlockId` / chunk lookups bound-check, entity sections clamp the chunk y | Crash candidate, not traced: after `/tp probe 0 1e300 0`, `/tp probe 0 -1e300 0` or a spread far outside +-30M, the player tick, entity sections, chunk tracking, `far_tick` / `lod_tick` / `proto2_tick` (lib.rs:1245-1248) and collision loops run with saturated block coordinates; any `as usize` index or `x + r` loop bound there could panic in Rust. | A server crash/kick from one op command. | low | `tpextreme`: `/tp probe 0 1e300 0`, `-1e300`, `1e10`, `/tp probe 3e7 64 3e7` boundary, `/spreadplayers 0 0 1 1e300 false probe`; run 100 ticks each, record position packets and the kick reason. |

## Read and found matching
11. `CommandRegistry.run` (`mod.rs:401`): `String.trim` (chars <= U+0020), one leading `/`, `split(" ")` dropping trailing empties,
    selector index before the permission check, the selector loop (each CommandException shown alone, IncorrectUsage unwrapped,
    a Throwable aborts and keeps the partial count), exception classes -> `commands.generic.usage` / plain / `exception`.
12. Permissions (`mod.rs:247`): player = op and `op_level >= level` except `tell/help/me`, `seed` on a non-dedicated server and
    `SeedCommand.canUse` in single player; command block `level <= 2`; console/RCON always; `isOp` (ops list, single-player cheats
    owner, `allowCommands`); ban commands' `isEnabled` gate gives the same red permission line.
13. `CommandManager.sendSuccess` (`mod.rs:371`): other ops get gray italic `chat.type.admin`, `commandBlockOutput` read live, the
    console logs unless it is the sender, flag 1 skips the feedback; command blocks swallow `sendMessage`.
14. Parsers: `parseInt` ranges and messages, `parseDouble` finite check with trailing `f/d`, `parseCoordinate` (`~` relative,
    +0.5 only for absolute numbers without '.', NaN centre for spreadplayers, `min == max == 0` = unchecked), `parseBoolean`,
    `asPlayer` text, `parsePlayer` (one-player selector, then name), `parsePlayerName`, `parseText` with selector expansion.
15. `TargetSelector` (`selector.rs`): the pattern with `@f`, `\G` positional `x,y,z,r` then `key=value` parsing (empty match stop),
    `MathHelper.parseInt` defaults, `rm/r/x/y/z` -> same-world filter, float squared distance vs `r*r` (wrapping), name/team `!`,
    team "" for none, score checks after name/team/distance with `getScore` creating entries in `HashMap` order, `_min`, game mode,
    `lm/l`, stable distance sort, reverse for `c < 0`, `abs(c)` truncation, `@a` = all, `@r` shuffle with an unpinned Random.
16. Commands: time (set/add on overworld data, day 0 / night 12500), gamemode (+ fallDistance 0, self vs other text, mode range
    0..2), defaultgamemode (+ force-gamemode loop; integrated vs dedicated storage), difficulty words/0..3, weather (the
    `new Random().nextInt(600)` draw happens even with a duration; times set before the kind check), toggledownfall (rainTime 1 +
    thundering), kill (`OUT_OF_WORLD`, `Float.MAX_VALUE`), seed, help (sorted, 7 per page, number errors -> usage of a command
    name), tell/w/msg (sameTarget, selectors only for non-players), say (empty first arg -> usage), me, gamerule (TreeMap names,
    `a = b`, norule via sendSuccess), testfor (command blocks only), xp (`L` suffix, `*= -1` of MIN_VALUE, withdraw usage),
    tp (arity 1-5, notSameDimension, dismount, 5 args = silent success), give (AIOOBE text at >= 32000, notFound, count 1..64,
    negative damage -> 0, server-side `Item.getDisplayName` table), effect (ids 1..23 else notFound, instant durations, 0 seconds
    removes, clear), enchant (noItem -> notFound -> cantEnchant -> level range -> cantCombine order), spawnpoint (0..256 y in
    vanilla bounds), clear (items, armour, cursor; update + `use()` in survival), playsound (block-pos origin, far branch at 2
    blocks, `(int)(pitch*63F)` clamp, volume range `Float.MAX_VALUE`), scoreboard (objective/team name 16 and display 32 limits,
    wrongType list, readOnly, colour NPE path, join/leave/empty), spreadplayers, op/deop (lowercase), ban/ban-ip/pardon/
    pardon-ip/banlist, kick, list, whitelist (case kept on add), save-all/off/on, setidletimeout, stop, publish, debug (the report
    has no profile dump and a fixed witty comment: known, NOT_PORTED).
17. Command blocks: `areCommandBlocksEnabled` gate, `MC|AdvCdm` (op level 2 + creative, 256-char string, success / notAllowed /
    notEnabled lines), success count = runs (comparator), name "@" or custom.
18. Tab completion (packet 203): command names in `HashMap` order filtered by `canUse` with "/" only when the line has no space,
    per-command `getSuggestions` arities (tp/spawnpoint 1-2, xp 2, me/tell any, say/kick/ban >= 1, op excludes ops, deop/pardon/
    pardon-ip lists, whitelist add from saved players), no `canUse` check for argument suggestions, plain chat completes names.
    The `MCRS|Sugg` channel (CMD-SUGGEST) is separate and leaves packet 203 alone.
19. Chat (`chat.rs:68`): visibility 2 refuses everything, 1 refuses plain chat but not commands, `updateLastActionTime` unless
    hidden, > 100 UTF-16 units -> kick, `normalizeSpace` (commons-lang3 regex = one space per whitespace run), `isValidChatChar`
    (>= 32, not 167), `chat.type.text` with the team display name, +20 cooldown and > 200 kick for non-ops, a self-kick by command.
