//! STUDIO-P13 (S1): a live publish whose world gen part does not fit the world leaves nothing installed: the answer says so, and the packs folder
//! and the lock are byte-identical to before.

use mc_content::{ContentPack, Meta};
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{BandBiome, WorldgenConfig};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-p13-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn config(dir: &Path) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: Some("vanilla".to_string()),
        worldgen_bounds: None,
        content_packs: true,
        ..HostConfig::integrated(dir.join("world"), "p13", 0, 0, dir.to_path_buf())
    }
}

fn snapshot(world: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let packs = world.join("content").join("packs");
    for e in std::fs::read_dir(&packs).into_iter().flatten().flatten() {
        out.insert(e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap());
    }
    out.insert("lock.json".into(), std::fs::read(world.join("content").join("lock.json")).unwrap_or_default());
    out
}

/// A pack whose band biome carries the name of a vanilla biome: it reads, and does not fit any world.
fn clashing_pack() -> Vec<u8> {
    let mut gen = mc_worldgen_config::GenConfig::vanilla(mc_core::gen_config::BaseKind::VanillaDefault);
    gen.band_biomes = vec![BandBiome::deep_caverns()];
    let cfg = WorldgenConfig::new("clash", mc_core::gen_config::BaseKind::VanillaDefault, gen);
    let mut pack = ContentPack::build(&Meta { name: "Clash".into(), ..Meta::default() }, "test", Some(&cfg), BTreeMap::new()).unwrap();
    for key in ["worldgen/config.json", "worldgen/biomes.json"] {
        let text = String::from_utf8(pack.entries[key].clone()).unwrap().replace("\"deep_caverns\"", "\"plains\"");
        pack.entries.insert(key.into(), text.into_bytes());
    }
    let bytes = pack.to_bytes().unwrap();
    let back = mc_content::read(&bytes).unwrap();
    assert!(back.worldgen.is_some(), "the clashing pack still reads: {:?}", back.warnings);
    bytes
}

#[test]
fn a_publish_whose_world_gen_part_does_not_fit_leaves_nothing_installed() {
    big(|| {
        let tmp = Temp::new("clash");
        let world = tmp.0.join("world");
        let plain = ContentPack::build(&Meta { name: "First".into(), ..Meta::default() }, "test", None, BTreeMap::from([("entities/x.json".to_string(), b"{}".to_vec())])).unwrap();
        mc_content::world::add_pack(&world, &plain.to_bytes().unwrap()).unwrap();
        let mut host = Host::open(config(&tmp.0), |_, _| {}).expect("the world opens");
        assert!(host.worldgen.is_some(), "worldgen is on");
        let before = snapshot(&world);
        let err = host.publish_content(&clashing_pack()).expect_err("the world gen part does not fit");
        assert!(err.contains("nothing was changed"), "{err}");
        assert_eq!(snapshot(&world), before, "the packs folder and the lock are as they were");
        // a world with no packs yet: the folder stays without the pack and the lock
        host.shutdown();
    });
}
