//! Differential test (P6): a player places stone where it stands and where other things are (oracle/golden/
//! worldplaceinside.golden, ScenarioPlaceinside). `BlockItem.onPlace` checks `World.canPlace(..., entity = player)`: the
//! player itself is no obstacle (its head and feet cells take the stone), a pig and an ender crystal refuse it, an item
//! entity and an arrow do not (they do not `blocksBuilding`), and empty air takes it. Every tick's packets and every
//! entity's state match the original's.

mod common;
use common::*;

use mc_core::entity::{CrystalEntity, Entity};
use mc_core::item::ItemStack;

#[test]
fn placeinside_matches_oracle() {
    let mut run = start("worldplaceinside.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 30);
    let (mut px, mut py, mut pz) = (0, 0, 0);
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 2 {
            // the stage the probe built (flags 2: no neighbour updates), and the stone in hotbar slot 0
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(ItemStack::new(1, 64, 0));
                px = p.base.x.floor() as i32;
                py = p.base.y.floor() as i32;
                pz = p.base.z.floor() as i32;
            }
        }
        // the item, the arrow, the pig and the crystal the probe made at tick 3
        for r in run.records.iter().filter(|r| r.op == "oent" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, v, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), (r.v(5).d(), r.v(6).d(), r.v(7).d()), r.v(8).i());
            run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, v, extra));
        }
        for r in run.records.iter().filter(|r| r.op == "omob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, init) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i() != 0);
            run.server.world_edit_at(t, |w| {
                common::nether::make_mob(w, kind, x, y, z, yaw, init, -1);
            });
        }
        for r in run.records.iter().filter(|r| r.op == "ocrystal" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
            run.server.world_edit_at(t, |w| {
                let mut c = CrystalEntity::new(w.entity_randoms);
                c.place(x, y, z, yaw);
                assert!(w.add_entity(Entity::Crystal(c)));
            });
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
        if t == 30 {
            let w = &mut run.server.world;
            // the pig and the crystal refuse the stone; empty air, the item, the arrow and the player's own cells take it
            assert_eq!(w.get_block(px + 3, py - 1, pz - 3), 1, "the floor");
            assert_eq!(w.get_block(px + 3, py, pz - 3), 1, "stone on empty air");
            assert_eq!(w.get_block(px - 3, py, pz), 1, "stone where the item floats");
            assert_eq!(w.get_block(px + 1, py, pz), 0, "stone refused by the pig");
            assert_eq!(w.get_block(px - 1, py, pz - 2), 0, "stone refused by the crystal");
            assert_eq!(w.get_block(px + 3, py, pz + 1), 1, "stone where the arrow floats");
            assert_eq!(w.get_block(px, py + 1, pz), 1, "stone in the player's head cell");
            assert_eq!(w.get_block(px, py, pz), 1, "stone in the player's feet cell");
            let crystals = w.entity_map.values().filter(|e| matches!(e, Entity::Crystal(_))).count();
            assert_eq!(crystals, 1, "the crystal is in the world");
        }
    }
    eprintln!("placeinside: {total} packets in 30 ticks identical");
}
