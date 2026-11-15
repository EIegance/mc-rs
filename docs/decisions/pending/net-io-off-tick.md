# Net IO off the tick thread (spec, 2026-11-13, main c3880a42e + server-abuse-audit)

Goal: socket accept, read, AES/CFB8 decrypt, packet framing/validation, and encrypt/write leave the tick thread, so one client
can no longer stall every player (`server-abuse-audit.md`, key fact) and the tick stops paying CFB8 and per-millisecond syscalls.
Hard constraint: the tick observes every connection's packets in exactly the order and at the tick boundaries the current
port does (which is how the port models vanilla's `RemoteConnection`); goldens and parity tests stay byte-identical.

Verdict: feasible with no golden risk. Every oracle golden either runs in log mode (no sockets: `Net::send` logs, the handler
reads `incoming` directly), behind the integrated server's memory pipe (`oracle_integrated`, `integrated.rs` `Link`), or
through `netio::Listener` in a mode this spec keeps bit-for-bit (`Inline`, the default of `Listener::bind`). Production
switches to `Threaded`, whose every run is provably a run of `Inline` under some TCP delivery timing.

## 1. Current architecture (file refs)

- `crates/mc-server/src/netio.rs` (680 lines), one `Listener` on the tick thread, non-blocking sockets:
  - `poll_at` (180-213): `voice_pump`, `accept` loop, then `service` per connection in accept order, then `reap`.
  - `service` (257-375): read until `WouldBlock` (8 KB at a time, CFB8 decrypt per chunk, no cap: audit #4); EOF / error
    closes **before parsing what was read in that poll**; 30 s timeout; then the parse loop: ping-partial wait (1.5 s),
    SRV-UPDATE handoff (pre-handshake), `C2S` check ("Bad packet id"), Login + non-`LOGIN_IDS` -> "Protocol error"
    without parsing the body, `mc_net::create(id).read()` to find the length (`Eof` = wait), `handle`; then the login
    tick (`counted_tick`, accept -> `server.login`, 600-tick timeout), then `write_out`.
  - `handle` (451-583): Play: 0 keep-alive stamped `Instant::now()` -> `keepalive_answered`; `HANDLED_IDS` ->
    `incoming_full` ? `disconnect_conn("disconnect.overflow")` : `queue_incoming(idx, next_tick, raw)`; 255 -> Closed;
    248 -> `voice_tcp_frame`; 1/2/252/254 -> kick. Login: 2 (Key), 252 (two RSA decrypts on the tick: audit #5, then the
    clear empty `ClientReply`, enc on, `rbuf` decrypted in place), 205, 254 (ping answer: needs `players.len()`).
  - `write_out_net` (382-449): outbox -> `wbuf` + encrypt (on the tick), keep-alive send time stamped here, departed
    player: cut at `closed_at`, then `close_after_flush`; socket write until `WouldBlock`; `wbuf > 2 MB` after the write =
    overflow; close 2 s after `wbuf` drains.
- Tick boundary rule (`poll` 157: `next_tick = ticks + 1`; `poll_at(tick)` inside the integrated connection phase): a
  packet is tagged with the tick whose `handler_tick` (`lib.rs` 1347-1462) reads it; 1001 per tick (`SOCKET_PACKETS_PER_TICK`).
- Callers: dedicated `bin/mc_serve.rs` 428-512 (`Host::tick` polls before and after `Server::tick`, `host.rs` 700;
  `poll_until` every ~1 ms between ticks; shutdown: `close_connections` + 10 polls x 30 ms); `eager_flush` ->
  `flush_player` (mc_serve 391, integrated 461); integrated LAN: `lan.rs` 293 binds, `integrated.rs` 482 `poll_at` in the
  connection phase, 525 `flush` at tick end. The owner's memory pipe never touches netio.
- Vanilla (`RemoteConnection`): a reader and a writer thread per connection; the reader parses, decrypts (the 252 secret
  is RSA-decrypted **on the reader**), and handles off the main thread only packets with `canBeHandledOffMainThread()`
  whose handler `canRunOffMainThread()`: server-side that is **only `KeepAlivePacket` (0)** (`ServerPlayNetworkHandler`
  667 true; `ServerLoginNetworkHandler` false; chat is not async in 1.6.4). Everything else goes to `readQueue`, drained by
  `tick()` (1001) in `ConnectionListener.tick` / `ListenThread.tick`. The writer serialises the send queue; `tick()` checks
  `sendQueueSize > 2097152`. The port's per-poll model is a discretisation of that; the Threaded design is a closer copy.

## 2. Proposed design

### 2.1 One codec, two transports

`netio/codec.rs`: `ConnCodec`, a pure state machine with the parse loop of `service` minus everything that reads tick state:
`rbuf`, `dec`, `phase: Login | Play`, `saw_handshake` (replaces `c.name.is_none()` for the SRV-UPDATE check: `name` is set
by every handled 2), ping-partial deadline. `fn feed(&mut self, bytes, now, out: &mut Vec<Event>)`, `fn resume(Control)`.

```
enum Event { Frame { id: u8, raw: Vec<u8>, at: Instant, rsa: Option<RsaResult> }, // raw = id + body
             Unparsed { id: u8 },              // Login + non-LOGIN id: the tick says "Protocol error" (body not parsed)
             Fail(String), Eof, IoError(String), Timeout, ToUpdater, Overflow }
enum Control { Resume { phase: Phase, decrypt: Option<[u8; 16]> }, Stop }
```

**Gates** (the codec stops framing and waits for a `Control`, because the next bytes' meaning depends on a tick decision):
`Unparsed` (Login + non-login id), a 252 frame (the decryptor switch), a 255 frame (terminal). Nothing else in the parse
loop reads tick state, so between gates the codec may run arbitrarily far ahead. For 252 the codec does both RSA decrypts
before emitting (`RsaResult { secret: Result<[u8;16]>, nonce: Result<Vec<u8>> }`): the tick only compares, so audit #5's
CPU leaves the tick (vanilla does the secret decrypt on the reader too).

`IoMode::Inline` (default of `Listener::bind`; every test, World Studio, server-ping tests): `poll_at` reads the
non-blocking sockets exactly as now, feeds the codec, and applies each event at once (gates resolve synchronously in the
same poll). The EOF/error-before-parse quirk stays in the Inline read loop. Result: today's behaviour, by construction.

`IoMode::Threaded` (`mc_serve`, `LanHost`): new `netio/threaded.rs`.
- **Accept thread**: blocking `accept`, `set_nodelay`, blocking socket with `set_read_timeout` (30 s, or the ping-partial
  remainder) and `set_write_timeout(20 ms)`; spawns the connection's two threads (128 KB stacks, named `<addr> read` /
  `write`); pushes `NewConn` to the accept queue. Stopped by a flag + a loopback self-connect.
- **Reader thread**: `read` up to 64 KB per call, decrypt, `codec.feed`, push events into the connection's queue
  (`Mutex<VecDeque<Event>>` + `AtomicUsize bytes` + `AtomicBool ready`), notify the listener's `Wake` (Mutex+Condvar).
  At a gate: wait on the connection's Condvar for `Control`. **Backpressure**: queue > 1 MB or > 4096 events -> the reader
  waits (TCP window closes on the client). SRV-UPDATE: the reader calls `UpdateServer::spawn` itself, emits `ToUpdater`.
  Panics are caught -> `Fail("Internal exception: ...")`. After `Stop`: read and discard (EOF detection only), 64 KB cap.
- **Writer thread**: `mpsc::Receiver<OutMsg>` with `Bytes(Vec<u8>)` (plaintext, whole packets), `EncryptFrom([u8;16])`,
  `Close`. Encrypts in place, writes; a write timeout counts as `WouldBlock`. `pending: AtomicUsize` = handed - written;
  after a write pass that left > 2 MB unwritten -> `Overflow` event (the current "measured after the socket was written
  to" rule; never at handoff, so a chunk burst a reading client takes is not an overflow). Buffers return through a
  recycle channel (keeps the SP3-SEND capacity reuse). `Close`: write the rest, then linger until client EOF or 2 s
  (audit #3: hard cap 5 s from `Close` whatever `pending`), `shutdown(Both)`, emit `Eof`-like `Closed`.
- **Tick side** (`Listener`, still `!Send`, still owns `Conn` records in accept order): `poll_at` = take new conns from the
  accept queue (append, accept order); for each conn in list order **drain** its queue (cap 4096 events per poll; the rest
  next poll) and apply events with today's `handle` logic (unchanged code paths: `queue_incoming(idx, next_tick, raw)`,
  `incoming_full`, `keepalive_answered(idx, id, at)`, login state machine, ping answer from `players.len()`); then the login
  tick; then `write_out`: outbox -> `OutMsg::Bytes` (swap with a recycled Vec), keep-alive stamp at handoff (the current
  stamp point), departed: cut at `closed_at`, `Bytes` + `Close`. `reap` unchanged. Empty poll cost: one atomic load per conn.
- `poll_until`: `poll; between(); Wake.wait_timeout(min(until - now, 1 ms))` (same cadence, wakes early on events).
- `flush_player` (eager flush): handoff only, no syscall on the tick.

### 2.2 Tick-observable rules (what Threaded must keep)

| Item | Inline / today | Threaded |
|---|---|---|
| Frame order per connection | stream order | same codec, FIFO queue |
| Tick tag | `next_tick` of the poll that parsed it | `next_tick` of the poll that drains it (same call sites) |
| Cross-connection order in a poll | accept (list) order | drain in list order |
| Login state machine, ping answer, `can_login`, `kick_same_name`, `login` | tick | tick (unchanged code) |
| Keep-alive 0 | stamped at the poll's read | stamped at the reader's read (vanilla: handled on the reader); applied at drain |
| 255 / handler disconnect | stops parsing | 255 is a gate; after a tick-side close later frames are discarded and `Stop` sent |
| EOF / IO error / 30 s timeout | applied before the poll's bytes are parsed | **applied only if at the head of the queue when the drain starts** (so frames before it are handled in an earlier poll: rule T1) |
| Overflow in (4096 / 1 MB `incoming`) | `incoming_full` at handling | unchanged (the event queue's own bound only throttles the reader) |
| Overflow out (2 MB) | after a socket write | after a writer pass, reported, applied at the next drain |
| Bytes on the wire | outbox order, encryption from the byte after the clear `ClientReply` | same; `EncryptFrom` is queued right after that packet's `Bytes` |

## 3. Invariants and proof sketch

- **I1** per connection, the tick applies frames in stream order (single codec instance, FIFO queue, single consumer).
- **I2** the tick consumes events only inside `poll` / `poll_at` (today's call sites), in list order; no I/O thread
  writes tick state (only its queue, atomics, the updater and the relay, which are off-tick today).
- **I3** between gates, the codec's output is a function of the byte stream only (it reads no tick state); at a gate it
  waits for the tick's decision, so phase and decryption never run ahead of the tick.
- **I4** each drain consumes a prefix of each connection's event stream; terminal events obey T1.

Claim: for every Threaded run there is a TCP delivery schedule D' under which Inline (= today's code) produces the same
tick-observable sequence (handler inputs with tags, login decisions, sends, closes). Sketch: let P1 < P2 < ... be the
polls. Choose D' so that the bytes of the frames drained at Pk arrive just before Pk, and a terminal event drained at Pk
(head of queue by T1) arrives as a FIN / error alone before Pk. Inline at Pk then reads exactly those bytes; by I3 its
codec emits the same frames (same stream, same gate decisions, which the tick made identically because by I1/I2 it saw
the same prefix); the ping-partial and timeout rules are wall-clock in both. Frames still queued at Pk are, in D', bytes
that arrived after Pk. D' is a valid schedule (monotone prefixes), and the handler is fed by `queue_incoming` with the
same tags. So Threaded adds no behaviour Inline could not show; Inline equals today's code (NIO-1 is a refactor proven
by the unchanged suite). Goldens: log-mode and pipe tests do not touch netio; `oracle_loginnet` keeps Inline (and runs
Threaded with `settle()`, where D' = the real schedule).

Deterministic Threaded mode for tests: `Listener::settle(timeout)` returns when the accept thread and every reader are
idle (blocked in `read` with nothing unframed, or at a gate), checked twice 1 ms apart; loopback `write` has put the
bytes in the receive buffer when it returns, so "client writes, test settles, test polls" drains exactly what was
written. A `trace: Option<Vec<TraceRow>>` on the listener records (poll no., conn index, event kind, id, fnv(raw), tag).

## 4. Work packages (in order; builders, no oracle captures)

| Pkg | Size | Files | Content | Tests |
|---|---|---|---|---|
| **NIO-1** codec refactor | M | `netio.rs` -> `netio/mod.rs` + `netio/codec.rs` | `ConnCodec`, `Event`, `Control`, gates; Inline path rebuilt on it; `trace` hook; RSA moved into the codec (still on the tick in Inline) | the whole suite unchanged (`oracle_loginnet`, `socket_forward`, `crash_safety`, `packet_fuzz`, `srv_update`, client net tests); new `codec` unit tests: a stream fed in one piece, byte by byte, and at every split point gives the same events; gates: Login + id 13 with a malformed body = "Protocol error" (not a read failure); 252 followed by encrypted bytes in the same segment; 255 then garbage |
| **NIO-2** threaded transport | L | `netio/threaded.rs` (new), `netio/mod.rs` (`IoMode`, drain, `settle`, `shutdown`, `Wake`) | §2.1 threads, backpressure, writer overflow rule, close linger + 5 s cap, T1; folds audit #3 (closing socket: discard + cap + hard close), #4 (64 KB per read), #5 (RSA off the tick) and #6's caps in the accept thread (pending logins <= 64, 4 per IP; `throttle_ms` field per the audit's P1 contract) | `tests/netio_threaded.rs`: Inline vs Threaded on 4 scripted bots (login, 300 mixed play packets, keep-alives, a ping in pieces, a bad id, a 255) with `settle` before each poll: identical traces; flood 50 MB from one bot: tick poll < 1 ms, other bots' packets keep their ticks, `disconnect.overflow` as today; a bot that never reads: overflow after 2 MB, others unaffected; kick: last bytes then close within 2 s, `lost_connection` once; shutdown: "Server closed" reaches 8 bots, threads joined < 1 s; `oracle_loginnet` again with `MC_NETIO=threaded` |
| **NIO-3** wiring + setting | S | `bin/mc_serve.rs` (Threaded, `shutdown(300 ms)` after the close polls), `lan.rs` 293 (Threaded), `crates/mc-settings` row + `properties.rs` / `settings.rs` | `network-io-threads` (bool) server and single-player rows, read at bind | a server started with the property off binds Inline (unit) |
| **NIO-4** voice fallback off the tick (optional) | S | `voice_net.rs`, `crates/mc-voice/src/relay.rs`, `netio/threaded.rs` hook | the reader hands 248 to `VoiceHost::tcp_frame` itself (an `Arc<VoiceHost>` and the registered set as `Arc<RwLock<HashSet<u32>>>` the tick updates); folds audit #13's per-conn budget; `voice_pump` stays on the tick (it writes outboxes) | 1e5 tiny 248 frames from one bot: tick poll time flat; frames reach the relay in order |
| **NIO-5** bench gate | S | `tools/scripts` or `tests/` (uses `mc_bot` + `MC_TICKSTAT`) | 1 / 8 / 32 / 100 bots (`mc_bot --bots N`, flying for chunk traffic) on the VM, Inline vs Threaded, tick-thread instruction counts (memory `perf-bench-instructions`) and p95 tick ms | table in the land report; **land NIO-2/3 only if** Threaded is not slower at 1 bot and saves at 8+ |

Order: NIO-1 -> NIO-2 -> (NIO-3, NIO-4, NIO-5 in parallel; NIO-4 and audit P1's `relay.rs` edit are serial). Audit P1:
its `netio.rs` rows (3, 4, 5, 6, 13-netio) move into NIO-2/NIO-4; its `lib.rs` `Net::send` cap (#9) and `mc-update`
(#17) stay in P1 and are disjoint. Audit P4 (hand the parsed packet to the handler) becomes simple after NIO-1: the codec
already holds the parsed `Box<dyn Packet>`; carrying it in `Frame` is P4's job, not this spec's.

## 5. Risks

- Shared socket clones: one blocking socket used by reader (read timeout) and writer (write timeout) is fine on Linux and
  Windows. After `Stop` the reader keeps reading and discarding (EOF detection) until the writer's linger ends and calls
  `shutdown(Both)`, which unblocks it on both systems (no reliance on `shutdown(Read)` waking a blocked `recv`).
- Thread count: 2 per connection; bounded only by NIO-2's accept caps (pending <= 64) + `max-players`. Without the caps a
  connect flood makes threads instead of fds: the caps are part of NIO-2, not optional.
- T1 changes which of two racy outcomes happens (frames that arrive with the FIN are now handled; today they are dropped
  if they arrive in the same millisecond). Both are vanilla-possible; no golden covers it.
- Ping (`player.ping`) gets smaller by the drain delay (stamp at read): closer to vanilla, LAN pings lose up to 50 ms of
  inflation (the integrated server polls LAN sockets once per tick).
- perf-layer deferred chunk packets: handoff must stay behind `server.net()` / `flush_now` (both resolve placeholders
  first); a builder must not read `players[i].outbox` through a path that skips that.
- Test flakiness: Threaded tests must `settle()`; everything else stays Inline by default.
- Not covered by this move: CPU a client causes in the handler (audit #1, #2, #7, #8 handler half, #11, #12) stays on the
  tick; those are audit P2/P4.

## 6. Expected gain (estimates; NIO-5 measures)

- In-tick: CFB8 of all outbound bytes leaves the tick. PERF.md 12 measured CFB8 at **4 % of the tick thread with 8
  exploring players** (sockets not even counted); it is linear in bytes sent (about 10-20 ns per byte, serial), so a
  joining or flying player's chunk burst (2-4 MB) costs the tick 20-80 ms today and nothing after; at 32-100 exploring
  players expect a cut of the order of 15 % or more of tick CPU, moved onto the writer threads. Inbound decrypt and the
  framing parse (small, except item NBT) leave too.
- Between ticks: today every ~1 ms poll does a `read` (+ `write`) syscall per connection: ~100-200 us per poll at 100
  connections, ~10-20 % of a core spent polling and delaying the next tick's start; Threaded: one atomic load per
  connection (~1 us per poll at 100).
- Isolation: audit #3, #4, #5, #13 (and the transport half of #6) can no longer stall other players; a slow or flooding
  client costs only its own threads.

## 7. Decisions for the user

- `network-io-threads`: default **on** (recommended: vanilla-identical transport, a kill switch for a bad build), server and
  single-player (LAN host) rows, per memory `sp-switch-for-server-extensions`.
