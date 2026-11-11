# Channel and packet robustness audit (2026-11-10)

Read-only audit of `crates/mc-server`, `crates/mc-net`, `crates/mc-core` (plus `mc-voice`, `mc-content`, `mc-update` where the server
calls them) against a malformed or malicious client. Nothing was run; costs are estimates from the code. Threat model: our own
servers, offline accounts, so a "player" can be anybody who can reach the port, under any name.

Context that raises every severity below: **the dedicated server does all socket I/O, packet parsing and login crypto on the tick
thread** (`netio.rs` `Listener::poll` runs inside `host.tick`, `bin/mc_serve.rs:422`). A slow parse is a slow tick for everyone. A
panic outside `handle_incoming` ends the process (`mc_serve.rs:467-469`). An allocation failure always ends the process: Rust aborts and
`catch_unwind` cannot catch it.

## Findings, most severe first

### C1. NBT allocation bomb, reachable before login: one packet aborts the server
- **Where:** `mc-core/src/nbt.rs:193-208` (list read: `count` elements, no total budget); `nbt.rs:38` (`MAX_END_LIST = 1 << 24` per list);
  `nbt.rs:542-545` (`read_compressed`: gzip with no output cap); `mc-net/src/lib.rs:202-221` (`In::compound` / `In::item`);
  `mc-server/src/netio.rs:296-312` (any id in `C2S` is parsed before the connection state is looked at, so 15/102/107 parse in Login).
- **Impact:** process abort (out of memory) for every player, or multi-GB memory spikes. A list of `TAG_End` costs 5 input bytes for 16M
  elements. With `Nbt` at roughly 50-80 bytes, that is about 1 GB per inner list, and an outer list can hold thousands of them inside
  32 KB of compressed input. A plain gzip bomb (32 KB to about 32 MB of 1-byte tags) also reaches GBs.
- **Exploit:** open TCP and, before any handshake, send packet 15 whose item NBT is a list of `TAG_End` lists, each claiming 16M elements.
- **Fix:**
  - (a) Parse only the ids the Login state accepts (2, 252, 205, 254, 1, 108, 250) before Play.
  - (b) Use a network-NBT budget, like 1.7's `NBTSizeTracker`. Charge each element at least `size_of::<Nbt>()`, with a cap of about 2 MB,
    a gzip output cap of about 2 MB, and a lower depth limit.
  - (c) Run the same budget for `MC|BEdit` / `MC|BSign` items.
  - The disk paths (`read_zlib` for regions, `level.dat`) can keep the parity limits.
- **Confidence:** high for the code path. The memory size was not measured.

### H1. No outbound queue cap: vanilla's 2 MB "disconnect.overflow" is missing
- **Where:** `netio.rs:128-133` (`send_raw` appends to `wbuf` without a cap) and `netio.rs:391-403`. There is no overflow check anywhere in
  `mc-server` (grep). Vanilla: `RemoteConnection.java:330` `if (sendQueueSize > 2097152) disconnect("disconnect.overflow")`.
- **Impact:** unbounded memory per connection. Chunks, far ring, LOD and entity updates keep queueing. `wbuf.drain(..n)` memmoves
  the whole buffer after every partial write, which costs O(n^2) CPU on the tick thread.
- **Exploit:** log in, keep sending a move packet every few seconds (no read timeout), never read the socket. A chunk-pacing client can
  also ack batches it never reads.
- **Fix:** port the vanilla check: bytes queued but not yet written above a limit disconnect with "disconnect.overflow". The limit
  should probably be larger than 2 MB with Auto chunk pace or LOD. Hold `wbuf` as a `VecDeque` or with a start offset. This is also a
  parity bug (vanilla behaviour that is missing).
- **Confidence:** high.

### H2. Unbounded inbound queue, re-cloned every tick
- **Where:** `netio.rs:245-317` reads and parses everything the socket has, every poll. `lib.rs:1778-1779` (`queue_incoming` pushes
  without a cap). `lib.rs:1266-1278` and `1327-1329`: every tick, `retain` walks the whole queue and clones each packet that is due. The
  1001-packet leftover moves to tick+1, so the whole backlog is due, and cloned and reallocated again, every tick.
- **Impact:** memory grows without limit. Tick CPU grows with the backlog (O(Q) clones per tick). The work is per player but runs on the
  shared tick thread.
- **Exploit:** send 2-byte packets (id 10, `PlayerMove`) faster than 1001 per tick, about 40 kB/s.
- **Fix:**
  - Use backpressure: stop reading a socket once its queue holds more than, for example, 2x1001 packets or 1 MB, or kick with
    "disconnect.overflow".
  - Make `incoming` a `VecDeque<(i32, Vec<u8>)>` and move packets instead of cloning them.
- **Confidence:** high.

### H3. `MCRS|Lod` Want: O(queue) work per node, without a rate limit
- **Where:** `lod_service.rs:400-411`. For each of up to 1024 nodes (`lod_channel.rs:30`), `l.st.queue.retain(|e| e.0 != node)` walks a
  queue of up to 4096 entries.
- **Impact:** about 4M comparisons per 13 KB packet, times up to 1001 packets per tick, which freezes the tick on a LAN. Repeating the same
  node keeps the queue below `MAX_QUEUE`, so the `break` at :401 never stops it.
- **Exploit:** after Hello, fill the queue to 4095, then send Wants that list one node 1024 times, back to back.
- **Fix:**
  - Keep a `HashSet<Node>` index next to the queue, or dedupe each message first.
  - Limit Wants to a few per player per tick, as `MCRS|Sugg` does (`suggest.rs:524-532`).
- **Confidence:** high for the complexity. The tick cost depends on the attacker's bandwidth.

### H4. Path traversal through the player name (offline accounts)
- **Where:**
  - `netio.rs:462-466`: the only name check is `strip_formatting`. The handshake allows 16 UTF-16 units, any characters
    (`packets_gen.rs:1163`).
  - Paths built from the name: `lib.rs:1119-1123` (save `players/{name}.dat`, `remove_file` + `rename`), `lib.rs:1809-1810` (load) and
    `achievement_ext.rs:35-36` (`{name}.achievements`).
- **Impact:**
  - The name `../level` saves the player's NBT over `world/level.dat`. The seed, the generator and the world settings are lost at the
    next start.
  - `../../x` writes `.dat` files outside the world folder.
  - On Windows, `a:b` makes an alternate data stream and `CON` fails silently.
  - Vanilla 1.6.4 offline mode has the same hole.
- **Exploit:** log in as `../level`, then disconnect (the save runs).
- **Fix:** at the handshake, refuse names outside `[A-Za-z0-9_]{1,16}` with "Invalid username!". Also check the name in the save/load
  helpers (defence in depth).
- **Confidence:** high.

### M1. Login crypto and unlimited pre-login connections on the tick thread
- **Where:**
  - `netio.rs:168-190`: the accept loop has no cap on total or per-IP pending connections, and vanilla has none either.
  - `netio.rs:475-498`: each `ClientReply` costs 1-2 RSA-1024 private-key operations on the tick thread.
- **Impact:** a TPS drop. Each bad reply costs about 0.3-1 ms of tick (unmeasured), and every pending connection is serviced every tick
  for up to 600 ticks.
- **Exploit:** many connections, each sending a handshake and then a reply that is not valid RSA.
- **Fix:**
  - Cap pending logins, in total and per IP.
  - Rate-limit connections per IP.
  - Do the RSA decrypt on a worker thread, or limit RSA operations per tick.
- **Confidence:** medium.

### M2. Panics outside `handle_incoming` crash the whole server
- **Where:**
  - Only `handle_incoming` is contained (`lib.rs:1301`).
  - These run outside it, with state the client set: `Listener::poll`, the per-player extension ticks (`lod_tick`, `content_tick`,
    `proto2_tick`, `art` `poll_*`) and `voice` `tcp_frame` (`mc-voice/src/relay.rs:215`: `lock().unwrap()` panics on the tick thread if
    the relay thread ever panicked while holding the lock).
- **Impact:** a crash with `exit(1)` for everyone if any of these panics. No concrete trigger was found in this pass.
- **Fix:**
  - Run each player's extension tick under the same containment, which kicks that player.
  - Use `lock().unwrap_or_else(PoisonError::into_inner)` on the relay queues.
  - Fuzz the decoders and these ticks with a property test.
- **Confidence:** medium (structural).

### M3. NBT recursion depth 512 on the tick thread's stack
- **Where:** `nbt.rs:194/211` (`read_payload` and `deserialize` recurse up to depth 512). The input costs about 3 bytes per level, so
  512 levels fit easily in one item.
- **Impact:** a stack overflow aborts the process and cannot be caught. The tick runs on the main thread, which has a 1 MB stack on Windows
  by default. The release build probably has room. The checked and dev builds have much larger frames.
- **Fix:** add a test that parses 512 nested compounds, and lists of lists, on a 1 MB thread in the `checked` profile. Use a much lower
  depth limit for network NBT (see C1).
- **Confidence:** low (not measured).

### M4. Art uploads can hold about 400 MB of partial uploads in memory
- **Where:** `art_net.rs:114` (`MAX_PARTIALS` 32), `:656-670` and `:690` (each partial buffers up to `total`, at most 12 MB for a disc,
  `:91`); `:714` (one validation thread per finished upload, one per name).
- **Impact:** about 384 MB of memory. Offline names are free, so one attacker can fill all 32 slots, up to `max-players`. The default is
  `uploads: Everyone`.
- **Exploit:** 32 accounts each Begin a 12 MB disc and send it slowly. A partial lives for 6000 ticks.
- **Fix:**
  - A global byte budget for partials, for example 64 MB.
  - Or spool partials to `custom_art/tmp` on disk.
  - Cap concurrent validations at about 2.
- **Confidence:** medium.

### M5. Amplification: control messages without rate limits that broadcast or restart sending
- **Where:**
  - Voice `State { disabled }` toggles broadcast to every registered player for each message (`voice_net.rs:194-199`).
  - The Proto2 bounds echo clears `sent`, so every band section is sent again (`proto2_net.rs:216-219`). The `deep_view` flip forces a full
    pass (`:208-213`).
  - The content `Need` queues a finished pack again (`mc-content/src/wire.rs:260-265`): 3 bytes in, a whole pack out, repeatable.
  - Every REGISTER sends the Ext announcement again (`ext_net.rs:13-23`).
- **Impact:** bandwidth and CPU, and with H1 also server memory. Sending is budgeted per tick in proto2 and content.
- **Fix:** rate-limit each message kind per player (a few per second). Allow a resent pack once per offer.
- **Confidence:** high (code), impact low to medium.

### L1. LOD node bounds check with `abs()`
- **Where:** `lod_service.rs:405`. `node.1.abs()` of `i32::MIN` wraps to `i32::MIN` in release (`overflow-checks = false`), so it passes
  the `< 1 << 20` check. In the checked and dev builds it panics instead (contained in `handle_incoming`).
- **Fix:** use `unsigned_abs()` or `(-(1<<20)+1..(1<<20)).contains(&x)`.
- **Confidence:** medium. The downstream effect was not traced.

### L2. The update download spawns a thread per request before its limits apply
- **Where:** `mc-update/src/server.rs:345-347` (before login): the spawn comes first, and `serve` checks `MAX_ACTIVE` and the per-IP limits
  afterwards.
- **Fix:** check the limits before `spawn`.
- **Confidence:** medium, low impact.

### L3. Offline impersonation (by design)
- Anyone can log in under an operator's name; `kick_same_name` (`netio.rs:342`) removes the real player.
- This is inherent to hard rule 1. It is worth a "trust on first use" option: a client key pinned per name, in a new pending decision.
  A whitelist mitigates it.

### Info: `CustomPayload` with size <= 0 or >= 32767 leaves its body unread
- `packets.rs:1711-1714`. This matches vanilla and only desyncs the sender's own connection.

## Already handled well
- **`MCRS|*` decoders:**
  - Every one caps the payload (`MAX_PAYLOAD` 16 KB, 32 KB for Art and Lod) and checks the version and exact lengths.
  - `registers()` is length-capped.
  - Counts are checked against the remaining length before allocating (Lod `n * 13`, Art, Biomes, Spec `count.min(64)`).
- **Primitive reads:**
  - `In::string(max)` bounds the length.
  - `read_fully` reads in `MAX_CHUNK` steps, so a claimed length is never preallocated.
  - NBT byte and int arrays are checked against an assumed heap. The `IntArray` capacity is capped at 1M.
- **Panic containment:** a panic in `handle_incoming` kicks only that player (`lib.rs:1301`, `crash.rs`). The panic strategy is unwind.
- **`MCRS|Sugg`:** a per-player limit per tick (`suggest.rs:524-532`), answered with the player's own permissions.
- **`MCRS|Lod`:** `MAX_QUEUE`, `MAX_INFLIGHT`, a byte and section budget per tick, the tick brake, level and coordinate checks, and reads on
  worker threads.
- **`MCRS|Art`:**
  - The PNG decoder's limits come from the declared size, before any allocation. Ogg Vorbis decoding has a time budget and a length cap,
    on a worker thread.
  - The SHA-256 is verified, and blob paths come from the hash (no client text in paths).
  - Quotas per kind, a total size limit, a download `MAX_QUEUE`, a rate in kB/s, an `OUTBOX_LIMIT` gate, `clean_text` titles, and only one
    upload in flight per name.
- **Voice:**
  - UDP sessions are sealed and authenticated.
  - Frames are limited per second and in size (`max_frame_bytes`).
  - The TCP fallback queues are bounded (`MAX_TCP_QUEUE`), and the pong does not amplify.
  - Group names and passwords are validated, `MAX_GROUPS` applies, and failed joins lock out (5 tries, 30 s).
- **Skin:** a fixed-size sheet, registration required, `MAX_UPLOADS` 8 per session.
- **Pick:** creative only, reach and loaded-chunk checks, slot <= 8.
- **Vehicle:** must be the boat's rider, the move is sanity-checked, finite values only, a cap of moves per tick.
- **Update server:** at most 8 active downloads, 2 per IP, 30 requests a minute.
- **World Studio admin socket:** loopback only, a random token, a client cap.
- **Vanilla's chat spam kick is ported** (`chat.rs:106`).
