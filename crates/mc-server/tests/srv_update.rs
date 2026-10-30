//! SRV-UPDATE on the game port: the server-list answer carries the update's announcement when the server has a signed bundle in `updates/`,
//! the bundle downloads before login (resumable), and with the extension off the wire is vanilla (no extra fields, the request id is a bad packet).

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::PingHost;
use mc_net::{JString, Out, Packet};
use mc_server::netio::Listener;
use mc_server::Server;
use mc_update::announce::Announce;
use mc_update::bundle::testing::good_bundle;
use mc_update::{ed25519, proto, server::UpdateServer};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SEED: [u8; 32] = [41; 32];

/// A game port on its own thread: returns its port and a stop flag. `updates`: the folder to serve (None: the extension is off).
fn start(updates: Option<&Path>) -> (u16, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    start_with_install(updates, None)
}

/// The same with the install's own `updates/` folder as well (what `mc_serve` reads next to its exe).
fn start_with_install(updates: Option<&Path>, install: Option<&Path>) -> (u16, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let folder = updates.map(Path::to_path_buf);
    let install = install.map(Path::to_path_buf);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let h = std::thread::spawn(move || {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 16);
        let mut listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
        if let Some(f) = folder {
            let mut u = UpdateServer::new(f, 2, Some(ed25519::public_key(&SEED))).with_rate(0);
            if let Some(i) = install {
                u = u.with_install_dir(i);
            }
            u.refresh();
            listener.updates = Some(u);
        }
        tx.send(listener.local_port()).unwrap();
        while !stop2.load(Ordering::Relaxed) {
            listener.poll(&mut server);
            server.tick();
            listener.poll(&mut server);
            std::thread::sleep(Duration::from_millis(3));
        }
    });
    (rx.recv_timeout(Duration::from_secs(120)).expect("the server starts"), stop, h)
}

fn ping_text(port: u16) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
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
fn the_ping_announces_the_update_and_the_bundle_downloads_before_login() {
    let dir = std::env::temp_dir().join(format!("mc-srv-update-{}", std::process::id()));
    let updates = dir.join("updates");
    std::fs::create_dir_all(&updates).unwrap();
    let m = good_bundle(&updates.join("new.mcu"), &SEED, "0.7.1", 2);
    let (port, stop, h) = start(Some(&updates));

    let text = ping_text(port);
    let parts: Vec<String> = text.split('\0').map(String::from).collect();
    assert_eq!(&parts[..6], ["\u{a7}1", "78", "1.6.4", "test", "0", "20"], "the six vanilla fields are unchanged: {text:?}");
    let a = Announce::from_parts(&parts[6..]).expect("the announcement follows");
    assert_eq!((a.compat, a.version.as_str()), (2, m.version.as_str()));
    assert_eq!(a.size, std::fs::metadata(updates.join("new.mcu")).unwrap().len());

    // the download, resumed from a part file left by an earlier try
    let part = dir.join("dl.part");
    let whole = std::fs::read(updates.join("new.mcu")).unwrap();
    std::fs::write(&part, &whole[..whole.len() / 3]).unwrap();
    proto::download(&format!("127.0.0.1:{port}"), &a.sha256, a.size, &part, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&part).unwrap(), whole);

    // a hash the server does not serve, and a request of an unknown version
    let r = proto::download(&format!("127.0.0.1:{port}"), &[9; 32], a.size, &dir.join("x.part"), &AtomicBool::new(false), &mut |_, _| {});
    assert!(matches!(r, Err(mc_update::UpdateError::Changed)), "{r:?}");
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut bad = proto::Request { sha256: a.sha256, offset: 0 }.encode();
    bad[1] = 99;
    s.write_all(&bad).unwrap();
    let mut head = [0u8; 9];
    s.read_exact(&mut head).unwrap();
    assert_eq!(head[0], proto::Status::BadVersion as u8);

    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_bundle_that_came_with_the_install_is_announced_and_downloads_are_counted() {
    // the host copied nothing: the signed bundle is in the install's own updates folder (the zip put it there)
    let dir = std::env::temp_dir().join(format!("mc-srv-update-install-{}", std::process::id()));
    let install = dir.join("install").join("updates");
    let server_updates = dir.join("server").join("updates");
    std::fs::create_dir_all(&install).unwrap();
    good_bundle(&install.join("client-0.7.2.mcu"), &SEED, "0.7.2", 2);
    let (port, stop, h) = start_with_install(Some(&server_updates), Some(&install));
    let text = ping_text(port);
    let parts: Vec<String> = text.split('\0').map(String::from).collect();
    let a = Announce::from_parts(&parts[6..]).expect("the install's bundle is announced");
    assert_eq!(a.version, "0.7.2");
    proto::download(&format!("127.0.0.1:{port}"), &a.sha256, a.size, &dir.join("dl.part"), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    // (the server counts right after it closes its end)
    let mut n = 0;
    for _ in 0..200 {
        n = mc_update::server::read_downloads(&server_updates).get("0.7.2").copied().unwrap_or(0);
        if n > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(n, 1, "one completed download of 0.7.2 is counted in the server's updates folder");
    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_the_extension_off_the_wire_is_vanilla() {
    let (port, stop, h) = start(None);
    let text = ping_text(port);
    assert_eq!(text, "\u{a7}1\u{0}78\u{0}1.6.4\u{0}test\u{0}0\u{0}20", "no announcement fields");
    // the download request's id is a bad packet id, as in 1.6.4: the connection is closed with no answer
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(&proto::Request { sha256: [1; 32], offset: 0 }.encode()).unwrap();
    let mut b = [0u8; 16];
    let n = s.read(&mut b).unwrap_or(0);
    assert_eq!(n, 0, "no bytes come back");
    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
}

#[test]
fn an_empty_updates_folder_keeps_the_ping_vanilla() {
    let dir = std::env::temp_dir().join(format!("mc-srv-update-empty-{}", std::process::id()));
    let updates = dir.join("updates");
    std::fs::create_dir_all(&updates).unwrap();
    let (port, stop, h) = start(Some(&updates));
    assert_eq!(ping_text(port), "\u{a7}1\u{0}78\u{0}1.6.4\u{0}test\u{0}0\u{0}20");
    stop.store(true, Ordering::Relaxed);
    h.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
