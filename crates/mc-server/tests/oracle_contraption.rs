//! Differential test (D175): a piston door (the minecraft.wiki "simplest 1x2 piston door" with stone plugs) and a
//! repeater / dust ring with a lamp and a sticky piston, operated by levers (with fast re-toggles); the cell states
//! (`cstate`: id | meta << 12 of every cell of the area, each tick), the packets and the entities match the original's
//! (oracle/golden/worldcontraption.golden, ScenarioContraption).

mod common;
use common::*;

/// The origin the probe used (its first `put` is the piston at px-5, py, pz+2).
fn cell_origin(run: &Run) -> (i32, i32, i32) {
    let r = run.records.iter().find(|r| r.op == "put").expect("a put");
    (r.v(0).i() + 5, r.v(1).i(), r.v(2).i() - 2)
}

#[test]
fn contraption_matches_oracle() {
    let mut run = start("worldcontraption.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        if t == 2 {
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
        }
        // the cells of the area before this tick (the probe records them in its before-hook, after its edits)
        if let Some(r) = run.records.iter().find(|r| r.op == "cstate" && r.v(0).i() == t).cloned() {
            let (px, py, pz) = cell_origin(&run);
            let mut n = 1;
            for y in py..=py + 2 {
                for z in pz + 2..=pz + 7 {
                    for x in px - 7..=px + 7 {
                        let got = run.server.world.get_block(x, y, z) | (run.server.world.get_block_metadata(x, y, z) << 12);
                        assert_eq!(got, r.v(n).i(), "tick {t}: cell rel ({} {} {}) id|meta<<12", x - px, y - py, z - pz);
                        n += 1;
                    }
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("contraption: {total} packets in 300 ticks identical");
}
