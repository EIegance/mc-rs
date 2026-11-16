//! Studio audit 1115: "Publish and activate" of a config that uses a stamp the server has never seen. The stamp travels with the publish request,
//! and a request that names a stamp without carrying it is still refused (the old behaviour).

use mc_core::worldgen_ext::WorldgenConfig;
use mc_server::host::{Host, HostConfig};
use mc_server::worldgen_admin::AdminServer;
use mc_worldgen_config::admin::{AdminClient, PROTOCOL_VERSION};
use mc_worldgen_config::stamps::{PathPoint, Shape};
use mc_worldgen_config::{ExtraCarver, ExtraKind, Stamp, StampRef, StampScatter};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wgstamp-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &Path) -> Host {
    let cfg = HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: Some("rare-diamonds".into()),
        worldgen_bounds: None,
        content_packs: false,
        ..HostConfig::integrated(dir.join("world"), "wgstamp", 0, 0, dir.to_path_buf())
    };
    Host::open(cfg, |_, _| {}).unwrap_or_else(|e| panic!("the world should open: {e}"))
}

fn serve<R: Send>(host: &mut Host, admin: &mut AdminServer, f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        let h = s.spawn(f);
        while !h.is_finished() {
            admin.poll(host);
            std::thread::sleep(Duration::from_millis(1));
        }
        h.join().expect("the client thread")
    })
}

#[test]
fn a_publish_carries_the_stamps_the_server_does_not_have() {
    let tmp = Temp::new("carry");
    let mut host = open(&tmp.0);
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let mut c = AdminClient::connect_with(admin.port(), admin.token(), &[PROTOCOL_VERSION], "test").expect("connects");

    // a stamp nobody registered in this process: only its bytes and sha exist
    let pts = vec![PathPoint { x: -31.5, y: 0.0, z: 0.0, radius: 2.5 }, PathPoint { x: 0.0, y: 4.5, z: 6.0, radius: 3.5 }, PathPoint { x: 29.5, y: 0.0, z: -4.0, radius: 2.5 }];
    let bytes = Stamp::new(Shape::Path { points: pts }).encode();
    let sha = mc_worldgen_config::canonical::sha256_hex(&bytes);
    assert!(mc_worldgen_config::stamps::lookup(&sha).is_none());
    let mut cfg: WorldgenConfig = mc_worldgen_config::preset("rare-diamonds").unwrap();
    let mut carver = ExtraCarver::new(ExtraKind::Stamps, false);
    carver.stamps = vec![StampScatter { spacing: 64, chance: 0.9, ..StampScatter::new(StampRef { name: "tunnel".into(), sha: sha.clone() }) }];
    cfg.gen.carvers.extra = vec![carver];
    let config: Value = serde_json::from_str(&cfg.pretty_json()).unwrap();

    // without the stamp: refused (and the server's library still has none)
    let (refused, c1) = {
        let config = config.clone();
        serve(&mut host, &mut admin, move || (c.call("publish", json!({"config": config})).map(|_| ()), c))
    };
    c = c1;
    assert!(refused.is_err());
    // with it: stored, and the version's folder holds the stamp
    let carried = json!({"config": config, "stamps": {sha.clone(): mc_content::b64::encode(&bytes)}});
    let (answer, c1) = serve(&mut host, &mut admin, move || (c.call("publish", carried).map(|r| r.json), c));
    c = c1;
    let answer = answer.unwrap_or_else(|e| panic!("the publish should work: {}", e.message));
    assert_eq!(answer["created"], json!(true), "{answer}");
    assert!(mc_worldgen_config::stamps::lookup(&sha).is_some());
    assert!(tmp.0.join(format!("world/worldgen/stamps/{sha}.stamp")).is_file(), "kept with the version");
    // a stamp that is not a stamp is refused
    let (bad, _c) = serve(&mut host, &mut admin, move || (c.call("publish", json!({"config": config, "stamps": {"x": mc_content::b64::encode(b"junk")}})).map(|_| ()), c));
    assert!(bad.is_err());
}
