//! The integrated server (single-player), headless: `IntegratedServer.tick` / `MinecraftServer.run` on a "Server thread" and
//! the in-memory connection the client talks to it through ([`MemoryPipe`], vanilla's `LocalConnection`).
//!
//! The world half is [`Host`]; this module adds what is only the integrated server's:
//! - the **run loop** (`MinecraftServer.run`: a millisecond accumulator, the 2000 ms catch-up cap with its warning, one tick per
//!   pass while every player sleeps, `sleep(1)`, `loading = true` after the first pass), with an injectable [`Clock`];
//! - `IntegratedServer.tick`: a paused game does not tick (no `ticks++`, no packet handling) and saves once when it pauses;
//! - the **connection phase** (`IntegratedConnectionListener.tick`, which `MinecraftServer.tickWorlds` calls after every world's
//!   tick, entities and tracker): a pending local login (`createForLogin`, `bind`, `onLogin`; no handshake, no encryption), then
//!   the handlers' tick - the new player's included - which read the packets the client sent (`LocalConnection.readQueue`)
//!   and answer a 255 (`handleDisconnect` + `onDisconnect`);
//! - the owner logging out stops the server (`onDisconnect`), `shutdown()` kicks everyone with "Server closed" and saves.
//!
//! Frames: the pipe carries byte chunks, each a whole number of packets (the id, then the body, as on a socket without
//! encryption); the server flushes each connection's outbox once per tick (after the login too, which is inside the tick).
//! A [`Handle`] runs it on a thread (the `World` is `!Send`: the [`Host`] is built on that thread); [`IntegratedServer::step`]
//! runs one `IntegratedServer.tick` on the caller's thread for deterministic tests.

use crate::host::{Host, HostConfig};
use crate::netio::is_queued;
use crate::{Net, Server};
use mc_core::level::NewLevel;
use mc_net::{In, NetError};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The packets held back by a simulated link delay ([`MemoryPipe::set_lag`]).
#[derive(Default)]
struct Lag {
    clock: u64,
    up: VecDeque<(u64, Vec<u8>)>,
    down: VecDeque<(u64, Vec<u8>)>,
}

#[derive(Default)]
struct Shared {
    /// The packets the client sent (`LocalConnection.readQueue` of the server's end), as byte chunks.
    to_server: Mutex<VecDeque<Vec<u8>>>,
    /// The `Block` objects' bounds, which the client's world and the server's worlds share (one JVM): both ends are given this handle.
    block_bounds: mc_core::world::BlockBounds,
    /// The cursors of the use packets the client sent, as the packet objects held them (`LocalConnection` passes the object, not the bytes
    /// the wire would round), in the order of the packets in `to_server`.
    exact_use: Mutex<VecDeque<[f32; 3]>>,
    /// What the server sent, in order.
    to_client: Mutex<VecDeque<Vec<u8>>>,
    /// Test harness (DEEP-BLOCK-LAG): a simulated link delay in ticks each way (0 = the pipe hands over at once, the shipped behaviour).
    lag_ticks: AtomicU32,
    lag: Mutex<Lag>,
    /// `IntegratedConnectionListener.setConnection(connection, name)`: a login waiting for the next tick's connection phase.
    login: Mutex<Option<String>>,
    /// `LocalConnection.paused` of the client's end: set by the client's game loop, read by the server thread.
    paused: AtomicBool,
    /// `!MinecraftServer.running` (set by `stop()`: the client's Save and Quit, the owner's logout, a `stop` command).
    stop: AtomicBool,
    /// `MinecraftServer.loading` (`isLoading`): true after the run loop's first pass.
    ready: AtomicBool,
    /// The server thread has ended.
    finished: AtomicBool,
    /// The server ended the player's connection (a kick, `Server closed`): the client reads what is queued, then sees it closed.
    server_closed: AtomicBool,
    /// The client's end was stopped (`LocalConnection.stop()`: Save and Quit / the window closed): the game is never paused.
    client_gone: AtomicBool,
    /// `MinecraftServer.loadingStage` (a translation key, `None` = no stage).
    stage: Mutex<Option<String>>,
    /// Why the server ended abnormally (a failed open, a crash): the client's disconnect screen shows it.
    error: Mutex<Option<String>>,
    /// `error` is an exception of the server thread (`MinecraftServer.run`'s `catch (Throwable)`: `onServerCrashed`), not a world that
    /// could not be opened.
    crashed: AtomicBool,
    /// The client's "Open to LAN" (`IntegratedServer.publish(mode, allowCommands)` is a call on the client thread in vanilla): the
    /// request waits for the server thread's next pass (it is served while the game is paused too), the answer is the port or none.
    publish_request: Mutex<Option<(i32, bool)>>,
    publish_result: Mutex<Option<Option<String>>>,
    /// `IntegratedServer.isPublished()`: the game is open to the LAN (the client no longer pauses it).
    published: AtomicBool,
    /// The owner's synced flags byte (entry 0: on fire 1, sneaking 2, sprinting 8, using an item 16, invisible 32) as the server's entity has it at the end of its
    /// last tick, or -1: the `EntityDataPacket` of a `LocalConnection` carries the server's live `SyncedData.Entry` objects, so the client reads what the value is
    /// when it handles the packet, not what it was when the packet was sent.
    owner_flags: AtomicI32,
    /// The client's wish for the view distance in chunks (0: none made): Render Distance and Server View, changed while the world runs.
    view_request: AtomicI32,
    /// The client's wish for the transport options (SETTINGS-AUDIT: Chunks Per Tick and Raw Local Chunks are live): the server acts on a change only.
    tuning: Mutex<Option<Tuning>>,
}

/// The transport options of the single-player server the client can change while the world runs: the chunks sent a tick (`chunk_send_rate`,
/// `chunk_send_auto`) and whether the bulk chunk packets of the in-memory connection go uncompressed (`memory_raw_chunks`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    pub chunk_send_rate: usize,
    pub chunk_send_auto: bool,
    pub raw_chunks: bool,
}

/// The connection between the client and the integrated server. Cloning shares it (the client keeps one end, the server
/// thread the other). Methods named for the client side are what `Minecraft` / `ClientNetworkHandler` do; the server side's
/// are private to this module.
#[derive(Clone, Default)]
pub struct MemoryPipe(Arc<Shared>);

impl MemoryPipe {
    pub fn new() -> Self {
        Self::default()
    }

    /// Client: asks for the login of `name` (`setConnection`; the server's next connection phase makes the player).
    pub fn connect(&self, name: &str) {
        self.0.client_gone.store(false, Ordering::SeqCst);
        self.0.server_closed.store(false, Ordering::SeqCst);
        *lock(&self.0.login) = Some(name.to_string());
    }

    /// Client: sends packets (whole packets, each the id then the body).
    pub fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let ticks = self.0.lag_ticks.load(Ordering::Relaxed);
            if ticks > 0 {
                let mut lag = lock(&self.0.lag);
                let due = lag.clock + u64::from(ticks);
                lag.up.push_back((due, bytes));
                return;
            }
            lock(&self.0.to_server).push_back(bytes);
        }
    }

    /// Test harness: delays every packet by `ticks` ticks each way (a ping of `2 * ticks` ticks; 0 = none). Call [`MemoryPipe::lag_step`] once a tick.
    #[doc(hidden)]
    pub fn set_lag(&self, ticks: u32) {
        self.0.lag_ticks.store(ticks, Ordering::Relaxed);
    }

    /// Test harness: one tick passes on the delayed link; what is due is handed over (in order).
    #[doc(hidden)]
    pub fn lag_step(&self) {
        let mut lag = lock(&self.0.lag);
        lag.clock += 1;
        let now = lag.clock;
        while lag.up.front().is_some_and(|(d, _)| *d <= now) {
            let (_, b) = lag.up.pop_front().expect("checked");
            lock(&self.0.to_server).push_back(b);
        }
        while lag.down.front().is_some_and(|(d, _)| *d <= now) {
            let (_, b) = lag.down.pop_front().expect("checked");
            lock(&self.0.to_client).push_back(b);
        }
    }

    /// Client: the exact cursor of a use packet just sent (see [`mc_net::Packet::exact_cursor`]).
    pub fn push_exact_use(&self, c: [f32; 3]) {
        lock(&self.0.exact_use).push_back(c);
    }

    /// The bounds of the shared block objects (see [`mc_core::world::BlockBounds`]): the client's world and the server's worlds hold this one.
    pub fn block_bounds(&self) -> mc_core::world::BlockBounds {
        // (`MC_SEPARATE_BLOCK_BOUNDS=1`: every world its own, as before P7-2's shared set - to tell a shared leftover's race from another cause)
        if std::env::var_os("MC_SEPARATE_BLOCK_BOUNDS").is_some() {
            return mc_core::world::BlockBounds::default();
        }
        self.0.block_bounds.clone()
    }

    /// Client: the server's current flags byte of the owner (see `Shared::owner_flags`), if it has one.
    pub fn owner_flags(&self) -> Option<i32> {
        let f = self.0.owner_flags.load(Ordering::SeqCst);
        (f >= 0).then_some(f)
    }

    /// The server's side of the pipe for the tests of the client: bytes the client reads as if the server had sent them.
    #[doc(hidden)]
    pub fn feed_client(&self, bytes: Vec<u8>) {
        self.push_to_client(bytes);
    }

    /// Client: the next chunk the server sent.
    pub fn recv(&self) -> Option<Vec<u8>> {
        lock(&self.0.to_client).pop_front()
    }

    /// Client: everything the server has sent so far, in order.
    pub fn recv_all(&self) -> Vec<Vec<u8>> {
        lock(&self.0.to_client).drain(..).collect()
    }

    /// Client: `IntegratedServer.publish(defaultGameMode, allowCommands)` (the "Open to LAN" screen): asks the server thread, which
    /// answers through [`MemoryPipe::take_publish_result`] (the port, or `None`: "commands.publish.failed").
    pub fn publish(&self, game_mode: i32, allow_commands: bool) {
        *lock(&self.0.publish_result) = None;
        *lock(&self.0.publish_request) = Some((game_mode, allow_commands));
    }

    /// Client: the answer to [`MemoryPipe::publish`], once, when the server has made it.
    pub fn take_publish_result(&self) -> Option<Option<String>> {
        lock(&self.0.publish_result).take()
    }

    /// Client: `IntegratedServer.isPublished()`.
    pub fn is_published(&self) -> bool {
        self.0.published.load(Ordering::SeqCst)
    }

    /// Client: the view distance the single-player server should have (chunks, 3..=80). Plain stores every frame are fine: the server thread
    /// looks at it once a tick and acts only on a change.
    pub fn set_view_distance(&self, chunks: i32) {
        self.0.view_request.store(chunks, Ordering::Relaxed);
    }

    fn view_request(&self) -> i32 {
        self.0.view_request.load(Ordering::Relaxed)
    }

    /// Client: the transport options the single-player server should have now (a plain store every frame is fine: the server thread acts on a change).
    pub fn set_tuning(&self, t: Tuning) {
        let mut g = lock(&self.0.tuning);
        if *g != Some(t) {
            *g = Some(t);
        }
    }

    fn tuning(&self) -> Option<Tuning> {
        *lock(&self.0.tuning)
    }

    /// Client: `LocalConnection.setPaused` (the game loop: a pausing screen in single-player, not published).
    pub fn set_paused(&self, paused: bool) {
        self.0.paused.store(paused, Ordering::SeqCst);
    }

    /// Client: `MinecraftServer.stop()` (`running = false`; the loop ends after its pass, then `shutdown()` saves).
    pub fn request_stop(&self) {
        self.0.stop.store(true, Ordering::SeqCst);
    }

    pub fn stop_requested(&self) -> bool {
        self.0.stop.load(Ordering::SeqCst)
    }

    /// SAVE-AUDIT 2: the client is about to exit abnormally (a Vulkan error, a panic): as `Minecraft.setWorld(null)` does, the server is
    /// asked to stop (it saves the players and the worlds in `shutdown()`), and this waits for its thread, at most `timeout`, so that the
    /// exit can never hang. True when the server thread has ended (saved), false at the timeout.
    pub fn stop_and_wait(&self, timeout: std::time::Duration) -> bool {
        self.close_client();
        self.request_stop();
        let end = std::time::Instant::now() + timeout;
        while !self.is_finished() {
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        true
    }

    /// Client: `LocalConnection.stop()` of its end (`setWorld(null)`): the server no longer treats the game as paused.
    pub fn close_client(&self) {
        self.0.client_gone.store(true, Ordering::SeqCst);
    }

    /// Client: `MinecraftServer.isLoading()`.
    pub fn is_ready(&self) -> bool {
        self.0.ready.load(Ordering::SeqCst)
    }

    /// Client: `MinecraftServer.getLoadingStage()` (`menu.loadingLevel` ..., `None` before and after).
    pub fn loading_stage(&self) -> Option<String> {
        lock(&self.0.stage).clone()
    }

    /// Client: the server ended the connection (read the rest of [`MemoryPipe::recv`] first).
    pub fn server_closed(&self) -> bool {
        self.0.server_closed.load(Ordering::SeqCst)
    }

    /// Client: the server thread has ended (normally, by a crash or because the world did not open).
    pub fn is_finished(&self) -> bool {
        self.0.finished.load(Ordering::SeqCst)
    }

    /// Client: why the server ended abnormally.
    pub fn error(&self) -> Option<String> {
        lock(&self.0.error).clone()
    }

    /// Client: the server thread ended with an exception (`MinecraftServer.onServerCrashed`: `Minecraft.integratedServerCrashed`), not
    /// because the world could not be opened.
    pub fn crashed(&self) -> bool {
        self.0.crashed.load(Ordering::SeqCst)
    }

    fn set_stage(&self, stage: Option<&str>) {
        *lock(&self.0.stage) = stage.map(str::to_string);
    }

    fn fail(&self, message: String) {
        *lock(&self.0.error) = Some(message);
    }

    /// `fail` for an exception of the thread (a panic).
    pub(crate) fn fail_crash(&self, message: String) {
        self.0.crashed.store(true, Ordering::SeqCst);
        self.fail(message);
    }

    fn take_publish(&self) -> Option<(i32, bool)> {
        lock(&self.0.publish_request).take()
    }

    fn set_publish_result(&self, port: Option<String>) {
        *lock(&self.0.publish_result) = Some(port);
    }

    fn take_login(&self) -> Option<String> {
        lock(&self.0.login).take()
    }

    fn take_exact_use(&self) -> Vec<[f32; 3]> {
        lock(&self.0.exact_use).drain(..).collect()
    }

    fn take_client_bytes(&self) -> Vec<Vec<u8>> {
        lock(&self.0.to_server).drain(..).collect()
    }

    fn push_to_client(&self, bytes: Vec<u8>) {
        let ticks = self.0.lag_ticks.load(Ordering::Relaxed);
        if ticks > 0 {
            let mut lag = lock(&self.0.lag);
            let due = lag.clock + u64::from(ticks);
            lag.down.push_back((due, bytes));
            return;
        }
        lock(&self.0.to_client).push_back(bytes);
    }
}

/// Splits a stream into whole packets (each: the id byte, then the body, as the registry reads it); what is left of a packet
/// that is not complete yet stays in `buf`. `Err(id)`: a byte the registry has no packet for (or a body it cannot read).
pub fn split_packets(buf: &mut Vec<u8>) -> Result<Vec<Vec<u8>>, u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let id = buf[pos];
        let Some(mut p) = mc_net::create(id) else { return Err(id) };
        let mut r = In::new(&buf[pos + 1..]);
        match p.read(&mut r) {
            Err(NetError::Eof) => break,
            Err(_) => return Err(id),
            Ok(()) => {}
        }
        let end = buf.len() - r.remaining();
        out.push(buf[pos..end].to_vec());
        pos = end;
    }
    buf.drain(..pos);
    Ok(out)
}

/// `System.nanoTime() / 1000000` and `Thread.sleep`, replaceable by a fake in tests.
pub trait Clock {
    fn millis(&mut self) -> i64;
    fn sleep(&mut self, ms: u64);
}

/// The real clock: `MinecraftServer.getTimeMillis()` is `System.currentTimeMillis()`, the wall clock since the epoch (not a
/// monotonic one: a system time change is "Can't keep up!" / "Time ran backwards!" as in vanilla, and `lastWarnTime`'s
/// initial 0 is decades behind it, so the first late pass is capped at once, not only after 15 s of server time).
pub struct SystemClock;

impl SystemClock {
    pub fn new() -> Self {
        SystemClock
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn millis(&mut self) -> i64 {
        // (`System.currentTimeMillis()`: a clock before the epoch reads negative)
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(e) => -(e.duration().as_millis() as i64),
        }
    }
    fn sleep(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// What the run loop ticks: `IntegratedServer.tick()` and `worlds[0].canSkipNight()`.
pub trait TickTarget {
    fn tick(&mut self);
    fn can_skip_night(&self) -> bool;
}

/// The state of `MinecraftServer.run`'s loop (its locals and `lastWarnTime`).
#[derive(Debug)]
pub struct RunLoop {
    /// `var1`: the time of the previous pass.
    last: i64,
    /// `var51`: milliseconds not yet ticked.
    acc: i64,
    /// `lastWarnTime`.
    last_warn: i64,
    /// How often "Can't keep up!" / "Time ran backwards!" were logged.
    pub cant_keep_up: u32,
    pub time_backwards: u32,
}

impl RunLoop {
    /// `long var1 = getTimeMillis()` after `init()` returned.
    pub fn new(now: i64) -> Self {
        RunLoop { last: now, acc: 0, last_warn: 0, cant_keep_up: 0, time_backwards: 0 }
    }

    /// The milliseconds the accumulator holds.
    pub fn pending(&self) -> i64 {
        self.acc
    }

    /// One pass of the loop body at time `now` (not the `sleep(1)` and `loading = true` that follow): returns how many times
    /// `tick()` was called.
    pub fn pass(&mut self, now: i64, target: &mut impl TickTarget) -> u32 {
        let mut elapsed = now - self.last;
        // (the cap applies only when its warning is due: within 15 s of the last one a long gap is ticked in full)
        if elapsed > 2000 && self.last - self.last_warn >= 15000 {
            crate::slog!("Can't keep up! Did the system time change, or is the server overloaded?");
            self.cant_keep_up += 1;
            elapsed = 2000;
            self.last_warn = self.last;
        }
        if elapsed < 0 {
            crate::slog!("Time ran backwards! Did the system time change?");
            self.time_backwards += 1;
            elapsed = 0;
        }
        self.acc += elapsed;
        self.last = now;
        let mut ticks = 0;
        if target.can_skip_night() {
            target.tick();
            ticks += 1;
            self.acc = 0;
        } else {
            while self.acc > 50 {
                self.acc -= 50;
                target.tick();
                ticks += 1;
            }
        }
        ticks
    }
}

/// The server's end of the pipe and the owner's connection.
struct Link {
    pipe: MemoryPipe,
    /// `MinecraftServer.getUsername()`: the player who owns the world.
    owner: String,
    /// The connection number of the player on the pipe (`IntegratedConnectionListener.connected`, `connection`).
    conn: Option<u32>,
    /// Bytes read from the client and not yet a whole packet.
    buf: Vec<u8>,
}

impl Link {
    /// `IntegratedConnectionListener.tick`, up to the handlers' tick (which follows in `Server::tick_with`): a pending login
    /// makes the player, then what the client sent is handed to the handler's queue for this tick.
    fn connection_phase(&mut self, server: &mut Server) {
        if let Some(name) = self.pipe.take_login() {
            if self.conn.is_some() {
                // (`createForLogin` kicks a player of the same name: "You logged in from another location")
                panic!("a second login on the memory connection is not ported");
            }
            // `createForLogin(name)`, `connection.bind(playerConnection)`, `onLogin(connection, player)`: no handshake, no key
            // exchange, no login packets of 252 / 253 / 205
            let idx = server.login(&name);
            let net = server.net();
            // (`LocalConnection.getAddress`: 127.0.0.1:0)
            net.players[idx].ip = Some("127.0.0.1".to_string());
            net.players[idx].memory = true;
            self.conn = Some(net.players[idx].conn);
            // `LocalConnection.send` puts a packet on the client's queue at once: a packet sent early in a long tick (the dimension change)
            // goes into the pipe at once (`Net::flush_now`); the LAN players' sockets get theirs the same way
            let (pipe, owner) = (self.pipe.clone(), net.players[idx].conn);
            net.eager_flush = Some(std::rc::Rc::new(move |net, i| {
                let conn = net.players[i].conn;
                if conn == owner {
                    let out = std::mem::take(&mut net.players[i].outbox);
                    if !out.is_empty() {
                        pipe.push_to_client(out);
                    }
                } else if let Some(lan) = net.lan.clone() {
                    if let Ok(mut l) = lan.try_borrow_mut() {
                        if let Some(listener) = l.listener.as_mut() {
                            listener.flush_player(net, conn);
                        }
                    }
                }
            }));
            self.buf.clear();
        }
        // `ListenThread.tick()` of a published game: the pending connections' login, the sockets' players' packets (queued for this tick)
        if let Some(lan) = server.net().lan.clone() {
            let tick = server.net().ticks;
            if let Some(listener) = lan.borrow_mut().listener.as_mut() {
                listener.poll_at(server, tick);
            }
        }
        for chunk in self.pipe.take_client_bytes() {
            self.buf.extend_from_slice(&chunk);
        }
        let Some(conn) = self.conn else {
            // no player: whatever a client wrote before its login is dropped with its connection
            self.buf.clear();
            return;
        };
        let packets = split_packets(&mut self.buf).unwrap_or_else(|id| panic!("the memory connection carried a bad packet (id {id})"));
        let net = server.net();
        let tick = net.ticks;
        let Some(idx) = net.players.iter().position(|p| p.conn == conn) else { return };
        net.players[idx].exact_use.extend(self.pipe.take_exact_use());
        for raw in packets {
            let id = raw[0];
            // `LocalConnection.accept`: the handler's `readQueue`, drained by its `tick()`. (Ids 0, 4, 6, 35, 200 are handled at
            // once on the sender's thread in vanilla; here they wait for the tick like everything else: the socket layer's rule.)
            if id == 255 || is_queued(id) {
                server.queue_incoming(idx, tick, raw);
            } else if id == 9 {
                // `handlePlayerRespawn` does nothing
            } else if id == mc_net::voice_packet::ID {
                // VOICE: the owner's frame of the TCP fallback (its UDP to this machine did not get through); the relay's thread takes it, no tick
                // is waited for. A server without voice ignores it.
                server.net().voice_tcp_raw(conn, &raw);
            } else {
                // every other packet has no handler in the game: `handleUnknownPacket` kicks (the ones after it are never read)
                server.disconnect_conn(conn, "Protocol error, unexpected packet");
                break;
            }
        }
    }

    /// The tick's end: what the connection was sent goes into the pipe (and a player who left is let go of: its last packets,
    /// then the pipe reads as closed).
    fn flush(&mut self, server: &mut Server) {
        self.flush_owner(server);
        // (the players on the LAN sockets: what the tick sent them goes out now)
        if let Some(lan) = server.net().lan.clone() {
            if let Some(listener) = lan.borrow_mut().listener.as_mut() {
                listener.flush(server);
            }
        }
    }

    fn flush_owner(&mut self, server: &mut Server) {
        let Some(conn) = self.conn else { return };
        let flags = {
            let eid = server.net().players.iter().find(|p| p.conn == conn).map(|p| p.eid);
            match eid.and_then(|e| server.world.entity_map.get(&e)) {
                Some(mc_core::entity::Entity::Player(p)) => {
                    let b = &p.base;
                    (b.fire_flag as i32) | (b.sneaking as i32) << 1 | (b.sprinting as i32) << 3 | (b.using_item as i32) << 4 | (b.invisible as i32) << 5
                }
                _ => -1,
            }
        };
        self.pipe.0.owner_flags.store(flags, Ordering::SeqCst);
        trace_server_state(server, conn);
        let net = server.net();
        let mut out = Vec::new();
        let mut closed = false;
        if let Some(p) = net.players.iter_mut().find(|p| p.conn == conn) {
            out = std::mem::take(&mut p.outbox);
        } else {
            // the server let the player go (255, a kick, `Server closed`): what it was sent last, then the connection ends
            let mut gone: Vec<(i32, String)> = Vec::new();
            net.departed.retain_mut(|p| {
                if p.conn == conn {
                    gone.push((p.network_id, p.name.clone()));
                    // (`LocalConnection.send` drops what was sent after the connection closed)
                    if let Some(n) = p.closed_at {
                        p.outbox.truncate(n);
                    }
                    out.append(&mut p.outbox);
                    closed = true;
                    false
                } else {
                    true
                }
            });
            for (nid, name) in gone {
                net.forget_conn(conn, nid, &name);
            }
        }
        if !out.is_empty() {
            self.pipe.push_to_client(out);
        }
        if closed {
            self.conn = None;
            self.pipe.0.server_closed.store(true, Ordering::SeqCst);
        }
    }
}

/// A hook run on the `Net` while the world opens (see [`IntegratedConfig::setup`]).
pub type Setup = Box<dyn FnOnce(&mut Net, &NewLevel) + Send>;

/// What [`IntegratedServer::spawn`] needs.
pub struct IntegratedConfig {
    pub host: HostConfig,
    /// The session's user name (`MinecraftServer.getUsername()`): the owner. Its logout ends the server.
    pub owner: String,
    /// Run on the `Net` after the defaults (the game mode and hardcore of the level), before the first save: ops, rules ...
    pub setup: Option<Setup>,
    /// The interface Open to LAN uses (tests: the loopback); `None`: `MC_LAN_HOST` or vanilla's every interface.
    pub lan_net: Option<crate::lan::LanNet>,
}

impl IntegratedConfig {
    pub fn new(host: HostConfig, owner: &str) -> Self {
        IntegratedConfig { host, owner: owner.to_string(), setup: None, lan_net: None }
    }
}

impl HostConfig {
    /// What `IntegratedServer` runs with (`init`, `IntegratedPlayerManager`, `loadWorld`) for the world in `dir`, given the client's
    /// difficulty option (`options.difficulty`) and the level's own game mode: offline, animals, NPCs, PvP and flight on, monsters
    /// unless the difficulty is peaceful (`setDifficulty`), view distance 10 (`IntegratedPlayerManager`), 8 players, the base
    /// `getSpawnProtectionRadius()` of 16 (it only spreads where a new player appears: `isSpawnProtected` is always false).
    pub fn integrated(dir: PathBuf, world_name: &str, game_mode: i32, difficulty: i32, files: PathBuf) -> HostConfig {
        HostConfig {
            clock_seed: None,
            dir,
            world_name: world_name.to_string(),
            seed: 0,
            level_type: "default".into(),
            generate_structures: true,
            generator_settings: String::new(),
            game_mode,
            difficulty,
            monsters: difficulty > 0,
            spawn_animals: true,
            pvp: true,
            view_distance: 10,
            simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
            monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
            mob_caps: mc_core::world::MobCaps::VANILLA,
            server_relight: false,
            modern_trapdoors: false,
            craft_shift_grid: true,
            sort_assist: true,
            backports: mc_backports::Backports::none(),
            enderman_griefing: true,
            tick_limit_to_view: true,
            drop_unloaded_ticks: false,
            snow_golem_damage: 0,
            mob_perf: mc_core::world::MobPerf::OFF,
            deep_rules: mc_core::world::DeepRules::OFF,
            announce_achievements: false,
            world_stamp: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            dry_nether_end: false,
            announce_sleep: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_death_odds: 0,
            modern_commands: false,
            enchanting_rework: None,
            mob_difficulty: None,
            breakable_bedrock: None,
            villagers: None,
            worldgen: None,
            worldgen_bounds: None,
            content_packs: false,
            max_players: 8,
            spawn_protection: 16,
            allow_flight: true,
            spawn_npcs: true,
            allow_nether: true,
            hardcore: false,
            files,
        }
    }
}

/// The single-player identity of an open world (`IntegratedServer` and its player manager): not dedicated, `isSingleplayer()` with
/// `owner` as the user, the level's `allowCommands` as the cheats, operator level 4, command blocks on. The world, the Nether and the
/// End are told they are not dedicated (a fall hurts a new player). The `Player` data of level.dat is already in the `Net`
/// ([`Host::open_integrated`]); the owner's logout, difficulty and the rest read these flags.
pub fn apply_rules(host: &mut Host, owner: &str) {
    let cheats = host.level.allow_commands;
    let net = host.server.net();
    net.dedicated = false;
    net.singleplayer = true;
    net.cheats = cheats;
    net.single_user = owner.to_string();
    net.command_blocks = true;
    net.op_level = 4;
    // (the registry is built on first use, from `dedicated`)
    net.registry = None;
    for o in net.others.iter_mut() {
        o.world.dedicated = false;
    }
    host.server.world.dedicated = false;
}

/// `IntegratedServer`: a [`Host`] with the run loop, the pause and the memory connection.
pub struct IntegratedServer {
    pub host: Host,
    link: Link,
    /// `IntegratedServer.paused`.
    paused: bool,
    /// How often the game saved because it paused ("Saving and pausing game...").
    pub pause_saves: u32,
    /// The extension `worldgen`, live mode (WG-B5): the World Studio admin socket of a world that has a worldgen folder.
    admin: Option<crate::worldgen_admin::AdminServer>,
    /// The last view distance the client asked for (the server acts on a change only).
    last_view_request: i32,
    /// The last transport options the client asked for (the server acts on a change only).
    last_tuning: Option<Tuning>,
}

impl IntegratedServer {
    /// `IntegratedServer.init`, on the calling thread (the world is `!Send`): stage `menu.loadingLevel` while the world opens
    /// (`Host::open`: load or create, Nether, End, the spawn area; vanilla's `menu.generatingTerrain` stage inside it has no
    /// hook there), then the stage is cleared.
    pub fn open(cfg: IntegratedConfig, pipe: MemoryPipe) -> Result<IntegratedServer, String> {
        pipe.set_stage(Some("menu.loadingLevel"));
        let IntegratedConfig { host, owner, setup, lan_net } = cfg;
        let opened = Host::open_integrated(host, |net, level| {
            net.default_game_mode = level.game_type;
            net.hardcore = level.hardcore;
            if let Some(f) = setup {
                f(net, level);
            }
        });
        pipe.set_stage(None);
        let mut opened = opened?;
        apply_rules(&mut opened, &owner);
        let mut server = Self::from_host(opened, pipe, &owner);
        if let (Some(n), Some(lan)) = (lan_net, server.host.server.net().lan.clone()) {
            lan.borrow_mut().net = n;
        }
        // (the extension `worldgen`: only a world that has the folder, i.e. the extension is on)
        server.start_worldgen_admin();
        Ok(server)
    }

    /// Wraps an open [`Host`] (the tests build theirs). Network mode is on: packets go to the outboxes the pipe flushes.
    pub fn from_host(mut host: Host, pipe: MemoryPipe, owner: &str) -> IntegratedServer {
        let motd = format!("{owner} - {}", host.level.level_name);
        // (one JVM: the server's worlds and the client's share the block objects, and so what a ray trace or a collision left in their bounds)
        host.server.world.share_block_bounds(pipe.block_bounds());
        for o in host.server.net().others.iter_mut() {
            o.world.share_block_bounds(pipe.block_bounds());
        }
        let net = host.server.net();
        net.net_mode = true;
        net.track_connection_losses = true;
        // (`IntegratedServer.init`: `setMotd(username + " - " + world name)`; `publish` opens the listener and the pinger later)
        net.lan = Some(std::rc::Rc::new(std::cell::RefCell::new(crate::lan::LanHost::new(&motd))));
        IntegratedServer {
            host,
            link: Link { pipe, owner: owner.to_string(), conn: None, buf: Vec::new() },
            paused: false,
            pause_saves: 0,
            admin: None,
            last_view_request: 0,
            last_tuning: None,
        }
    }

    /// Opens the World Studio admin socket (`<world>/worldgen/admin.json`) when the world has a worldgen folder (`open` does it).
    /// A failure is a log line, never a failed world.
    pub fn start_worldgen_admin(&mut self) {
        if self.admin.is_some() || self.host.worldgen.is_none() {
            return;
        }
        match crate::worldgen_admin::AdminServer::start(&self.host.dir) {
            Ok(a) => {
                crate::slog!("World Studio admin socket on 127.0.0.1:{}", a.port());
                self.admin = Some(a);
            }
            Err(e) => crate::slog!("(the World Studio admin socket could not start: {e})"),
        }
    }

    /// The admin socket's port, when it is open.
    pub fn worldgen_admin_port(&self) -> Option<u16> {
        self.admin.as_ref().map(|a| a.port())
    }

    pub fn pipe(&self) -> &MemoryPipe {
        &self.link.pipe
    }

    /// `MinecraftServer.ticks`.
    pub fn ticks(&mut self) -> i32 {
        self.host.server.net().ticks
    }

    /// `IntegratedConnectionListener.isPaused`: a connected, open connection whose client end says paused.
    fn is_paused(&self) -> bool {
        self.link.conn.is_some() && !self.link.pipe.0.client_gone.load(Ordering::SeqCst) && self.link.pipe.0.paused.load(Ordering::SeqCst)
    }

    /// `IntegratedServer.tick()`: the paused flag follows the client's; on the change to paused the game is saved once; a paused
    /// game skips `MinecraftServer.tick()` (no world tick, no `ticks++`, no packets handled). Otherwise one tick with the
    /// connection phase inside it, then the outbox goes into the pipe.
    pub fn tick(&mut self) {
        self.serve_publish();
        // (a live Render Distance / Server View change of the client: the chunk maps follow at their next tick)
        let want = self.link.pipe.view_request();
        if want > 0 && want != self.last_view_request {
            self.last_view_request = want;
            self.host.server.set_view_distance(want);
        }
        // (Chunks Per Tick and Raw Local Chunks, live: the next chunks sent follow them)
        if let Some(t) = self.link.pipe.tuning().filter(|t| self.last_tuning != Some(*t)) {
            self.last_tuning = Some(t);
            let net = self.host.server.net();
            net.chunk_send_rate = t.chunk_send_rate;
            net.chunk_send_auto = t.chunk_send_auto;
            net.memory_raw_chunks = t.raw_chunks;
        }
        // (before the pause check: the app's requests are answered while the game menu is open too)
        if let Some(a) = self.admin.as_mut() {
            a.poll(&mut self.host);
        }
        let was = self.paused;
        self.paused = self.is_paused();
        if !was && self.paused {
            crate::slog!("Saving and pausing game...");
            self.host.save(false);
            self.pause_saves += 1;
        }
        if self.paused {
            // (SAVE-FIX F5: a paused game still owns its world: the lock stays fresh for the tools)
            self.host.heartbeat();
            return;
        }
        let Self { host, link, .. } = self;
        let stop = host.tick_with(|server| link.connection_phase(server));
        // (`/publish` published the game inside the tick: the client's `isPublished()` reads the same flag)
        if host.server.net().lan.as_ref().is_some_and(|l| l.borrow().published) {
            link.pipe.0.published.store(true, Ordering::SeqCst);
        }
        // `deleteWorldAndStop` (the owner died in a hardcore world): the world's folder is deleted, nothing is saved from then on
        if host.server.net().delete_world_requested && host.dir.exists() {
            crate::slog!("Deleting the world {}", host.dir.display());
            // (the File IO Threads finish first, or a late flush would make the folder again)
            host.wait_chunk_io();
            let _ = std::fs::remove_dir_all(&host.dir);
        }
        let losses = std::mem::take(&mut host.server.net().connection_losses);
        // `ServerPlayNetworkHandler.onDisconnect`: the owner's connection ended -> "Stopping singleplayer server as player logged out"
        if losses.contains(&link.owner) {
            crate::slog!("Stopping singleplayer server as player logged out");
            link.pipe.request_stop();
        }
        if stop {
            link.pipe.request_stop();
        }
        link.flush(&mut host.server);
        if mc_core::memstat::enabled() && host.server.net().ticks % 600 == 0 {
            let t = host.server.net().ticks;
            mc_core::memstat::report(&format!("server t={t}"), &host.server.mem_counts());
        }
    }

    /// The client's "Open to LAN" (`publish`), run on this thread: the screen that asked has paused the game, so this is not behind the
    /// pause check. The answer (and `isPublished`) go back through the pipe.
    pub fn serve_publish(&mut self) {
        let Some((mode, cheats)) = self.link.pipe.take_publish() else { return };
        let net = self.host.server.net();
        let lan = net.lan.clone().expect("an integrated server has its LAN host");
        let port = lan.borrow_mut().publish(net, mode, cheats);
        if lan.borrow().published {
            self.link.pipe.0.published.store(true, Ordering::SeqCst);
        }
        self.link.pipe.set_publish_result(port);
    }

    /// One `IntegratedServer.tick()` and the end of a run-loop pass (`loading = true`), without a thread: the deterministic mode.
    pub fn step(&mut self) {
        self.tick();
        self.link.pipe.0.ready.store(true, Ordering::SeqCst);
    }

    /// `MinecraftServer.shutdown()` (the `finally` of `run`): `PlayerManager.onServerClosed` kicks everyone ("Server closed", the
    /// players are saved as they leave), then the players and the worlds are saved. The client reads the kick, then the pipe
    /// reads as closed.
    pub fn shutdown(&mut self) {
        crate::slog!("Stopping server");
        let started = std::time::SystemTime::now();
        self.host.server.close_connections("Server closed");
        let Self { host, link, .. } = self;
        link.flush(&mut host.server);
        crate::slog!("Saving worlds");
        host.shutdown();
        // (SAVE-FIX F4: a final save that started failing - a disk that was full for a moment, a file a scanner held - is tried again twice before the
        // world is given up; what still fails is shown to the player by the client, see `save_warning`)
        for attempt in 1..=2 {
            if !mc_core::save_health::all().iter().any(|h| h.since >= started) {
                break;
            }
            crate::slog!("The world could not be saved: trying again ({attempt}/2)");
            std::thread::sleep(std::time::Duration::from_millis(1500));
            host.shutdown();
        }
        // (`shutdown`: the connection listener closes, then the pinger is interrupted)
        if let Some(lan) = host.server.net().lan.clone() {
            lan.borrow_mut().close();
        }
        link.pipe.0.server_closed.store(true, Ordering::SeqCst);
    }

    /// `MinecraftServer.run` after `init()`: the loop with `clock`, then `shutdown()`. A panic (a feature that is not ported) is
    /// `run`'s `catch (Throwable)`: the crash report is written and the world saved ([`Host::crash`]); the message is the error.
    pub fn run(&mut self, clock: &mut impl Clock) -> Result<(), String> {
        let mut rl = RunLoop::new(clock.millis());
        let looped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while !self.link.pipe.stop_requested() {
                // (DEEP-TNT-FREEZE: the watchdog's sign of life)
                crate::crash_watch::beat();
                let now = clock.millis();
                rl.pass(now, self);
                crate::crash_watch::beat();
                mc_core::hang_note::set(mc_core::hang_note::Note::Idle);
                clock.sleep(1);
                self.link.pipe.0.ready.store(true, Ordering::SeqCst);
            }
            self.shutdown();
        }));
        match looped {
            Ok(()) => Ok(()),
            Err(payload) => {
                let message = crate::crash::payload_message(&*payload);
                self.host.crash(payload);
                self.link.pipe.fail_crash(message.clone());
                // (what the world still had for the client)
                let Self { host, link, .. } = self;
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| link.flush(&mut host.server)));
                link.pipe.0.server_closed.store(true, Ordering::SeqCst);
                Err(message)
            }
        }
    }

    /// Starts the "Server thread" with the real clock.
    pub fn spawn(cfg: IntegratedConfig) -> Handle {
        Self::spawn_with_clock(cfg, SystemClock::new())
    }

    /// [`IntegratedServer::spawn`] with another clock.
    pub fn spawn_with_clock<C: Clock + Send + 'static>(cfg: IntegratedConfig, clock: C) -> Handle {
        let pipe = MemoryPipe::new();
        let mine = pipe.clone();
        let join = std::thread::Builder::new()
            .name("Server thread".into())
            // (the default 2 MiB is small for the port's frames: worldgen, nested explosions, light floods; the main thread has 256 MiB, the world loader 64)
            .stack_size(256 << 20)
            .spawn(move || {
                struct Done(MemoryPipe);
                impl Drop for Done {
                    fn drop(&mut self) {
                        self.0.0.finished.store(true, Ordering::SeqCst);
                    }
                }
                let _done = Done(pipe.clone());
                let mut clock = clock;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let files = cfg.host.files.clone();
                    let mut server = IntegratedServer::open(cfg, pipe.clone())?;
                    // DEEP-TNT-FREEZE: a tick that never ends (no panic, so no report) is written up after 90 s and ends the game as a crash
                    // of the server thread; `MC_WATCHDOG_SECONDS` changes the limit, 0 turns it off
                    let limit = std::env::var("MC_WATCHDOG_SECONDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(90);
                    if limit > 0 {
                        let (p_done, p_stop, p_fail) = (pipe.clone(), pipe.clone(), pipe.clone());
                        crate::crash_watch::beat();
                        crate::crash_watch::spawn_watchdog(
                            files,
                            std::time::Duration::from_secs(limit),
                            crate::crash_watch::stop_limit(),
                            move || p_done.is_finished(),
                            move || p_stop.stop_requested(),
                            move |message| {
                                p_fail.set_stage(None);
                                p_fail.fail_crash(message);
                                // (the client reads the end of the connection: its game crashes with the report)
                                p_fail.0.server_closed.store(true, Ordering::SeqCst);
                            },
                        );
                    }
                    server.run(&mut clock)
                }));
                match result {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(message)) => {
                        pipe.fail(message.clone());
                        Err(message)
                    }
                    Err(payload) => {
                        let message = crate::crash::payload_message(&*payload);
                        pipe.set_stage(None);
                        pipe.fail_crash(message.clone());
                        Err(message)
                    }
                }
            })
            .expect("the server thread starts");
        Handle { pipe: mine, join: Some(join) }
    }
}

impl TickTarget for IntegratedServer {
    fn tick(&mut self) {
        IntegratedServer::tick(self);
    }

    /// `worlds[0].canSkipNight()` (the overworld is in the slot between ticks).
    fn can_skip_night(&self) -> bool {
        self.host.server.world.can_skip_night()
    }
}

/// A running integrated server: the client's end of the pipe and the thread.
pub struct Handle {
    pub pipe: MemoryPipe,
    join: Option<std::thread::JoinHandle<Result<(), String>>>,
}

impl Handle {
    /// Waits for the server thread (`Err`: it did not open the world, or crashed).
    pub fn join(mut self) -> Result<(), String> {
        match self.join.take().expect("joined once").join() {
            Ok(r) => r,
            Err(payload) => Err(crate::crash::payload_message(&*payload)),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(|j| j.is_finished())
    }

    /// [`Handle::join`] with an end: waits for the server thread until it ends, the watchdog calls it hung ([`MemoryPipe::crashed`] while
    /// stopping) or `limit` has passed. A thread that is still running is left alone (detached; it cannot be saved from outside without
    /// racing it) and the outcome is [`StopWait::Hung`] with the reason. `poll` runs between the checks (the caller's frame work).
    pub fn wait_stopped(self, limit: std::time::Duration, mut poll: impl FnMut()) -> StopWait {
        let start = std::time::Instant::now();
        let mut crashed_since: Option<std::time::Instant> = None;
        loop {
            if self.is_finished() {
                return StopWait::Stopped(self.join());
            }
            // (a thread that panicked while stopping ends within moments: `crashed` is set a little before it returns; one that is still
            // running 2 s later is the watchdog's hang)
            if self.pipe.crashed() && crashed_since.get_or_insert_with(std::time::Instant::now).elapsed() >= std::time::Duration::from_secs(2) {
                let why = self.pipe.error().unwrap_or_else(|| "the server thread hung".into());
                return StopWait::Hung(why);
            }
            if start.elapsed() >= limit {
                return StopWait::Hung(format!("the server thread did not end within {} s of the stop", limit.as_secs()));
            }
            poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// The end of [`Handle::wait_stopped`].
#[derive(Debug, PartialEq)]
pub enum StopWait {
    /// The thread ended: [`Handle::join`]'s answer.
    Stopped(Result<(), String>),
    /// It did not (the reason): the program should end without it.
    Hung(String),
}

/// `MC_TRACE_SRV=1` (INTERACT-AUDIT harness; the cells are `MC_TRACE_P86_WATCH`, `x:y:z;...`): the server's watched cells, the owner's inventory, food
/// and the number of non-player entities, printed as `[psrv] ...` whenever they change (the original's `SRVST` of `SceneShot`'s `simsrv`).
fn trace_server_state(server: &mut Server, conn: u32) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    if !*ON.get_or_init(|| std::env::var_os("MC_TRACE_SRV").is_some()) {
        return;
    }
    let Some(eid) = server.net().players.iter().find(|p| p.conn == conn).map(|p| p.eid) else { return };
    let mut s = String::from(" cells=");
    for c in std::env::var("MC_TRACE_P86_WATCH").unwrap_or_default().split(';').filter(|c| !c.is_empty()) {
        let n: Vec<i32> = c.split(':').filter_map(|v| v.parse().ok()).collect();
        if let [x, y, z] = n[..] {
            s.push_str(&format!("{}/{},", server.world.get_block(x, y, z), server.world.get_block_metadata(x, y, z)));
        }
    }
    let text = |st: &Option<mc_core::item::ItemStack>| st.as_ref().map(|st| format!("{}x{}d{}{}", st.id, st.size, st.metadata, if st.nbt.is_some() { "t" } else { "" }));
    s.push_str(" inv=");
    if let Some(mc_core::entity::Entity::Player(p)) = server.world.entity_map.get(&eid) {
        for (i, st) in p.inventory.items.iter().enumerate() {
            if let Some(t) = text(st) {
                s.push_str(&format!("{i}:{t},"));
            }
        }
        for (i, st) in p.inventory.armor.iter().enumerate() {
            if let Some(t) = text(st) {
                s.push_str(&format!("a{i}:{t},"));
            }
        }
        s.push_str(&format!(" food={}", p.food_level));
    }
    // (the entities that were not there at the first sample, within 8 blocks of `MC_TRACE_SRV_AT=x,z`: what the click made; the wandering mobs of
    // the spots around are not counted)
    static KNOWN: std::sync::Mutex<Option<std::collections::HashSet<u64>>> = std::sync::Mutex::new(None);
    let at: Vec<f64> = std::env::var("MC_TRACE_SRV_AT").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
    let mut known = KNOWN.lock().unwrap();
    let n = if let Some(set) = known.as_ref() {
        server
            .world
            .entity_map
            .iter()
            .filter(|(id, e)| !matches!(e, mc_core::entity::Entity::Player(_)) && !set.contains(id))
            .filter(|(_, e)| at.len() != 2 || (e.base().x - at[0]).powi(2) + (e.base().z - at[1]).powi(2) <= 64.0)
            .count()
    } else {
        // (the first sample is taken once the player stands at its spot: the world around it has loaded its entities by then)
        let near = match server.world.entity_map.get(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => at.len() != 2 || (p.base.x - at[0]).powi(2) + (p.base.z - at[1]).powi(2) <= 6.25,
            _ => false,
        };
        // (and 35 ticks later: the original's trace starts 100 ticks into its world, the chunks round the spot have loaded their mobs)
        static NEAR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let seen = if near { NEAR.fetch_add(1, std::sync::atomic::Ordering::Relaxed) } else { 0 };
        if near && (seen == 0 || seen == 8) {
            let list: Vec<String> = server.world.entity_map.iter().filter(|(_, e)| at.len() == 2 && (e.base().x - at[0]).powi(2) + (e.base().z - at[1]).powi(2) <= 400.0).map(|(id, e)| format!("{id}@{:.2},{:.2},{:.2}", e.base().x, e.base().y, e.base().z)).collect();
            crate::slog!("[psrv-ents] early {seen}: {list:?}");
        }
        if near && seen >= 35 {
            *known = Some(server.world.entity_map.keys().copied().collect());
            // (the mobs round the spot, to see why a click found none)
            let list: Vec<String> = server.world.entity_map.iter().filter(|(_, e)| at.len() == 2 && (e.base().x - at[0]).powi(2) + (e.base().z - at[1]).powi(2) <= 64.0).map(|(id, e)| format!("{id}@{:.2},{:.2},{:.2}", e.base().x, e.base().y, e.base().z)).collect();
            crate::slog!("[psrv-ents] {list:?}");
        }
        0
    };
    drop(known);
    s.push_str(&format!(" ents={n}"));
    let mut last = LAST.lock().unwrap();
    if *last != s {
        crate::slog!("[psrv]{s}");
        *last = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::packets_gen::Disconnect;
    use mc_net::{JString, Out, Packet};
    use std::path::{Path, PathBuf};

    // ---- the wait for a stopping server (THREADS-AUDIT 1)

    #[test]
    fn the_wait_for_the_server_thread_ends_when_it_does() {
        let h = Handle { pipe: MemoryPipe::new(), join: Some(std::thread::spawn(|| Ok(()))) };
        assert_eq!(h.wait_stopped(std::time::Duration::from_secs(30), || {}), StopWait::Stopped(Ok(())));
        let h = Handle { pipe: MemoryPipe::new(), join: Some(std::thread::spawn(|| Err("no world".to_string()))) };
        assert_eq!(h.wait_stopped(std::time::Duration::from_secs(30), || {}), StopWait::Stopped(Err("no world".into())));
    }

    #[test]
    fn the_wait_for_a_hung_server_thread_is_bounded_and_leaves_the_thread() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let h = Handle { pipe: MemoryPipe::new(), join: Some(std::thread::spawn(move || { let _ = rx.recv(); Ok(()) })) };
        let t = std::time::Instant::now();
        let mut polls = 0;
        let got = h.wait_stopped(std::time::Duration::from_millis(200), || polls += 1);
        assert!(matches!(&got, StopWait::Hung(m) if m.contains("did not end")), "{got:?}");
        assert!(t.elapsed() < std::time::Duration::from_secs(10) && polls > 0);
        let _ = tx.send(());
    }

    #[test]
    fn a_thread_that_panicked_while_stopping_is_joined_not_called_hung() {
        let pipe = MemoryPipe::new();
        pipe.fail_crash("boom".into());
        let h = Handle { pipe, join: Some(std::thread::spawn(|| { std::thread::sleep(std::time::Duration::from_millis(300)); Err("boom".to_string()) })) };
        assert_eq!(h.wait_stopped(std::time::Duration::from_secs(60), || {}), StopWait::Stopped(Err("boom".into())));
    }

    #[test]
    fn the_wait_ends_soon_when_the_watchdog_called_the_thread_hung() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let pipe = MemoryPipe::new();
        pipe.fail_crash("the server did not finish saving".into());
        let h = Handle { pipe, join: Some(std::thread::spawn(move || { let _ = rx.recv(); Ok(()) })) };
        let t = std::time::Instant::now();
        let got = h.wait_stopped(std::time::Duration::from_secs(300), || {});
        assert_eq!(got, StopWait::Hung("the server did not finish saving".into()));
        assert!(t.elapsed() < std::time::Duration::from_secs(20));
        let _ = tx.send(());
    }

    // ---- the run loop, with a counting target

    struct Count {
        ticks: u32,
        skip: bool,
    }
    impl TickTarget for Count {
        fn tick(&mut self) {
            self.ticks += 1;
        }
        fn can_skip_night(&self) -> bool {
            self.skip
        }
    }

    /// The ticks a pass makes of `total` milliseconds: one per 50 while more than 50 are left.
    fn due(total: i64) -> u32 {
        if total > 50 { ((total - 1) / 50) as u32 } else { 0 }
    }

    #[test]
    fn the_accumulator_ticks_every_50_ms_and_keeps_the_rest() {
        let mut rl = RunLoop::new(1000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(1049, &mut c), 0, "49 ms: not yet");
        assert_eq!(rl.pending(), 49);
        assert_eq!(rl.pass(1051, &mut c), 1, "51 ms in all: more than 50, one tick");
        assert_eq!(rl.pending(), 1, "the rest stays");
        assert_eq!(rl.pass(1150, &mut c), 1, "99 ms more: 100 in all, one tick, 50 left (not more than 50)");
        assert_eq!(rl.pending(), 50);
        assert_eq!(c.ticks, 2);
    }

    #[test]
    fn a_gap_over_2000_ms_is_capped_but_only_when_its_warning_is_due() {
        // (`var7 > 2000L && var1 - lastWarnTime >= 15000L`: the cap and the warning go together)
        let mut rl = RunLoop::new(20_000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(25_000, &mut c), due(2000), "5000 ms behind: capped at 2000");
        assert_eq!(rl.cant_keep_up, 1);
        assert_eq!(rl.pending(), 50);
        // 5 s after the warning (`lastWarnTime` is the previous pass's time, 20000): no warning, no cap
        assert_eq!(rl.pass(30_000, &mut c), due(50 + 5000), "within 15 s of the last warning a long gap is ticked in full");
        assert_eq!(rl.cant_keep_up, 1);
        assert_eq!(rl.pass(45_000, &mut c), due(50 + 15_000), "the previous pass was 10 s after the warning: still no cap");
        assert_eq!(rl.cant_keep_up, 1);
        // the previous pass (45000) is 25 s after the warning: due again
        assert_eq!(rl.pass(65_000, &mut c), due(50 + 2000));
        assert_eq!(rl.cant_keep_up, 2);
    }

    #[test]
    fn the_warning_is_due_exactly_15_seconds_after_the_last_one() {
        // `lastWarnTime = var1`: the time of the pass BEFORE the late one, not the late pass's own time
        let mut rl = RunLoop::new(20_000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(25_000, &mut c), due(2000));
        assert_eq!((rl.cant_keep_up, rl.pending()), (1, 50));
        assert_eq!(rl.pass(35_000, &mut c), due(50 + 10_000), "the previous pass was 5 s after the warning: uncapped");
        assert_eq!(rl.cant_keep_up, 1);
        // the previous pass (35000) is exactly 15000 after 20000: `>= 15000L`
        assert_eq!(rl.pass(60_000, &mut c), due(50 + 2000));
        assert_eq!(rl.cant_keep_up, 2);
    }

    #[test]
    fn a_gap_of_exactly_2000_ms_is_not_late() {
        let mut rl = RunLoop::new(20_000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(22_000, &mut c), due(2000));
        assert_eq!(rl.cant_keep_up, 0, "`var7 > 2000L`");
        assert_eq!(rl.pass(24_001, &mut c), due(50 + 2000), "2001 ms is late, and capped to 2000");
        assert_eq!(rl.cant_keep_up, 1);
        assert_eq!(rl.pending(), 50);
    }

    #[test]
    fn the_first_warning_needs_15_seconds_of_clock() {
        // `lastWarnTime` starts at 0: a server that started at 3 s cannot have warned yet, but 3 s is not 15 s apart from 0
        let mut rl = RunLoop::new(3000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(8000, &mut c), due(5000), "uncapped: 3000 - 0 < 15000");
        assert_eq!(rl.cant_keep_up, 0);
        // exactly 15000 is enough (`>=`)
        let mut rl = RunLoop::new(15_000);
        assert_eq!(rl.pass(20_000, &mut c), due(2000));
        assert_eq!(rl.cant_keep_up, 1);
    }

    #[test]
    fn the_real_clock_is_the_epoch_clock_so_the_first_late_pass_is_capped() {
        // `getTimeMillis()` = `System.currentTimeMillis()`: `var1 - lastWarnTime(0) >= 15000` holds from the first pass
        let mut clock = SystemClock::new();
        let now = clock.millis();
        assert!(now > 1_500_000_000_000, "milliseconds since 1970, not since the server started: {now}");
        let mut rl = RunLoop::new(now);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(now + 5000, &mut c), due(2000), "a 5 s hitch right after the start is capped");
        assert_eq!(rl.cant_keep_up, 1);
    }

    #[test]
    fn time_running_backwards_adds_nothing() {
        let mut rl = RunLoop::new(10_000);
        let mut c = Count { ticks: 0, skip: false };
        assert_eq!(rl.pass(9_000, &mut c), 0);
        assert_eq!(rl.time_backwards, 1);
        assert_eq!(rl.pending(), 0);
        // the clock continues from the earlier time; no time elapsing is not time running backwards
        assert_eq!(rl.pass(9_000, &mut c), 0);
        assert_eq!(rl.time_backwards, 1);
        assert_eq!(rl.pass(9_100, &mut c), 1);
    }

    #[test]
    fn sleeping_players_get_one_tick_per_pass_and_no_catch_up_burst() {
        // `if (worlds[0].canSkipNight()) { tick(); var51 = 0; }`: the night is skipped one tick per pass
        let mut rl = RunLoop::new(0);
        let mut c = Count { ticks: 0, skip: true };
        assert_eq!(rl.pass(1000, &mut c), 1, "a second late: still one tick");
        assert_eq!(rl.pending(), 0);
        assert_eq!(rl.pass(1001, &mut c), 1, "a tick even with no time elapsed");
        c.skip = false;
        assert_eq!(rl.pass(1101, &mut c), 1, "awake again: 100 ms is 1 tick with 50 left (the accumulator was zeroed)");
    }

    // ---- a real server on a temporary world

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Temp {
            let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let p = std::env::temp_dir().join(format!("mc-integrated-{tag}-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(dir: &Path) -> IntegratedConfig {
        IntegratedConfig::new(
            HostConfig {
                clock_seed: None,
                dir: dir.join("world"),
                world_name: "integratedworld".into(),
                seed: 4242,
                level_type: "default".into(),
                generate_structures: true,
                generator_settings: String::new(),
                game_mode: 0,
                difficulty: 2,
                monsters: false,
                spawn_animals: false,
                pvp: true,
                view_distance: 3,
                simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
                monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
                mob_caps: mc_core::world::MobCaps::VANILLA,
                server_relight: false,
                modern_trapdoors: false,
                craft_shift_grid: true,
                sort_assist: true,
                backports: mc_backports::Backports::none(),
                enderman_griefing: true,
                tick_limit_to_view: true,
                drop_unloaded_ticks: false,
                snow_golem_damage: 0,
                mob_perf: mc_core::world::MobPerf::OFF,
                deep_rules: mc_core::world::DeepRules::OFF,
                announce_achievements: false,
                world_stamp: false,
                stats_survival_only: false,
                entity_net_smooth: false,
                fix_traveller_position: false,
                dry_nether_end: false,
            announce_sleep: false,
                spectator_mode: false,
                ragdoll_physics: false,
                ragdoll_mob_death_odds: 0,
                modern_commands: false,
                enchanting_rework: None,
                mob_difficulty: None,
                breakable_bedrock: None,
                villagers: None,
                worldgen: None,
                worldgen_bounds: None,
                content_packs: false,
                max_players: 8,
                spawn_protection: 16,
                allow_flight: true,
                spawn_npcs: true,
                allow_nether: true,
                hardcore: false,
                files: dir.to_path_buf(),
            },
            "steve",
        )
    }

    fn open(dir: &Path) -> IntegratedServer {
        IntegratedServer::open(config(dir), MemoryPipe::new()).expect("the world opens")
    }

    fn frame(p: &dyn Packet) -> Vec<u8> {
        let mut o = Out::new();
        p.write(&mut o).expect("encodes");
        let mut v = vec![p.id()];
        v.extend_from_slice(&o.buf);
        v
    }

    fn ids(chunks: Vec<Vec<u8>>) -> Vec<u8> {
        let mut buf: Vec<u8> = chunks.concat();
        let packets = split_packets(&mut buf).expect("whole packets");
        assert!(buf.is_empty());
        packets.iter().map(|p| p[0]).collect()
    }

    #[test]
    fn the_login_of_a_loaded_hardcore_large_biomes_world_says_so() {
        // `LoginPacket(.., world.getData().getGeneratorType(), mode, world.getData().isHardcore(), .., difficulty, .., maxPlayers)`
        let tmp = Temp::new("hardcore-login");
        let dir = tmp.0.join("world");
        std::fs::create_dir_all(&dir).unwrap();
        let level = NewLevel {
            seed: 4242,
            generator_name: "largeBiomes".into(),
            generator_options: String::new(),
            game_type: 0,
            map_features: false,
            spawn: (0, 64, 0),
            level_name: "integratedworld".into(),
            hardcore: true,
            allow_commands: false,
            last_played: 0,
            size_on_disk: 0,
        };
        std::fs::write(dir.join("level.dat"), level.to_bytes()).unwrap();
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let mut buf: Vec<u8> = pipe.recv_all().concat();
        let packets = split_packets(&mut buf).expect("whole packets");
        assert_eq!(packets[0][0], 1, "the login packet first");
        let mut login = mc_net::packets::Login::default();
        mc_net::Packet::read(&mut login, &mut In::new(&packets[0][1..])).expect("decodes");
        assert_eq!(login.generatorType, Some(mc_net::packets::GEN_LARGE_BIOMES));
        assert!(login.hardcore, "the hardcore flag");
        assert_eq!(login.difficulty, 3, "a hardcore world is difficulty 3");
        assert_eq!(login.maxPlayerCount, 8);
    }

    #[test]
    fn defaultgamemode_in_single_player_is_the_player_managers_not_the_levels() {
        // `IntegratedServer.setDefaultGameMode(mode)` -> `PlayerManager.setDefaultGameMode`: level.dat keeps its GameType, the next login takes the mode
        let tmp = Temp::new("defaultmode");
        let mut s = open(&tmp.0);
        s.host.server.net().cheats = true;
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let chat = mc_net::packets_gen::ChatMessage { message: mc_net::JString::from("/defaultgamemode creative"), system: false };
        pipe.send(frame(&chat));
        s.step();
        let net = s.host.server.net();
        assert_eq!(net.pm_default_game_mode, Some(1));
        assert_eq!(net.default_game_mode, 0, "the level's own default stays");
        let idx = s.host.server.login("alex");
        let eid = s.host.server.net().players[idx].eid;
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => assert_eq!(p.game_mode, 1, "the next login is in the manager's mode"),
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_stage_is_loading_level_while_the_world_opens_then_cleared() {
        let tmp = Temp::new("stage");
        let pipe = MemoryPipe::new();
        assert_eq!(pipe.loading_stage(), None);
        let s = IntegratedServer::open(config(&tmp.0), pipe.clone()).unwrap();
        assert_eq!(pipe.loading_stage(), None, "cleared when the world is open");
        assert!(!pipe.is_ready(), "`loading` turns true after the run loop's first pass, not at the end of init");
        drop(s);
    }

    #[test]
    fn the_login_is_made_in_the_connection_phase_and_its_handler_ticks_the_same_tick() {
        let tmp = Temp::new("login");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        s.step();
        assert!(pipe.is_ready(), "ready after the first pass");
        assert!(s.host.server.net().players.is_empty(), "nobody logged in yet");
        assert!(pipe.recv_all().is_empty(), "no connection: nothing sent");
        pipe.connect("steve");
        assert!(s.host.server.net().players.is_empty(), "the login waits for the next tick's connection phase");
        s.step();
        let net = s.host.server.net();
        assert_eq!(net.ticks, 2);
        assert_eq!(net.players.len(), 1);
        assert_eq!(net.players[0].handler_ticks, 1, "the new handler ticked in the tick it was made (`super.tick()` follows the login)");
        assert_eq!(net.players[0].ip.as_deref(), Some("127.0.0.1"));
        let got = ids(pipe.recv_all());
        assert_eq!(got[0], 1, "the login packet first: no handshake, no key exchange (252 / 253 / 205)");
        assert!(!got.contains(&252) && !got.contains(&253));
    }

    #[test]
    fn the_owners_voice_fallback_frame_reaches_the_relay_and_is_no_protocol_error() {
        // VOICE: the owner talks to its own LAN host over the memory pipe; when its UDP does not get through its frames travel as packet 248
        let tmp = Temp::new("voice-fallback");
        let mut s = open(tmp.0.as_path());
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        {
            let net = s.host.server.net();
            net.start_voice("127.0.0.1", 0, &crate::voice_net::VoiceConfig { enabled: true, ..Default::default() }).unwrap();
            net.voice_register(0, Some(&mc_net::ench_channel::register_list(&[mc_voice::control::CHANNEL])));
        }
        pipe.send(frame(&mc_net::voice_packet::VoiceFrame { speaker: 0, seq: 1, flags: 0, data: vec![7; 30] }));
        s.step();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut seen = 0;
        while std::time::Instant::now() < end && seen == 0 {
            seen = s.host.server.net().voice.as_ref().unwrap().host.stats().frames_in;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(seen, 1, "the relay got the owner's frame");
        assert_eq!(s.host.server.net().players.len(), 1, "no 'Protocol error, unexpected packet' kick");
    }

    #[test]
    fn open_to_lan_with_voice_on_registers_the_host_without_a_hand_made_register() {
        // V1: the host's REGISTER arrives at login (no relay yet); the relay starts at Open to LAN and must give the host its session
        let tmp = Temp::new("voice-lan-host");
        let mut s = open(tmp.0.as_path());
        let pipe = s.pipe().clone();
        s.host.server.net().voice_cfg = crate::voice_net::VoiceConfig { enabled: true, ..Default::default() };
        pipe.connect("steve");
        s.step();
        let list = mc_net::ench_channel::register_list(&[mc_voice::control::CHANNEL]);
        let size = list.len() as i32;
        pipe.send(frame(&mc_net::packets::CustomPayload { channel: JString::from("REGISTER"), size, data: Some(list) }));
        s.step();
        assert!(s.host.server.net().voice.is_none(), "no relay before Open to LAN");
        pipe.publish(0, false);
        s.step();
        let net = s.host.server.net();
        let conn = net.players[0].conn;
        let registered = net.voice.as_ref().is_some_and(|v| v.host.has_session(conn));
        let lan = net.lan.clone().unwrap();
        lan.borrow_mut().close();
        assert!(registered, "the host has a voice session after Open to LAN");
    }

    #[test]
    fn a_voice_frame_on_a_server_without_voice_is_ignored_not_a_kick() {
        let tmp = Temp::new("voice-fallback-off");
        let mut s = open(tmp.0.as_path());
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.send(frame(&mc_net::voice_packet::VoiceFrame { speaker: 0, seq: 1, flags: 0, data: vec![7; 30] }));
        s.step();
        assert_eq!(s.host.server.net().players.len(), 1);
    }

    /// A server whose Open to LAN has no sockets (the answer is a fixed port).
    fn open_stubbed(dir: &Path) -> IntegratedServer {
        let mut s = open(dir);
        s.host.server.net().lan = Some(std::rc::Rc::new(std::cell::RefCell::new(crate::lan::LanHost::stub("steve - integratedworld", 25999))));
        s
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn the_motd_of_the_lan_game_is_the_owner_and_the_world() {
        // `IntegratedServer.init`: `setMotd(getUsername() + " - " + worlds[0].getData().getName())`; `publish` sends `getServerMotd()`
        let tmp = Temp::new("lan-motd");
        let mut s = open(tmp.0.as_path());
        let lan = s.host.server.net().lan.clone().expect("an integrated server has its LAN host");
        assert_eq!(lan.borrow().motd, "steve - integratedworld");
        assert!(!lan.borrow().published);
    }

    #[test]
    fn a_publish_request_is_served_while_the_game_is_paused() {
        // the Open to LAN screen pauses the game: the server thread answers anyway (`publish` is a call on the client thread in vanilla)
        let tmp = Temp::new("lan-paused");
        let mut s = open_stubbed(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.set_paused(true);
        s.step();
        assert_eq!(s.pause_saves, 1);
        let ticks = s.ticks();
        assert!(!pipe.is_published());
        pipe.publish(2, true);
        s.step();
        assert_eq!(s.ticks(), ticks, "the game is still paused: no tick");
        assert_eq!(pipe.take_publish_result(), Some(Some("25999".to_string())));
        assert_eq!(pipe.take_publish_result(), None, "answered once");
        assert!(pipe.is_published());
        let net = s.host.server.net();
        assert_eq!((net.pm_default_game_mode, net.allow_commands), (Some(2), true), "what the joiners get");
        assert!(net.is_op("alex"), "`allowCommands` makes everyone an operator");
    }

    /// Render Distance / Server View while the world runs: the client's request reaches the server through the pipe and the chunk map adds or removes
    /// the ring (an RD raise applies live, finding 3 of the settings audit); a change to the same value and an empty request do nothing.
    #[test]
    fn a_live_view_distance_request_resizes_the_chunk_map() {
        let tmp = Temp::new("live-view");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        let mut steps = 0;
        while s.host.server.with_net(|net, _| net.players.is_empty()) {
            s.step();
            steps += 1;
            assert!(steps < 40, "no login");
        }
        let held = |s: &mut IntegratedServer| s.host.server.with_net(|net, _| (net.chunk_map.view_distance, net.chunk_map.holders.len(), net.players[0].pending_chunks.len()));
        let (v, n, _) = held(&mut s);
        assert_eq!((v, n), (3, 49));
        s.step();
        assert_eq!(held(&mut s).0, 3, "no request: nothing changes");
        pipe.set_view_distance(5);
        for _ in 0..3 {
            s.step();
        }
        let (v, n, pending) = held(&mut s);
        assert_eq!((v, n), (5, 121), "raised while the game runs");
        assert!(pending > 0 || n == 121, "the new chunks are on their way to the client");
        pipe.set_view_distance(4);
        for _ in 0..3 {
            s.step();
        }
        assert_eq!((held(&mut s).0, held(&mut s).1), (4, 81));
        pipe.set_view_distance(1);
        for _ in 0..3 {
            s.step();
        }
        assert_eq!((held(&mut s).0, held(&mut s).1), (3, 49), "limited to 3..=80 like the server's own view");
    }

    /// SETTINGS-AUDIT: Chunks Per Tick and Raw Local Chunks are live: a request through the pipe changes the running server's transport options, an
    /// identical request later changes nothing, and with no request the options stay as the world opened with them.
    #[test]
    fn a_live_tuning_request_changes_the_chunk_transport_of_the_running_server() {
        let tmp = Temp::new("live-tuning");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        let before = s.host.server.with_net(|net, _| (net.chunk_send_rate, net.chunk_send_auto, net.memory_raw_chunks));
        s.step();
        assert_eq!(s.host.server.with_net(|net, _| (net.chunk_send_rate, net.chunk_send_auto, net.memory_raw_chunks)), before, "no request: unchanged");
        let want = Tuning { chunk_send_rate: 17, chunk_send_auto: true, raw_chunks: !before.2 };
        pipe.set_tuning(want);
        s.step();
        assert_eq!(s.host.server.with_net(|net, _| (net.chunk_send_rate, net.chunk_send_auto, net.memory_raw_chunks)), (17, true, !before.2));
        pipe.set_tuning(Tuning { chunk_send_rate: 5, chunk_send_auto: false, raw_chunks: before.2 });
        s.step();
        assert_eq!(s.host.server.with_net(|net, _| (net.chunk_send_rate, net.chunk_send_auto, net.memory_raw_chunks)), (5, false, before.2), "and back");
    }

    #[test]
    fn a_new_publish_request_drops_the_answer_nobody_read() {
        let tmp = Temp::new("lan-stale");
        let mut s = open_stubbed(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.publish(1, false);
        s.step();
        pipe.publish(2, true);
        assert_eq!(pipe.take_publish_result(), None, "the first answer is not the second request's");
        s.step();
        assert_eq!(pipe.take_publish_result(), Some(Some("25999".to_string())));
    }

    #[test]
    fn a_publish_that_cannot_open_its_listener_answers_none_and_changes_nothing() {
        // `getPort()` throws before `published` is set: `publish` answers null ("commands.publish.failed")
        let tmp = Temp::new("lan-fail");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        let lan = s.host.server.net().lan.clone().unwrap();
        // (a documentation address: no interface of this machine has it, the bind fails)
        lan.borrow_mut().net = crate::lan::LanNet { host: Some(std::net::Ipv4Addr::new(203, 0, 113, 1)) };
        pipe.publish(1, true);
        s.step();
        assert_eq!(pipe.take_publish_result(), Some(None));
        assert!(!pipe.is_published() && !lan.borrow().published);
        let net = s.host.server.net();
        assert_eq!((net.pm_default_game_mode, net.allow_commands), (None, false));
    }

    #[test]
    fn the_publish_command_answers_with_the_port_and_publishes_in_survival_without_cheats() {
        // `PublishCommand.run`: `publish(SURVIVAL, false)`, `sendSuccess(source, "commands.publish.started", port)`; an operator's command only
        let tmp = Temp::new("lan-command");
        let mut s = open_stubbed(&tmp.0);
        s.host.server.net().cheats = true;
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.recv_all();
        pipe.send(frame(&mc_net::packets_gen::ChatMessage { message: mc_net::JString::from("/publish"), system: false }));
        s.step();
        let got = pipe.recv_all().concat();
        assert!(contains(&got, &utf16("commands.publish.started")) && contains(&got, &utf16("25999")), "the reply names the key and the port");
        assert!(pipe.is_published(), "a command publishes for the client's `isPublished()` too");
        let net = s.host.server.net();
        assert_eq!((net.pm_default_game_mode, net.allow_commands), (Some(0), false));
    }

    #[test]
    fn the_publish_command_is_for_operators() {
        let tmp = Temp::new("lan-command-locked");
        let mut s = open_stubbed(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.send(frame(&mc_net::packets_gen::ChatMessage { message: mc_net::JString::from("/publish"), system: false }));
        s.step();
        assert!(!pipe.is_published(), "no cheats: the owner is no operator");
        assert_eq!(s.host.server.net().pm_default_game_mode, None);
    }

    #[test]
    fn the_connection_phase_follows_the_worlds_of_its_tick() {
        // a player made in tick 2 is not ticked as an entity in it: the worlds tick first, the connection afterwards
        let tmp = Temp::new("order");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        s.step();
        pipe.connect("steve");
        s.step();
        let eid = s.host.server.net().players[0].eid;
        let world = &s.host.server.world;
        let p = match &world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => p,
            _ => unreachable!(),
        };
        assert_eq!(p.spawn_protection_ticks, 60, "the entity was added after tickEntities: it has not ticked yet");
        s.step();
        let p = match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => p,
            _ => unreachable!(),
        };
        assert_eq!(p.spawn_protection_ticks, 59, "ticked in the next tick");
    }

    #[test]
    fn a_paused_game_consumes_time_without_ticking_and_does_not_burst_afterwards() {
        let tmp = Temp::new("pause");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let mut rl = RunLoop::new(1000);
        assert_eq!(rl.pass(1500, &mut s), 9, "500 ms: nine ticks, 50 ms left (a tick needs more than 50)");
        let t = s.ticks();
        assert_eq!(t, 10);
        pipe.set_paused(true);
        assert_eq!(rl.pass(2500, &mut s), 20, "the loop still calls tick() for the second that passed (and the 50 ms left)");
        assert_eq!(s.ticks(), t, "but none of them ticked the server");
        assert!(rl.pending() <= 50, "the accumulator was consumed");
        pipe.set_paused(false);
        assert_eq!(rl.pass(2550, &mut s), 1, "unpaused: the time paused is gone, no burst");
        assert_eq!(s.ticks(), t + 1);
    }

    #[test]
    fn pausing_saves_once() {
        let tmp = Temp::new("pausesave");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let level = tmp.0.join("world").join("level.dat");
        std::fs::remove_file(&level).unwrap();
        pipe.set_paused(true);
        s.step();
        assert_eq!(s.pause_saves, 1);
        assert!(level.exists(), "`saveAll()` + `saveWorlds(false)` when the game pauses");
        std::fs::remove_file(&level).unwrap();
        s.step();
        s.step();
        assert_eq!(s.pause_saves, 1, "once per pause");
        assert!(!level.exists(), "paused: nothing is written again");
        pipe.set_paused(false);
        s.step();
        pipe.set_paused(true);
        s.step();
        assert_eq!(s.pause_saves, 2);
        assert!(level.exists());
    }

    #[test]
    fn no_player_means_never_paused() {
        // `IntegratedConnectionListener.isPaused` needs a connected, open connection
        let tmp = Temp::new("nopause");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.set_paused(true);
        s.step();
        assert_eq!(s.ticks(), 1);
        assert_eq!(s.pause_saves, 0);
        pipe.connect("steve");
        s.step();
        pipe.close_client();
        s.step();
        assert_eq!(s.ticks(), 3, "a client whose end was stopped does not pause the game");
    }

    #[test]
    fn a_255_ends_the_connection_in_the_tick_and_the_owners_logout_stops_the_server() {
        let tmp = Temp::new("quit");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        // login in tick 20: its handler's keep-alive is due in tick 40, the tick of a time sync too
        for _ in 0..19 {
            s.step();
        }
        pipe.connect("steve");
        for _ in 20..40 {
            s.step();
            assert!(s.ticks() < 40);
        }
        pipe.recv_all();
        pipe.send(frame(&Disconnect { reason: JString::from("disconnect.quitting") }));
        assert!(!pipe.stop_requested());
        s.step();
        let after = ids(pipe.recv_all());
        assert_eq!(s.ticks(), 40);
        // (the time sync at the start of the tick was sent before the 255 was handled: delivered; the removal's chunk unloads (51) and
        // the handler's keep-alive after `onDisconnect` (0) go to a closed connection: dropped)
        assert!(after.contains(&4), "sent before the close: {after:?}");
        assert!(!after.contains(&51) && !after.contains(&0), "`handleDisconnect` closed the connection: what is sent after it is dropped; got {after:?}");
        assert!(s.host.server.net().players.is_empty(), "`handleDisconnect` + `onDisconnect`: the player left in the tick");
        assert!(pipe.stop_requested(), "\"Stopping singleplayer server as player logged out\"");
        assert!(pipe.server_closed());
        assert!(tmp.0.join("world").join("players").join("steve.dat").exists(), "the player is saved as it is removed");
        std::fs::remove_file(tmp.0.join("world").join("level.dat")).unwrap();
        s.shutdown();
        assert!(tmp.0.join("world").join("level.dat").exists(), "`shutdown()` saves the worlds");
    }

    #[test]
    fn what_the_packets_after_a_255_send_is_dropped() {
        // `handleDisconnect` closes the connection when the 255 is handled; `LocalConnection.tick` goes on with the queue (the
        // chat after it is handled: its broadcast reaches the player's closed connection, where `send` drops it)
        let tmp = Temp::new("after255");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        s.step();
        pipe.recv_all();
        let mut bytes = frame(&Disconnect { reason: JString::from("disconnect.quitting") });
        bytes.extend(frame(&mc_net::packets_gen::ChatMessage { message: JString::from("hi"), system: false }));
        pipe.send(bytes);
        s.step();
        let after = ids(pipe.recv_all());
        assert!(!after.contains(&3), "the chat's broadcast went to a closed connection: {after:?}");
        assert!(s.host.server.net().players.is_empty());
        assert!(pipe.stop_requested() && pipe.server_closed());
    }

    #[test]
    fn the_server_closing_kicks_the_player_with_server_closed() {
        let tmp = Temp::new("closed");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.recv_all();
        std::fs::remove_file(tmp.0.join("world").join("level.dat")).unwrap();
        s.shutdown();
        assert!(tmp.0.join("world").join("level.dat").exists(), "the worlds are saved");
        let mut buf: Vec<u8> = pipe.recv_all().concat();
        let packets = split_packets(&mut buf).unwrap();
        let last = packets.last().expect("the kick");
        assert_eq!(last[0], 255, "nothing after the kick: the connection is closed (the removal's chunk unloads are dropped)");
        let mut d = Disconnect::default();
        d.read(&mut In::new(&last[1..])).unwrap();
        assert_eq!(d.reason.to_string(), "Server closed");
        assert!(pipe.server_closed());
        assert!(tmp.0.join("world").join("players").join("steve.dat").exists());
    }

    #[test]
    fn what_the_client_sent_before_the_login_tick_is_handled_in_it() {
        // the connection phase reads the pipe after the login: a packet sent before the tick is in the handler's queue of that tick
        let tmp = Temp::new("early");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.send(frame(&mc_net::packets_gen::SelectSlot { slot: 3 }));
        pipe.connect("steve");
        s.step();
        let eid = s.host.server.net().players[0].eid;
        assert_eq!(s.host.server.net().players[0].incoming.len(), 0, "handled in the login tick");
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => assert_eq!(p.selected_slot, 3),
            _ => unreachable!(),
        }
        // and one sent after the tick waits for the next
        pipe.send(frame(&mc_net::packets_gen::SelectSlot { slot: 5 }));
        let eid = s.host.server.net().players[0].eid;
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => assert_eq!(p.selected_slot, 3, "not before the connection phase"),
            _ => unreachable!(),
        }
        s.step();
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => assert_eq!(p.selected_slot, 5),
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_spam_kick_of_the_owner_ends_the_connection_and_stops_the_server() {
        // eleven chat messages in one tick: the handler disconnects the player while its queue is handled (`onDisconnect` follows)
        let tmp = Temp::new("spam");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.recv_all();
        for _ in 0..11 {
            pipe.send(frame(&mc_net::packets_gen::ChatMessage { message: JString::from("hi"), system: false }));
        }
        s.step();
        assert!(s.host.server.net().players.is_empty(), "kicked for spam");
        assert!(pipe.stop_requested(), "the owner's connection ended: the server stops");
        assert!(pipe.server_closed());
        let got = pipe.recv_all();
        let mut buf: Vec<u8> = got.concat();
        let packets = split_packets(&mut buf).unwrap();
        assert_eq!(packets.last().map(|p| p[0]), Some(255), "the kick's 255 is the last the client reads");
    }

    fn slot_of(s: &mut IntegratedServer, eid: u64) -> i32 {
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => p.selected_slot,
            _ => unreachable!(),
        }
    }

    fn count(hay: &[u8], needle: &[u8]) -> usize {
        hay.windows(needle.len()).filter(|w| *w == needle).count()
    }

    /// A step for the owner: its own position (the answer to the login teleport once, then small moves), stance 1.62.
    fn step_packet(s: &mut IntegratedServer, eid: u64, dx: f64) -> Vec<u8> {
        let (x, y, z, yaw, pitch) = match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        frame(&mc_net::packets_gen::PlayerMovePositionAndAngles { x: x + dx, minY: y, y: y + 1.62, z, yaw, pitch, onGround: true, hasPos: true, hasAngles: true })
    }

    #[test]
    fn a_memory_connection_reads_2501_packets_per_tick_and_the_rest_next_tick() {
        // `LocalConnection.tick`: `int n = 2500; while (n-- >= 0 && !readQueue.isEmpty())` handles 2501 packets
        let tmp = Temp::new("cap-memory");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.recv_all();
        let eid = s.host.server.net().players[0].eid;
        let mut bytes = Vec::new();
        for _ in 0..2501 {
            bytes.extend(frame(&mc_net::packets_gen::SelectSlot { slot: 3 }));
        }
        for _ in 0..2 {
            bytes.extend(frame(&mc_net::packets_gen::SelectSlot { slot: 5 }));
        }
        pipe.send(bytes);
        s.step();
        assert_eq!(slot_of(&mut s, eid), 3, "the 2501st packet was the last one read");
        assert_eq!(s.host.server.net().players[0].incoming.len(), 2, "two are left in the queue");
        s.step();
        assert_eq!(slot_of(&mut s, eid), 5, "the rest is read first in the next tick");
        assert!(s.host.server.net().players[0].incoming.is_empty());
        // and exactly 2501 fit: nothing is left over
        let mut bytes = Vec::new();
        for _ in 0..2501 {
            bytes.extend(frame(&mc_net::packets_gen::SelectSlot { slot: 1 }));
        }
        pipe.send(bytes);
        s.step();
        assert_eq!(slot_of(&mut s, eid), 1);
        assert!(s.host.server.net().players[0].incoming.is_empty(), "2501 packets are one tick's");
    }

    #[test]
    fn a_mid_tick_flush_puts_the_owners_packets_in_the_pipe_at_once_and_the_tick_end_sends_the_rest() {
        // P7-1: `LocalConnection.send` is on the client's queue the moment it returns; `Net::flush_now` (the dimension change, after the Respawn
        // packet) hands the outbox to the pipe in the middle of the tick, the tick's end then flushes only what was sent after it
        let tmp = Temp::new("mid-tick");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        pipe.recv_all();
        let net = s.host.server.net();
        assert!(net.eager_flush.is_some(), "the owner's login installs the pipe as the transport");
        let idx = net.players.iter().position(|p| p.name == "steve").expect("steve");
        let tick = net.ticks;
        net.send(idx, tick, &mc_net::packets_gen::SelectSlot { slot: 3 });
        assert!(pipe.recv_all().is_empty(), "nothing in the pipe before the flush");
        net.flush_now(idx);
        assert!(net.players[idx].outbox.is_empty(), "the outbox was handed over");
        let mut buf: Vec<u8> = pipe.recv_all().concat();
        let ids: Vec<u8> = split_packets(&mut buf).expect("whole packets").iter().map(|p| p[0]).collect();
        assert_eq!(ids, vec![16], "the packet sent before the flush is in the pipe");
        net.send(idx, tick, &mc_net::packets_gen::SelectSlot { slot: 4 });
        let IntegratedServer { host, link, .. } = &mut s;
        link.flush(&mut host.server);
        let mut buf: Vec<u8> = pipe.recv_all().concat();
        assert_eq!(split_packets(&mut buf).expect("whole packets").len(), 1, "the tick's end sends what came after");
    }

    #[test]
    fn a_socket_connection_polls_1001_packets_per_tick_and_the_rest_waits() {
        // `RemoteConnection.tick`: `int n = 1000; while (n-- >= 0) poll()`: 1001 polls (the LAN players of an integrated server)
        let tmp = Temp::new("cap-socket");
        let mut s = open(&tmp.0);
        let idx = s.host.server.login("alex");
        let eid = s.host.server.net().players[idx].eid;
        assert!(!s.host.server.net().players[idx].memory);
        let t = s.ticks() + 1;
        for _ in 0..1001 {
            s.host.server.queue_incoming(idx, t, frame(&mc_net::packets_gen::SelectSlot { slot: 2 }));
        }
        s.host.server.queue_incoming(idx, t, frame(&mc_net::packets_gen::SelectSlot { slot: 6 }));
        s.step();
        assert_eq!(slot_of(&mut s, eid), 2, "1001 are handled");
        assert_eq!(s.host.server.net().players[idx].incoming.len(), 1);
        s.step();
        assert_eq!(slot_of(&mut s, eid), 6);
    }

    #[test]
    fn the_queue_behind_a_kick_is_still_handled_on_the_removed_player_and_on_disconnect_runs_again() {
        // `ServerPlayNetworkHandler.disconnect` removes the player and closes the connection; `LocalConnection.tick` goes on with the
        // queue (the handler keeps handling: a turn changes the removed entity, a chat is still broadcast, a second spam check does
        // nothing: `!disconnected`) and then, the connection closed and the queue empty, calls `onDisconnect`, which has no guard:
        // the leaving message and the player list entry go out a second time and the player is saved again.
        let tmp = Temp::new("kick-queue");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let eid = s.host.server.net().players[0].eid;
        let answer = step_packet(&mut s, eid, 0.0);
        pipe.send(answer);
        s.step();
        assert!(s.host.server.net().players[0].teleported, "the answer to the login teleport");
        let alex = s.host.server.login("alex");
        s.host.server.net().players[alex].outbox.clear();
        pipe.recv_all();
        let mut bytes = Vec::new();
        for _ in 0..11 {
            bytes.extend(frame(&mc_net::packets_gen::ChatMessage { message: JString::from("hi"), system: false }));
        }
        bytes.extend(frame(&mc_net::packets_gen::SelectSlot { slot: 7 }));
        bytes.extend(frame(&mc_net::packets_gen::PlayerMoveAngles { yaw: 33.0, pitch: 12.0, onGround: true, ..Default::default() }));
        for _ in 0..2 {
            bytes.extend(frame(&mc_net::packets_gen::ChatMessage { message: JString::from("late"), system: false }));
        }
        pipe.send(bytes);
        s.step();
        let net = s.host.server.net();
        assert!(net.players.iter().all(|p| p.name != "steve"), "kicked for spam");
        let seen = net.players.iter().find(|p| p.name == "alex").expect("alex").outbox.clone();
        assert_eq!(count(&seen, &utf16("multiplayer.player.left")), 2, "told twice: `disconnect` and `onDisconnect`");
        let mut buf = seen.clone();
        let ids: Vec<u8> = split_packets(&mut buf).expect("whole packets").iter().map(|p| p[0]).collect();
        assert_eq!(ids.iter().filter(|&&i| i == 201).count(), 2, "the player list entry goes out twice: {ids:?}");
        assert_eq!(count(&seen, &utf16("\"late\"")), 2, "the chat behind the kick is still handled, and broadcast");
        assert_eq!(slot_of(&mut s, eid), 7, "the removed player's handler still handled the packets behind the kick");
        let yaw = match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => p.base.yaw,
            _ => unreachable!(),
        };
        assert_eq!(yaw, 33.0, "the removed player turned");
        assert!(pipe.stop_requested(), "`onDisconnect` of the owner's handler stops the server");
        // the client gets the kick and nothing after it
        let mut buf: Vec<u8> = pipe.recv_all().concat();
        let packets = split_packets(&mut buf).unwrap();
        assert_eq!(packets.last().map(|p| p[0]), Some(255));
        assert_eq!(packets.iter().filter(|p| p[0] == 255).count(), 1, "one kick packet");
    }

    #[test]
    fn a_kick_with_more_packets_behind_it_than_one_tick_reads_never_runs_on_disconnect() {
        // the handler is disconnected: `ConnectionListener.tick` removes it after this tick; the packets left in the queue are never
        // handled and `closed && readQueue.isEmpty()` is false, so `onDisconnect` does not run (the owner's logout is not seen)
        let tmp = Temp::new("kick-capped");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let alex = s.host.server.login("alex");
        s.host.server.net().players[alex].outbox.clear();
        pipe.recv_all();
        let mut bytes = Vec::new();
        for _ in 0..11 {
            bytes.extend(frame(&mc_net::packets_gen::ChatMessage { message: JString::from("hi"), system: false }));
        }
        for _ in 0..2600 {
            bytes.extend(frame(&mc_net::packets_gen::SelectSlot { slot: 1 }));
        }
        pipe.send(bytes);
        s.step();
        let net = s.host.server.net();
        assert!(net.players.iter().all(|p| p.name != "steve"));
        let seen = net.players.iter().find(|p| p.name == "alex").expect("alex").outbox.clone();
        assert_eq!(count(&seen, &utf16("multiplayer.player.left")), 1, "only `disconnect` told them");
        assert!(!pipe.stop_requested(), "no `onDisconnect`: the server goes on");
    }

    #[test]
    fn another_name_leaving_does_not_stop_the_server() {
        // `getCommandSourceName().equals(getUsername())`: only the owner's logout stops it
        let tmp = Temp::new("other");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("alex");
        s.step();
        pipe.send(frame(&Disconnect { reason: JString::from("disconnect.quitting") }));
        s.step();
        assert!(s.host.server.net().players.is_empty());
        assert!(!pipe.stop_requested());
        assert!(pipe.server_closed());
    }

    #[test]
    fn a_stop_command_ends_the_loop_and_shutdown_does_the_saving() {
        let tmp = Temp::new("stopcmd");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        let level = tmp.0.join("world").join("level.dat");
        std::fs::remove_file(&level).unwrap();
        s.host.server.net().stop_requested = true;
        s.step();
        assert!(pipe.stop_requested(), "`stop()`: running = false");
        assert!(!level.exists(), "the tick does not save: `shutdown()` after the loop does");
        s.shutdown();
        assert!(level.exists());
    }

    #[test]
    fn the_levels_game_mode_is_the_default_the_player_logs_in_with() {
        let tmp = Temp::new("mode");
        let mut cfg = config(&tmp.0);
        cfg.host.game_mode = 1;
        let mut s = IntegratedServer::open(cfg, MemoryPipe::new()).expect("opens");
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        let eid = s.host.server.net().players[0].eid;
        match &s.host.server.world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => assert_eq!(p.game_mode, 1),
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_run_loop_skips_the_night_when_every_player_has_slept_long_enough() {
        let tmp = Temp::new("skip");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        assert!(!TickTarget::can_skip_night(&s));
        let eid = s.host.server.net().players[0].eid;
        if let Some(mc_core::entity::Entity::Player(p)) = s.host.server.world.entity_map.get_mut(&eid) {
            p.living.sleeping = true;
            p.sleeping_time = 100;
        }
        s.host.server.world.update_players_sleeping_status(None);
        assert!(TickTarget::can_skip_night(&s), "`worlds[0].canSkipNight()`");
        let mut rl = RunLoop::new(0);
        assert_eq!(rl.pass(1000, &mut s), 1, "one tick per pass, no catch-up");
    }
    #[test]
    fn stop_and_wait_saves_the_running_world_and_never_hangs() {
        // SAVE-AUDIT 2: the exit path of a client that dies (Vulkan error, panic)
        let tmp = Temp::new("stopwait");
        let handle = IntegratedServer::spawn(config(&tmp.0));
        let pipe = handle.pipe.clone();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while !pipe.is_ready() && !pipe.is_finished() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(pipe.is_ready(), "the world opened: {:?}", pipe.error());
        assert!(pipe.stop_and_wait(std::time::Duration::from_secs(60)), "the server saved and ended");
        assert!(tmp.0.join("world").join("level.dat").exists(), "`shutdown()` wrote the level");
        assert!(handle.join().is_ok());
        // a second call on an ended server returns at once; a pipe whose server never ends gives up at the timeout
        assert!(pipe.stop_and_wait(std::time::Duration::from_millis(10)));
        let t = std::time::Instant::now();
        assert!(!MemoryPipe::new().stop_and_wait(std::time::Duration::from_millis(80)));
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn a_world_that_does_not_open_ends_the_thread_with_the_message() {
        let tmp = Temp::new("bad");
        // the world folder is a file: the world cannot be created there
        std::fs::write(tmp.0.join("world"), b"not a folder").unwrap();
        let handle = IntegratedServer::spawn(config(&tmp.0));
        let pipe = handle.pipe.clone();
        let err = handle.join().unwrap_err();
        assert!(err.contains("world directory"), "{err}");
        // (an exception of the thread, as vanilla's `MinecraftServer.run` catches it: the client's `crashed`)
        assert!(pipe.crashed());
        assert!(pipe.is_finished());
        assert_eq!(pipe.error().as_deref(), Some(err.as_str()));
        assert!(!pipe.is_ready());
        assert_eq!(pipe.loading_stage(), None);
    }

    #[test]
    fn a_packet_that_panics_crashes_the_integrated_server_instead_of_kicking() {
        // `ConnectionListener.tick`: an exception of a memory connection's handler is a `CrashException` ("Ticking memory
        // connection"), the dedicated server's kick ("Internal server error") is for the other connections
        let tmp = Temp::new("pktcrash");
        let mut s = open(&tmp.0);
        let pipe = s.pipe().clone();
        pipe.connect("steve");
        s.step();
        s.host.server.net().test_panic_packet = Some(16);
        pipe.send(frame(&mc_net::packets_gen::SelectSlot { slot: 3 }));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.step()));
        let payload = r.expect_err("the tick panics");
        assert!(crate::crash::payload_message(&*payload).contains("packet 16"));
    }

    #[test]
    fn a_panicking_tick_writes_the_report_saves_the_world_and_ends_with_the_message() {
        let tmp = Temp::new("crash");
        let mut cfg = config(&tmp.0);
        cfg.setup = Some(Box::new(|net, _| net.test_panic_tick = Some(3)));
        let handle = IntegratedServer::spawn(cfg);
        let pipe = handle.pipe.clone();
        let err = handle.join().unwrap_err();
        assert!(err.contains("tick 3 panics"), "{err}");
        // `MinecraftServer.onServerCrashed` -> `Minecraft.integratedServerCrashed`: the client's game crashes (it exits)
        assert!(pipe.crashed());
        assert_eq!(pipe.error().as_deref(), Some(err.as_str()));
        assert!(tmp.0.join("crash-reports").is_dir(), "the crash report");
        assert!(tmp.0.join("world").join("level.dat").exists());
    }

    /// A decoded column: x, z, data.
    type Column = (i32, i32, Vec<u8>);

    /// The bulk chunk packets (0x38) a fresh world sends the memory connection in `ticks` ticks: the first byte of each one's data, and its chunks
    /// as `mc_net` decodes them.
    fn bulk_chunks(raw: bool, ticks: usize) -> (Vec<u8>, Vec<Column>) {
        let tmp = Temp::new(if raw { "raw-chunks" } else { "zlib-chunks" });
        // (the clock seed is fixed: the two worlds must be the same world)
        let mut cfg = config(&tmp.0);
        cfg.host.clock_seed = Some(1234567);
        let mut s = IntegratedServer::open(cfg, MemoryPipe::new()).expect("the world opens");
        s.host.server.net().memory_raw_chunks = raw;
        let pipe = s.pipe().clone();
        s.step();
        pipe.connect("steve");
        let (mut buf, mut first, mut chunks) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..ticks {
            s.step();
            for c in pipe.recv_all() {
                buf.extend_from_slice(&c);
            }
            for p in split_packets(&mut buf).expect("whole packets") {
                if p[0] == 0x38 {
                    // (short count, int size, boolean light, then the data)
                    first.push(p[8]);
                    let mut w = mc_net::packets::WorldChunks::default();
                    w.read(&mut mc_net::In::new(&p[1..])).expect("the bulk packet decodes");
                    for (i, d) in w.data.unwrap().into_iter().enumerate() {
                        chunks.push((w.chunkX.as_ref().unwrap()[i], w.chunkZ.as_ref().unwrap()[i], d.unwrap()));
                    }
                }
            }
        }
        (first, chunks)
    }

    /// HZ-4 measurement (set `MC_HZ4_BENCH=1` and `MC_HZ4_VIEW=12`, release; the result is written to `$TMP/hz4-bench.txt`): the CPU a view fill spends on the zlib of
    /// the bulk chunk packets (the server's deflate and the client's inflate) against the stored form (a copy each side). Silent without the variable.
    #[test]
    fn hz4_fill_cost_bench() {
        use std::fmt::Write as _;
        if std::env::var("MC_HZ4_BENCH").is_err() {
            return;
        }
        let view: i32 = std::env::var("MC_HZ4_VIEW").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let tmp = Temp::new("fillbench");
        let mut cfg = config(&tmp.0);
        cfg.host.clock_seed = Some(1234567);
        cfg.host.view_distance = view;
        cfg.setup = Some(Box::new(|net, _| {
            net.chunk_send_rate = 40;
            net.memory_raw_chunks = true;
        }));
        let mut s = IntegratedServer::open(cfg, MemoryPipe::new()).expect("the world opens");
        let pipe = s.pipe().clone();
        s.step();
        pipe.connect("steve");
        let want = ((2 * view + 1) * (2 * view + 1)) as usize;
        let (mut buf, mut bodies, mut columns) = (Vec::new(), Vec::new(), 0usize);
        for _ in 0..3000 {
            if columns >= want {
                break;
            }
            s.step();
            for c in pipe.recv_all() {
                buf.extend_from_slice(&c);
            }
            for p in split_packets(&mut buf).expect("whole packets") {
                if p[0] == 0x38 {
                    let size = i32::from_be_bytes([p[3], p[4], p[5], p[6]]) as usize;
                    columns += u16::from_be_bytes([p[1], p[2]]) as usize;
                    bodies.push(p[9..8 + size].to_vec());
                }
            }
        }
        let raw_bytes: usize = bodies.iter().map(Vec::len).sum();
        let t = std::time::Instant::now();
        let zipped: Vec<Vec<u8>> = bodies.iter().map(|b| crate::data::deflate_into_input_sized(b)).collect();
        let deflate = t.elapsed();
        let t = std::time::Instant::now();
        let mut sink = 0usize;
        for (z, b) in zipped.iter().zip(&bodies) {
            let mut out = vec![0u8; b.len()];
            mc_core::compression::inflate_once(z, &mut out).expect("inflates");
            sink += out[out.len() / 2] as usize;
        }
        let inflate = t.elapsed();
        let t = std::time::Instant::now();
        let stored: Vec<Vec<u8>> = bodies.iter().map(|b| crate::data::store_uncompressed(b)).collect();
        let store = t.elapsed();
        let t = std::time::Instant::now();
        for st in &stored {
            let mut out = vec![0u8; st.len() - 1];
            out.copy_from_slice(&st[1..]);
            sink += out[out.len() / 2] as usize;
        }
        let copy = t.elapsed();
        let zbytes: usize = zipped.iter().map(Vec::len).sum();
        let per_col = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / columns.max(1) as f64;
        let mut out = String::new();
        writeln!(out, "[hz4] view {view}: {columns} columns, {} packets, {raw_bytes} raw bytes, {zbytes} zlib bytes (sink {sink})", bodies.len()).unwrap();
        writeln!(out, "[hz4] ms/column: server deflate {:.3}, client inflate {:.3} | stored: server {:.4}, client copy {:.4}", per_col(deflate), per_col(inflate), per_col(store), per_col(copy)).unwrap();
        for v in [12, 16, 24, 32] {
            let n = ((2 * v + 1) * (2 * v + 1)) as f64;
            writeln!(
                out,
                "[hz4] a view-{v} fill ({n} columns): zlib {:.0} ms server + {:.0} ms client, stored {:.1} + {:.1} ms",
                per_col(deflate) * n,
                per_col(inflate) * n,
                per_col(store) * n,
                per_col(copy) * n
            )
            .unwrap();
        }
        // (a test's stdout is hidden: the result is in a file)
        std::fs::write(std::env::temp_dir().join("hz4-bench.txt"), &out).unwrap();
    }

    #[test]
    fn hz4_a_memory_connection_gets_the_same_chunks_uncompressed() {
        let (zfirst, zchunks) = bulk_chunks(false, 40);
        let (rfirst, rchunks) = bulk_chunks(true, 40);
        assert!(!zchunks.is_empty(), "the world sent chunks");
        assert!(zfirst.iter().all(|&b| b == 0x78), "off: zlib streams ({zfirst:?})");
        assert!(!rfirst.is_empty() && rfirst.iter().all(|&b| b == mc_net::packets::RAW_CHUNK_MARKER), "on: stored ({rfirst:?})");
        let coords = |c: &[Column]| c.iter().map(|&(x, z, _)| (x, z)).collect::<Vec<_>>();
        assert_eq!(coords(&zchunks), coords(&rchunks), "the same chunks, in the same order");
        for (z, r) in zchunks.iter().zip(&rchunks) {
            let diff = z.2.iter().zip(&r.2).filter(|(a, b)| a != b).count();
            assert!(z.2 == r.2, "chunk ({}, {}): {} of {} bytes differ ({} vs {})", z.0, z.1, diff, z.2.len(), z.2.len(), r.2.len());
        }
    }
}
