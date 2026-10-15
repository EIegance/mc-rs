//! Differential test (D181): rays through tripwire strings (block 132) in several metadata states
//! (oracle/golden/worldtripwire.golden, ScenarioTripwire). `World.rayTrace` is recorded by the original after each
//! set-up: the hit block, face and point (bit for bit), or a miss. Before the port knew the string's bounds
//! (`TripwireBlock.updateShape`) the rays panicked.

mod common;
use common::*;

#[test]
fn tripwire_rays_match_oracle() {
    let mut run = start("worldtripwire.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 8);
    let (mut rays, mut hits) = (0usize, 0usize);
    for k in 0..ticks {
        let t = k as i32 + 1;
        // the probe's before(t): the set-ups, then the rays, then the tick
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "wset") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                "wfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                _ => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), 132, r.v(4).i(), 2),
            }
        }
        for r in run.records.iter().filter(|r| r.op == "tripray" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let from = (r.v(1).d(), r.v(2).d(), r.v(3).d());
            let to = (r.v(4).d(), r.v(5).d(), r.v(6).d());
            let got = run.server.world.ray_trace(from, to);
            let ctx = format!("tick {t} line {}: ray {from:?} -> {to:?}", r.line);
            rays += 1;
            if r.tokens.len() == 8 {
                assert!(got.is_none(), "{ctx}: vanilla misses, port hits {got:?}");
            } else {
                hits += 1;
                let h = got.unwrap_or_else(|| panic!("{ctx}: vanilla hits, port misses"));
                let want_block = (r.v(8).i(), r.v(9).i(), r.v(10).i());
                let want_face = r.v(11).i();
                let want_point = (r.v(12).d(), r.v(13).d(), r.v(14).d());
                let ours_point = (h.point.0, h.point.1, h.point.2);
                let same_bits = want_point.0.to_bits() == ours_point.0.to_bits()
                    && want_point.1.to_bits() == ours_point.1.to_bits()
                    && want_point.2.to_bits() == ours_point.2.to_bits();
                assert!(
                    want_block == (h.x, h.y, h.z) && want_face == h.face && same_bits,
                    "{ctx}: vanilla block {want_block:?} face {want_face} point {want_point:?}, port {:?} face {} point {:?}",
                    (h.x, h.y, h.z),
                    h.face,
                    h.point
                );
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
    }
    eprintln!("tripwire: {rays} rays ({hits} hits) through tripwires in {ticks} ticks identical");
    assert!(hits > 100 && rays > 200);
}
