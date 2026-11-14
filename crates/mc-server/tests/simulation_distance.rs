//! The extension `simulation-distance` (D1) through the server's own entry points: `server.properties` (absent = vanilla and not
//! written), `HostConfig` -> `Host::open` -> all three dimensions, and the clamp. The ticking / spawning squares themselves are
//! `mc-core/tests/simulation_distance.rs`.

use mc_server::host::{Host, HostConfig};
use mc_server::properties::ServerProperties;
use mc_server::settings::{CommandLine, DedicatedSettings};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-simdist-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, simulation_distance: i32) -> HostConfig {
    HostConfig {
        clock_seed: None,
        simulation_distance,
        view_distance: 4,
        ..HostConfig::integrated(dir.join("world"), "simdist", 0, 2, dir.to_path_buf())
    }
}

fn distances(host: &mut Host) -> (i32, i32, i32) {
    let overworld = host.server.world.simulation_distance;
    (overworld, host.server.with_nether(|w| w.simulation_distance), host.server.with_end(|w| w.simulation_distance))
}

#[test]
fn the_integrated_servers_default_is_vanilla() {
    let tmp = Temp::new("default");
    let cfg = HostConfig::integrated(tmp.0.join("world"), "simdist", 0, 2, tmp.0.clone());
    assert_eq!(cfg.simulation_distance, 7);
    let mut host = Host::open(cfg, |_, _| {}).expect("the world opens");
    assert_eq!(distances(&mut host), (7, 7, 7));
}

#[test]
fn a_configured_value_reaches_the_overworld_the_nether_and_the_end() {
    let tmp = Temp::new("set");
    let mut host = Host::open(config(&tmp.0, 3), |_, _| {}).expect("the world opens");
    assert_eq!(distances(&mut host), (3, 3, 3));
    assert_eq!(host.server.set_simulation_distance(0), 1, "below the range: the nearest value");
    assert_eq!(host.server.set_simulation_distance(99), 15, "above the range");
    assert_eq!(host.server.set_simulation_distance(11), 11);
    assert_eq!(distances(&mut host), (11, 11, 11));
}

#[test]
fn the_property_is_read_only_when_present_and_never_written() {
    let read = |text: &[u8]| {
        let mut p = ServerProperties::from_text(text).unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        (s.simulation_distance, p.store_text(0))
    };
    let (absent, file) = read(b"view-distance=8\n");
    assert_eq!(absent, None, "absent: vanilla");
    assert!(!file.contains("simulation"), "a vanilla file stays what vanilla writes:\n{file}");
    assert_eq!(read(b"simulation-distance=4\n").0, Some(4));
    assert_eq!(read(b"simulation-distance=many\n").0, Some(7), "a bad number is 7 (vanilla)");
}

/// The host limits the ticking and the spawner of every dimension to the chunks the players hold (the view distance), so a small view
/// distance does not generate chunks that no holder keeps. The squares themselves: `mc-core/tests/simulation_distance.rs`.
#[test]
fn the_host_limits_all_dimensions_to_the_view_distance() {
    let tmp = Temp::new("view");
    let mut host = Host::open(config(&tmp.0, 7), |_, _| {}).expect("the world opens");
    let held = (host.server.world.held_view, host.server.with_nether(|w| w.held_view), host.server.with_end(|w| w.held_view));
    assert_eq!(held, (Some(4), Some(4), Some(4)));
}

/// The extension `tick-limit-to-view`: off, nothing limits the ticking to the view distance (vanilla's radii 7 / 8 hold at a view of 4), in all
/// three dimensions; the switch works while the world runs, and on again limits them as before.
#[test]
fn tick_limit_to_view_off_leaves_the_vanilla_radius_and_the_switch_is_live() {
    let tmp = Temp::new("tlv-off");
    assert!(HostConfig::integrated(tmp.0.join("w"), "x", 0, 2, tmp.0.clone()).tick_limit_to_view, "the default is the limited behaviour");
    let cfg = HostConfig { tick_limit_to_view: false, ..config(&tmp.0, 7) };
    let mut host = Host::open(cfg, |_, _| {}).expect("the world opens");
    let held = |host: &mut Host| (host.server.world.held_view, host.server.with_nether(|w| w.held_view), host.server.with_end(|w| w.held_view));
    assert_eq!(held(&mut host), (None, None, None));
    host.server.set_tick_limit_to_view(true);
    assert_eq!(held(&mut host), (Some(4), Some(4), Some(4)));
    host.server.set_tick_limit_to_view(false);
    assert_eq!(held(&mut host), (None, None, None));
}

#[test]
fn the_tick_limit_property_is_on_unless_the_file_says_false_and_never_written() {
    let read = |text: &[u8]| {
        let mut p = ServerProperties::from_text(text).unwrap();
        let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| false);
        (s.tick_limit_to_view, p.store_text(0))
    };
    let (absent, file) = read(b"view-distance=4\n");
    assert!(absent && !file.contains("tick-limit"), "{file}");
    assert!(!read(b"tick-limit-to-view=false\n").0);
    assert!(read(b"tick-limit-to-view=true\n").0);
}
