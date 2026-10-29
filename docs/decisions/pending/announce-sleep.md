## D-pending: announceSleep gamerule (EXT-SLEEP, chat when a player sleeps)

Brief (user 2026-10-28): a gamerule `announceSleep`, default true, that announces in chat when a player gets into a bed and how
many players are asleep, "just like the legacy console editions, same writing".

Wording research (not fully confirmed):
- Could NOT confirm the exact Legacy Console Edition (Xbox 360 / PS3) chat text. The Minecraft Wiki pages (minecraft.fandom.com
  Bed, Loading tips; minecraftbedrock-archive Sleeping; minecraft.wiki Bed) returned no LCE sleep chat line (fandom answered 402).
  Sources read: https://minecraft.wiki/w/Bed , https://minecraft.fandom.com/wiki/Loading_tips (Xbox-era tip: "all players in a
  multiplayer game need to sleep in beds at the same time"), https://www.spigotmc.org/resources/sleepmessage.91191/ (a plugin that
  imitates the Xbox 360 chat alert "that a player is sleeping in a bed"; its wording is not Mojang's).
- Line 1 used: `<name> is sleeping in a bed.` (the most-cited form; the console line is the sleeper's name + "is sleeping in a bed").
- Line 2 used: `<n>/<m> players are sleeping. To skip to dawn, all players need to sleep in beds at the same time.` The count part
  is our addition; the sentence after it follows the wiki's Xbox-era wording. Replace with the LCE string once confirmed (in
  `crates/mc-server/src/tracker.rs`, the `SleepAnnounce` arm, and the test helper `sleep_lines`).
- Leave-bed message: none sent (no LCE line found).

Decisions:
- Plain literal chat text (`Tx::lit`), not a translation key: a new key would need a lang entry the client does not ship.
- The rule is the switch: no registry row (vanilla gamerules have none). Default true per the user; read with `get_bool`, so a
  level.dat without the rule reads true (`UNWRITTEN_DEFAULTS` in game_rules.rs: the rule is in level.dat only once set, so a fresh level.dat has no key, as vanilla).
- Counts: all `player_ids` (the overworld's players, as `updatePlayersSleepingStatus`); the sleeper counts as asleep.
- Sent to every player through `broadcast_message` (console too), after the vanilla Sleep packets.
- Oracle harness (`tests/common/mod.rs`) sets the rule off and hides it (`GameRules::hide`): the goldens are vanilla servers, which
  have no such rule, so their `/gamerule` list and tab completion must not show it. In play the list shows it (user's spec).
