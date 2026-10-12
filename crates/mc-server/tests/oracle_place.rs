//! Differential test: the dig and pickup of oracle_pickup, then the dirt is placed back where the player first stood, an
//! empty-handed click and a click in the air; both connections match the original's (oracle/golden/worldplace.golden).

mod common;
use common::*;

#[test]
fn place_matches_oracle() {
    let mut run = start("worldplace.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let stats = run.records.iter().find(|r| r.op == "statmined").expect("statmined").clone();
    for b in 0..256 {
        let want = stats.v(b).i();
        assert_eq!(mc_server::interact::mined_stat(b as i32).unwrap_or(-1), want, "Stats.BLOCKS_MINED[{b}]");
    }
    let used = run.records.iter().find(|r| r.op == "statused").expect("statused").clone();
    for b in 0..512 {
        assert_eq!(mc_server::interact::used_stat(b as i32).unwrap_or(-1), used.v(b).i(), "Stats.ITEMS_USED[{b}]");
    }
    let dig = run.records.iter().find(|r| r.op == "digblock").expect("digblock").clone();
    let (bx, by, bz) = (dig.v(0).i(), dig.v(1).i(), dig.v(2).i());
    assert_eq!(run.server.world.get_block(bx, by, bz), dig.v(3).i(), "the block to dig");
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let mut second = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            second = Some(run.server.login_at("probe2", t));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some(i) = second {
            let sent2 = run.server.net().players[i].sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert_eq!(run.server.world.get_block(bx, by, bz), 0, "the block was mined");
    let at = run.records.iter().find(|r| r.op == "placeat").expect("placeat").clone();
    assert_eq!(run.server.world.get_block(at.v(0).i(), at.v(1).i(), at.v(2).i()), 3, "the dirt was placed");
    // the first player's save data (players/NAME.dat) as the original writes it
    let want = run.records.iter().find(|r| r.op == "playernbt").expect("playernbt").bytes(0).to_vec();
    let eid = run.eid;
    let have = match &run.server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => mc_core::entity_nbt::write_player(p),
        _ => unreachable!(),
    };
    let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &have).expect("encodes");
    if ours != want {
        let w = mc_core::nbt::read(&want).unwrap().compound;
        for (k, v) in w.iter() {
            match have.get_j(k) {
                None => eprintln!("missing {k}"),
                Some(o) if format!("{o:?}") != format!("{v:?}") => eprintln!("{k}: want {v:?} have {o:?}"),
                _ => {}
            }
        }
        for (k, _) in have.iter() {
            if w.get_j(k).is_none() {
                eprintln!("extra {k}");
            }
        }
        panic!("the player's NBT differs");
    }
    eprintln!("place: {total} packets in 160 ticks identical");
}
