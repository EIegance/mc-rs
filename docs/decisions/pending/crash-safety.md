## D-pending: crash safety for mc_serve, and three reachable panics ported

**What.** (A) The port keeps its "not ported" panics, but contains them as vanilla contains exceptions.
- A panic while one connection's packets are handled (`Net::handler_tick`, `catch_unwind` around `handle_incoming`) is
  `ConnectionListener.tick`'s `catch (Exception)`: log "Failed to handle packet for NAME/IP: <message>" (+ the hook's
  location and backtrace), then `disconnect("Internal server error")` = the normal kick/disconnect path. The rest of that
  player's tick does not run (the exception skips it in vanilla). Other players and the server go on.
- It is only contained when the state can be trusted (`Net::contain_packet_panic`): the player is still on the list, its
  dimension can be entered and its entity is in that world's map, and the kick itself does not panic. Otherwise the
  panic goes on as a tick panic.
- Panics no longer lose state on the way out: `handler::with_player` puts the entity back, `Server::with_net` and the three
  `hooks.take()` sites (`World::with_hooks`) put the `Net` back, then re-raise.
- A panic of the tick (`mc_serve` main loop, `catch_unwind` around poll/tick/save) is `MinecraftServer.run`'s catch +
  `finally`: `FILES/crash-reports/crash-<yyyy-MM-dd_HH.mm.ss UTC>-server.txt` (message, location, backtrace, tick),
  then the overworld is put back in the slot (`Server::recover_after_panic`) and the same `save()` as `stop` runs (players,
  chunks of all three dimensions, data files, level.dat), exit code 1.
- Test hooks: `Net::test_panic_packet` / `test_panic_tick`; `mc_serve` reads `MC_SERVE_TEST_PANIC_TICK`.
- (B) Ported, each with the oracle `crashfix` (ScenarioCrashfix, `oracle_crashfix`: 2273 packets in 100 ticks identical):
  1. block at y=255, face 1: "build.tooHigh" (red, arg 256) as a system chat packet, then the two block updates.
  2. anvil rename: `new String(data)` in the JVM default charset (`mc_jvm::JString::from_default_charset`: windows-1252 on
     Windows, UTF-8 elsewhere, like `java_math` per platform), `stripInvalidChars` per UTF-16 unit, limit 30.
  3. enchanting table drag: no panic; the HashSet order of `InventorySlot` identity hashes cannot show (copies per slot,
     cursor replaced after the loop, the table's slot is one Random draw); the golden is `deterministic` over reruns.

**Found by the oracle.** `SharedConstants.isValidChatChar` is `c != 167 && (font.txt contains c || c > ' ')`; the server
jar's font.txt only has the space below 33, so DEL (127) is valid. `chat.rs::valid_chat_char` wrongly rejected it (also in
chat); now `c != 167 && c >= 32`.

**Alternatives.** Treat every packet panic as a tick panic (rejected: one crafted packet stops everyone); catch inside
each handler (rejected: the catch belongs where vanilla has it); a feature-gated panic hook for the tests (rejected: the
plain hook field costs one compare).

**Evidence.** `crash_safety` (3 tests, 127.0.0.1 sockets; the tick test runs the real `mc_serve` binary, checks the crash
report, `players/keeper.dat`, and `level.dat` time >= the panic tick), `oracle_crashfix` identical, regression run
421 passed, clippy `-D warnings` clean on mc-jvm / mc-core / mc-server.

**Open.** The golden's charset is the machine's (the test asserts `charset` against `DEFAULT_CHARSET`); a Linux VM whose JVM
defaults to ASCII needs its own handling. UTF-8 malformed-input replacement was not checked on a UTF-8 JVM.
