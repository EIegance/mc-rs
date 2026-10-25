//! DMD-1 (Dynamic Mob Difficulty, inert plumbing) through the server's own entry points: the extension is off by default (`World.dmd` is
//! `None` in all three dimensions, no file is created), and `HostConfig.mob_difficulty` reaches the three dimensions with a Random of
//! their own. Nothing reads the runtime yet, so a world with it on ticks exactly as one with it off.

use mc_core::dmd_ext::{DmdConfig, DmdWorld};
use mc_server::host::{Host, HostConfig};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdcfg-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path) -> HostConfig {
    HostConfig::integrated(dir.join("world"), "dmdcfg", 0, 0, dir.to_path_buf())
}

#[test]
fn the_extension_is_off_by_default_in_all_three_dimensions_and_creates_no_file() {
    let tmp = Temp::new("off");
    assert!(config(&tmp.0).mob_difficulty.is_none());
    let mut host = Host::open(config(&tmp.0), |_, _| {}).expect("the world opens");
    assert!(host.server.world.dmd.is_none());
    assert!(host.server.with_net_in(-1, |_, w| w.dmd.is_none()), "the Nether");
    assert!(host.server.with_net_in(1, |_, w| w.dmd.is_none()), "the End");
    assert!(host.server.net().dmd_config.is_none());
    assert!(mc_core::world::World::new(true).dmd.is_none());
    drop(host);
    assert!(!tmp.0.join(mc_server::dmd_config_file::FILE_NAME).exists(), "an off server never creates the parameter file");
}

#[test]
fn the_config_reaches_the_three_dimensions_each_with_its_own_seeded_random() {
    let tmp = Temp::new("on");
    let cfg = Arc::new(DmdConfig { exempt_players: vec!["alice".into()], ..DmdConfig::default() });
    let mut host = Host::open(HostConfig { mob_difficulty: Some(cfg.clone()), ..config(&tmp.0) }, |_, _| {}).expect("the world opens");
    let probe = |w: &DmdWorld| (Arc::ptr_eq(&w.config, &cfg), w.epoch, w.is_exempt("Alice"), w.random.internal_seed());
    let over = probe(host.server.world.dmd.as_ref().expect("the overworld"));
    let nether = host.server.with_net_in(-1, |_, w| probe(w.dmd.as_ref().expect("the Nether")));
    let end = host.server.with_net_in(1, |_, w| probe(w.dmd.as_ref().expect("the End")));
    for (name, p) in [("overworld", over), ("Nether", nether), ("End", end)] {
        assert_eq!((p.0, p.1, p.2), (true, 0, true), "{name}");
    }
    assert!(host.server.net().dmd_config.is_some());
    // (each world's Random starts from the world seed ^ the extension's constant)
    let want = mc_jvm::JavaRandom::new(HostConfig::integrated(tmp.0.join("world"), "dmdcfg", 0, 0, tmp.0.clone()).seed ^ mc_core::dmd_ext::state::RANDOM_SEED_MIX).internal_seed();
    assert_eq!((over.3, nether.3, end.3), (want, want, want));

    // switching it off again clears every world
    host.server.set_mob_difficulty(None);
    assert!(host.server.world.dmd.is_none());
    assert!(host.server.with_net_in(-1, |_, w| w.dmd.is_none()) && host.server.with_net_in(1, |_, w| w.dmd.is_none()));
    assert!(host.server.net().dmd_config.is_none());
}
