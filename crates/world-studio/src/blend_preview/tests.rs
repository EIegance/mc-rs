use super::*;
use crate::voxel::Kind;
use mc_worldgen_config::admin::{write_message, VersionEntry, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::io::BufRead;

const SEED: i64 = 12345;

/// The tests need a deep stack (population recurses).
fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

/// A saved world: chunks 0..3 x 0..3 loaded (populating their neighbours too) and written, made by the vanilla config of a
/// `worldgen/` folder (`stamped`) or by a plain chunk source (the world of before the extension: no stamp, no folder).
fn saved_world(dir: &Path, stamped: bool) {
    let mut world = World::new(true);
    let mut source;
    if stamped {
        let setup = WorldGenSetup::create(dir, "vanilla", WorldGeneratorType::Default).unwrap();
        source = ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, setup.config.clone());
        source.gen_stamp = Some(setup.stamp.clone());
    } else {
        std::fs::create_dir_all(dir).unwrap();
        source = ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, mc_core::gen_config::for_world(WorldGeneratorType::Default));
    }
    world.source = Some(Box::new(source));
    world.storage = Some(RegionStorage::new(dir));
    world.seed_unpinned(SEED);
    for cx in 0..3 {
        for cz in 0..3 {
            world.load_chunk(cx, cz);
        }
    }
    world.save_all_chunks().unwrap();
}

fn draft() -> Arc<WorldgenConfig> {
    Arc::new(mc_worldgen_config::preset("wild-caves").unwrap())
}

fn request(dir: &Path, cfg: Arc<WorldgenConfig>, cx0: i32, cz0: i32, n: i32) -> BlendRequest {
    BlendRequest { world: RealWorld::Folder { dir: dir.to_path_buf(), seed: SEED, generator: "default".into() }, cfg, cx0, cz0, n }
}

fn run(req: &BlendRequest) -> (HashMap<(i32, i32), ChunkBlocks>, Made) {
    let mut out = HashMap::new();
    let made = generate(req, &|| true, &mut |_| {}, &mut |c| {
        out.insert((c.cx, c.cz), c);
    })
    .expect("the preview")
    .expect("not cancelled");
    (out, made)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// The server's way, on a copy of the whole world: publish + activate the draft, a chunk source as the host makes it, the
/// area loaded in the preview's order.
fn server_world(dir: &Path, cfg: &WorldgenConfig, req: &BlendRequest) -> World {
    let mut setup = match WorldGenSetup::open(dir).unwrap() {
        Some(s) => s,
        None => WorldGenSetup::create(dir, "vanilla", WorldGeneratorType::Default).unwrap(),
    };
    setup.publish(cfg).unwrap();
    let mut world = World::new(true);
    let mut source = ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, setup.config.clone());
    source.gen_stamp = Some(setup.stamp.clone());
    source.set_blend(setup.blend.clone());
    world.source = Some(Box::new(source));
    world.storage = Some(RegionStorage::new(dir));
    world.seed_unpinned(SEED);
    for (cx, cz) in load_order(req.rect()) {
        world.load_chunk(cx, cz);
    }
    world
}

fn same_as_server(got: &HashMap<(i32, i32), ChunkBlocks>, world: &World, req: &BlendRequest) {
    let r = req.rect();
    assert_eq!(got.len(), r.count(), "every chunk of the area is sent");
    for (&(cx, cz), c) in got {
        let want = ChunkBlocks::from_chunk(world.chunk(cx, cz).unwrap(), Kind::Full);
        assert!(c.ids == want.ids, "chunk {cx},{cz} differs in block ids from the server's");
        assert!(c.meta == want.meta, "chunk {cx},{cz} differs in metadata");
        assert_eq!(c.biomes, want.biomes, "chunk {cx},{cz} differs in biomes");
    }
}

fn exactness(stamped: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real");
    saved_world(&real, stamped);
    let before = listing(&real);
    let req = request(&real, draft(), -5, -5, 14);
    let (got, made) = run(&req);
    // the preview left the real world alone
    assert_eq!(listing(&real), before, "files of the real world changed");
    assert!(!real.join("session.lock").exists());
    let server = tmp.path().join("server");
    copy_tree(&real, &server);
    let world = server_world(&server, &draft(), &req);
    same_as_server(&got, &world, &req);
    // the classification: the saved chunks as they were, the zone around them blended, the rest new
    let st = &made.stats;
    assert!(st.saved >= 9, "{st:?}");
    assert!(st.blended > 0 && st.new > 0, "{st:?}");
    assert_eq!(st.saved + st.blended + st.new, req.rect().count());
    assert!((16..=96 + 4).contains(&st.band_blocks), "the band reaches {} blocks", st.band_blocks);
    for (&(cx, cz), &o) in &made.origins {
        let ch = world.chunk(cx, cz).unwrap();
        if o != ORIGIN_REAL {
            assert_eq!(o == ORIGIN_BLENDED, ch.gen_blended, "chunk {cx},{cz}");
            assert_eq!(ch.gen_stamp.as_ref().map(|s| s.config.clone()), Some(draft().content_hash()));
        } else {
            assert_ne!(ch.gen_stamp.as_ref().map(|s| s.config.clone()), Some(draft().content_hash()), "a saved chunk is not the draft's");
        }
    }
    assert!((0..3).all(|c| made.origins[&(c, c)] == ORIGIN_REAL));
}

/// Names, sizes and modification times of every file under `dir`.
fn listing(dir: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>)> {
    let mut out = Vec::new();
    fn walk(p: &Path, root: &Path, out: &mut Vec<(String, u64, Option<std::time::SystemTime>)>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let m = e.metadata().unwrap();
                out.push((path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), m.len(), m.modified().ok()));
            }
        }
    }
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn the_preview_equals_the_servers_chunks_after_publish_and_activate() {
    big(|| exactness(true));
}

#[test]
fn a_world_without_a_worldgen_folder_blends_as_a_vanilla_version_zero_would() {
    big(|| exactness(false));
}

#[test]
fn far_from_every_saved_chunk_nothing_blends_and_the_chunks_are_the_plain_draft() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let req = request(&real, draft(), 80, 80, 4);
        let (got, made) = run(&req);
        assert_eq!((made.stats.saved, made.stats.blended, made.stats.read), (0, 0, 0));
        assert_eq!(made.stats.new, 16);
        assert!(made.stats.note.contains("no saved chunks"), "{}", made.stats.note);
        let server = tmp.path().join("server");
        copy_tree(&real, &server);
        same_as_server(&got, &server_world(&server, &draft(), &req), &req);
    });
}

#[test]
fn the_draft_that_is_the_active_version_blends_nothing() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let same = Arc::new(mc_worldgen_config::preset("vanilla").unwrap());
        let (_, made) = run(&request(&real, same, -2, -2, 8));
        assert_eq!(made.stats.blended, 0);
        assert!(made.stats.note.contains("nothing differs"), "{}", made.stats.note);
    });
}

/// A server that answers the admin protocol for a world folder: world_info, version, chunks.
fn fake_chunk_server(world: &Path, picked: &Path) -> std::thread::JoinHandle<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let info = AdminInfo { protocol: PROTOCOL_VERSION, port, token: "tok".into(), pid: 1, engine: 1 };
    let file = AdminInfo::path_in(picked);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, serde_json::to_string(&info).unwrap()).unwrap();
    let world = world.to_path_buf();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let store = WorldGenStore::open(&world).unwrap().unwrap();
        let versions: Vec<WorldgenConfig> = store.versions().iter().map(|v| store.config_for_hash(&v.hash).unwrap().unwrap()).collect();
        let mut disk = RegionStorage::new(&world);
        let mut line = String::new();
        while reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            let req: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            let mut binary = Vec::new();
            let mut body = match req["cmd"].as_str().unwrap() {
                "hello" => json!({"ok": true, "protocol": 1, "engine": 1}),
                "world_info" => json!({
                    "ok": true, "seed": SEED, "level_name": "w", "bounds": {"min_y": 0, "max_y": 255}, "engine": 1,
                    "versions": store.versions().iter().map(|v| VersionEntry { number: v.number, hash: v.hash.clone(), name: String::new() }).collect::<Vec<_>>(),
                    "active": store.active_number(), "active_hash": store.active_version().hash, "previous": Value::Null,
                    "players": [], "loaded_chunks": 0, "stamps": {}
                }),
                "version" => json!({"ok": true, "config": versions[req["version"].as_u64().unwrap() as usize].to_value()}),
                "chunks" => {
                    let a: Area = serde_json::from_value(req["area"].clone()).unwrap();
                    assert!(a.count() <= MAX_CHUNKS_PER_REQUEST);
                    let mut list = Vec::new();
                    for cz in a.z0..=a.z1 {
                        for cx in a.x0..=a.x1 {
                            if let Some(root) = disk.read(cx, cz) {
                                let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &root).unwrap();
                                let packed = mc_core::compression::gzip_compress(&bytes);
                                list.push(json!({"x": cx, "z": cz, "source": "disk", "stamp": Value::Null, "len": packed.len()}));
                                binary.extend_from_slice(&packed);
                            }
                        }
                    }
                    json!({"ok": true, "chunks": list})
                }
                other => json!({"ok": false, "code": "unknown_command", "error": other}),
            };
            body["id"] = req["id"].clone();
            if write_message(&mut stream, &body, &binary).is_err() {
                return;
            }
        }
    })
}

#[test]
fn a_live_server_gives_the_same_preview_as_the_world_folder() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let offline_req = request(&real, draft(), -4, -4, 12);
        let (offline, off_made) = run(&offline_req);
        let picked = tmp.path().join("server");
        let _server = fake_chunk_server(&real, &picked);
        let live_req = BlendRequest { world: RealWorld::Live { picked: picked.clone(), seed: SEED, level: "w".into() }, ..offline_req.clone() };
        let (live, live_made) = run(&live_req);
        assert_eq!(live.len(), offline.len());
        for (k, c) in &live {
            assert!(c.ids == offline[k].ids && c.meta == offline[k].meta && c.origin == offline[k].origin, "chunk {k:?}");
        }
        assert_eq!(live_made.stats, off_made.stats);
    });
}

#[test]
fn a_cancelled_preview_stops_and_the_scratch_folder_goes_with_it() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let req = request(&real, draft(), -2, -2, 8);
        assert!(generate(&req, &|| false, &mut |_| {}, &mut |_| panic!("no chunk after the cancel")).unwrap().is_none());
        let n = std::cell::Cell::new(0);
        let alive = || {
            n.set(n.get() + 1);
            n.get() < 40
        };
        assert!(generate(&req, &alive, &mut |_| {}, &mut |_| {}).unwrap().is_none(), "stopped part-way");
        // (tests run side by side, so the scratch folder is checked on its own)
        let path = {
            let t = TempDir::new().unwrap();
            assert!(t.0.is_dir());
            t.0.clone()
        };
        assert!(!path.exists());
    });
}

#[test]
fn unusable_worlds_are_refused_with_a_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let mut req = request(tmp.path(), draft(), 0, 0, 4);
    let e = generate(&req, &|| true, &mut |_| {}, &mut |_| {}).err().expect("no region folder");
    assert!(e.contains("no saved chunks"), "{e}");
    req.world = RealWorld::Folder { dir: tmp.path().to_path_buf(), seed: 1, generator: "flat".into() };
    assert!(generate(&req, &|| true, &mut |_| {}, &mut |_| {}).err().unwrap().contains("flat"));
    req.n = 40;
    assert!(generate(&req, &|| true, &mut |_| {}, &mut |_| {}).err().unwrap().contains("at most"));
    req.world = RealWorld::Live { picked: tmp.path().join("nothing"), seed: 1, level: "w".into() };
    req.n = 4;
    assert!(generate(&req, &|| true, &mut |_| {}, &mut |_| {}).err().unwrap().contains("admin.json"));
}

#[test]
fn the_edge_of_the_explored_land_is_found_from_the_region_headers() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let (x, z) = nearest_edge(&real, 1, 1).expect("saved chunks");
        let f = Frontier::scan_world(&real);
        // the point lies on the border of a saved chunk and an unsaved one
        let (a, b) = ((x - 8).div_euclid(16), (z - 8).div_euclid(16));
        let (c, d) = ((x + 7).div_euclid(16), (z + 7).div_euclid(16));
        assert!(f.contains(a, b) != f.contains(c, d) || f.contains(a, d) != f.contains(c, b), "({x}, {z})");
        assert!(nearest_edge(&tmp.path().join("empty"), 0, 0).is_none());
        assert_eq!(live_world_dir(&tmp.path().join("nothing"), "w"), None);
    });
}

#[test]
fn blend_gen_runs_a_job_and_drops_a_cancelled_one() {
    big(|| {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        saved_world(&real, true);
        let mut g = BlendGen::new();
        g.update(&request(&real, draft(), -2, -2, 6));
        let t = Instant::now();
        let mut chunks = 0;
        while g.running && t.elapsed() < Duration::from_secs(120) {
            chunks += g.poll().iter().filter(|m| matches!(m, BMsg::Chunk { .. })).count();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(g.failure.is_none(), "{:?}", g.failure);
        assert!(chunks >= 36 && g.stats.is_some(), "{chunks}");
        assert!(g.ms.is_some());
        g.update(&request(&real, draft(), -2, -2, 6));
        g.cancel();
        std::thread::sleep(Duration::from_millis(300));
        assert!(g.poll().is_empty(), "a cancelled job is silent");
        assert!(!g.running);
    });
}

/// Makes the demo world of the screenshot (`MC_STUDIO_DEMO_DIR=<folder> cargo test --release -p world-studio demo_world -- --ignored`):
/// an explored 8 x 8 chunk square of the vanilla config, with a level.dat so the studio can open it.
#[test]
#[ignore]
fn demo_world() {
    let Some(dir) = std::env::var_os("MC_STUDIO_DEMO_DIR") else { return };
    let dir = PathBuf::from(dir);
    big(move || {
        let setup = WorldGenSetup::create(&dir, "vanilla", WorldGeneratorType::Default).unwrap();
        let mut source = ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, setup.config.clone());
        source.gen_stamp = Some(setup.stamp.clone());
        let mut world = World::new(true);
        world.source = Some(Box::new(source));
        world.storage = Some(RegionStorage::new(&dir));
        world.seed_unpinned(SEED);
        for cx in 0..8 {
            for cz in 0..8 {
                world.load_chunk(cx, cz);
            }
        }
        world.save_all_chunks().unwrap();
        let level = mc_core::level::NewLevel {
            seed: SEED,
            generator_name: "default".into(),
            generator_options: String::new(),
            game_type: 1,
            map_features: true,
            spawn: (64, 70, 64),
            level_name: "Blend demo".into(),
            hardcore: false,
            allow_commands: true,
            last_played: 0,
            size_on_disk: 0,
        };
        std::fs::write(dir.join("level.dat"), world.level_dat(&level)).unwrap();
    });
}

/// AUDIT-1115 #8: the mirror of a tall / deep world has the world's vertical bounds (it used to preview with the vanilla ones, cutting terrain
/// the server does not cut).
#[test]
fn the_mirror_of_a_tall_world_has_its_bounds() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real");
    let made = WorldGenSetup::create_with_bounds(&real, "vanilla", WorldGeneratorType::Default, mc_worldgen_config::WorldBounds::TALL).unwrap();
    assert_eq!(made.bounds, mc_worldgen_config::WorldBounds::TALL);
    let saved = Saved { seed: SEED, generator: WorldGeneratorType::Default, chunks: Vec::new(), worldgen_dir: Some(WorldGenStore::folder(&real)), versions: Vec::new(), active_hash: None, data_dir: None };
    let mirror = tmp.path().join("mirror");
    std::fs::create_dir_all(&mirror).unwrap();
    let setup = make_worldgen(&mirror, &saved).unwrap();
    assert_eq!(setup.bounds, mc_worldgen_config::WorldBounds::TALL);
}
