//! The extension `pause-when-empty-seconds` (SERVER-PAUSE; not a vanilla property): a dedicated server that has had no player for that many seconds saves
//! the world and stops ticking until somebody joins, so a server that runs all day for a few hours of play costs almost no power. The process stays loaded
//! (the memory is kept), the network keeps answering the server list and the logins, and the world's clock does not move while it is paused (it is the tick
//! that advances it). 0 is off, and with it off `mc_serve` runs exactly the loop it always ran.
//!
//! The state machine ([`EmptyPause`]) says when to pause; [`wait_paused`] is the loop that runs instead of the ticks. `mc_serve` is the shell around both.

use crate::host::Host;
use crate::netio::Listener;
use crate::Server;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// The default of `pause-when-empty-seconds`: five minutes.
pub const DEFAULT_SECONDS: i32 = 300;
/// The most `pause-when-empty-seconds` the property takes (one day).
pub const MAX_SECONDS: i32 = 86_400;

/// The longest a paused server sleeps between two looks at its sockets and the signal flag, with nothing else to serve. A stop signal (SIGTERM, Ctrl+C)
/// only sets a flag, so this is the most it waits to be noticed; one wakeup a second is what the process costs while paused.
pub const IDLE_CAP: Duration = Duration::from_secs(1);
/// The cap when the query or rcon listener is on: they are polled sockets without a doorbell.
pub const POLLED_CAP: Duration = Duration::from_millis(100);
/// The cap while the World Studio admin socket is open.
pub const ADMIN_CAP: Duration = Duration::from_millis(250);

/// When to pause: the server has had no player for `after`.
#[derive(Debug)]
pub struct EmptyPause {
    after: Option<Duration>,
    /// Since when nobody has been on (the start of the server counts).
    empty_since: Option<Instant>,
    paused: bool,
}

impl EmptyPause {
    /// `seconds` is the property: 0 (or less) is off.
    pub fn new(seconds: i32) -> Self {
        let after = (seconds > 0).then(|| Duration::from_secs(seconds.min(MAX_SECONDS) as u64));
        Self { after, empty_since: None, paused: false }
    }

    pub fn enabled(&self) -> bool {
        self.after.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn after(&self) -> Option<Duration> {
        self.after
    }

    /// Called once after every tick: `players` online, `blocked` when something wants the server to keep ticking (a World Studio client is connected).
    /// True when the server must pause now. The count starts again whenever somebody is on.
    pub fn observe(&mut self, players: usize, blocked: bool, now: Instant) -> bool {
        let Some(after) = self.after else { return false };
        if self.paused {
            return false;
        }
        if players > 0 || blocked {
            self.empty_since = None;
            return false;
        }
        let since = *self.empty_since.get_or_insert(now);
        now.saturating_duration_since(since) >= after
    }

    /// The server has stopped ticking.
    pub fn enter(&mut self) {
        self.paused = true;
    }

    /// The server ticks again. A wake without a player (a console command, a stop) starts the empty count from `now`; a player's login resets it at
    /// the next [`EmptyPause::observe`].
    pub fn leave(&mut self, now: Instant) {
        self.paused = false;
        self.empty_since = Some(now);
    }
}

/// The console commands a paused server runs without waking up: they need no world (lists, the operator and ban files, the save commands the Server
/// Manager's backup sends, `stop`). Anything else is queued for the next tick and wakes the server. The first word, with a leading `/` allowed.
pub fn world_free(line: &str) -> bool {
    let first = line.trim_start().trim_start_matches('/').split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(
        first.as_str(),
        "list" | "help" | "?" | "save-all" | "save-on" | "save-off" | "stop" | "say" | "op" | "deop" | "ban" | "ban-ip" | "pardon" | "pardon-ip" | "banlist" | "whitelist" | "kick"
    )
}

/// Why the paused loop ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Resume {
    /// A player logged in (or a login is being served: somebody is in `Net::players`).
    Player,
    /// A console line that needs the world: queue it, then tick.
    Console(String),
    /// `stop` (console, rcon) or a stop signal: tick once more and stop as always.
    Stop,
    /// A World Studio client connected: it edits the live world, which needs the ticks.
    Studio,
}

/// What a paused server does instead of ticking: the listener is polled (the server list is answered, a login completes), `extra` polls the other
/// sockets (query, rcon), world-free console lines run, and everything else sleeps on the listener's doorbell for at most `cap`. Returns at the first
/// reason to tick again. Nothing here advances the world: `Net::ticks`, the time of day and every entity stay as they were.
pub fn wait_paused(host: &mut Host, listener: &mut Listener, console: &Receiver<String>, cap: Duration, extra: &mut dyn FnMut(&mut Server), interrupt: &dyn Fn() -> Option<Resume>) -> Resume {
    loop {
        // SAVE-FIX F5: `session.lock` stays fresh while no tick runs (rate-limited inside: a touch at most every 20 s)
        host.heartbeat();
        listener.poll(&mut host.server);
        extra(&mut host.server);
        // an rcon `save-all` (run by `extra`) is written now, the server stays paused
        host.write_requested_save();
        if !host.server.net().players.is_empty() {
            return Resume::Player;
        }
        while let Ok(line) = console.try_recv() {
            if line.is_empty() {
                continue;
            }
            if !world_free(&line) {
                return Resume::Console(line);
            }
            host.run_paused_command(&line);
        }
        if host.server.net().stop_requested {
            return Resume::Stop;
        }
        if let Some(why) = interrupt() {
            return why;
        }
        listener.wait_idle(cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{open, saved_time, Temp};
    use crate::netio::IoMode;
    use mc_net::packets::PingHost;
    use mc_net::{JString, Out, Packet};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::Arc;

    fn secs(t0: Instant, n: u64) -> Instant {
        t0 + Duration::from_secs(n)
    }

    #[test]
    fn the_server_pauses_after_the_configured_seconds_without_a_player() {
        let t0 = Instant::now();
        let mut p = EmptyPause::new(300);
        assert!(p.enabled() && !p.is_paused());
        assert!(!p.observe(0, false, t0), "the count starts at the first empty tick");
        assert!(!p.observe(0, false, secs(t0, 299)));
        assert!(p.observe(0, false, secs(t0, 300)));
        p.enter();
        assert!(p.is_paused());
        assert!(!p.observe(0, false, secs(t0, 900)), "a paused server is not paused again");
    }

    #[test]
    fn a_player_or_a_studio_client_restarts_the_count_and_zero_is_off() {
        let t0 = Instant::now();
        let mut p = EmptyPause::new(60);
        assert!(!p.observe(0, false, t0));
        assert!(!p.observe(1, false, secs(t0, 50)), "somebody joined");
        assert!(!p.observe(0, false, secs(t0, 100)), "the count starts again when he leaves");
        assert!(!p.observe(0, true, secs(t0, 150)), "a blocked server is not empty");
        assert!(!p.observe(0, false, secs(t0, 200)));
        assert!(p.observe(0, false, secs(t0, 260)));
        let mut off = EmptyPause::new(0);
        assert!(!off.enabled());
        assert!(!off.observe(0, false, t0) && !off.observe(0, false, secs(t0, 100_000)));
        assert!(!EmptyPause::new(-5).enabled());
    }

    #[test]
    fn a_wake_without_a_player_starts_the_count_again() {
        let t0 = Instant::now();
        let mut p = EmptyPause::new(60);
        p.observe(0, false, t0);
        p.enter();
        p.leave(secs(t0, 500));
        assert!(!p.is_paused());
        assert!(!p.observe(0, false, secs(t0, 559)));
        assert!(p.observe(0, false, secs(t0, 560)));
    }

    #[test]
    fn only_the_commands_that_need_no_world_run_while_paused() {
        for l in ["list", "/list", "  save-all", "SAVE-OFF", "save-on", "stop", "op Alice", "ban Bob griefing", "whitelist add Eve", "say hi", "help", "?"] {
            assert!(world_free(l), "{l}");
        }
        for l in ["give Alice 1", "time set day", "tp a b", "weather rain", "gamerule x y", "seed", "summon Pig", "", "   "] {
            assert!(!world_free(l), "{l}");
        }
    }

    fn paused_host(tag: &str) -> (Temp, Host, Listener) {
        let tmp = Temp::new(tag);
        let host = open(&tmp.0);
        let listener = Listener::bind_with("127.0.0.1", 0, "pause-motd", IoMode::Inline).expect("a listener");
        (tmp, host, listener)
    }

    fn ping_text(port: u16) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let p = PingHost { protocol: 78, address: Some(JString::from("localhost")), port: port.into() };
        let mut o = Out::new();
        p.write(&mut o).unwrap();
        let mut req = vec![254u8];
        req.extend_from_slice(&o.buf);
        s.write_all(&req).unwrap();
        let mut head = [0u8; 3];
        s.read_exact(&mut head).unwrap();
        assert_eq!(head[0], 255);
        let n = i16::from_be_bytes([head[1], head[2]]) as usize;
        let mut raw = vec![0u8; n * 2];
        s.read_exact(&mut raw).unwrap();
        let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_server_list_answers_while_paused_and_the_world_does_not_move() {
        let (tmp, mut host, mut listener) = paused_host("pause-ping");
        for _ in 0..7 {
            host.tick(|_| {});
        }
        host.save_for_pause();
        assert_eq!(saved_time(&tmp.0), 7, "the world is saved before it stops");
        let (ticks, time) = (host.server.net().ticks, host.server.world.time);
        let port = listener.local_port();
        let answered = Arc::new(AtomicBool::new(false));
        let a2 = answered.clone();
        let client = std::thread::spawn(move || {
            let text = ping_text(port);
            a2.store(true, Ordering::SeqCst);
            text
        });
        let (_tx, rx) = mpsc::channel::<String>();
        let r = wait_paused(&mut host, &mut listener, &rx, Duration::from_millis(5), &mut |_| {}, &|| answered.load(Ordering::SeqCst).then_some(Resume::Stop));
        assert_eq!(r, Resume::Stop);
        let text = client.join().unwrap();
        assert!(text.contains("pause-motd"), "{text:?}");
        assert_eq!((host.server.net().ticks, host.server.world.time), (ticks, time), "time does not pass while paused");
        assert_eq!(saved_time(&tmp.0), 7);
    }

    #[test]
    fn a_login_resumes_at_once_and_ticking_goes_on_from_the_same_time() {
        let (_tmp, mut host, mut listener) = paused_host("pause-login");
        for _ in 0..3 {
            host.tick(|_| {});
        }
        let ticks = host.server.net().ticks;
        let polls = AtomicUsize::new(0);
        let (_tx, rx) = mpsc::channel::<String>();
        let r = wait_paused(
            &mut host,
            &mut listener,
            &rx,
            Duration::from_millis(5),
            &mut |server| {
                if polls.fetch_add(1, Ordering::SeqCst) == 2 {
                    server.login("Alice");
                }
            },
            &|| None,
        );
        assert_eq!(r, Resume::Player);
        assert_eq!(polls.load(Ordering::SeqCst), 3, "it returned in the poll that saw the player");
        assert_eq!(host.server.net().ticks, ticks, "no tick ran while paused");
        host.tick(|_| {});
        assert_eq!(host.server.net().ticks, ticks + 1, "ticking goes on from where it stopped");
        assert_eq!(host.server.net().players.len(), 1);
    }

    #[test]
    fn console_lines_that_need_the_world_wake_the_server_and_the_others_do_not() {
        let (tmp, mut host, mut listener) = paused_host("pause-console");
        for _ in 0..4 {
            host.tick(|_| {});
        }
        let ticks = host.server.net().ticks;
        let (tx, rx) = mpsc::channel::<String>();
        // `list` and `save-all` run paused (the save is written, the time does not move); `time set day` wakes
        tx.send("list".into()).unwrap();
        tx.send(String::new()).unwrap();
        tx.send("save-all".into()).unwrap();
        tx.send("time set day".into()).unwrap();
        let r = wait_paused(&mut host, &mut listener, &rx, Duration::from_millis(5), &mut |_| {}, &|| None);
        assert_eq!(r, Resume::Console("time set day".into()));
        assert_eq!(host.server.net().ticks, ticks);
        assert_eq!(saved_time(&tmp.0), 4, "the save-all of the paused server wrote the world");
    }

    #[test]
    fn an_rcon_save_all_while_paused_writes_the_world_and_does_not_resume() {
        let (tmp, mut host, mut listener) = paused_host("pause-rcon-save");
        for _ in 0..5 {
            host.tick(|_| {});
        }
        let ticks = host.server.net().ticks;
        let polls = AtomicUsize::new(0);
        let (_tx, rx) = mpsc::channel::<String>();
        let r = wait_paused(
            &mut host,
            &mut listener,
            &rx,
            Duration::from_millis(5),
            // the rcon poll runs `save-all`, which only raises the flag
            &mut |server| {
                if polls.fetch_add(1, Ordering::SeqCst) == 1 {
                    server.net().save_requested = true;
                }
            },
            &|| (polls.load(Ordering::SeqCst) >= 4).then_some(Resume::Stop),
        );
        assert_eq!(r, Resume::Stop, "the save did not end the pause");
        assert_eq!(saved_time(&tmp.0), 5, "the world was written while paused");
        assert!(!host.server.net().save_requested);
        assert_eq!(host.server.net().ticks, ticks);
    }

    #[test]
    fn the_paused_loop_keeps_session_lock_fresh() {
        use std::time::SystemTime;
        let (_tmp, mut host, mut listener) = paused_host("pause-heartbeat");
        let lock = host.dir.join("session.lock");
        let age = |secs: u64| {
            let f = std::fs::OpenOptions::new().write(true).open(&lock).expect("the open world has a session.lock");
            f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
        };
        // (nothing has ticked: the first beat of this world is due at once)
        age(70);
        assert!(mc_core::worldgen_upgrade::world_in_use(&host.dir, SystemTime::now()).is_none(), "an unrefreshed lock is stale after 60 s");
        let polls = AtomicUsize::new(0);
        let (_tx, rx) = mpsc::channel::<String>();
        let r = wait_paused(&mut host, &mut listener, &rx, Duration::from_millis(5), &mut |_| {}, &|| (polls.fetch_add(1, Ordering::SeqCst) >= 2).then_some(Resume::Stop));
        assert_eq!(r, Resume::Stop);
        assert!(mc_core::worldgen_upgrade::world_in_use(&host.dir, SystemTime::now()).is_some(), "the paused loop touched the lock");
    }

    #[test]
    fn stop_ends_the_pause_and_a_closed_console_neither_ends_nor_spins_the_wait() {
        let (_tmp, mut host, mut listener) = paused_host("pause-stop");
        let (tx, rx) = mpsc::channel::<String>();
        tx.send("stop".into()).unwrap();
        assert_eq!(wait_paused(&mut host, &mut listener, &rx, Duration::from_millis(5), &mut |_| {}, &|| None), Resume::Stop);
        assert!(host.server.net().stop_requested);
        host.server.net().stop_requested = false;
        // a closed console (stdin at EOF): only the interrupt ends the wait, and it sleeps between the polls
        drop(tx);
        let t = Instant::now();
        let n = AtomicUsize::new(0);
        let r = wait_paused(&mut host, &mut listener, &rx, Duration::from_millis(20), &mut |_| {}, &|| (n.fetch_add(1, Ordering::SeqCst) >= 3).then_some(Resume::Studio));
        assert_eq!(r, Resume::Studio);
        assert!(t.elapsed() >= Duration::from_millis(40), "it slept between polls: {:?}", t.elapsed());
    }
}
