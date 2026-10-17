## D-pending: Integrated server thread + memory pipe, headless (integrated server slice 2): every ordering decision

**What.** `mc_server::integrated`: `MemoryPipe` (login request, byte chunks both ways, paused / stop / ready / finished /
server-closed / client-gone flags, loading stage, error), `IntegratedServer` (`open`, `from_host`, `tick` = `IntegratedServer.tick`,
`step`, `shutdown`, `run(clock)`, `spawn` -> `Handle`), `RunLoop` (`MinecraftServer.run`'s loop body, `Clock` / `TickTarget` traits).
Small hooks: `Server::tick_with(connection)` (`tick()` = no-op hook), `Server::close_connections` (`onServerClosed`),
`Host::tick_with` (+ `after_tick`), `ServerPlayer.close_requested`, `ServerPlayer.closed_at`, `Net.connection_losses` / `track_connection_losses`, an id-255 early
return in `handle_incoming` (not an arm: `HANDLED_IDS` and the socket layer are untouched).

**Ordering decisions** (vanilla `MinecraftServer.tickWorlds`, `IntegratedConnectionListener.tick`, `LocalConnection`):
1. The connection phase is inside the tick after every world's tick / entities / tracker (overworld, Nether, End) and before the
   handlers tick and `PlayerManager.tick`. mc_serve polls its sockets before and after `Server::tick`; the pipe does not.
2. A pending login (`createForLogin`, `bind`, `onLogin`; no handshake / key / 205 packets) is made first, then the LAN
   `ListenThread.tick()` (not ported), then the handlers: the new handler ticks in its login tick (`handler_ticks` 1, packets of that tick).
3. So the world ticks before the player exists. In the dig world the empty tick spawned 3 entities that took network ids / Random
   seeds the player would otherwise get: login packets, spawn jitter and what follows differ from a dedicated server's login between ticks.
   vanilla's thread timing makes this 0..n ticks; `step()` logs in at tick 1 when the client asked before it.
4. The client's packets are read once, in the connection phase (a snapshot of `LocalConnection.readQueue`): all are handled by the
   handler's tick of that tick, later ones next tick. Ids 0 / 4 / 6 / 35 / 200 (handled at once on the sender's thread in vanilla) wait for the tick
   like every other packet (the socket layer's rule, one rule for both transports).
5. 255: queued in order; `handleDisconnect` closes, `onDisconnect` runs after the tick's queued packets (they are still handled), the
   rest of the handler tick runs on the departed player. `LocalConnection.send` drops what is sent once the connection is closed
   (the removal's chunk unloads, the handler's keep-alive): `ServerPlayer.closed_at` (outbox length at the close: before the
   removal for a 255, after the 255 for `Net::disconnect`'s kick) cuts the departed outbox at the flush. TCP ignores it.
6. Owner logout (`onDisconnect` of the owner's connection: 255, or a kick while its packets were handled) -> `stop()`. A removal
   outside the owner's own handler tick (a command at the tick's end) does not stop it here; vanilla ticks that handler once more
   (`ConnectionListener.tick` removes a `disconnected` handler only after its tick), whose `LocalConnection.tick` ends with
   `onDisconnect`: not ported (slice 1.2b, open). `stop()` only clears `running`: the inner
   `while (acc > 50) tick()` goes on, `shutdown()` runs after the pass (`Host::tick_with` does not save on `stop`).
7. Flush: once at the end of each tick (after the 900-tick save): the outbox -> one chunk of whole packets; the login's packets arrive
   at the end of the login tick. `shutdown()` = saveAll via the kicks ("Server closed" reaches the client), then the worlds.
8. Pause: `paused = connected && client end open && flag`, evaluated at every `IntegratedServer.tick` call (also those of a catch-up burst);
   false -> true saves once (`Host::save`); a paused call returns before `super.tick()` (no tick, no `ticks++`, no packets, no flush).
9. Run loop as vanilla: the 2000 ms cap applies only when its warning is due (>= 15 s since `lastWarnTime`, initial 0); a skip-night pass ticks once and
   zeroes the accumulator; `loading` (ready) after the first pass (`step()`: after each step).
10. A panic ends the thread: `Host::crash` (report + save), the message in `pipe.error()`; no per-tick `catch_unwind`.

**Not done (left for slices 3-5).** `Net.dedicated / singleplayer / single_user` stay at the dedicated defaults (slice 4's rules);
`IntegratedPlayerManager.save` (owner NBT in level.dat), `canLogin`, 204 difficulty; stage `menu.generatingTerrain` (Host::open has no
progress hook: one stage `menu.loadingLevel` covers it); a second login of the owner panics ("not ported", vanilla kicks the first);
LAN (done since: slice 5).

**Evidence.** `tests/integrated_loopback.rs` (dig scenario, 2370 packets in 160 ticks): pipe == harness with the login inside the
connection phase (logins at tick 1 and 3); pipe == classic harness (same world state at login) except the keep-alive one tick earlier
(the login tick's handler tick); threaded login / 40 ticks / 255 / save / join. 16 unit tests (run loop, pause, 255, kick, crash, open failure).

**Review fixes (architect).** (a) `SystemClock` is `System.currentTimeMillis()` (epoch), not a monotonic clock from the server
start: with `lastWarnTime` 0 the first late pass is capped at once (decision 9's "needs 15 s" holds only for test clocks).
(b) Decision 5: `closed_at` is taken when the 255 is handled (`LocalConnection.disconnect` sets `closed` then), so what the rest of
the queue sends is dropped too; a kick after it keeps the first close. (c) `ConnectionListener.tick`: a memory connection's handler
exception is a `CrashException` (`ServerPlayer.memory`, per player since 1.2b: a LAN socket player on the same server is still kicked), not the "Internal server error" kick.

**Slice 1.2b: the memory connection's packet queue (oracle `worldintegratedqueue`, `oracle_integrated.rs`).**
- Cap: `LocalConnection.tick` is `int n = 2500; while (n-- >= 0 && !readQueue.isEmpty())`: **2501** packets per tick (not 2500); the rest
  stays first in the queue, read before what arrives later. `RemoteConnection.tick` is `int n = 1000; while (n-- >= 0) poll()`: 1001 polls
  (`MEMORY_PACKETS_PER_TICK`, `SOCKET_PACKETS_PER_TICK`; the dedicated harness gets the socket cap). The overburden warning is logged
  when 2500 or more were read (the golden's log shows it); the log line is the only effect.
- A kick inside the queue (`ServerPlayNetworkHandler.disconnect`: player.onDisconnect, 255, `connection.close()`, "left" message,
  `PlayerManager.remove`, `disconnected = true`): `LocalConnection.tick` has no `isDisconnected()` check, so every packet still queued
  (up to the cap) is handled by the same handler on the removed entity (flagged removed, in the world until the next tick's sweep): a
  chat is still broadcast, a step still moves the entity, a second would-be kick does nothing (`disconnect`'s `!disconnected` guard;
  `ServerPlayer.disconnected`). Then `closed && readQueue.isEmpty()`: `onDisconnect`, which has **no guard**: "left" message again,
  `PlayerManager.remove` again (the player is saved again, with what the packets after the kick did; the chunk map and the world's
  player list have nothing left to remove; the player list entry goes out again), owner -> "Stopping singleplayer server".
  The golden's log shows exactly that sequence (left, the late chats, "lost connection", left, Stopping). If packets are left over
  after the cap, `closed && readQueue.isEmpty()` is false and the handler (disconnected) leaves `ConnectionListener`'s list after this
  tick: they are never handled, `onDisconnect` never runs. Port: `handle_on_departed` (the departed player is put back on the list for one
  packet: the handlers index `players`), `on_disconnect_departed`; a respawn of a removed player panics ("not ported").
- A socket (`RemoteConnection.tick`) polls but does not handle once `listener.isDisconnected()`: the port stops there (unchanged), no
  second `onDisconnect` (the handler is out of the list; its `disconnect("disconnect.closed")` comes 2 s later from a thread).
- Open, not ported: a handler whose player was removed *outside* its own tick (a command at the tick's end, another player's `/kick`)
  ticks once more in vanilla: queue handled, then `onDisconnect` again (the owner: stops the server). Packet ids 0 / 4 / 6 / 35 / 200 count
  toward the cap here; in vanilla they are handled on the sender's thread and never queued.
