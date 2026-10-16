## D-pending: Host library (integrated server slice 1): mc_serve's world half moves to `mc_server::host`

**What.** `crates/mc-server/src/host.rs`: `HostConfig` (dir, world name, seed / level type / structures / generator settings of a new
world, game mode, difficulty, monsters / animals / pvp, view, max players, spawn protection, allow-flight, files dir),
`Host::open(cfg, setup)` (load or create, Nether, End, unpinned seeds, `net_mode`, first save), `tick(io)`, `save(silent)`,
`shutdown()`, `crash(payload)`. The save writers (`write_world`: players, chunks of 3 dims, villages, scoreboard, maps, level.dat),
the loaders and `civil_date` moved verbatim. `mc_serve` keeps properties parsing, the console reader, the TCP `Listener`, the
50 ms schedule and `catch_unwind`.

**Pure refactor, same order.** Open steps, the Net setup, the first save and every log line are unchanged. `Listener::poll` still
runs before and after `Server::tick`: `tick` takes an `io: FnMut(&mut Server)` called at exactly those two points (slice 2's pipe
plugs its own connection phase in the same way). The console drain stays in `mc_serve` just before `host.tick`. The
`catch_unwind` stays in the shell (no catch inside the Host: the spec wants none per tick for the integrated path); on a panic the
shell calls `host.crash(payload)` then exits 1, as before.

**Choices.**
- `setup: FnOnce(&mut Net, &NewLevel)` runs where `main()` had the commands block (files dir, ops, bans, white list, op level,
  properties, English text): that block stays in `mc_serve.rs`, so the unlanded `command_blocks` line merges there unchanged.
- A level.dat of the wrong version returns `Err(message)` from `open`; the shell prints it and exits 1 (same text, same code).
- `save(silent)`: vanilla's flag only hides its log; this server logs nothing on save, so the parameter is accepted and unused.
  `save` syncs `level.game_type` from `net.default_game_mode` first (the old call sites each did it; the first save after
  open does not, as before). `shutdown()` = `save`; a `stop` and the crash path call it.
- The variable `host` (bind address) in `mc_serve` is now `bind_ip`.

**Evidence.** `check_world_export.py`, `check_leveldat_export.py`, `check_properties_export.py` OK; `tests/crash_safety.rs` (the
real `mc_serve` with the panic hook) passes; 11 new unit tests in `host.rs` (open, io hook order, stop / save-all, game-mode sync, data files, hardcore, tracker,
900-tick save with save-off, reopen, crash report + save, generator keys / calendar). Mutants (`tests/mutants/host_lib.py`, 12): all killed; dropped as unobservable: the unpinned seeds, Nether/End Random bounds, `last_played`, log lines.
