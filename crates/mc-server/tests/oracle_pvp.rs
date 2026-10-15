//! Differential tests (D183): a player hits a player (oracle/golden/worldpvp.golden, ScenarioPvp). The second player
//! (joined at 40, put beside the first at 42) is punched while spawn-protected (refused), then hit with a diamond sword
//! through iron armour (the armour wears, the knockback, the invulnerability window refuses a second blow), by a
//! sprinting attacker (the extra knockback), until it dies ("death.attack.player" to both, its inventory dropped, the
//! killer's players-killed statistic); a dead player is hit once more; its client respawns it. The packets of both
//! connections, every entity's state and the victim's state before each tick match the original's.
//! `worldpvpquit` (ScenarioPvpquit): the second player boards a boat and its connection is lost: the boat is removed
//! at once, the player gets off it (the attach and teleport packets to the connection that goes away).
//! `worldpvpoff`: the same with `pvp=false` (every blow refused). `worldpvpbow` (ScenarioPvpbow): arrows shot by a
//! player at the second player: bounced off while it is spawn-protected, then hits (the shooter's game event 6, the
//! stuck arrows, the armour) until "death.attack.arrow"; `worldpvpbowoff`: with `pvp=false` the arrows fly through.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn pvp_matches_oracle() {
    run_pvp("worldpvp.golden", true);
}

/// `worldpvpthorns` (ScenarioPvpthorns, D196): the attacker's sword is renamed ("death.attack.player.item") and the victim's
/// chestplate and helmet have thorns III and I (`ThornsEnchantment.applyDamageWildcard` on the attacker's Random: the
/// "thorns" damage, its sound, the armour's wear).
#[test]
fn pvpthorns_matches_oracle() {
    run_pvp("worldpvpthorns.golden", true);
}

#[test]
fn pvpoff_matches_oracle() {
    run_pvp("worldpvpoff.golden", false);
}

#[test]
fn pvpbow_matches_oracle() {
    run_pvp("worldpvpbow.golden", true);
}

#[test]
fn pvpquit_matches_oracle() {
    run_pvp("worldpvpquit.golden", true);
}

/// `worldpvpdead` (ScenarioPvpdead, D193): the dead victim never respawns; its body is removed 20 ticks after the death
/// (the entity leaves the world and the tracker, the connection and the player lists stay) and its client keeps sending
/// move packets to the end.
#[test]
fn pvpdead_matches_oracle() {
    run_pvp("worldpvpdead.golden", true);
}

#[test]
fn pvpbowoff_matches_oracle() {
    run_pvp("worldpvpbowoff.golden", false);
}

fn run_pvp(golden: &str, pvp: bool) {
    let mut run = start(golden);
    run.server.world.pvp = pvp;
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert!(ticks == 200 || ticks == 130 || ticks == 230);
    // the identity hashes of the attribute instances, from the tick each player entity was added in (the respawned victim
    // keeps its network id)
    let mut attr: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut seen = 0;
    for r in &run.records {
        if r.op == "tickstate" {
            seen += 1;
        } else if r.op == "attrhash" {
            attr.push((seen + 1, r.v(0).i(), r.v(1).i(), r.v(2).i()));
        }
    }
    for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    let mut second: Option<u64> = None;
    let mut conn2: Option<u32> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            conn2 = Some(run.server.net().players[i].conn);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "give" | "p2at" | "p2armor" | "p2health" | "p2xp" | "boatat" | "p2quit" | "p1name" | "p2ench") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            match r.op.as_str() {
                "wfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                "give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), 0));
                    }
                }
                "p2at" => {
                    let eid2 = second.expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                    }
                    // (the world's ticking chunks read the players' live positions)
                    run.server.world.sync_player_pos_from_map(eid2);
                }
                "boatat" => {
                    let boat = run.server.world.new_boat(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    assert!(run.server.add_entity_at(boat, t), "the boat is added at tick {t}");
                }
                "p2quit" => {
                    // the second player's connection is lost between ticks (PlayerManager.remove)
                    let idx = run.server.net().players.iter().position(|p| Some(p.conn) == conn2).expect("the second player");
                    run.server.lost_connection(idx, t);
                }
                "p2xp" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        p.xp_level = r.v(1).i();
                    }
                }
                "p1name" => {
                    // a renamed stack in the first player's hotbar (D196)
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        let st = p.inventory.items[r.v(1).i() as usize].as_mut().expect("the stack to rename");
                        mc_core::anvil::set_name(st, &String::from_utf16(r.units(2)).expect("a name"));
                    }
                }
                "p2ench" => {
                    // an enchantment on the second player's armour piece (D196)
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        let st = p.inventory.armor[r.v(1).i() as usize].as_mut().expect("the armour piece");
                        mc_core::enchant::add_enchantment(st, r.v(2).i(), r.v(3).i());
                    }
                }
                "p2health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        p.living.health = r.v(1).f();
                    }
                }
                _ => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&second.expect("the second player")) {
                        use mc_core::item::ItemStack;
                        p.inventory.armor[3] = Some(ItemStack::new(306, 1, 0));
                        p.inventory.armor[2] = Some(ItemStack::new(307, 1, 0));
                        p.inventory.items[0] = Some(ItemStack::new(1, 5, 0));
                        p.inventory.items[3] = Some(ItemStack::new(260, 3, 0));
                    }
                }
            }
        }
        // the first player's Random before the tick (ScenarioPvpthorns records it: the thorns rolls draw from it)
        if let Some(want) = run.records.iter().find(|r| r.op == "p1seed" && r.v(0).i() == t) {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
                assert_eq!(p.living.random.internal_seed(), want.v(1).l(), "tick {t}: the first player's Random");
            }
        }
        // the victim's state before the tick (recorded by the scenario after its changes)
        if let (Some(eid), Some(want)) = (second, run.records.iter().find(|r| r.op == "p2state" && r.v(0).i() == t)) {
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the second player") };
            let armor = |s: &Option<mc_core::item::ItemStack>| s.as_ref().map_or(-1, |s| s.metadata);
            let mine = (
                p.living.health.to_bits(),
                [p.base.x.to_bits(), p.base.y.to_bits(), p.base.z.to_bits(), p.base.velocity_x.to_bits(), p.base.velocity_y.to_bits(), p.base.velocity_z.to_bits()],
                p.living.invulnerable_timer,
                armor(&p.inventory.armor[2]),
                armor(&p.inventory.armor[3]),
            );
            let wantv = (
                want.v(1).f_bits(),
                [want.v(2).d_bits(), want.v(3).d_bits(), want.v(4).d_bits(), want.v(5).d_bits(), want.v(6).d_bits(), want.v(7).d_bits()],
                want.v(8).i(),
                want.v(9).i(),
                want.v(10).i(),
            );
            assert_eq!(mine, wantv, "tick {t}: the victim before the tick");
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(conn) = conn2 {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{golden}: {total} packets in {ticks} ticks identical");
}
