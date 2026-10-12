//! Differential test: the dig of oracle_dig, then the client walks to the dropped item and picks it up (sound, pickup,
//! the inventory slot); both connections match the original's (oracle/golden/worldpickup.golden, PlayerProbe "pickup").

mod common;
use common::*;

#[test]
fn pickup_matches_oracle() {
    let mut run = start("worldpickup.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let stats = run.records.iter().find(|r| r.op == "statmined").expect("statmined").clone();
    for b in 0..256 {
        let want = stats.v(b).i();
        assert_eq!(mc_server::interact::mined_stat(b as i32).unwrap_or(-1), want, "Stats.BLOCKS_MINED[{b}]");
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
    // and read back into a new player, written again: the same bytes
    let root = mc_core::nbt::read(&want).unwrap().compound;
    let spawn = run.server.world.spawn_point;
    let mut fresh = run.server.world.new_server_player("probe", spawn, 16, 0);
    mc_core::entity_nbt::read_player(&mut fresh, &root).expect("the data reads");
    let again = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &mc_core::entity_nbt::write_player(&fresh)).unwrap();
    assert_eq!(again, want, "the player's NBT read back and written again");
    eprintln!("pickup: {total} packets in 160 ticks identical");
}
