//! ATM-6: builds the world the live-apply screenshots are taken in (`tools/scripts/atm6_scene.py`, `tools/scripts/atm6_shots.py`). It does nothing unless
//! `WG_ATM6_SCENE_DIR` is set. A vanilla-height world (seed 7, `worldgen/` folder, so the running game opens the World Studio's admin socket) with
//! pack `atm6` (a green haze on every vanilla biome) already in its `content/` folder; `$DIR/pack_b.mcsp` is the same pack id with an orange, thicker haze
//! (what the Studio publishes live). `scene.txt`: `x y z` of the eye and `file <name of pack A's file>`.
//! `WG_ATM6_SCENE_DIR=<dir> cargo test -p mc-server --release --test atm6_scene -- --nocapture`

use mc_content::atmos::def::{FogColor, FogDef, ProfileDef};
use mc_content::{ContentPack, Meta};
use mc_server::host::{Host, HostConfig};

fn pack(color: [f32; 3], density: f32, start: f32) -> Vec<u8> {
    let biomes: Vec<String> = (0..23).filter_map(mc_core::biome::Biome::by_id).map(|b| b.name.to_string()).collect();
    let fog = FogDef { color: FogColor::Rgb(color), density, start, sky_tint: 0.7, fade: 0.0, max_opacity: 0.9, ..FogDef::default() };
    let profile = ProfileDef { name: "Haze".into(), biomes, fog: Some(fog), ..ProfileDef::default() };
    let meta = Meta { id: "atm6".into(), name: "Live apply".into(), author: "ATM-6".into(), version: "1".into(), ..Meta::default() };
    let extra = mc_content::atmos::pack_entries("haze", &profile, &[], &[]).expect("its entries");
    ContentPack::build(&meta, "atm6_scene 1", None, extra).expect("the pack builds").to_bytes().expect("bytes")
}

#[test]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_ATM6_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let world_dir = dir.join("world");
            std::fs::create_dir_all(&world_dir).expect("the world folder");
            let report = mc_content::world::add_pack(&world_dir, &pack([0.45, 0.75, 0.35], 0.03, 6.0)).expect("pack A is added");
            std::fs::write(dir.join("pack_b.mcsp"), pack([0.95, 0.55, 0.2], 0.06, 4.0)).expect("pack B");
            let cfg = HostConfig { seed: 7, generate_structures: false, worldgen: Some("vanilla".into()), content_packs: true, ..HostConfig::integrated(world_dir.clone(), "atm6", 1, 0, dir.clone()) };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -6..=6 {
                for cz in -6..=6 {
                    w.load_chunk(cx, cz);
                }
            }
            w.time = 6000;
            w.day_time = 6000;
            let top = w.chunk(0, 0).map_or(70, |c| c.get_height(8, 8));
            let eye_y = top.max(66) + 8;
            w.spawn_point = (8, eye_y, 8);
            std::fs::write(dir.join("scene.txt"), format!("8.5 {eye_y} 8.5\nfile {}\n", report.file)).expect("writes the coordinates");
            println!("[scene] eye 8.5 {eye_y} 8.5, pack A in {}", report.file);
            for _ in 0..200 {
                host.tick(|_| {});
            }
            host.save(true);
        })
        .unwrap()
        .join()
        .unwrap();
}
