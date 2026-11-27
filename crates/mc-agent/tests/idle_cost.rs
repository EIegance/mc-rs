//! A measurement, not a check (SERVER-PAUSE): what the agent itself costs while its server sits idle (a server paused for lack of players does nothing, so the
//! agent's loops are all that wakes the machine). It returns at once unless `MC_IDLE_MEASURE=SECONDS` is set; the numbers are in the failure message.
#![cfg(target_os = "linux")]

use mc_agent::daemon::{Daemon, DaemonOptions};
use mc_agent::supervisor::{Status, Timing};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// (utime + stime in clock ticks, context switches of every thread) of this process.
fn proc_cost() -> (u64, u64) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let rest: Vec<&str> = stat.rsplit_once(')').unwrap().1.split_whitespace().collect();
    let cpu = rest[11].parse::<u64>().unwrap() + rest[12].parse::<u64>().unwrap();
    let mut switches = 0;
    for t in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let status = std::fs::read_to_string(t.path().join("status")).unwrap_or_default();
        for l in status.lines() {
            if l.starts_with("voluntary_ctxt_switches") || l.starts_with("nonvoluntary_ctxt_switches") {
                switches += l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            }
        }
    }
    (cpu, switches)
}

#[test]
fn measure_the_idle_cost_of_the_agent_with_a_running_server() {
    let Some(window) = std::env::var("MC_IDLE_MEASURE").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    let t = tempfile::tempdir().unwrap();
    let mut o = DaemonOptions::new(t.path());
    o.port = Some(0);
    o.bind = Some("127.0.0.1".into());
    o.timing = Timing::default();
    o.serve_override = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake_serve")));
    let d = Daemon::start(o).unwrap();
    d.supervisor().create("idle").unwrap();
    d.supervisor().start("idle").unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while d.supervisor().server("idle").unwrap().status() != Status::Running {
        assert!(Instant::now() < end, "the server did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(5));
    let before = proc_cost();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(window));
    let after = proc_cost();
    let wall = t0.elapsed().as_secs_f64();
    panic!(
        "\nMEASURE agent with one running idle server: {wall:.0} s window, cpu {:.2} s, {} context switches = {:.1} wakeups/s (the test process's own threads are idle)",
        (after.0 - before.0) as f64 / 100.0,
        after.1 - before.1,
        (after.1 - before.1) as f64 / wall
    );
}
