//! The extension `extended-view-distance` (SRV-RD) through the server's own entry points: `server.properties` -> `HostConfig` ->
//! `Host::open` -> all three dimensions' chunk maps, and what a client then receives (vanilla packets, a window of the configured
//! radius and no chunk beyond it). The property parsing and the clamp are unit-tested in `settings.rs`.

use mc_server::host::{Host, HostConfig};
use mc_server::integrated::{split_packets, IntegratedConfig, IntegratedServer};
use mc_server::properties::ServerProperties;
use mc_server::settings::{CommandLine, DedicatedSettings};
use mc_server::ChunkMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-viewdist-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The view distance the dedicated server would run with for a `server.properties`.
fn from_properties(text: &[u8]) -> i32 {
    let mut p = ServerProperties::from_text(text).unwrap();
    DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false).view_distance
}

fn config(dir: &Path, view: i32) -> HostConfig {
    HostConfig { view_distance: view, ..HostConfig::integrated(dir.join("world"), "viewdist", 0, 0, dir.to_path_buf()) }
}

#[test]
fn view_distance_24_is_limited_without_the_extension_and_honoured_with_it() {
    let tmp = Temp::new("props");
    for (props, want) in [
        (&b"view-distance=24\n"[..], 15),
        (b"view-distance=24\nextended-view-distance=false\n", 15),
        (b"view-distance=24\nextended-view-distance=true\n", 24),
        (b"view-distance=40\nextended-view-distance=true\n", 40),
        (b"view-distance=99\nextended-view-distance=true\n", 80),
        (b"view-distance=10\nextended-view-distance=true\n", 10),
    ] {
        let view = from_properties(props);
        assert_eq!(view, want, "{}", String::from_utf8_lossy(props));
        // the host the dedicated binary builds from it: the overworld, the Nether and the End all use it
        let mut host = Host::open(config(&tmp.0, view), |_, _| {}).expect("the world opens");
        assert_eq!(host.server.with_net(|net, _| net.chunk_map.view_distance), want);
        assert_eq!(host.server.with_net_in(-1, |net, _| net.chunk_map.view_distance), want);
        assert_eq!(host.server.with_net_in(1, |net, _| net.chunk_map.view_distance), want);
        drop(host);
        let _ = std::fs::remove_dir_all(tmp.0.join("world"));
    }
}

#[test]
fn the_chunk_map_takes_3_to_80_and_refuses_the_rest() {
    for v in [3, 15, 16, 24, 32, 64, 80] {
        assert_eq!(ChunkMap::new(v).view_distance, v);
    }
    for v in [81, 100, 2, 0, -1] {
        assert!(std::panic::catch_unwind(|| ChunkMap::new(v)).is_err(), "{v}");
    }
}

/// The chunk columns a client is sent, from the map-chunk-bulk packets (0x38: the entries `x, z, primary mask, add mask` are the last
/// 12 bytes per chunk of the packet) and the single chunk packets (0x33: `x, z, groundUp, masks`; a mask of 0 is the unload).
fn columns(packets: &[Vec<u8>], loaded: &mut HashSet<(i32, i32)>) {
    let int = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    for p in packets {
        match p[0] {
            0x38 => {
                let n = u16::from_be_bytes([p[1], p[2]]) as usize;
                let meta = &p[p.len() - 12 * n..];
                for e in meta.chunks(12) {
                    loaded.insert((int(&e[0..4]), int(&e[4..8])));
                }
            }
            0x33 => {
                let key = (int(&p[1..5]), int(&p[5..9]));
                let mask = u16::from_be_bytes([p[10], p[11]]);
                if mask == 0 {
                    loaded.remove(&key);
                } else {
                    loaded.insert(key);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn a_client_gets_the_whole_window_of_an_extended_view_distance_and_nothing_beyond() {
    use std::time::{Duration, Instant};
    const VIEW: i32 = 20;
    let tmp = Temp::new("window");
    let mut cfg = config(&tmp.0, VIEW);
    cfg.seed = 4242;
    let handle = IntegratedServer::spawn(IntegratedConfig::new(cfg, "probe"));
    let pipe = handle.pipe.clone();
    let give_up = Instant::now() + Duration::from_secs(540);
    while !pipe.is_ready() {
        assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
        std::thread::sleep(Duration::from_millis(2));
    }
    pipe.connect("probe");
    let mut buf: Vec<u8> = Vec::new();
    let mut loaded = HashSet::new();
    let (mut centre, mut seen_login) = (None, false);
    let want = ((2 * VIEW + 1) * (2 * VIEW + 1)) as usize;
    let mut ever: HashSet<(i32, i32)> = HashSet::new();
    while loaded.len() < want {
        assert!(Instant::now() < give_up, "only {} of {want} chunks (error {:?})", loaded.len(), pipe.error());
        for chunk in pipe.recv_all() {
            buf.extend_from_slice(&chunk);
        }
        let packets = split_packets(&mut buf).expect("whole packets");
        for p in &packets {
            // 0x0D: the player's position (x, stance, y, z as doubles), the centre of the window
            if p[0] == 0x0D && centre.is_none() {
                let x = f64::from_be_bytes(p[1..9].try_into().unwrap());
                let z = f64::from_be_bytes(p[25..33].try_into().unwrap());
                centre = Some(((x.floor() as i32) >> 4, (z.floor() as i32) >> 4));
            }
            seen_login |= p[0] == 1;
        }
        columns(&packets, &mut loaded);
        ever.extend(loaded.iter().copied());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(seen_login);
    let (cx, cz) = centre.expect("a position packet");
    // exactly the (2v+1)^2 square round the player's chunk, vanilla's window
    for &(x, z) in &ever {
        assert!((x - cx).abs() <= VIEW && (z - cz).abs() <= VIEW, "chunk ({x}, {z}) is beyond {VIEW} of ({cx}, {cz})");
    }
    assert_eq!(loaded.len(), want);
    pipe.request_stop();
    pipe.close_client();
    handle.join().expect("the server thread ends cleanly");
}
