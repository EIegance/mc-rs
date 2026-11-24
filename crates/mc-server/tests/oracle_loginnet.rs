//! Differential test (S4, G14): the login of a 1.6.4 client over a real socket (oracle/golden/worldloginnet.golden, ScenarioLoginnet, a bot
//! `LoginBot` against the original's `ListenThread`). The probe's bot wrote `bact <case> ...` records for what it sent and `brecv <case> ...`
//! for what the server answered; this test replays the first against `netio::Listener` on a loopback socket, in order, and compares each answer
//! (the key packet's shape, the empty client reply, the login packet, every disconnect text, whether the connection is closed after it, ...).

mod common;

use mc_golden::Token;
use mc_net::cfb8::Cfb8;
use mc_server::netio::Listener;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const SECRET: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

struct Bot {
    stream: TcpStream,
    enc: Option<Cfb8>,
    dec: Option<Cfb8>,
    /// Decrypted bytes read and not yet consumed.
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
    nonce: Vec<u8>,
    key: Option<RsaPublicKey>,
    lost: bool,
}

/// The time a wait of the bot may still take (`LoginBot`'s milliseconds). A gap between two looks at the clock longer than a poll can take (the VM
/// stopped the thread, a disk write of the server's tick stalled) is not counted beyond [`Budget::MAX_GAP`]: the server's own clocks (the 2 s of a
/// close, `close_at`) run in wall time and only move on a poll, so a wait that a stall of seconds used up without a poll after the server's deadline
/// read "the stream is still open" where the original's bot (which never stalls) saw it end (the flake of case c06).
struct Budget {
    left: Duration,
    last: Instant,
    polls_at: u64,
}

impl Budget {
    const MAX_GAP: Duration = Duration::from_millis(200);

    fn new(ms: u64, polls_at: u64) -> Budget {
        Budget { left: Duration::from_millis(ms), last: Instant::now(), polls_at }
    }

    /// Takes the time since the last look off the budget (at most [`Self::MAX_GAP`] plus one `pace` sleep).
    fn charge(&mut self, now: Instant, pace: u64) {
        let gap = now.saturating_duration_since(self.last).min(Self::MAX_GAP + Duration::from_millis(pace));
        self.left = self.left.saturating_sub(gap);
        self.last = now;
    }
}

struct Replay {
    run: common::Run,
    listener: Listener,
    port: u16,
    /// The bots by case label (a case may keep one open while another connects); `cur` is the one an action or answer is about.
    bots: std::collections::HashMap<String, Bot>,
    cur: String,
    /// Milliseconds a pump sleeps (`slow`).
    pace: u64,
    /// Polls of the listener so far.
    polls: u64,
}

fn units(s: &str) -> Token {
    Token::Units(s.encode_utf16().collect())
}

fn int(v: i32) -> Token {
    Token::Val(mc_golden::Value::I(v))
}

fn word(s: &str) -> Token {
    Token::Word(s.to_string())
}

impl Replay {
    fn cur_bot(&self) -> &Bot {
        self.bots.get(&self.cur).expect("a connected bot")
    }

    fn cur_bot_mut(&mut self) -> &mut Bot {
        self.bots.get_mut(&self.cur).expect("a connected bot")
    }

    fn pump(&mut self) {
        self.polls += 1;
        self.listener.poll(&mut self.run.server);
        std::thread::sleep(Duration::from_millis(self.pace));
    }

    /// Whether a wait with the budget `b` is over: its time is used up and `MIN_POLLS` polls were made. The login timeout of the server counts 600
    /// polls, not time, and the bot's waits are milliseconds: where a 1 ms sleep takes 15 ms (Windows) or the PC is busy, the time runs out before the
    /// polls are made. So a wait lasts until the time is up and `MIN_POLLS` polls were made.
    fn expired(&self, b: &mut Budget) -> bool {
        const MIN_POLLS: u64 = 700;
        b.charge(Instant::now(), self.pace);
        b.left.is_zero() && self.polls - b.polls_at >= MIN_POLLS
    }

    /// Waits (polling the listener) until `n` bytes are buffered past `pos`, the stream ends or `ms` pass.
    fn need(&mut self, n: usize, ms: u64) -> bool {
        let mut budget = Budget::new(ms, self.polls);
        loop {
            {
                let b = self.cur_bot();
                if b.buf.len() >= b.pos + n || b.eof {
                    return b.buf.len() >= b.pos + n;
                }
            }
            self.pump();
            let b = self.cur_bot_mut();
            let mut tmp = [0u8; 4096];
            match b.stream.read(&mut tmp) {
                Ok(0) => b.eof = true,
                Ok(r) => {
                    let mut got = tmp[..r].to_vec();
                    if let Some(d) = &mut b.dec {
                        d.decrypt(&mut got);
                    }
                    b.buf.extend_from_slice(&got);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => b.eof = true,
            }
            if self.expired(&mut budget) {
                let b = self.cur_bot();
                return b.buf.len() >= b.pos + n;
            }
        }
    }

    fn u8(&mut self) -> u8 {
        let b = self.cur_bot_mut();
        b.pos += 1;
        b.buf[b.pos - 1]
    }

    fn i16(&mut self) -> i32 {
        let b = self.cur_bot_mut();
        let v = i16::from_be_bytes([b.buf[b.pos], b.buf[b.pos + 1]]);
        b.pos += 2;
        v as i32
    }

    fn i32(&mut self) -> i32 {
        let b = self.cur_bot_mut();
        let v = i32::from_be_bytes([b.buf[b.pos], b.buf[b.pos + 1], b.buf[b.pos + 2], b.buf[b.pos + 3]]);
        b.pos += 4;
        v
    }

    fn string(&mut self, ms: u64) -> Option<String> {
        if !self.need(2, ms) {
            return None;
        }
        let len = self.i16().max(0) as usize;
        if !self.need(len * 2, ms) {
            return None;
        }
        let b = self.cur_bot_mut();
        let u: Vec<u16> = (0..len).map(|k| u16::from_be_bytes([b.buf[b.pos + 2 * k], b.buf[b.pos + 2 * k + 1]])).collect();
        b.pos += 2 * len;
        Some(String::from_utf16_lossy(&u))
    }

    fn take(&mut self, n: usize, ms: u64) -> Option<Vec<u8>> {
        if !self.need(n, ms) {
            return None;
        }
        let b = self.cur_bot_mut();
        let v = b.buf[b.pos..b.pos + n].to_vec();
        b.pos += n;
        Some(v)
    }

    fn consume(&mut self) {
        let b = self.cur_bot_mut();
        b.buf.drain(..b.pos);
        b.pos = 0;
    }

    /// `LoginBot.read`: one server packet within `ms`, as the tokens `brecv` records after the label.
    fn read(&mut self, ms: u64) -> Vec<Token> {
        if self.cur_bot().lost {
            return vec![word("lost")];
        }
        if !self.need(1, ms) {
            return vec![word(if self.cur_bot().eof { "eof" } else { "none" })];
        }
        let id = self.u8();
        let partial = vec![word("partial"), int(id as i32)];
        match id {
            253 => {
                let Some(sid) = self.string(ms) else { return self.give_up(partial) };
                if !self.need(2, ms) {
                    return self.give_up(partial);
                }
                let kl = self.i16() as usize;
                let Some(key) = self.take(kl, ms) else { return self.give_up(partial) };
                if !self.need(2, ms) {
                    return self.give_up(partial);
                }
                let nl = self.i16() as usize;
                let Some(nonce) = self.take(nl, ms) else { return self.give_up(partial) };
                let b = self.cur_bot_mut();
                b.nonce = nonce;
                b.key = Some(RsaPublicKey::from_public_key_der(&key).expect("the server's public key"));
                self.consume();
                vec![word("key"), units(&sid), int(kl as i32), int(nl as i32)]
            }
            252 => {
                if !self.need(2, ms) {
                    return self.give_up(partial);
                }
                let a = self.i16() as usize;
                if self.take(a, ms).is_none() || !self.need(2, ms) {
                    return self.give_up(partial);
                }
                let c = self.i16() as usize;
                if self.take(c, ms).is_none() {
                    return self.give_up(partial);
                }
                self.consume();
                let b = self.cur_bot_mut();
                let mut d = Cfb8::new(&SECRET);
                d.decrypt(&mut b.buf);
                b.dec = Some(d);
                vec![word("reply"), int(a as i32), int(c as i32)]
            }
            255 => {
                let Some(r) = self.string(ms) else { return self.give_up(partial) };
                self.consume();
                vec![word("disc"), units(&r)]
            }
            1 => {
                if !self.need(4, ms) {
                    return self.give_up(partial);
                }
                let eid = self.i32();
                let Some(lt) = self.string(ms) else { return self.give_up(partial) };
                if !self.need(5, ms) {
                    return self.give_up(partial);
                }
                let (mode, dim, diff, h, maxp) = (self.u8() as i32, self.u8() as i8 as i32, self.u8() as i32, self.u8() as i32, self.u8() as i32);
                self.consume();
                vec![word("login"), int(eid), units(&lt), int(mode), int(dim), int(diff), int(h), int(maxp)]
            }
            other => {
                self.cur_bot_mut().lost = true;
                vec![word("other"), int(other as i32)]
            }
        }
    }

    fn give_up(&mut self, t: Vec<Token>) -> Vec<Token> {
        self.cur_bot_mut().lost = true;
        t
    }

    /// `LoginBot.expectEof`.
    fn expect_eof(&mut self, ms: u64) -> Vec<Token> {
        let mut budget = Budget::new(ms, self.polls);
        while !self.cur_bot().eof && !self.expired(&mut budget) {
            self.pump();
            let b = self.cur_bot_mut();
            let mut tmp = [0u8; 4096];
            match b.stream.read(&mut tmp) {
                Ok(0) => b.eof = true,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => b.eof = true,
            }
        }
        vec![word(if self.cur_bot().eof { "eof" } else { "open" })]
    }

    /// `LoginBot.expectDisconnectIn`: reads until the stream ends; whether a disconnect packet with `reason` was among the bytes.
    fn expect_disconnect_in(&mut self, reason: &str, ms: u64) -> Vec<Token> {
        let mut budget = Budget::new(ms, self.polls);
        let mut all = self.cur_bot().buf.clone();
        while !self.cur_bot().eof && !self.expired(&mut budget) {
            self.pump();
            let b = self.cur_bot_mut();
            let mut tmp = [0u8; 8192];
            match b.stream.read(&mut tmp) {
                Ok(0) => b.eof = true,
                Ok(r) => {
                    let mut got = tmp[..r].to_vec();
                    if let Some(d) = &mut b.dec {
                        d.decrypt(&mut got);
                    }
                    all.extend_from_slice(&got);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => b.eof = true,
            }
        }
        let mut want = vec![255u8];
        put_str(&mut want, reason);
        let found = all.windows(want.len()).any(|w| w == want.as_slice());
        vec![word("eofdisc"), units(reason), int(found as i32), int(self.cur_bot().eof as i32)]
    }

    fn write(&mut self, mut bytes: Vec<u8>) {
        let b = self.cur_bot_mut();
        if let Some(e) = &mut b.enc {
            e.encrypt(&mut bytes);
        }
        let _ = b.stream.write_all(&bytes);
    }

    fn connect(&mut self) {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).expect("the listener");
        stream.set_nonblocking(true).unwrap();
        stream.set_nodelay(true).unwrap();
        self.bots.insert(self.cur.clone(), Bot { stream, enc: None, dec: None, buf: Vec::new(), pos: 0, eof: false, nonce: Vec::new(), key: None, lost: false });
    }
}

fn put_str(o: &mut Vec<u8>, s: &str) {
    let u: Vec<u16> = s.encode_utf16().collect();
    o.extend_from_slice(&(u.len() as i16).to_be_bytes());
    for c in u {
        o.extend_from_slice(&c.to_be_bytes());
    }
}

#[test]
fn the_login_over_a_socket_matches_the_originals() {
    replay_golden("worldloginnet.golden");
}

/// COV3c (ScenarioCov3cnet): the same bot after the login, in the play state: the client's leave (255), the ignored respawn packet (9), the
/// packets of the login and the ping (kicked), an unknown id, a chat string that is too long, a cut packet, and bans / kicks from the console.
#[test]
fn the_play_state_over_a_socket_matches_the_originals() {
    replay_golden("worldcov3cnet.golden");
}

fn replay_golden(golden: &str) {
    let records = mc_golden::load(golden);
    let mut run = common::start(golden);
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    for r in records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    // the probe's server.properties: max-players=3; the players' files are kept (a name that comes back is read from its file)
    let dir = std::env::temp_dir().join(format!("mc-loginnet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    run.server.net().max_players = 3;
    run.server.net().player_dir = Some(dir.join("players"));
    run.server.net().files_dir = Some(dir.clone());
    run.server.net().init_lists();
    // the probe runs the bot before its tick 2: tick 1 has run
    run.server.tick();
    run.server.net().net_mode = true;
    let mut listener = Listener::bind("127.0.0.1", 0, "A Minecraft Server").expect("a loopback port");
    // (the probe ticks the listener by hand: every poll is a tick of the login handlers)
    listener.count_every_poll = true;
    let port = listener_port(&listener);
    let mut rp = Replay { run, listener, port, bots: Default::default(), cur: String::new(), pace: 1, polls: 0 };

    let mut last_act = true;
    let mut checked = 0;
    for r in records.iter().filter(|r| r.op == "bact" || r.op == "brecv") {
        let label = match &r.tokens[0] {
            Token::Word(w) => w.clone(),
            other => panic!("line {}: {other:?}", r.line),
        };
        let kind = match &r.tokens[1] {
            Token::Word(w) => w.clone(),
            other => panic!("line {}: {other:?}", r.line),
        };
        if label != "con" {
            rp.cur = label.clone();
        }
        if r.op == "bact" {
            last_act = true;
            match (label.as_str(), kind.as_str()) {
                ("con", "console") => {
                    let line = String::from_utf16(r.units(2)).unwrap();
                    mc_server::console::run(&mut rp.run.server, &line, 2);
                }
                ("con", "count") => {
                    let want = r.v(2).i() as usize;
                    let mut budget = Budget::new(5000, rp.polls);
                    loop {
                        if rp.run.server.net().players.len() == want {
                            break;
                        }
                        budget.charge(Instant::now(), rp.pace);
                        if budget.left.is_zero() {
                            break;
                        }
                        rp.pump();
                    }
                    assert_eq!(rp.run.server.net().players.len(), want, "players in the game (line {})", r.line);
                }
                ("con", "settle") => std::thread::sleep(Duration::from_millis(60)),
                ("con", "base") => assert_eq!(rp.run.server.net().players.len() as i32, r.v(2).i(), "players at the start"),
                ("con", "done") => {}
                (_, "connect") => {
                    rp.pace = 1;
                    rp.connect()
                }
                (_, "hs") => {
                    let mut o = vec![2u8, r.v(2).i() as u8];
                    put_str(&mut o, &String::from_utf16(r.units(3)).unwrap());
                    put_str(&mut o, &String::from_utf16(r.units(4)).unwrap());
                    o.extend_from_slice(&r.v(5).i().to_be_bytes());
                    rp.write(o);
                }
                (_, "reply") => {
                    let mode = r.v(2).i();
                    let b = rp.cur_bot_mut();
                    let (a, c) = if mode == 2 {
                        (vec![1, 2, 3, 4, 5], vec![6, 7, 8, 9, 10])
                    } else {
                        let key = b.key.clone().expect("the key came");
                        let mut n = b.nonce.clone();
                        if mode == 1 {
                            n[0] ^= 1;
                        }
                        (key.encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, &SECRET).unwrap(), key.encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, &n).unwrap())
                    };
                    let mut o = vec![252u8];
                    o.extend_from_slice(&(a.len() as i16).to_be_bytes());
                    o.extend_from_slice(&a);
                    o.extend_from_slice(&(c.len() as i16).to_be_bytes());
                    o.extend_from_slice(&c);
                    rp.write(o);
                    rp.cur_bot_mut().enc = Some(Cfb8::new(&SECRET));
                }
                (_, "status") => rp.write(vec![205, r.v(2).i() as u8]),
                (_, "raw") => rp.write(r.bytes(2).to_vec()),
                (_, "wait") => {
                    for _ in 0..r.v(2).i() {
                        rp.listener.poll(&mut rp.run.server);
                    }
                }
                (_, "slow") => rp.pace = r.v(2).i() as u64,
                (_, "close") => {
                    rp.bots.remove(&label);
                }
                other => panic!("line {}: bact {other:?}", r.line),
            }
        } else {
            let got = match kind.as_str() {
                "open" => rp.expect_eof(3000),
                "eof" if !last_act => rp.expect_eof(3000),
                "eofdisc" => rp.expect_disconnect_in(&String::from_utf16(r.units(2)).unwrap(), 5000),
                // (an answer that did not come: the bot gave up after a second at most)
                "none" => rp.read(1200),
                _ => rp.read(6000),
            };
            last_act = false;
            // (the answer is compared without the label)
            assert_eq!(got, r.tokens[1..].to_vec(), "case {label}, line {}", r.line);
            checked += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("{golden}: {checked} answers identical");
}

fn listener_port(l: &Listener) -> u16 {
    l.local_port()
}

/// The wait budget does not count a stall (a thread the VM stopped for seconds) as time spent: the c06 flake of the 2 s close.
#[test]
fn a_stall_is_not_counted_as_waited_time() {
    let t0 = Instant::now();
    let mut b = Budget { left: Duration::from_millis(5000), last: t0, polls_at: 0 };
    // an ordinary poll: its time is spent
    b.charge(t0 + Duration::from_millis(2), 1);
    assert_eq!(b.left, Duration::from_millis(4998));
    // a stall of 4 s between two looks costs no more than a MAX_GAP and a pace sleep
    b.charge(t0 + Duration::from_millis(4002), 1);
    assert_eq!(b.left, Duration::from_millis(4998 - 201));
    // the budget never goes below zero
    for k in 0..100u64 {
        b.charge(t0 + Duration::from_secs(10 + k), 1);
    }
    assert!(b.left.is_zero());
}
