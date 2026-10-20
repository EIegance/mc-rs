## D-pending: F1-CMD - /debug, and what the "not ported" packet / command diagnostics really were

**What.** Audit of `CommandManager` (41 registrations: 25 base + 15 dedicated + `publish`) against the dispatcher, and of the client-to-server
packet ids (`Packet.register(.., c2s)`: 0 1 2 3 7 9 10-16 18 19 27 101 102 106 107 108 130 202-205 250 252 254 255) against `handle_incoming`,
`netio` and the memory link.

- Commands: the only missing one was `/debug` (it printed "/debug is not ported in this build"). Ported: `start` (sendSuccess, then
  `MinecraftServer.enableProfiling`: `profiling = true`, turned into `Profiler.profiling` by the NEXT tick, `startMillis/startTicks`),
  `stop` ("notStarted" until a tick has turned the profiler on, so `start` + `stop` in one tick is "notStarted"; else the report file and
  `sendSuccess commands.debug.stop` with a Float and an Integer, rendered by `toString` since the .lang `%.2f` / `%d` become `%s`), the usage
  error, the case-sensitive `equals`, the tab completion (`start`, `stop`), level 3. Deviation: the report file (`debug/profile-results-<UTC date>.txt`
  under `files_dir`) has an empty profile dump (the port has no profiler sections) and its witty comment is fixed; it is not observable
  through the protocol.
- Packets: every C2S id was already handled. The "(ignoring packet ..)" lines were unreachable in `netio` (the reader rejects other ids as
  "Bad packet id"; now a kept NP4 panic) and reachable only on the integrated server's memory link for 9 and 1/2/252/254: 9 does nothing
  (`handlePlayerRespawn`), the others kick "Protocol error, unexpected packet" (`handleUnknownPacket`), as the socket layer already did (s4).

**Why this shape.** The one real command gap gets a multi-case probe (`cmds7`, 70 ticks, op / non-op / console / tab completion). A successful
`stop` text carries wall-clock seconds, so the golden cannot hold it: `debug_stop_reports_the_ticks_since_start` checks the tick span and the
"notStarted" afterwards without a golden. The memory-link kick is covered by `integrated_loopback` (no oracle: the stage harness bypasses the link).

**Alternatives.** Queueing 9 / 1 / 2 / 252 / 254 through `HANDLED_IDS` (so the stage harness could probe them): rejected, the socket layer's
immediate handling was oracle-checked by s4 and `socket_forward` pins the list.

**Evidence.** `cmds7: identical` (worldcmds7, deterministic); `integrated_loopback` 4/4; NP triage `--check` OK (11 open, 143 kept).
