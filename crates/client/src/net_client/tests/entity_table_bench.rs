//! PERF O4: a micro-bench of the client entity table under a mob farm (420 mobs): the packet handlers' id lookups, the entity tick, the draw
//! order and the plain walks, per tick. Gated by `MC_ENT_BENCH=1` (it only prints); `MC_ENT_BENCH_REPORT=1` makes it fail with the numbers
//! as the panic text, which is what `remote.py test --summary` hands back.

use super::*;

const N: i32 = 420;

fn world() -> World {
    let mut w = World::new(true);
    for cx in -3..6 {
        for cz in -3..6 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w.is_multiplayer = true;
    w
}

fn filled() -> Entities {
    let mut e = Entities::new();
    for id in 1..=N {
        assert!(e.add_mob(id, 90, ((id % 21) * 64 + 16, 70 * 32, (id / 21) * 64 + 16), (id * 7) as i8, 0, (id * 7) as i8, &None));
    }
    e
}

#[test]
fn entity_table_bench() {
    if std::env::var("MC_ENT_BENCH").is_err() {
        return;
    }
    let mut w = world();
    let mut e = filled();
    let rounds = 5;
    let ticks = 300;
    let mut report = format!("size_of RemoteEntity {} bytes\n", std::mem::size_of::<super::entities::RemoteEntity>());
    for round in 0..rounds {
        let (mut t_pkt, mut t_tick, mut t_draw, mut t_iter) = (0u128, 0u128, 0u128, 0u128);
        let mut sink = 0usize;
        for t in 0..ticks {
            let t0 = std::time::Instant::now();
            for id in 1..=N {
                e.moved(&mut w, id, ((t % 5 - 2) as i8, 0, (id % 3 - 1) as i8), Some(((t * 3 + id) as i8, 0)));
                e.head(id, (t * 5 + id) as i8);
                e.velocity(id, (t * 11 - id, id, -t));
            }
            t_pkt += t0.elapsed().as_nanos();
            let t0 = std::time::Instant::now();
            let p = e.tick(&mut w);
            sink += p.len();
            t_tick += t0.elapsed().as_nanos();
            // (a frame draws and culls: the draw order and the passes over the table, several a tick at 240 fps)
            let t0 = std::time::Instant::now();
            for _ in 0..12 {
                sink += e.draw_order().len();
            }
            t_draw += t0.elapsed().as_nanos();
            let t0 = std::time::Instant::now();
            for _ in 0..12 {
                sink += e.iter().filter(|x| x.base().y > 0.0).count() + e.map.values().filter(|r| !r.hidden).count() + e.map.get(&(N / 2)).is_some() as usize;
            }
            t_iter += t0.elapsed().as_nanos();
        }
        let per = |v: u128| v as f64 / ticks as f64 / 1e6;
        report += &format!("round {round}: packets {:.3} ms, tick {:.3} ms, draw_order x12 {:.3} ms, walk x12 {:.3} ms (sink {sink})\n", per(t_pkt), per(t_tick), per(t_draw), per(t_iter));
    }
    println!("{report}");
    if std::env::var("MC_ENT_BENCH_REPORT").is_ok() {
        panic!("BENCH\n{report}");
    }
}
