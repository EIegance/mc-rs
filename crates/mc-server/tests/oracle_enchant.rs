//! Differential test: the enchanting table (D126). A table with 0, 8, 15 and 32 bookshelves around it; a sword, a pickaxe,
//! a book, a bow, armour and a hoe go into its slot (shift-click, hotbar swap, by hand, dragging), the three buttons are
//! clicked (some too dear for the levels), the item is taken out or dropped, a menu is closed with an item in the slot, the
//! table is removed under an open menu, and a named table is opened; a second player (joined at 40) watches. The menu's own
//! Random is pinned to the probe's recorded seeds; both connections, the menu's costs and seed and every entity's state
//! match the original's (oracle/golden/worldenchant.golden, ScenarioEnchant).

mod common;
use common::*;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;

fn supply(p: &mut mc_core::entity::PlayerEntity) {
    let items: [(i32, i32); 9] = [(276, 1), (257, 1), (340, 1), (261, 1), (307, 1), (314, 1), (340, 5), (290, 1), (301, 1)];
    for (i, (id, n)) in items.into_iter().enumerate() {
        p.inventory.items[i] = Some(ItemStack::new(id, n, 0));
    }
}

#[test]
fn enchant_matches_oracle() {
    let mut run = start("worldenchant.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 400);
    // what the probe did between the ticks: (op, tick, ...)
    let script: Vec<mc_golden::Record> = run
        .records
        .iter()
        .filter(|r| matches!(r.op.as_str(), "bfill" | "bput" | "gone" | "supply" | "xp" | "ename" | "enchpin" | "enchinfo"))
        .cloned()
        .collect();
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut infos = 0usize;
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
        // what the probe did between the ticks, at this tick
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "bfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                "bput" => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 0, 2),
                "gone" => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), 0, 0, 3),
                "supply" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        supply(p);
                    }
                }
                "xp" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.xp_level = r.v(1).i();
                    }
                }
                "ename" => {
                    match run.server.world.get_block_entity(r.v(1).i(), r.v(2).i(), r.v(3).i()) {
                        Some(mc_core::block_entity::BlockEntity::EnchantTable(name)) => *name = Some(mc_jvm::JString::from("Arcane")),
                        other => panic!("an enchanting table was expected, found {other:?}"),
                    }
                }
                "enchpin" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        let m = p.open_menu.as_mut().expect("the enchanting table menu");
                        m.enchant.random = Some(mc_jvm::JavaRandom::new(r.v(1).l()));
                    }
                }
                "enchinfo" => {
                    // the menu's state after the previous tick
                    match &run.server.world.entity_map[&eid] {
                        Entity::Player(p) => {
                            let m = p.open_menu.as_ref().expect("the enchanting table menu");
                            assert_eq!(m.enchant.costs, [r.v(1).i(), r.v(2).i(), r.v(3).i()], "tick {t}: the costs");
                            assert_eq!(m.enchant.seed, r.v(4).l(), "tick {t}: the menu's seed");
                            assert_eq!(p.xp_level, r.v(5).i(), "tick {t}: the player's levels");
                            infos += 1;
                        }
                        _ => unreachable!(),
                    }
                }
                _ => {}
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
    eprintln!("enchant: {total} packets in 400 ticks identical ({infos} menu states)");
}
