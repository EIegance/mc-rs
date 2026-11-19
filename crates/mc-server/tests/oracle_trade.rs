//! Differential test (D150): trading with villagers (a farmer and a blacksmith beside the player): opening the menu (the
//! contents, `OpenInventoryMenu` type 6, the offers as `MC|TrList`), selecting offers (`MC|TrSel`), payments into the
//! input slots (the result follows, the villager says yes or no), shift-clicks on the result (the trades: uses, riches,
//! the new offer after a level-up, the regeneration), clicks that do not trade, closing (the payments dropped, the
//! customer forgotten); a second player (joined at 40) watches; both connections and every entity's state match the
//! original's (oracle/golden/worldtrade.golden, ScenarioTrade).

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn trade_matches_oracle() {
    let mut run = start("worldtrade.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 880);
    let limit = std::env::var("TRADE_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(ticks);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        if t == 1 {
            // the static Random behind Collections.shuffle, pinned by the probe
            let seed = run.records.iter().find(|r| r.op == "shuffleseed").expect("shuffleseed").v(0).l();
            run.server.world.shuffle_random = mc_jvm::JavaRandom::new(seed);
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        // the stacks the probe gives the player, the villagers it places
        for r in run.records.iter().filter(|r| r.op == "give" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
            }
        }
        for r in run.records.iter().filter(|r| r.op == "vil" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (prof, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let w = &mut run.server.world;
            let mut m = w.new_villager(prof, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        if std::env::var("TRADE_DEBUG").is_ok() {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
                if let Some(m) = p.open_menu.as_ref() {
                    eprintln!("dbg {t} menu grid {:?} cursor {:?}", m.grid.iter().map(|s| s.as_ref().map(|s| (s.id, s.size))).collect::<Vec<_>>(), p.inventory.cursor.as_ref().map(|s| (s.id, s.size)));
                }
            }
            for e in run.server.world.entities() {
                if let Entity::PathMob(m) = e {
                    let uses: Vec<(i32, i32)> = m.vil.offers.iter().flatten().map(|o| (o.uses, o.max_uses)).collect();
                    eprintln!("dbg {t} {} customer {:?} riches {} lvl {} {} offers {:?}", m.base.network_id, m.vil.customer, m.vil.riches, m.vil.level_up, m.vil.level_up_countdown, uses);
                }
            }
        }
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("trade: {total} packets in {limit} ticks identical");
}
