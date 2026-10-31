//! The extension `chunk-send-rate` (chunk-load-speed): how many chunks a player is sent in one tick while its view fills in. A bare `Net` sends
//! vanilla's five; the setting raises it; the chunks sent are the same ones. The parsing of the property is unit-tested in `settings.rs`.

use mc_server::host::HostConfig;
use mc_server::integrated::{split_packets, IntegratedConfig, IntegratedServer};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-chunkrate-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const VIEW: i32 = 6;

/// A fresh world joined with the given rate (None: the `Net` as it is): the sizes of the map-chunk-bulk packets (0x38) in the order they came,
/// and the columns they carried.
fn join_and_collect(rate: Option<usize>) -> (Vec<usize>, HashSet<(i32, i32)>) {
    let tmp = Temp::new("join");
    let mut host = HostConfig::integrated(tmp.0.join("world"), "chunkrate", 0, 0, tmp.0.clone());
    host.view_distance = VIEW;
    host.seed = 4242;
    let mut cfg = IntegratedConfig::new(host, "probe");
    if let Some(n) = rate {
        cfg.setup = Some(Box::new(move |net, _| net.chunk_send_rate = n));
    }
    let handle = IntegratedServer::spawn(cfg);
    let pipe = handle.pipe.clone();
    let give_up = Instant::now() + Duration::from_secs(540);
    while !pipe.is_ready() {
        assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
        std::thread::sleep(Duration::from_millis(2));
    }
    pipe.connect("probe");
    let want = ((2 * VIEW + 1) * (2 * VIEW + 1)) as usize;
    let int = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let (mut buf, mut sizes, mut loaded) = (Vec::new(), Vec::new(), HashSet::new());
    while loaded.len() < want {
        assert!(Instant::now() < give_up, "only {} of {want} chunks (error {:?})", loaded.len(), pipe.error());
        for chunk in pipe.recv_all() {
            buf.extend_from_slice(&chunk);
        }
        for p in split_packets(&mut buf).expect("whole packets") {
            if p[0] == 0x38 {
                let n = u16::from_be_bytes([p[1], p[2]]) as usize;
                sizes.push(n);
                for e in p[p.len() - 12 * n..].chunks(12) {
                    loaded.insert((int(&e[0..4]), int(&e[4..8])));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    pipe.request_stop();
    pipe.close_client();
    handle.join().expect("the server thread ends cleanly");
    (sizes, loaded)
}

#[test]
fn a_bare_net_sends_five_chunks_a_tick_and_the_setting_raises_it() {
    let (vanilla, cols_vanilla) = join_and_collect(None);
    assert!(vanilla.iter().all(|&n| n <= 5), "vanilla: at most five chunks in a packet ({vanilla:?})");
    assert!(vanilla.contains(&5), "vanilla: five a tick ({vanilla:?})");
    let (fast, cols_fast) = join_and_collect(Some(12));
    assert!(fast.iter().all(|&n| n <= 12), "at most twelve ({fast:?})");
    assert!(fast.contains(&12), "twelve a tick ({fast:?})");
    assert!(fast.len() * 2 < vanilla.len() + 4, "fewer ticks of sending: {} packets against {}", fast.len(), vanilla.len());
    // the whole window both times (the spawn point differs from run to run, the window does not)
    let want = ((2 * VIEW + 1) * (2 * VIEW + 1)) as usize;
    assert_eq!((cols_vanilla.len(), cols_fast.len()), (want, want));
    assert_eq!(vanilla.iter().sum::<usize>(), want);
    assert_eq!(fast.iter().sum::<usize>(), want);
}

#[test]
fn the_rate_is_vanilla_without_the_performance_layer_and_clamped_with_it() {
    assert_eq!(mc_server::VANILLA_CHUNK_SEND_RATE, 5);
    #[cfg(feature = "perf-layer")]
    if mc_core::perf::config().enabled {
        assert_eq!(mc_server::chunk_send_rate_for(12), 12);
        assert_eq!(mc_server::chunk_send_rate_for(1), 5, "never below vanilla's");
        assert_eq!(mc_server::chunk_send_rate_for(1000), 40);
        return;
    }
    assert_eq!(mc_server::chunk_send_rate_for(12), 5);
}
