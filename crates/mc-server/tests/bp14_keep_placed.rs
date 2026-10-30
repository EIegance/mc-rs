//! BP-14 (keep placed): a world that stored a stonecutter keeps it across a reload with the Backports master switch OFF, because its own stamp
//! `<world>/mcrs/backports.json` lists id 200. A world with no stamp (a vanilla or oracle world) erases the unknown id on load, as 1.6.4 does.
//! One test function: the keep state is process-wide and set by each open, so two parallel tests would race on it.

use mc_server::host::{Host, HostConfig};
use std::path::{Path, PathBuf};

const STONECUTTER: i32 = 200;
const AT: (i32, i32, i32) = (8, 70, 8);

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-bp14-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world with every backport switch off (`Backports::none()`).
fn config(dir: &Path) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: None,
        worldgen_bounds: None,
        clock_seed: Some(7),
        backports: mc_backports::Backports::none(),
        ..HostConfig::integrated(dir.join("world"), "keep", 0, 0, dir.to_path_buf())
    }
}

/// Places a stonecutter, saves, and returns the id the stone-cutter cell reads after a reopen (with `stamp` kept or taken away first).
fn place_save_reopen(tag: &str, keep_stamp: bool) -> i32 {
    let tmp = Temp::new(tag);
    let world = tmp.0.join("world");
    {
        let mut host = Host::open(config(&tmp.0), |_, _| {}).unwrap();
        host.server.world.set_block_with_metadata(AT.0, AT.1, AT.2, STONECUTTER, 0, 3);
        assert_eq!(host.server.world.get_block(AT.0, AT.1, AT.2), STONECUTTER);
        host.save(true);
        host.wait_chunk_io();
    }
    assert!(mc_backports::stamp::path(&world).exists(), "the save stamped the placed stonecutter");
    if !keep_stamp {
        // (a vanilla or oracle world never got a stamp: the placement stamped this one, so the stamp is taken away)
        std::fs::remove_file(mc_backports::stamp::path(&world)).unwrap();
    }
    let mut host = Host::open(config(&tmp.0), |_, _| {}).unwrap();
    host.server.world.get_block(AT.0, AT.1, AT.2)
}

#[test]
fn a_stamped_world_keeps_its_stonecutter_across_a_reload_with_the_master_switch_off_and_a_stamp_less_one_erases_it() {
    // the world's own stamp names id 200: it survives the load, the switches are all off
    assert_eq!(place_save_reopen("stamped", true), STONECUTTER, "a stamped world keeps the stonecutter with the master switch off");
    // no stamp: 1.6.4's loader erases the unknown id 200
    assert_eq!(place_save_reopen("plain", false), 0, "a stamp-less world erases id 200 on load (parity)");
    // and the stamped world again, after the stamp-less open reset the process state
    assert_eq!(place_save_reopen("again", true), STONECUTTER);
}
