//! WG-D3 on the server: the build limit follows the world's top, the commands that take a y accept the world's range (and nothing
//! outside it), a vanilla-bounds world keeps its 64..256 property and its 0..256 command range.

use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wgd3-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &Path, bounds: Option<WorldBounds>) -> Host {
    let cfg = HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: bounds.map(|_| "vanilla".to_string()),
        worldgen_bounds: bounds,
        content_packs: false,
        modern_commands: true, // (`/setworldspawn` is an extension command now)
        ..HostConfig::integrated(dir.join("world"), "wgd3", 0, 0, dir.to_path_buf())
    };
    let mut host = Host::open(cfg, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host
}

fn console(host: &mut Host, line: &str) -> Vec<String> {
    host.server.net().console_lines.clear();
    mc_server::console::run(&mut host.server, line, 0);
    host.server.net().console_lines.clone()
}

fn limit(host: &mut Host) -> i32 {
    host.server.with_net(|net, world| net.build_limit(world))
}

#[test]
fn the_build_limit_is_the_worlds_top_in_a_tall_world_and_the_property_otherwise() {
    let tall = Temp::new("limit-tall");
    let mut host = open(&tall.0, Some(WorldBounds::TALL));
    host.server.net().world_height = 256;
    assert_eq!(limit(&mut host), 512, "the property's 64..256 cannot describe a taller world");
    drop(host);

    let flat = Temp::new("limit-vanilla");
    let mut host = open(&flat.0, None);
    assert_eq!(limit(&mut host), 256);
    host.server.net().world_height = 96;
    assert_eq!(limit(&mut host), 96, "max-build-height still applies to a vanilla-bounds world");
}

#[test]
fn setworldspawn_takes_the_worlds_range() {
    let tall = Temp::new("spawn-tall");
    let mut host = open(&tall.0, Some(WorldBounds::TALL));
    for (y, ok) in [(450, true), (-50, true), (511, true), (512, true), (513, false), (-129, false)] {
        let lines = console(&mut host, &format!("setworldspawn 0 {y} 0"));
        let set = host.server.world.spawn_point.1 == y;
        assert_eq!(set, ok, "y {y}: {lines:?}");
    }
    drop(host);

    let flat = Temp::new("spawn-vanilla");
    let mut host = open(&flat.0, None);
    for (y, ok) in [(200, true), (256, true), (257, false), (-1, false)] {
        let lines = console(&mut host, &format!("setworldspawn 0 {y} 0"));
        assert_eq!(host.server.world.spawn_point.1 == y, ok, "y {y}: {lines:?}");
    }
}
