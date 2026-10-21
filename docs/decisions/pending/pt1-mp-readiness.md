## D-pending: mc_serve multiplayer playtest readiness (PT1)

**What.** `mc_serve` checked for the big multi-client playtest (2026-10-21) with bots (12 at once, 25 min, nether portals, deaths,
quits, frozen clients, random packets) and with the Rust client + the original client + bots together. Blockers found and fixed:
1. **A kicked, banned or "stop"-ped original client crashed** (NPE in its world tick): the socket layer sent the removal's chunk unloads
   and the player's own "left the game" after the 255. `closed_at` (the point where the connection closed, `NetworkManager.serverShutdown`)
   was only honoured by the integrated server's pipe; `netio::write_out_net` now cuts the departed player's outbox there.
   Test: `crash_safety` asserts nothing follows the kick.
2. **Server panic "an attacker of that kind is not ported: None"** (`World::attacker_name`, a monster hitting a player, soak minute 13):
   `monster_try_damage` now names the attacker from itself (`acting_names`, as thorns does) and `attacker_name` also looks at ghosts.
   Same name wherever the entity was found before.
3. **Server panic "a connected player"** (`tracker_update_player`, minute 24, right after a bot left): a viewer without a connection is
   skipped (the original's closed handler changes nothing anyone sees). Not reproduced in a unit test (a dead quitter whose body moves
   passes without the fix); the guard sits at the panic site.
4. `stop` kicks everybody with "Server closed" (`onServerClosed`) after saving; before, the sockets were just dropped.
Added: `MC_TICKSTAT=SECONDS` (tick mean/p95/max, slow ticks >= 500 ms with tick % 900, players, memory), `mc_bot --portal --churn --fuzz`,
`tools/scripts/soak_serve.py` (admin checks incl. restart, soak, fuzz, reload; `vm` runs it on the VM), `check_mixed_clients.py`.
HOSTING.md rewritten for the admin commands (the "no whitelist" text was stale; they were ported).

**Vanilla, kept.** `whitelist add Steve` stores the name as typed, the login check lower-cases it, so it never matches until
`whitelist reload` / restart (no `toLowerCase` in `PlayerManager.addToWhitelist`). The soak asserts it. Type names in lower case.

**Open.** The 900-tick autosave writes whole region files on the tick thread (PERF.md item 8): hitches of 0.7 s (9 min) to 3 s (25 min,
12 players spread over +-400 blocks, VM under other load), every 45 s, growing with the explored area. Async region IO is the fix; not
done. A panic outside a packet handler still ends the server (crash report, save, exit 1), as vanilla's tick loop does.

**Alternatives.** Catching panics of the whole tick: rejected (state after a half-run tick is not trustworthy; vanilla stops too).

**Evidence.** Final soak and numbers: see the slice report; `U:/mcwt/reports/pt1-*.txt`.
