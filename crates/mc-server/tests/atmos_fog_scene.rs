//! ATM-3: builds the worlds the Simple fog's screenshots are taken in (`tools/scripts/atm3_shots.py`). It does nothing unless `WG_AF_SCENE_DIR` is set,
//! so the normal test runs pass it by. A tall world (seed 7, preset `vanilla`, the Deep below y 0) with
//! * a biome border on the surface: a stretch of biome A next to biome B (both dry land, a straight edge along z), found by scanning the loaded chunks, and
//! * the Deep tunnel of `deep_view_scene.rs` (floor y -104, roof y -91, along +x from x -8).
//!
//! `$WG_AF_SCENE_DIR/world` has no pack; `world_pack` is the same world with a content pack whose one fog-only profile is on biome A and on the biome of
//! the column at the tunnel's start (so the Deep tunnel has the haze too). `scene.txt`: one `name x y z` line per eye (`a`, `border`, `b`, `deep`).
//! Settings of the haze: `WG_AF_COLOR` (`r,g,b`, default `0.45,0.75,0.35`), `WG_AF_DENSITY` (default 0.03), `WG_AF_START` (blocks of clear air, default 6).
//! `WG_AF_SCENE_DIR=<dir> cargo test -p mc-server --release --test atmos_fog_scene -- --nocapture`

use mc_content::atmos::def::{FogColor, FogDef, ProfileDef};
use mc_content::{ContentPack, Meta};
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;

fn env_f32(name: &str, default: f32) -> f32 {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for e in std::fs::read_dir(from).expect("a listing").flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else if e.file_name() != "session.lock" {
            std::fs::copy(&src, &dst).expect("a copy");
        }
    }
}

#[test]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_AF_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let cfg = HostConfig {
                seed: 7,
                generate_structures: false,
                worldgen: Some("vanilla".into()),
                worldgen_bounds: Some(WorldBounds::TALL),
                content_packs: true,
                ..HostConfig::integrated(dir.join("world"), "afscene", 1, 0, dir.clone())
            };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -2..=21 {
                for cz in -2..=21 {
                    w.load_chunk(cx, cz);
                }
            }
            w.spawn_point = (-6, 70, 8);
            w.time = 6000;
            w.day_time = 6000;
            // the tunnel (as in deep_view_scene.rs)
            let (z0, y_floor, y_roof) = (8, -104, -91);
            for x in -8..=192 {
                for z in z0 - 5..=z0 + 5 {
                    for y in y_floor..=y_roof {
                        let wall = z == z0 - 5 || z == z0 + 5 || y == y_floor || y == y_roof;
                        w.set_block_with_metadata(x, y, z, if wall { 1 } else { 0 }, 0, 3);
                    }
                }
                if x % 6 == 0 {
                    w.set_block_with_metadata(x, y_floor, z0, 89, 0, 3);
                    w.set_block_with_metadata(x, -100, z0 - 5, 89, 0, 3);
                    w.set_block_with_metadata(x, -100, z0 + 5, 89, 0, 3);
                }
            }
            for x in -7i32..=191 {
                for z in z0 - 4..=z0 + 4 {
                    for y in y_floor + 1..y_roof {
                        let near = (x.rem_euclid(6)).min(6 - x.rem_euclid(6));
                        w.set_light(mc_core::world::LightType::Block, x, y, z, 14 - near * 2);
                    }
                }
            }
            let tunnel_biome = w.get_biome(-6, z0).name;
            // the border: a column x where the 16 columns to the left are one biome A and the 10 to the right one other biome B, both dry land of about
            // the same height, along a stretch of 9 rows of z; away from the tunnel (z >= 40)
            let dry_top = |w: &mut mc_core::world::World, x: i32, z: i32| -> Option<i32> {
                let c = w.chunk(x >> 4, z >> 4)?;
                let top = c.get_height(x & 15, z & 15);
                let b = c.get_block(x & 15, top - 1, z & 15);
                (top >= 64 && b != 8 && b != 9).then_some(top)
            };
            let mut found: Option<(i32, i32, &'static str, &'static str)> = None;
            'scan: for z in (40..330).step_by(4) {
                for x in 20..340 {
                    let a = w.get_biome(x, z).name;
                    let b = w.get_biome(x + 1, z).name;
                    if a == b || b == tunnel_biome {
                        continue;
                    }
                    let clean = (1..=16).all(|i| w.get_biome(x - i + 1, z).name == a && w.get_biome(x + i, z).name == b)
                        && (-3..=3).all(|dz| w.get_biome(x, z + dz).name == a && w.get_biome(x + 1, z + dz).name == b);
                    if !clean {
                        continue;
                    }
                    let (ta, tb) = (dry_top(w, x - 14, z), dry_top(w, x + 14, z));
                    if let (Some(ta), Some(tb)) = (ta, tb) {
                        if (ta - tb).abs() <= 8 && dry_top(w, x, z).is_some() {
                            found = Some((x, z, a, b));
                            break 'scan;
                        }
                    }
                }
            }
            let (bx, bz, a_name, b_name) = found.expect("a clean dry border in the loaded chunks");
            let top = |w: &mut mc_core::world::World, x: i32, z: i32| dry_top(w, x, z).unwrap_or(70);
            let (ya, yb, yc) = (top(w, bx - 14, bz), top(w, bx, bz), top(w, bx + 14, bz));
            let eyes = format!(
                "a {} {} {}\nborder {} {} {}\nb {} {} {}\ndeep -6.5 -97 8.5\n",
                bx - 14,
                ya + 2,
                bz,
                bx,
                yb + 2,
                bz,
                bx + 14,
                yc + 2,
                bz
            );
            let line = format!("border at x {bx} z {bz}: {a_name} | {b_name}; tunnel biome {tunnel_biome}");
            println!("[scene] {line}");
            std::fs::write(dir.join("scene.txt"), format!("{eyes}{line}\n")).expect("writes the coordinates");
            for _ in 0..200 {
                host.tick(|_| {});
            }
            host.save(true);
            drop(host);
            // the pack: one fog-only profile on A and on the tunnel's biome
            let color: Vec<f32> = std::env::var("WG_AF_COLOR").unwrap_or_else(|_| "0.45,0.75,0.35".into()).split(',').filter_map(|v| v.trim().parse().ok()).collect();
            let fog = FogDef {
                color: FogColor::Rgb([color[0], color[1], color[2]]),
                density: env_f32("WG_AF_DENSITY", 0.03),
                start: env_f32("WG_AF_START", 6.0),
                sky_tint: 0.7,
                fade: 0.0,
                max_opacity: 0.9,
                ..FogDef::default()
            };
            let mut biomes = vec![a_name.to_string()];
            if tunnel_biome != a_name {
                biomes.push(tunnel_biome.to_string());
            }
            let profile = ProfileDef { name: "Haze".into(), biomes, fog: Some(fog), ..ProfileDef::default() };
            let extra = mc_content::atmos::pack_entries("haze", &profile, &[], &[]).expect("its entries");
            let meta = Meta { id: "afscene".into(), name: "Fog scene".into(), author: "ATM-3".into(), version: "1".into(), ..Meta::default() };
            let pack = ContentPack::build(&meta, "atmos_fog_scene 1", None, extra).expect("the pack builds");
            copy_dir(&dir.join("world"), &dir.join("world_pack"));
            mc_content::world::add_pack(&dir.join("world_pack"), &pack.to_bytes().expect("bytes")).expect("the pack is added to the world");
        })
        .unwrap()
        .join()
        .unwrap();
}
