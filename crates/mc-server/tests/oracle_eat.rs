//! Differential test: a hungry player eats bread (the eating animation, the using-item flag, the bites' draws and sounds,
//! status 9, the burp, the food and the slot), then starts another and changes the hotbar slot (cleared), with a move
//! packet every tick, watched by a second player (joined at 40); both connections match the original's
//! (oracle/golden/worldeat.golden, PlayerProbe "eat").

mod common;
use common::*;

#[test]
fn eat_matches_oracle() {
    let mut run = start("worldeat.golden");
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
                p.food_level = 10;
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(297, 3, 0));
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
    // P7-3: `PlayerEntity.playSound` is `World.playSound(PlayerEntity, ...)`: the eater is not sent its own bites (its client plays
    // them), the onlooker is; the burp is `World.playSound(Entity, ...)`: both are sent it. A sound packet's size tells the two names
    // apart (`random.burp` is one char longer than `random.eat`: two bytes).
    let (_, eid2) = second.expect("the second player");
    let net = run.server.net();
    let lens = |eid: u64| -> Vec<usize> {
        net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("a player").sent.iter().filter(|s| s.id == 62).map(|s| s.len).collect()
    };
    let (eater, onlooker) = (lens(run.eid), lens(eid2));
    let burp = *onlooker.iter().max().expect("sounds heard by the onlooker");
    assert_eq!(eater, vec![burp], "the eater is sent the burp only, never its own bites");
    assert!(onlooker.iter().filter(|&&l| l + 2 == burp).count() >= 3, "the onlooker hears the bites: {onlooker:?}");
    assert_eq!(onlooker.iter().filter(|&&l| l == burp).count(), 1, "and the burp once: {onlooker:?}");
    eprintln!("eat: {total} packets in 100 ticks identical");
}
