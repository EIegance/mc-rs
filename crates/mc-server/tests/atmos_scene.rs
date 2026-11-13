//! ATM-2: builds the world the biome atmosphere's screenshots are taken in (`tools/scripts/atmos_shots.py`). It does nothing unless
//! `WG_ATM_SCENE_DIR` is set, so the normal test runs pass it by. A vanilla-height world (seed 7) with one content pack in its `content/` folder: a
//! preset of the atmosphere (`WG_ATM_PRESET`, default `spore_forest`) attached to every vanilla biome, and the clock set to the night
//! (`WG_ATM_TIME`, default 15000) so that the glow emitters run.
//!
//! The world goes to `$WG_ATM_SCENE_DIR/world`; the spawn point and the surface height there are printed (`[scene] ...`) and written to
//! `scene.txt` (`x,y,z`, the eye of the first picture).
//! `WG_ATM_SCENE_DIR=<dir> cargo test -p mc-server --release --test atmos_scene -- --nocapture`

use mc_content::atmos::presets;
use mc_content::{ContentPack, Meta};
use mc_server::host::{Host, HostConfig};

#[test]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_ATM_SCENE_DIR") else { return };
    let preset = std::env::var("WG_ATM_PRESET").unwrap_or_else(|_| "spore_forest".into());
    let time: i64 = std::env::var("WG_ATM_TIME").ok().and_then(|v| v.parse().ok()).unwrap_or(15000);
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let world_dir = dir.join("world");
            std::fs::create_dir_all(&world_dir).expect("the world folder");
            // the pack: the preset on every vanilla biome (names as the profile writes them)
            let biomes: Vec<String> = (0..23).filter_map(mc_core::biome::Biome::by_id).map(|b| b.name.to_string()).collect();
            // (`WG_ATM_SCALE` makes every particle that many times bigger, `WG_ATM_SPRITE` gives them another `particles.png` frame: the presets' own
            // flakes and motes are a pixel or two on a screenshot)
            let scale: f32 = std::env::var("WG_ATM_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
            let sprite = std::env::var("WG_ATM_SPRITE").ok();
            let p = presets::get(&preset).expect("a preset");
            let mut profile = p.profile.clone();
            profile.biomes = biomes.clone();
            let mut emitters = p.emitters.clone();
            for e in emitters.values_mut() {
                e.size = [e.size[0] * scale, e.size[1] * scale];
                if let Some(s) = &sprite {
                    e.sprite = s.clone();
                }
            }
            let list: Vec<(&str, &_)> = emitters.iter().map(|(n, e)| (n.as_str(), e)).collect();
            let extra = mc_content::atmos::pack_entries(&p.id, &profile, &list, &[]).expect("its entries");
            let meta = Meta { id: "atmscene".into(), name: "Atmosphere scene".into(), author: "ATM-2".into(), version: "1".into(), ..Meta::default() };
            let pack = ContentPack::build(&meta, "atmos_scene 1", None, extra).expect("the pack builds");
            mc_content::world::add_pack(&world_dir, &pack.to_bytes().expect("bytes")).expect("the pack is added to the world");
            let cfg = HostConfig { seed: 7, generate_structures: false, content_packs: true, ..HostConfig::integrated(world_dir.clone(), "atmscene", 1, 0, dir.clone()) };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -4..=4 {
                for cz in -4..=4 {
                    w.load_chunk(cx, cz);
                }
            }
            w.time = time;
            w.day_time = time;
            let (sx, sz) = (w.spawn_point.0, w.spawn_point.2);
            let top = w.chunk(sx >> 4, sz >> 4).map_or(64, |c| c.get_height(sx & 15, sz & 15));
            let line = format!("spawn: x {sx} z {sz} surface {top}; preset {preset} on {} biomes; time {time}", biomes.len());
            println!("[scene] {line}");
            std::fs::write(dir.join("scene.txt"), format!("{sx},{top},{sz}\n{line}\n")).expect("writes the coordinates");
            for _ in 0..100 {
                host.tick(|_| {});
            }
            host.save(true);
        })
        .unwrap()
        .join()
        .unwrap();
}
