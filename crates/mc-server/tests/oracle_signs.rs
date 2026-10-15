//! Differential test: a player places three signs (a standing one, a wall one, one on top of the first: a sign's material
//! is solid), types into them (a line of 15, empty lines, characters outside `font.txt`: "!?"), edits the first again
//! (it stays editable), is refused on the underside of a block; a second player (joined at 40) tries to change signs it
//! does not edit, and sends a position in no loaded chunk; both connections and every entity's state match the
//! original's (oracle/golden/worldsigns.golden, PlayerProbe "signs"). The bare hand then digs the block under the first
//! sign (it breaks, and the sign on it with it) and the block a wall sign hangs on: `SignBlock.neighborChanged`, the
//! dropped signs.

mod common;
use common::*;

#[test]
fn signs_match_oracle() {
    let mut run = start("worldsigns.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut checked_spots = false;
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
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                let count = run.records.iter().find(|r| r.op == "signcount").expect("signcount").v(0).i();
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(323, count, 0));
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
        if t == 100 && !checked_spots {
            // the signs stand where the probe put them, with the text the editors left
            checked_spots = true;
            let w = &mut run.server.world;
            let spot1 = run.records.iter().find(|r| r.op == "signspot1").expect("signspot1");
            let (sx, sy, sz) = (spot1.v(0).i(), spot1.v(1).i() + 1, spot1.v(2).i());
            assert_eq!(w.get_block(sx, sy, sz), 63, "the standing sign");
            assert_eq!(w.get_block(sx, sy + 1, sz), 63, "the sign on the sign");
            let lines = |w: &mut mc_core::world::World, x, y, z| match w.get_block_entity(x, y, z) {
                Some(mc_core::block_entity::BlockEntity::Sign { lines, .. }) => lines.iter().map(|l| l.to_string_lossy()).collect::<Vec<_>>(),
                other => panic!("no sign at {x},{y},{z}: {other:?}"),
            };
            assert_eq!(lines(w, sx, sy, sz), ["back", "to", "the", "editor"]);
            assert_eq!(lines(w, sx, sy + 1, sz), ["top", "of", "a", "sign"]);
            // the other faces of the wall's block: a sign where the probe said it was placed
            for r in run.records.iter().filter(|r| r.op == "signextra") {
                let (face, ex, ey, ez, ok) = (r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i() == 1);
                let want = if !ok { 0 } else if face == 1 { 63 } else { 68 };
                let have = w.get_block(ex, ey, ez);
                assert!(have == want || !ok, "the sign on face {face}");
                if ok && face != 1 {
                    assert_eq!(w.get_block_metadata(ex, ey, ez), face);
                }
            }
            let spot2 = run.records.iter().find(|r| r.op == "signspot2").expect("signspot2");
            if spot2.tokens.len() > 1 {
                let (bx, by, bz, face) = (spot2.v(0).i(), spot2.v(1).i(), spot2.v(2).i(), spot2.v(3).i());
                let (wx, wz) = match face {
                    2 => (bx, bz - 1),
                    3 => (bx, bz + 1),
                    4 => (bx - 1, bz),
                    _ => (bx + 1, bz),
                };
                assert_eq!(w.get_block(wx, by, wz), 68, "the wall sign");
                assert_eq!(w.get_block_metadata(wx, by, wz), face);
                assert_eq!(lines(w, wx, by, wz), ["caf\u{e9} \u{c7}\u{fc}\u{2302}", "!?", "!?", "!?"]);
            }
        }
    }
    // the bare hand dug the block under the first sign (it and the sign on it broke) and the wall's block (the wall sign broke)
    let w = &mut run.server.world;
    let spot1 = run.records.iter().find(|r| r.op == "signspot1").expect("signspot1");
    let (sx, sy, sz) = (spot1.v(0).i(), spot1.v(1).i(), spot1.v(2).i());
    assert_eq!([w.get_block(sx, sy, sz), w.get_block(sx, sy + 1, sz), w.get_block(sx, sy + 2, sz)], [0, 0, 0], "the signs broke with their support");
    assert!(w.get_block_entity(sx, sy + 1, sz).is_none() && w.get_block_entity(sx, sy + 2, sz).is_none());
    eprintln!("signs: {total} packets in 160 ticks identical");
}
