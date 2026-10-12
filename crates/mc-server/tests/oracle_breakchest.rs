//! Differential test: a filled chest broken with an iron axe - the contents scatter (the chest block's own Random, pinned
//! by the probe), the chest drops itself, the axe wears - watched by a second player (joined at 40); both connections
//! match the original's (oracle/golden/worldbreakchest.golden, PlayerProbe "breakchest").

mod common;
use common::*;

#[test]
fn breakchest_matches_oracle() {
    let mut run = start("worldbreakchest.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 120);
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
            // what PlayerProbe gives the player before tick 2
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(258, 1, 0));
            }
            let at = run.records.iter().find(|r| r.op == "chestat").expect("chestat").clone();
            let (x, y, z) = (at.v(0).i(), at.v(1).i(), at.v(2).i());
            run.server.world.set_block_with_metadata(x, y, z, 54, 0, 3);
            run.server.world.chest_set_item(x, y, z, 0, mc_core::item::ItemStack::new(4, 40, 0));
            run.server.world.chest_set_item(x, y, z, 5, mc_core::item::ItemStack::new(17, 3, 0));
            run.server.world.chest_set_item(x, y, z, 13, mc_core::item::ItemStack::new(267, 1, 17));
            if false {
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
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
    eprintln!("breakchest: {total} packets in 100 ticks identical");
}
