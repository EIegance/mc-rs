## D-pending: Command Suggestions (`command_suggestions`, QoL, not vanilla; QUEUE CMD-SUGGEST)

**What.** While the chat line starts with `/`, a popup above the input lists the candidates for the word before the cursor (command names, then
the argument's players / `~ ~ ~` and the looked-at block's coordinates / block-item-entity-effect-enchantment-biome names / enum options /
sub-commands) and a grey usage line of the rest of the command. Up / Down select, Tab inserts (Tab again cycles), Escape closes the popup first.
Plain chat (no `/`) and the option off keep vanilla's player-name Tab.

**Wire.** New channel `MCRS|Sugg` (`mc_net::suggest_channel`, versioned): the client lists it in its REGISTER, the server answers Hello, then one
`Answer` per `Request` (seq; the client uses only the newest; the request carries the looked-at block). `COMPAT` 24 -> 25. A server without the
channel (or no Hello) gets packet 203 with the line, one request in flight, and the client builds a text-only popup (no usage, no coordinates).

**Server.** `commands/suggest.rs`: a form table per command (the alternatives of its usage), so the candidates and the usage come from the words
typed before. Only commands the player may run (`command_can_use`, same as `/help`); the extension commands (`locate setblock fill clone summon`
with `modern_commands`, `art` with Custom Art, `mobdifficulty` with DMD, `worldgen`, `setworldspawn`) show while their extension is on. Names (items,
effects, ...) are offered only with `modern_commands` (without it the commands take ids; the usage still shows). `/scoreboard` keeps the vanilla
suggestions (no form table). Packet 203's answers are unchanged.

**Decisions made (spec silent).**
- The REGISTER lists `MCRS|Sugg` only when the option is on at login; toggling it on later falls back to packet 203 until the next login (live otherwise).
- The popup has no mouse selection; Esc in the bed screen still leaves the bed (the sleep screen takes it first).
- Matching is prefix first, then names with a `_word` that starts with the typed text (`sword` finds `diamond_sword`); 200 candidates at most, 10 rows shown.
- A position argument offers `~ ~ ~` and `x y z` of the looked-at block as a triple at the first coordinate, then `~` / the block's single coordinate.
- Tab inserts without a trailing space (as modern Minecraft); a Tab pressed before the answer arrives sends the request at once and applies when it comes.
- A flood guard on the server: at most 4 requests per player per tick.
- No server setting (the user: "respects nothing new"); single-player uses the same channel through the integrated server.

**Modern look (2026-11-12) decisions.** Marks ride at the end of the VERSION 1 answer (an old client stops reading after the items; an old
server sends none, the client then shows the plain popup): no version kick. Argument colours as modern (aqua, yellow, green, light purple, gold;
keywords stay white); the invalid word and all after it red. A word still being typed is red only when it has no candidates and cannot become a
number. Names are validated only with `modern_commands` (ids otherwise). The list stays top-down (first candidate on top). The mouse selects only
when it moves; the wheel over the list scrolls it, elsewhere the chat. Player names are not validated (they may be offline). Scenes:
`gui_chat_suggest_error.txt`, `gui_chat_suggest_usage.txt`.

**Not done.** No Vulkan/GL drawing path of its own (the popup is plain GUI fills and text). Scene check: `tools/screens/scenes/gui_chat_suggest.txt` (Rust only).
