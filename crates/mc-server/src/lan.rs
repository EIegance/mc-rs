//! Open to LAN: what `IntegratedServer.publish` starts (`ListenThread` on a free port, `LanServerPinger`), the discovery on the
//! other side (`LanServerDetector`, `LanServerList`) and the `[MOTD]...[/MOTD][AD]port[/AD]` datagram between them.
//!
//! The sockets are vanilla's: the pinger is an unbound `DatagramSocket` sending the metadata to the multicast group 224.0.2.60,
//! port 4445, every 1500 ms (until it is interrupted or a send fails: a warning, then the thread ends); the detector is a
//! `MulticastSocket(4445)` joined to that group; the listener binds the port `HttpUtil.getLocalPort()` found free (25564 when that
//! failed) on every interface. Test runs (not vanilla) set `MC_LAN_HOST=<ipv4>`: the listener, the pinger's outgoing interface and the
//! detector's group membership then stay on that address. A loopback address (`127.0.0.1`, what the checks use) sends the datagram to
//! that address itself instead of the group: the Windows loopback has no multicast ("network unreachable" for a send through it), and
//! nothing may leave the machine in a check. The datagram, the pinger and the detector are the same.

use crate::netio::Listener;
use crate::Net;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// The multicast group the pinger sends to and the detector joins (`InetAddress.getByName("224.0.2.60")`).
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
/// The datagrams' port (`new DatagramPacket(..., group, 4445)`, `new MulticastSocket(4445)`).
pub const PORT: u16 = 4445;
/// The port a published game falls back to when no free one could be found (`IntegratedConnectionListener.getPort`).
pub const FALLBACK_PORT: u16 = 25564;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LanServerPinger.getMetadata(motd, port)`.
pub fn get_metadata(motd: &str, port: &str) -> String {
    format!("[MOTD]{motd}[/MOTD][AD]{port}[/AD]")
}

/// `LanServerPinger.parseMotd(metadata)`: the text between the tags, "missing no" when there is none.
pub fn parse_motd(metadata: &str) -> String {
    let Some(start) = metadata.find("[MOTD]") else { return "missing no".into() };
    match metadata[start + "[MOTD]".len()..].find("[/MOTD]") {
        Some(end) => metadata[start + "[MOTD]".len()..start + "[MOTD]".len() + end].to_string(),
        None => "missing no".into(),
    }
}

/// `LanServerPinger.parsePort(metadata)`: the text of `[AD]...[/AD]` after the motd; none when the motd's end tag is missing or
/// repeated, or the tags are not there.
pub fn parse_port(metadata: &str) -> Option<String> {
    let motd_end = metadata.find("[/MOTD]")?;
    let after = motd_end + "[/MOTD]".len();
    if metadata[after..].contains("[/MOTD]") {
        return None;
    }
    let ad = metadata[after..].find("[AD]")? + after;
    let from = ad + "[AD]".len();
    let end = metadata[from..].find("[/AD]")? + from;
    Some(metadata[from..end].to_string())
}

/// The interface of a test run (`MC_LAN_HOST`), vanilla's "every interface, the system's default for multicast" when unset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LanNet {
    pub host: Option<Ipv4Addr>,
}

impl LanNet {
    pub fn from_env() -> Self {
        LanNet { host: std::env::var("MC_LAN_HOST").ok().and_then(|h| h.trim().parse().ok()) }
    }

    fn bind_address(&self) -> Ipv4Addr {
        self.host.unwrap_or(Ipv4Addr::UNSPECIFIED)
    }

    /// The test knob names a loopback address: no multicast, the datagram goes straight to it.
    fn loopback(&self) -> bool {
        self.host.is_some_and(|h| h.is_loopback())
    }
}

/// `HttpUtil.getLocalPort()`: the port the system gives a socket bound to port 0 (the socket is closed again at once).
pub fn local_port(net: &LanNet) -> io::Result<u16> {
    let l = TcpListener::bind(SocketAddr::from((net.bind_address(), 0)))?;
    Ok(l.local_addr()?.port())
}

// ---------------------------------------------------------------------------------------------------- the pinger

/// `LanServerPinger`: a daemon thread that sends the metadata to the group every 1500 ms. Dropping it does not stop it (as a Java
/// thread that nobody interrupts): `interrupt()` does.
pub struct LanServerPinger {
    running: Arc<AtomicBool>,
    thread: std::thread::Thread,
}

impl LanServerPinger {
    /// `new LanServerPinger(motd, port)` (an unbound `DatagramSocket`) and `start()`.
    pub fn start(motd: &str, port: &str, net: &LanNet) -> io::Result<LanServerPinger> {
        Self::start_to(motd, port, net, SocketAddrV4::new(GROUP, PORT))
    }

    /// [`LanServerPinger::start`] with another destination (the tests' own group and port).
    pub fn start_to(motd: &str, port: &str, net: &LanNet, to: SocketAddrV4) -> io::Result<LanServerPinger> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.bind(&SockAddr::from(SocketAddrV4::new(net.bind_address(), 0)))?;
        let to = if net.loopback() { SocketAddrV4::new(net.bind_address(), to.port()) } else { to };
        if let Some(h) = net.host.filter(|_| !net.loopback()) {
            socket.set_multicast_if_v4(&h)?;
        }
        // (`DatagramSocket`'s multicast defaults: time to live 1, looped back to the machine)
        socket.set_multicast_ttl_v4(1)?;
        socket.set_multicast_loop_v4(true)?;
        let bytes = get_metadata(motd, port).into_bytes();
        let running = Arc::new(AtomicBool::new(true));
        let flag = running.clone();
        let handle = std::thread::Builder::new().name("LanServerPinger".into()).spawn(move || {
            while flag.load(Ordering::SeqCst) {
                if let Err(e) = socket.send_to(&bytes, &SockAddr::from(to)) {
                    crate::slog!("LanServerPinger: {e}");
                    break;
                }
                std::thread::park_timeout(Duration::from_millis(1500));
            }
        })?;
        Ok(LanServerPinger { running, thread: handle.thread().clone() })
    }

    /// `interrupt()`: the loop ends (also a pause in `sleep`).
    pub fn interrupt(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.thread.unpark();
    }
}

// ---------------------------------------------------------------------------------------------------- the list

/// `LanServer`: what a datagram announced.
#[derive(Clone, Debug, PartialEq)]
pub struct LanServer {
    pub motd: String,
    /// "address:port" (`LanServerList.add` joins the sender's address and the advertised port).
    pub port: String,
    pub last_ping: std::time::Instant,
}

/// `LanServerList`: the servers heard, in the order they were first heard; `has_servers` is set by a new one and cleared by `refresh`.
#[derive(Default)]
pub struct LanServerList {
    servers: Vec<LanServer>,
    pub has_servers: bool,
}

impl LanServerList {
    pub fn refresh(&mut self) {
        self.has_servers = false;
    }

    pub fn servers(&self) -> &[LanServer] {
        &self.servers
    }

    /// `add(metadata, address)`: a datagram without a parsable port is dropped; one for a known "address:port" only pings it.
    pub fn add(&mut self, metadata: &str, address: IpAddr) {
        let motd = parse_motd(metadata);
        let Some(port) = parse_port(metadata) else { return };
        let key = format!("{address}:{port}");
        if let Some(s) = self.servers.iter_mut().find(|s| s.port == key) {
            s.last_ping = std::time::Instant::now();
        } else {
            self.servers.push(LanServer { motd, port: key, last_ping: std::time::Instant::now() });
            self.has_servers = true;
        }
    }
}

// ---------------------------------------------------------------------------------------------------- the detector

/// `LanServerDetector`: a thread that receives the datagrams of the group on port 4445 into a [`LanServerList`] until it is interrupted.
pub struct LanServerDetector {
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LanServerDetector {
    /// `new LanServerDetector(list)` (a `MulticastSocket(4445)` that joined the group) and `start()`.
    pub fn start(list: Arc<Mutex<LanServerList>>, net: &LanNet) -> io::Result<LanServerDetector> {
        Self::start_on(list, net, SocketAddrV4::new(GROUP, PORT))
    }

    /// [`LanServerDetector::start`] on another group and port (the tests').
    pub fn start_on(list: Arc<Mutex<LanServerList>>, net: &LanNet, group: SocketAddrV4) -> io::Result<LanServerDetector> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        // (`MulticastSocket` sets `SO_REUSEADDR` before it binds: several games on one machine hear the group)
        socket.set_reuse_address(true)?;
        socket.bind(&SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, group.port())))?;
        if !net.loopback() {
            socket.join_multicast_v4(group.ip(), &net.host.unwrap_or(Ipv4Addr::UNSPECIFIED))?;
        }
        // (`setSoTimeout(5000)` in vanilla: a shorter wait only makes the thread notice its interrupt sooner)
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        let running = Arc::new(AtomicBool::new(true));
        let flag = running.clone();
        let loopback = net.loopback();
        let thread = std::thread::Builder::new().name("LanServerDetector".into()).spawn(move || {
            let mut buf = [std::mem::MaybeUninit::<u8>::uninit(); 1024];
            while flag.load(Ordering::SeqCst) {
                match socket.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        // SAFETY: `recv_from` initialised the first `n` bytes
                        let bytes: Vec<u8> = buf[..n].iter().map(|b| unsafe { b.assume_init() }).collect();
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        if let Some(addr) = from.as_socket() {
                            lock(&list).add(&text, addr.ip());
                        }
                    }
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => continue,
                    Err(e) => {
                        crate::slog!("{e}");
                        break;
                    }
                }
            }
            if !loopback {
                let _ = socket.leave_multicast_v4(group.ip(), &Ipv4Addr::UNSPECIFIED);
            }
        })?;
        Ok(LanServerDetector { running, thread: Some(thread) })
    }

    /// `interrupt()`: the thread ends within a moment and its socket closes. Does not wait.
    pub fn interrupt(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        self.thread.take();
    }

    /// Interrupts and waits for the thread (the tests: the port is free afterwards).
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for LanServerDetector {
    /// A screen that is dropped has been `removed()`: the thread is interrupted.
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------------------------------- the host side

/// What `IntegratedServer.publish` / `IntegratedConnectionListener.getPort` own: the listening socket of a published game and its
/// pinger. Lives in [`Net::lan`] so that the `/publish` command (inside the tick) and the client's "Open to LAN" screen (through the
/// pipe) reach the same thing.
pub struct LanHost {
    /// `getServerMotd()`: "owner - world name" (`IntegratedServer.init`).
    pub motd: String,
    pub net: LanNet,
    /// `IntegratedConnectionListener.listenThread`.
    pub(crate) listener: Option<Listener>,
    /// `IntegratedServer.pinger` (a second `publish` replaces it without interrupting the first, as in vanilla).
    pinger: Option<LanServerPinger>,
    /// `IntegratedServer.published`.
    pub published: bool,
    /// Tests: no sockets, `publish` answers this port (the oracle's probe does the same).
    stub_port: Option<u16>,
    /// The port of the open listener.
    pub port: Option<u16>,
    /// `network-io-threads` (NIO-3), taken from [`Net::network_io_threads`] when the game is published: the listener serves its sockets on I/O threads.
    pub io_threads: bool,
}

impl LanHost {
    pub fn new(motd: &str) -> LanHost {
        LanHost { motd: motd.to_string(), net: LanNet::from_env(), listener: None, pinger: None, published: false, stub_port: None, port: None, io_threads: false }
    }

    /// A host that opens no sockets and always publishes on `port` (tests and the oracle comparison).
    pub fn stub(motd: &str, port: u16) -> LanHost {
        LanHost { stub_port: Some(port), ..LanHost::new(motd) }
    }

    /// `IntegratedConnectionListener.getPort()`: opens the listener on the first call, then answers its port.
    fn get_port(&mut self) -> io::Result<String> {
        if let Some(p) = self.stub_port {
            return Ok(p.to_string());
        }
        if self.listener.is_none() {
            // (an IOException of the free-port search is swallowed: -1; a port <= 0 is the fallback)
            let found = local_port(&self.net).map(i32::from).unwrap_or(-1);
            let port = if found <= 0 { FALLBACK_PORT } else { found as u16 };
            let listener = Listener::bind_with(&self.net.bind_address().to_string(), port, &self.motd, crate::netio::IoMode::for_setting(self.io_threads))?;
            self.port = Some(port);
            self.listener = Some(listener);
        }
        Ok(self.port.expect("open").to_string())
    }

    /// `IntegratedServer.publish(defaultGameMode, allowCommands)`: the listener, the log line, `published`, the pinger (a failure of
    /// the pinger's socket answers null, with the game already published), then the player manager's game mode and cheats for the
    /// players who join. `None` is vanilla's null ("commands.publish.failed").
    pub fn publish(&mut self, net: &mut Net, game_mode: i32, allow_commands: bool) -> Option<String> {
        self.io_threads = net.network_io_threads;
        let port = self.get_port().ok()?;
        crate::slog!("Started on {port}");
        self.published = true;
        if self.stub_port.is_none() {
            match LanServerPinger::start(&self.motd, &port, &self.net) {
                Ok(p) => self.pinger = Some(p),
                Err(_) => return None,
            }
        }
        net.pm_default_game_mode = Some(game_mode);
        net.allow_commands = allow_commands;
        // VOICE: a LAN world with voice on (the client's `voice_lan`) runs the relay beside the LAN port (nothing otherwise, and none in a stub)
        if self.stub_port.is_none() && net.voice_cfg.enabled && net.voice.is_none() {
            let cfg = net.voice_cfg;
            match net.start_voice(&self.net.bind_address().to_string(), port.parse().unwrap_or(0), &cfg) {
                Ok(udp) => {
                    crate::slog!("[voice] proximity voice chat on UDP {udp}");
                    // (the players who registered the channel before the relay existed, the host first of all, get their session now)
                    net.voice_register_listed();
                }
                Err(e) => crate::slog!("[voice] proximity voice chat is off: {e}"),
            }
        }
        Some(port)
    }

    /// `IntegratedServer.shutdown()` / `stop()`: the listener closes ("Stopping server connection"), the last pinger is interrupted.
    pub fn close(&mut self) {
        if let Some(mut l) = self.listener.take() {
            // (threaded: the queued kicks are sent and the I/O threads end; inline: nothing to do)
            l.shutdown(std::time::Duration::from_millis(300));
            crate::slog!("Stopping server connection");
        }
        if let Some(p) = self.pinger.take() {
            p.interrupt();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listener_follows_network_io_threads() {
        for threads in [false, true] {
            let mut h = LanHost::new("t - w");
            h.io_threads = threads;
            h.get_port().expect("a free port");
            assert_eq!(h.listener.as_ref().unwrap().mode(), crate::netio::IoMode::for_setting(threads));
            h.close();
        }
    }

    #[test]
    fn the_metadata_is_motd_and_port_in_their_tags() {
        assert_eq!(get_metadata("Steve - New World", "25564"), "[MOTD]Steve - New World[/MOTD][AD]25564[/AD]");
        assert_eq!(parse_motd("[MOTD]Steve - New World[/MOTD][AD]25564[/AD]"), "Steve - New World");
        assert_eq!(parse_port("[MOTD]Steve - New World[/MOTD][AD]25564[/AD]").as_deref(), Some("25564"));
    }

    #[test]
    fn a_motd_without_its_tags_is_missing_no() {
        assert_eq!(parse_motd("hello"), "missing no");
        assert_eq!(parse_motd("[MOTD]open"), "missing no");
        assert_eq!(parse_motd("[/MOTD][MOTD]x"), "missing no");
        assert_eq!(parse_motd("[MOTD][/MOTD]"), "");
    }

    #[test]
    fn the_port_needs_the_motds_end_tag_once_and_its_own_tags() {
        assert_eq!(parse_port("[AD]1[/AD]"), None);
        assert_eq!(parse_port("[MOTD]a[/MOTD][MOTD]b[/MOTD][AD]1[/AD]"), None);
        assert_eq!(parse_port("[MOTD]a[/MOTD][AD]1"), None);
        assert_eq!(parse_port("[MOTD]a[/MOTD]1[/AD]"), None);
        assert_eq!(parse_port("[MOTD]a[/MOTD][AD]1[/AD][AD]2[/AD]").as_deref(), Some("1"));
        assert_eq!(parse_port("[AD]7[/AD][MOTD]a[/MOTD][AD]1[/AD]").as_deref(), Some("1"), "only the tags after the motd count");
        assert_eq!(parse_port("[MOTD]a[/MOTD][AD][/AD]").as_deref(), Some(""));
    }

    #[test]
    fn the_list_adds_a_server_once_per_address_and_port_and_flags_news() {
        let mut l = LanServerList::default();
        let a: IpAddr = "10.0.0.5".parse().unwrap();
        l.add("garbage", a);
        assert!(l.servers().is_empty() && !l.has_servers, "no port: dropped");
        l.add("[MOTD]Alex - World[/MOTD][AD]4000[/AD]", a);
        assert_eq!(l.servers().len(), 1);
        assert_eq!((l.servers()[0].motd.as_str(), l.servers()[0].port.as_str()), ("Alex - World", "10.0.0.5:4000"));
        assert!(l.has_servers);
        l.refresh();
        l.add("[MOTD]Alex - World[/MOTD][AD]4000[/AD]", a);
        assert_eq!(l.servers().len(), 1);
        assert!(!l.has_servers, "a ping is not news");
        l.add("[MOTD]Alex - World[/MOTD][AD]4001[/AD]", a);
        l.add("[MOTD]Alex - World[/MOTD][AD]4000[/AD]", "10.0.0.6".parse().unwrap());
        assert_eq!(l.servers().iter().map(|s| s.port.as_str()).collect::<Vec<_>>(), ["10.0.0.5:4000", "10.0.0.5:4001", "10.0.0.6:4000"]);
        assert!(l.has_servers);
    }

    #[test]
    fn the_free_port_search_answers_a_port() {
        let net = LanNet { host: Some(Ipv4Addr::LOCALHOST) };
        assert!(local_port(&net).unwrap() > 0);
    }

    #[test]
    fn a_pinger_is_heard_by_a_detector_on_the_loopback() {
        pinger_heard(LanNet { host: Some(Ipv4Addr::LOCALHOST) }, 44461, false);
    }

    /// The multicast path itself (the system's default interface, a group and a port of the test's own): skipped when this machine has no
    /// multicast route (the pinger's send fails: vanilla's logged warning), or the datagram does not come back.
    #[test]
    fn a_pinger_is_heard_by_a_detector_through_the_multicast_group() {
        pinger_heard(LanNet::default(), 44462, true);
    }

    /// A pinger and a detector (`MC_LAN_HOST`'s 127.0.0.1: the datagram goes to that address): the detector hears the metadata.
    fn pinger_heard(net: LanNet, port: u16, may_skip: bool) {
        let group = SocketAddrV4::new(Ipv4Addr::new(224, 0, 2, 61), port);
        let list = Arc::new(Mutex::new(LanServerList::default()));
        let mut det = match LanServerDetector::start_on(list.clone(), &net, group) {
            Ok(d) => d,
            Err(e) if may_skip => {
                crate::slog!("skipped: no multicast detector here ({e})");
                return;
            }
            Err(e) => panic!("the detector: {e}"),
        };
        let ping = match LanServerPinger::start_to("Probe - World", "25999", &net, group) {
            Ok(p) => p,
            Err(e) if may_skip => {
                det.stop();
                crate::slog!("skipped: no multicast pinger here ({e})");
                return;
            }
            Err(e) => panic!("the pinger: {e}"),
        };
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < end && !lock(&list).has_servers {
            std::thread::sleep(Duration::from_millis(50));
        }
        ping.interrupt();
        det.stop();
        let l = lock(&list);
        if l.servers().is_empty() && may_skip {
            crate::slog!("skipped: the datagram did not come back on this machine");
            return;
        }
        assert!(!l.servers().is_empty(), "the detector heard nothing");
        assert_eq!(l.servers()[0].motd, "Probe - World");
        assert!(l.servers()[0].port.ends_with(":25999"), "{}", l.servers()[0].port);
    }
}
