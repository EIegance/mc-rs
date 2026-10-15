//! `mc_bot` - a headless protocol bot for soaking `mc_serve` (docs/SOAK_SERVE.md).
//!
//! `mc_bot [--host H] [--port P] [--bots N] [--prefix Bot] [--seed S] [--minutes M] [--no-kill] [--no-fall]`
//!
//! N offline players (`Bot1`..`BotN`) log in with the 1.6.4 handshake (key exchange answered with a fresh secret, no
//! session server: offline mode only), answer keep-alives, send a position packet every tick (20 Hz) and run a seeded
//! script: stand, walk around, chat, `/gamemode 1` / `/gamemode 0`, `/tp` high up to fall, `/kill`, dig / place a
//! block, attack a mob they were told about. When the health packet says 0 the bot sends `ClientStatus 1` (respawn)
//! and carries on: death and respawn are a core part of the loop. Start the server with `--op Bot1 --op Bot2 ...` so
//! the commands work. A lost connection (kick, reset, server exit) is logged with its reason and the bot reconnects.
//!
//! The bot has no world: it does not know where the ground is. It falls with the vanilla gravity until the server
//! corrects its position (packet 13), then stands on that spot. That is what a client does, minus the collision.
//!
//! Output: one line per notable event, `[mm:ss] BotN message`; lines with `!!` are findings (disconnects, respawn that
//! never came, connect failures). A summary per bot at the end.

use mc_jvm::JString;
use mc_net::packets::{AddMob, ClientReply, ClientSettings, CustomPayload, Key, Login, PlayerRespawn, RemoveEntities};
use mc_net::packets_gen::{
    ChatMessage, ClientStatus, Disconnect, GameEvent, Handshake, KeepAlive, PlayerHandAction, PlayerHealth, PlayerInteractEntity, PlayerMove,
    PlayerMovePositionAndAngles,
};
use mc_net::{In, NetError, NetItem, Out, Packet};
use rand::rngs::StdRng;
use rand::{Rng, RngCore, SeedableRng};
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

struct Conn {
    stream: TcpStream,
    rbuf: Vec<u8>,
    wbuf: Vec<u8>,
    enc: Option<mc_net::cfb8::Cfb8>,
    dec: Option<mc_net::cfb8::Cfb8>,
    secret: Option<[u8; 16]>,
    closed: Option<String>,
}

impl Conn {
    fn open(host: &str, port: u16) -> Result<Conn, String> {
        let addr = (host, port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("unknown host")?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| e.to_string())?;
        stream.set_nonblocking(true).map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        Ok(Conn { stream, rbuf: Vec::new(), wbuf: Vec::new(), enc: None, dec: None, secret: None, closed: None })
    }
    fn send(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        if p.write(&mut o).is_err() {
            return;
        }
        let mut v = vec![p.id()];
        v.extend_from_slice(&o.buf);
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut v);
        }
        self.wbuf.extend_from_slice(&v);
    }
    fn flush(&mut self) {
        while !self.wbuf.is_empty() && self.closed.is_none() {
            match self.stream.write(&self.wbuf) {
                Ok(0) => break,
                Ok(n) => {
                    self.wbuf.drain(..n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => self.closed = Some(e.to_string()),
            }
        }
    }
    fn fill(&mut self) {
        let mut buf = [0u8; 65536];
        while self.closed.is_none() {
            match self.stream.read(&mut buf) {
                Ok(0) => self.closed = Some("end of stream".into()),
                Ok(n) => {
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut chunk);
                    }
                    self.rbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => self.closed = Some(e.to_string()),
            }
        }
    }
    /// The next complete packet as (id, the bytes including the id).
    fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        self.flush();
        self.fill();
        if self.rbuf.is_empty() {
            return None;
        }
        let id = self.rbuf[0];
        let Some(mut p) = mc_net::create(id) else {
            self.closed = Some(format!("bad packet id {id}"));
            self.rbuf.clear();
            return None;
        };
        let mut r = In::new(&self.rbuf[1..]);
        match p.read(&mut r) {
            Err(NetError::Eof) => return None,
            Err(e) => {
                self.closed = Some(format!("protocol error in packet {id}: {e:?}"));
                self.rbuf.clear();
                return None;
            }
            Ok(()) => {}
        }
        let used = self.rbuf.len() - r.remaining();
        let raw: Vec<u8> = self.rbuf.drain(..used).collect();
        if id == 252 {
            if let Some(s) = self.secret {
                let mut d = mc_net::cfb8::Cfb8::new(&s);
                d.decrypt(&mut self.rbuf);
                self.dec = Some(d);
            }
        }
        Some((id, raw))
    }
}

fn parse<T: Packet + Default>(raw: &[u8]) -> T {
    let mut p = T::default();
    p.read(&mut In::new(&raw[1..])).expect("a packet that parsed once parses again");
    p
}

#[derive(Default, Clone)]
struct Stats {
    sessions: u32,
    disconnects: u32,
    connect_fails: u32,
    ticks: u64,
    deaths: u32,
    respawns: u32,
    respawn_timeouts: u32,
    teleports: u32,
    chats_sent: u32,
    commands_sent: u32,
    digs: u32,
    places: u32,
    attacks: u32,
    server_chat: u32,
    falls: u32,
    packets_in: u64,
    max_mobs_known: usize,
}

struct Cfg {
    host: String,
    port: u16,
    prefix: String,
    seed: u64,
    kill: bool,
    fall: bool,
    deadline: Instant,
    start: Instant,
}

fn stamp(cfg: &Cfg) -> String {
    let s = cfg.start.elapsed().as_secs();
    format!("[{:02}:{:02}]", s / 60, s % 60)
}

struct Bot<'a> {
    cfg: &'a Cfg,
    name: String,
    rng: StdRng,
    st: Stats,
    conn: Conn,
    eid: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    vy: f64,
    airborne: bool,
    hold: u32,
    probe: u32,
    expect_tp_fall: bool,
    got_pos: bool,
    health: f32,
    dead_ticks: u32,
    respawn_sent: bool,
    mode: i32,
    mobs: Vec<i32>,
    walk_left: u32,
    next_event: u64,
    tick: u64,
    last_kill: u64,
}

impl<'a> Bot<'a> {
    fn log(&self, s: &str) {
        println!("{} {} {}", stamp(self.cfg), self.name, s);
    }

    fn chat(&mut self, s: &str) {
        let mut m = s.to_string();
        m.truncate(100);
        self.conn.send(&ChatMessage { message: JString::from(m.as_str()), system: false });
        if s.starts_with('/') {
            self.st.commands_sent += 1;
        } else {
            self.st.chats_sent += 1;
        }
    }

    fn handle(&mut self, id: u8, raw: &[u8]) -> Result<(), String> {
        self.st.packets_in += 1;
        match id {
            0 => {
                let k: KeepAlive = parse(raw);
                self.conn.send(&KeepAlive { timeMillis: k.timeMillis });
            }
            1 => {
                let l: Login = parse(raw);
                self.eid = l.gameVersion;
                self.mode = l.gameMode.map_or(0, |g| g.id());
                self.log(&format!("logged in: entity {} mode {} dimension {}", self.eid, self.mode, l.dimension));
                self.conn.send(&ClientSettings { language: JString::from("en_US"), viewDistance: 1, chatVisibility: 0, chatColors: true, difficulty: 3, showCape: true });
                self.conn.send(&CustomPayload { channel: JString::from("MC|Brand"), size: 7, data: Some(b"vanilla".to_vec()) });
            }
            3 => {
                let c: ChatMessage = parse(raw);
                self.st.server_chat += 1;
                let t = c.message.to_string();
                // red text = a command refused or failed; death messages mention the name
                if t.contains("commands.") || t.starts_with("{\"") && t.contains("red") || t.contains("\u{a7}c") {
                    let mut t = t;
                    t.truncate(160);
                    self.log(&format!("chat: {t}"));
                }
            }
            8 => {
                let h: PlayerHealth = parse(raw);
                let was = self.health;
                self.health = h.health;
                if h.health <= 0.0 && was > 0.0 {
                    self.st.deaths += 1;
                    self.dead_ticks = 0;
                    self.respawn_sent = false;
                    self.log(&format!("died at ({:.1}, {:.1}, {:.1})", self.x, self.y, self.z));
                }
            }
            9 => {
                let r: PlayerRespawn = parse(raw);
                self.st.respawns += 1;
                self.health = 20.0;
                self.dead_ticks = 0;
                self.respawn_sent = false;
                self.mode = r.gameMode.map_or(self.mode, |g| g.id());
                self.airborne = false;
                self.vy = 0.0;
                self.mobs.clear();
                self.log(&format!("respawned (dimension {}, mode {})", r.dimension, self.mode));
            }
            13 => {
                let p: PlayerMovePositionAndAngles = parse(raw);
                self.st.teleports += 1;
                // the server sends the eye height in the first y slot and the feet in the second
                self.x = p.x;
                self.y = p.y;
                self.z = p.z;
                self.yaw = p.yaw;
                self.pitch = p.pitch;
                // the echo of handlePlayerMove: feet in the first slot, eye in the second
                self.conn.send(&PlayerMovePositionAndAngles { x: p.x, minY: p.y, z: p.z, y: p.minY, yaw: p.yaw, pitch: p.pitch, onGround: false, hasPos: true, hasAngles: true });
                self.got_pos = true;
                self.vy = 0.0;
                self.probe = 0;
                if self.expect_tp_fall {
                    self.expect_tp_fall = false;
                    self.airborne = true;
                    self.st.falls += 1;
                    self.hold = 0;
                } else {
                    self.airborne = false;
                    self.hold = 6;
                    self.walk_left = 0;
                }
            }
            24 => {
                let m: AddMob = parse(raw);
                if !self.mobs.contains(&m.id) {
                    self.mobs.push(m.id);
                }
                self.st.max_mobs_known = self.st.max_mobs_known.max(self.mobs.len());
            }
            29 => {
                let r: RemoveEntities = parse(raw);
                if let Some(ids) = r.ids {
                    self.mobs.retain(|m| !ids.contains(m));
                }
            }
            70 => {
                let g: GameEvent = parse(raw);
                if g.event == 3 {
                    self.mode = g.data;
                }
            }
            255 => {
                let d: Disconnect = parse(raw);
                return Err(format!("kicked: {}", d.reason));
            }
            _ => {}
        }
        Ok(())
    }

    fn send_pos(&mut self, on_ground: bool) {
        self.conn.send(&PlayerMovePositionAndAngles { x: self.x, minY: self.y, z: self.z, y: self.y + 1.62, yaw: self.yaw, pitch: self.pitch, onGround: on_ground, hasPos: true, hasAngles: true });
    }

    fn movement(&mut self) {
        if !self.got_pos {
            return;
        }
        if self.health <= 0.0 {
            self.conn.send(&PlayerMove { x: self.x, minY: self.y, z: self.z, y: self.y + 1.62, yaw: self.yaw, pitch: self.pitch, onGround: true, hasPos: false, hasAngles: false });
            self.dead_ticks += 1;
            if !self.respawn_sent && self.dead_ticks >= 10 + (self.eid as u32 % 40) {
                self.conn.send(&ClientStatus { status: 1 });
                self.respawn_sent = true;
                self.dead_ticks = 0;
                self.log("sent respawn request");
            } else if self.respawn_sent && self.dead_ticks > 200 {
                self.st.respawn_timeouts += 1;
                self.log("!! no respawn packet 10 s after ClientStatus 1; asking again");
                self.conn.send(&ClientStatus { status: 1 });
                self.dead_ticks = 0;
            }
            return;
        }
        if self.airborne {
            self.vy = (self.vy - 0.08) * 0.98;
            self.y += self.vy;
            self.send_pos(false);
            if self.y < -60.0 {
                // fell out of the world without a correction: the void kills, nothing else to do
                self.y = -60.0;
            }
            return;
        }
        if self.hold > 0 {
            self.hold -= 1;
        } else if self.probe > 0 {
            // a free-fall step was sent last tick and the server did not answer: there is no ground below
            self.probe = 0;
            self.airborne = true;
            self.vy = -0.0784;
            return;
        }
        let walking = self.walk_left > 0;
        if walking {
            self.walk_left -= 1;
            let yaw = (self.yaw as f64).to_radians();
            self.x += -yaw.sin() * 0.2158;
            self.z += yaw.cos() * 0.2158;
        } else if self.rng.gen_range(0..40) == 0 {
            self.walk_left = self.rng.gen_range(20..120);
            self.yaw = self.rng.gen_range(0.0..360.0);
            self.pitch = self.rng.gen_range(-20.0..40.0);
        }
        if self.hold == 0 && walking && self.walk_left % 10 == 0 {
            // probe: one gravity step; a correction (packet 13) means ground
            self.y -= 0.0784;
            self.probe = 1;
            self.send_pos(false);
        } else {
            self.send_pos(true);
        }
    }

    fn event(&mut self) {
        if self.health <= 0.0 || !self.got_pos || self.tick < self.next_event {
            return;
        }
        self.next_event = self.tick + self.rng.gen_range(100..400);
        let n = self.name.clone();
        let roll = self.rng.gen_range(0..22);
        match roll {
            0..=2 => {
                let lines = ["hello", "anyone here?", "night already", "zombie!", "creeper behind me", "/me waves", "brb"];
                let l = lines[self.rng.gen_range(0..lines.len())];
                self.chat(l);
            }
            3..=4 => {
                let m = if self.mode == 1 { 0 } else { 1 };
                self.chat(&format!("/gamemode {m}"));
                self.mode = m;
            }
            5..=7 if self.cfg.fall && self.mode == 0 && !self.airborne => {
                let h = self.rng.gen_range(70..160);
                self.expect_tp_fall = true;
                let (x, z) = (self.x.floor() as i32, self.z.floor() as i32);
                self.chat(&format!("/tp {n} {x} {h} {z}"));
            }
            8..=9 if self.cfg.kill && self.mode == 0 && self.tick > self.last_kill + 600 => {
                self.last_kill = self.tick;
                self.chat("/kill");
            }
            10..=13 => {
                let (bx, by, bz) = (self.x.floor() as i32, self.y.floor() as i32 - 1, self.z.floor() as i32);
                if self.rng.gen_bool(0.5) {
                    self.conn.send(&PlayerHandAction { x: bx + 1, y: by, z: bz, face: 1, action: 0 });
                    self.conn.send(&PlayerHandAction { x: bx + 1, y: by, z: bz, face: 1, action: 2 });
                    self.st.digs += 1;
                } else {
                    let item = Some(NetItem { id: 4, size: 64, metadata: 0, nbt: None });
                    self.conn.send(&mc_net::packets::PlayerUse { x: bx + 1, y: by, z: bz, face: 1, itemInHand: item, faceX: 0.5, faceY: 1.0, faceZ: 0.5 });
                    self.st.places += 1;
                }
            }
            14 => self.chat(&format!("/give {n} 4 64")),
            15..=17 if !self.mobs.is_empty() => {
                let t = self.mobs[self.rng.gen_range(0..self.mobs.len())];
                self.conn.send(&PlayerInteractEntity { playerId: self.eid, targetId: t, action: 1 });
                self.st.attacks += 1;
            }
            18 => {
                let t = if self.rng.gen_bool(0.7) { 13000 } else { 18000 };
                self.chat(&format!("/time set {t}"));
            }
            _ => {}
        }
    }

    fn login(&mut self) -> Result<(), String> {
        self.conn.send(&Handshake { version: 78, username: JString::from(self.name.as_str()), address: JString::from(self.cfg.host.as_str()), port: self.cfg.port as i32 });
        self.conn.flush();
        let t0 = Instant::now();
        let mut phase = 0;
        loop {
            if t0.elapsed() > Duration::from_secs(30) {
                return Err("login timed out".into());
            }
            let Some((id, raw)) = self.conn.next() else {
                if let Some(c) = &self.conn.closed {
                    return Err(format!("closed during login: {c}"));
                }
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            match (phase, id) {
                (_, 255) => {
                    let d: Disconnect = parse(&raw);
                    return Err(format!("kicked at login: {}", d.reason));
                }
                (0, 253) => {
                    let k: Key = parse(&raw);
                    if k.key.to_string() != "-" {
                        return Err("server is in online mode".into());
                    }
                    let der = k.publicKey.clone().ok_or("no public key")?;
                    let pubkey = RsaPublicKey::from_public_key_der(&der).map_err(|e| e.to_string())?;
                    let mut rng = rand::thread_rng();
                    let mut secret = [0u8; 16];
                    rng.fill_bytes(&mut secret);
                    let reply = ClientReply {
                        reply: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).map_err(|e| e.to_string())?,
                        nonce: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &k.nonce).map_err(|e| e.to_string())?,
                    };
                    self.conn.send(&reply);
                    self.conn.flush();
                    self.conn.enc = Some(mc_net::cfb8::Cfb8::new(&secret));
                    self.conn.secret = Some(secret);
                    phase = 1;
                }
                (1, 252) => {
                    self.conn.send(&ClientStatus { status: 0 });
                    phase = 2;
                }
                (2, 1) => {
                    self.handle(1, &raw)?;
                    return Ok(());
                }
                (2, 0) => self.handle(0, &raw)?,
                (p, i) => return Err(format!("unexpected packet {i} in login phase {p}")),
            }
        }
    }

    /// One session: log in, then 20 ticks a second until the deadline or the connection ends.
    fn session(&mut self) -> Result<(), String> {
        self.login()?;
        self.st.sessions += 1;
        let mut next = Instant::now();
        let mut last_report = Instant::now();
        while Instant::now() < self.cfg.deadline {
            while let Some((id, raw)) = self.conn.next() {
                self.handle(id, &raw)?;
            }
            if let Some(c) = &self.conn.closed {
                return Err(format!("connection lost: {c}"));
            }
            self.tick += 1;
            self.st.ticks += 1;
            self.movement();
            self.event();
            self.conn.flush();
            if last_report.elapsed() > Duration::from_secs(300) {
                last_report = Instant::now();
                let s = &self.st;
                self.log(&format!("status: tick {} deaths {} respawns {} teleports {} mobs known {} health {}", self.tick, s.deaths, s.respawns, s.teleports, self.mobs.len(), self.health));
            }
            next += Duration::from_millis(50);
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else if now - next > Duration::from_secs(1) {
                next = now;
            }
        }
        self.conn.send(&Disconnect { reason: JString::from("Quitting") });
        self.conn.flush();
        std::thread::sleep(Duration::from_millis(300));
        Ok(())
    }
}

fn run_bot(cfg: &Cfg, idx: usize) -> Stats {
    let name = format!("{}{}", cfg.prefix, idx + 1);
    let mut st = Stats::default();
    let mut carry = (0u64, 0u64);
    while Instant::now() < cfg.deadline {
        let conn = match Conn::open(&cfg.host, cfg.port) {
            Ok(c) => c,
            Err(e) => {
                st.connect_fails += 1;
                println!("{} {} !! connect failed: {}", stamp(cfg), name, e);
                std::thread::sleep(Duration::from_secs(3));
                continue;
            }
        };
        let seed = cfg.seed.wrapping_mul(1_000_003).wrapping_add(idx as u64).wrapping_add(carry.0);
        let mut bot = Bot {
            cfg,
            name: name.clone(),
            rng: StdRng::seed_from_u64(seed),
            st: st.clone(),
            conn,
            eid: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            vy: 0.0,
            airborne: false,
            hold: 0,
            probe: 0,
            expect_tp_fall: false,
            got_pos: false,
            health: 20.0,
            dead_ticks: 0,
            respawn_sent: false,
            mode: 0,
            mobs: Vec::new(),
            walk_left: 0,
            next_event: carry.1 + 60,
            tick: carry.1,
            last_kill: 0,
        };
        let r = bot.session();
        carry = (carry.0 + 1, bot.tick);
        st = bot.st.clone();
        if let Err(e) = r {
            st.disconnects += 1;
            println!("{} {} !! DISCONNECT: {}", stamp(cfg), name, e);
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    st
}

fn main() {
    let mut host = "127.0.0.1".to_string();
    let mut port = 25565u16;
    let mut bots = 3usize;
    let mut prefix = "Bot".to_string();
    let mut seed = 1u64;
    let mut minutes = 30.0f64;
    let (mut kill, mut fall) = (true, true);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("a value after the option");
        match a.as_str() {
            "--host" => host = v(),
            "--port" => port = v().parse().expect("a port"),
            "--bots" => bots = v().parse().expect("a number"),
            "--prefix" => prefix = v(),
            "--seed" => seed = v().parse().expect("a number"),
            "--minutes" => minutes = v().parse().expect("a number"),
            "--no-kill" => kill = false,
            "--no-fall" => fall = false,
            other => panic!("unknown option {other}"),
        }
    }
    let start = Instant::now();
    let cfg = Cfg { host, port, prefix, seed, kill, fall, deadline: start + Duration::from_secs_f64(minutes * 60.0), start };
    let cfg = &cfg;
    let results: Vec<(usize, Stats)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..bots)
            .map(|i| {
                std::thread::sleep(Duration::from_millis(400));
                (i, s.spawn(move || run_bot(cfg, i)))
            })
            .collect();
        hs.into_iter().map(|(i, h)| (i, h.join().unwrap_or_default())).collect()
    });
    println!("---- summary after {} s", start.elapsed().as_secs());
    for (i, s) in &results {
        println!(
            "{}{}: sessions {} disconnects {} connect_fails {} ticks {} deaths {} respawns {} respawn_timeouts {} teleports {} falls {} chats {} commands {} digs {} places {} attacks {} server_chat {} packets_in {} max_mobs_known {}",
            cfg.prefix, i + 1, s.sessions, s.disconnects, s.connect_fails, s.ticks, s.deaths, s.respawns, s.respawn_timeouts, s.teleports, s.falls, s.chats_sent, s.commands_sent, s.digs, s.places, s.attacks, s.server_chat, s.packets_in, s.max_mobs_known
        );
    }
}
