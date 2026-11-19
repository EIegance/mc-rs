//! Differential test (D184): dye, shears and name tags used on sheep and a cow (oracle/golden/worlddyesheep.golden,
//! ScenarioDyesheep). `DyeItem.interact` recolours a sheep that is not sheared (one dye used up, none when the sheep has
//! that colour; a click on any sheep counts as used), a cow takes nothing; `NameTagItem.interact` names a mob (custom name in
//! its synced data, persistent) and uses up one tag, an unnamed tag does nothing. The second player joins at 40 and sees
//! the named mobs in their spawn packets. The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn dyesheep_matches_oracle() {
    let mut run = start("worlddyesheep.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 60);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 4);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        if t == 2 {
            for &(id, x, y, z, yaw) in &mobs {
                let kind = match id {
                    91 => MobKind::Sheep,
                    92 => MobKind::Cow,
                    _ => unreachable!(),
                };
                let mut m = run.server.world.new_animal(kind, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "give" | "givenamed") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            let mut s = mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), if r.op == "give" { r.v(4).i() } else { 0 });
            if r.op == "givenamed" {
                mc_core::anvil::set_name(&mut s, std::str::from_utf8(r.bytes(4)).expect("ascii"));
            }
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[r.v(1).i() as usize] = Some(s);
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("dyesheep: {total} packets in {ticks} ticks identical");
}
