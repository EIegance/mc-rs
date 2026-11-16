# Playtest 1115 misc (M2, M4, M5, M7)

Decisions made where the brief left room (user may overrule):

- **M2 /locate [Teleport]**: 1.6.4 chat has no click events, so ours: the chat JSON of `Tx::Click` carries `clickEvent`
  (`run_command`, `/tp @s x y z`) on a green `[Teleport]`; the client's `net_client::text` turns it into private-use markers that
  `ChatGui::add_message_with_id` strips (the word stays clickable on every wrapped line). Click works while the chat screen is open
  (like the chat links); `run_command` sends the line and closes the chat, `suggest_command` fills the input. Only a player source that
  may `/tp` (op level 2) gets the button; console / rcon / command blocks / others keep the old text line ("... Teleport: /tp @s x y z").
  Other ops still get the unchanged "[Player: ...]" notice. The y of the command stays `~` (as the text hint was) except the stronghold's:
  the target chunk is not loaded at `/locate` time and generating it would change the world.
- **M4 doWeatherCycle**: gated by the existing `modern_commands` extension (no new setting; modern rule name, same switch as the other modern
  commands): hidden from `/gamerule` / level.dat until set when the extension is off (a world saved with the rule false does not freeze the weather
  with the extension off). False: rain / thunder timers stand still and never flip, strength still eases to the current state, sleeping through
  the night does not clear weather, `/weather` and `/toggledownfall` still change it.
- **M5 F3 day counter**: no new level-data field: the world's age (`level.dat` `Time`, ticks the world has run: it runs only while the server /
  single-player world ticks and no `/time` command touches it, only `day_time`) is the counter; the F3 "Day N" is `age / 24000`. Same value for
  old worlds (their age is their time invested). Client-only row `f3_day_counter` (Quality of Life, default on, live); off: the vanilla
  time-of-day count. No packet, no COMPAT bump.
- **M7 Tab**: the delay was the round trip (request at the next client tick, server answer, applied at the next client tick) plus a 1-tick
  debounce, whenever Tab came before the answer for the latest keystroke. Now: requests go out in the same tick the line changes
  (`DEBOUNCE_TICKS` 0, prefetch), and a Tab on a line that only grew within the same word is completed instantly from the last server answer
  narrowed by prefix (permission-aware: the list is the server's). Another word / deleted char / no match: asks the server as before.
