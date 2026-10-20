## D-pending: COV3c - the server shell (respawn, netio, commands) covered by three probes

**What.** Three multi-case probes, each compared against the original, closing the uncovered blocks of `COVERAGE_MEASURED.md` section H:
- `cov3crsp` (`ScenarioCov3crsp`, 640 ticks, `oracle_cov3crsp.rs`): one player sleeps in a bed (real `wakeUp`: spawn point, not forced), then ten
  `/kill` + respawn rounds: bed intact, bed gone (game event 0), forced `/spawnpoint` on a free cell / solid cell / water / a cell with a block over
  it, a bed enclosed by stone, an open bed facing west, the same free cell again, no command. Player save data (`pnbt`: SpawnX/Y/Z/SpawnForced)
  compared every tick. Covers `respawn.rs` `loadSpawnPoint` (27 lines).
- `cov3ccmd` (`ScenarioCov3ccmd`, 80 ticks, `oracle_cov3ccmd.rs`): `/enchant` ids 3, 4, 5, 6, 35, 48-51 and the `cantCombine` refusals,
  `/clear` with a stack on the cursor, `/playsound` from afar (`playerTooFar`, minimum volume), tab completion of `/whitelist add|remove`,
  `/deop`, `/op` (after `save-all`: the test replays the host's save of the players into a temp `players/`), `/ban-ip <name>` of a connection
  without an address.
- `cov3cnet` (`ScenarioCov3cnet`, suite `worldcov3cnet` with `max-players=3`, second test in `oracle_loginnet.rs`): the `LoginBot` after the
  login, in the play state: packet 255 and 9 from the client, packets 2 / 252 / 1 / 254 in play (kick "Protocol error, unexpected packet"), id 99,
  a chat string of negative length, a cut packet, `ban-ip <name>` (with the probe's address-less player in the game: throws after the ban was
  entered), then `kick probe` and `ban-ip <name>` / `ban-ip 127.0.0.1` with only socket players (victims are kicked), `ban`, `kick`.

**Result.** All three identical on the first complete run: no port divergence found. Two test-harness fixes only (not game code): the `cmds` test
must perform the host's `save-all` (`save_requested`) itself; `loginnet` cases that end in an EOF after an action are recorded with
`expectDisconnectIn` (the Rust replay reads a packet when an `eof` answer follows an action).

**Findings about the original (now pinned by goldens).**
- `ban-ip <name>` (and `ban-ip <ip>`) with any address-less player in the game (the oracle's in-memory probe player) throws a NullPointerException
  in `getAtIp` AFTER the entry is added; the port already did this.
- A listener ticked 1200 times with no data from a client closes it with `disconnect.timeout` (long `expectDisconnectIn` waits tick the listener
  fast); not reproduced as a case.

**Not reached (one line each).**
- `netio.rs` `Listener::flush` / `flush_player`: called only by the integrated server's tick; the dedicated oracle never runs it.
- `console.rs` `parse_game_mode`: unused duplicate of `commands/basic.rs` (no caller in the repo): dead code.
- `text.rs` `Lang::format` `%%` / stray `%` arms and `Lang::is_empty`: only the console log and the tests with a loaded language use them; packets
  carry keys, so no oracle packet reaches them.
- `admin.rs` zone parsing `GMT/UTC/Z` of a ban entry's expiry: needs a `banned-players.txt` the probe server does not have.
- `basic.rs` `/gamerule` over the other loaded dimensions: needs a Nether / End loaded and a command source there (dims harness has no `console`).
- A chat string longer than 100 characters in the play state: handled at the next server tick, which the loginnet probe does not run (harness).
