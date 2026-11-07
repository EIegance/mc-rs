//! ENT-COLLIDE benches (ignored tests that print numbers; `cargo test --release -p mc-core --lib ent_collide -- --ignored --nocapture`).
use super::*;
use crate::entity::{Entity, MobKind, PathMob};

/// A 3 x 3 cell (stone floor y 3; walls and a roof round x, z 20..23) with `n` mobs in it.
fn farm(n: usize, sealed: bool, client: bool) -> (World, Vec<PathMob>) {
    let mut w = World::new(true);
    w.is_multiplayer = client;
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    for x in 0..40 {
        for z in 0..40 {
            w.set_block_with_metadata(x, 3, z, 1, 0, 0);
        }
    }
    if sealed {
        for x in 19..=23 {
            for z in 19..=23 {
                for y in 4..=6 {
                    if x == 19 || x == 23 || z == 19 || z == 23 || y == 6 {
                        w.set_block_with_metadata(x, y, z, 1, 0, 0);
                    }
                }
            }
        }
    }
    let mut mobs = Vec::new();
    for i in 0..n {
        let a = i as f64 * 2.399963;
        let r = 1.35 * ((i as f64 + 0.5) / n as f64).sqrt();
        let (x, z) = (21.5 + r * a.cos(), 21.5 + r * a.sin());
        let kind = [MobKind::Zombie, MobKind::Zombie, MobKind::Skeleton, MobKind::Creeper][i % 4];
        let mut m = w.new_animal(kind, x, 4.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 4.0, z, 0.0, 0.0);
        mobs.push(m);
    }
    (w, mobs)
}

/// What a multiplayer client's tick of `ENT_N` (120) crammed mobs costs: `client_mob_tick` of each (the call the client's `Entities` table
/// makes), with a position packet for each every 4th tick. A client world holds no entity lists, so its collision query scans none.
#[test]
#[ignore]
fn ent_collide_client_bench() {
    use crate::world::client_mobs::{ClientLerp, ClientMobCtx};
    let n: usize = std::env::var("ENT_N").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    for sealed in [true, false] {
        let name = if sealed { "sealed" } else { "open" };
        let (mut w, mut mobs) = farm(n, sealed, true);
        let mut lerps = vec![ClientLerp::default(); n];
        let lookup = |_: i32| None;
        let mut run = |w: &mut World, t: i32| {
            for (i, (m, lerp)) in mobs.iter_mut().zip(lerps.iter_mut()).enumerate() {
                if (t + i as i32) % 4 == 0 {
                    *lerp = ClientLerp { steps: 3, x: m.base.x + 0.03, y: m.base.y, z: m.base.z - 0.03, yaw: 10.0, pitch: 0.0 };
                }
                let lerped = World::client_lerp(&mut m.base, &mut m.living, lerp);
                let ctx = ClientMobCtx { rider: None, crystals: &[], entity: &lookup };
                w.client_mob_tick(m, lerped, lerp, &ctx);
            }
        };
        for t in 0..100 {
            run(&mut w, t);
        }
        let mut best = f64::MAX;
        for round in 0..5 {
            let t0 = std::time::Instant::now();
            for t in 0..400 {
                run(&mut w, t);
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0 / 400.0;
            println!("ENT-COLLIDE client {name} n={n} round {round}: {ms:.4} ms/tick");
            best = best.min(ms);
        }
        println!("ENT-COLLIDE client {name} n={n}: best {best:.4} ms/tick");
    }
}
