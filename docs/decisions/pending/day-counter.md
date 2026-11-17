# day-counter: F3 day = time with players online (user 2026-11-16)

- Counter: `World::played_ticks` (overworld). Advances each tick only while `played_active` (the server sets it from "any player connected, any dimension"). Single player: the player is always connected while the world ticks, so it runs unpaused.
- A slept-through night adds the skipped ticks (`tick_server` night skip, only with doDaylightCycle on). `/time set|add` change only `day_time`, never the counter.
- Storage: `data/mcrs_played.dat` (gzip NBT `{version:1, PlayedTicks:long}`), written with every save. level.dat stays the vanilla file (the oracle compares it). Missing/unreadable file = start from the world's age (`time`), so old worlds keep their count; a new world starts at 0.
- Wire: new channel `MCRS|Day` (`mc_net::day_channel`, 9 bytes), gated like Spec/Dust (`CH_DAY`): sent once a second with the time sync, at login / dimension change / respawn, and on a late REGISTER. A client without it (vanilla server) shows the world age as before. COMPAT 38 -> 39.
- F3 line unchanged: `Day = played / 24000` (no +1; it never had one). Setting `f3_day_counter` (client, default on) still switches to the time of day; only its hint text changed.
- Decision: no separate server switch (it changes no gameplay and sends nothing to a client that did not list the channel).
- Not tested: a live two-client session; unit tests drive `Server::tick`.
