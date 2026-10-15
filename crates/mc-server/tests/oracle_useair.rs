//! Differential test: a player right-clicks the air (face 255) with each item whose use() does nothing, one per tick from
//! the selected slot (103 ids: the base startUsing, the arrow, the painting, the records, ...); then blocks with a diamond
//! sword for 50 ticks and releases it, drinks a milk bucket to the end (32 ticks: the drinking sounds, the empty bucket
//! back), blocks with an iron sword that a slot change drops (the release finds nothing), and blocks with a gold sword
//! (283) for 30 ticks; with a move packet every tick, watched by a second player (joined at 40). Both connections and every entity's state match the original's
//! (oracle/golden/worlduseair.golden, oracle ScenarioUseair).

mod common;
use common::*;

/// Every item id whose use() does nothing (the ids of `ScenarioUseair.NOOP`).
const NOOP: [i32; 103] = [
    256, 257, 258, 259, 262, 263, 264, 265, 266, 269, 270, 271, 273, 274, 275, 277, 278, 279, 280, 281, 284, 285, 286, 287, 288,
    289, 290, 291, 292, 293, 294, 295, 296, 318, 321, 323, 324, 328, 329, 330, 331, 334, 336, 337, 338, 339, 340, 341, 342, 343,
    345, 347, 348, 351, 352, 353, 354, 355, 356, 359, 361, 362, 369, 370, 371, 372, 376, 377, 378, 379, 380, 382, 385, 388,
    389, 390, 397, 399, 401, 402, 403, 404, 405, 406, 407, 408, 417, 418, 419, 420, 421, 2256, 2257, 2258, 2259, 2260, 2261,
    2262, 2263, 2264, 2265, 2266, 2267,
];

#[test]
fn useair_matches_oracle() {
    let mut run = start("worlduseair.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 240);
    let n = NOOP.len() as i32;
    let s = 2 + n;
    let m = s + 52;
    let t_iron = m + 42;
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
        // what the scenario gives the player before a tick: the item in slot 0 (the scenario's order)
        let held: Option<i32> = if t >= 2 && t < 2 + n {
            Some(NOOP[(t - 2) as usize])
        } else if t == s {
            Some(276)
        } else if t == m {
            Some(335)
        } else if t == t_iron {
            Some(267)
        } else if t == t_iron + 10 {
            Some(283)
        } else {
            None
        };
        if let Some(id) = held {
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(id, 1, 0));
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
    eprintln!("useair: {total} packets in 240 ticks identical");
}
