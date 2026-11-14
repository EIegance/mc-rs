//! Bug report 2026-11-13 (build 0.7.11): a dedicated server on an older world stopped at start with "worldgen/versions/0005-206971192855eddd.json: the
//! file's content hashes to 272c1bcb39b0a419, not the 206971192855eddd in its name (edited?)". The folder of that world (versions 0-5) is the fixture
//! of mc-worldgen-config; here the whole host starts on it, with and without a content pack that brings a world gen part.

use mc_content::{ContentPack, Meta};
use mc_core::gen_config::BaseKind;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_net::proto2::WorldBounds;
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::GenConfig;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-oldver-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// (the first save generates chunks: population recurses deeply)
fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn config(dir: &Path, content_packs: bool) -> HostConfig {
    HostConfig {
        seed: 101132,
        generate_structures: false,
        worldgen: Some("vanilla".to_string()),
        worldgen_bounds: Some(WorldBounds::TALL),
        content_packs,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "oldver", 0, 0, dir.to_path_buf())
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A tall world made by this build, closed, whose worldgen folder is then replaced by the old one (versions 0-5, active 0005).
fn old_world(tmp: &Path) {
    let host = Host::open(config(tmp, false), |_, _| {}).expect("a new tall world");
    drop(host);
    let wg = tmp.join("world").join("worldgen");
    std::fs::remove_dir_all(&wg).unwrap();
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../mc-worldgen-config/tests/data/old_world_nov5"), &wg);
}

#[test]
fn the_server_starts_on_a_world_whose_versions_were_written_by_an_older_build() {
    big(|| {
        let tmp = Temp::new("start");
        old_world(&tmp.0);
        let host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens");
        let setup = host.worldgen.as_ref().expect("custom world gen is on");
        assert_eq!(setup.stamp.config, "206971192855eddd", "the world keeps generating with its active version 0005");
    });
}

#[test]
fn a_content_pack_with_a_world_gen_part_applies_on_top_of_the_old_versions() {
    big(|| {
        let tmp = Temp::new("pack");
        old_world(&tmp.0);
        let mut cfg = GenConfig::vanilla(BaseKind::VanillaDefault);
        cfg.layers.zoom_count += 1;
        let pack = WorldgenConfig::new("gib", BaseKind::VanillaDefault, cfg);
        let meta = Meta { name: "gib".into(), ..Meta::default() };
        let bytes = ContentPack::build(&meta, "test", Some(&pack), BTreeMap::new()).unwrap().to_bytes().unwrap();
        mc_content::world::add_pack(&tmp.0.join("world"), &bytes).unwrap();
        let host = Host::open(config(&tmp.0, true), |_, _| {}).expect("the world opens");
        let setup = host.worldgen.as_ref().expect("custom world gen is on");
        assert_eq!(setup.stamp.config, pack.content_hash(), "the pack's config is the active one");
    });
}
