//! Differential test (P8-6c): a player right-clicks cake, repeater, comparator, flower pot, cauldron and brewing stand into its own
//! cell (oracle/golden/worldnpplace.golden, ScenarioNpplace). `PlaceableItem.useOn` calls `World.canPlace(.., entity = null, ..)`: the
//! player counts as an obstacle (a `BlockItem` passes the player and so ignores it), likewise `SlabItem`'s merge and the snow layer's
//! (`isUnobstructed(box)`). Every tick's packets and every entity's state match the original's.

mod common;
use common::*;

use mc_core::entity::Entity;
use mc_core::item::ItemStack;

#[test]
fn npplace_matches_oracle() {
    let mut run = start("worldnpplace.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 70);
    let (mut px, mut py, mut pz) = (0, 0, 0);
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        // the stage and the cells the probe changed this tick (flags 2: no neighbour updates)
        for r in run.records.iter().filter(|r| (r.op == "fill" || r.op == "put") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if r.op == "fill" {
                for x in r.v(1).i()..=r.v(4).i() {
                    for y in r.v(2).i()..=r.v(5).i() {
                        for z in r.v(3).i()..=r.v(6).i() {
                            set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                        }
                    }
                }
            } else {
                set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2);
            }
        }
        if t == 2 {
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                for (slot, id) in [354, 356, 404, 390, 380, 379, 44, 78].into_iter().enumerate() {
                    p.inventory.items[slot] = Some(ItemStack::new(id, 64, 0));
                }
                px = p.base.x.floor() as i32;
                py = p.base.y.floor() as i32;
                pz = p.base.z.floor() as i32;
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
        let w = &mut run.server.world;
        if t == 14 {
            // the player's own feet cell refuses all six
            assert_eq!(w.get_block(px, py, pz), 0, "nothing in the player's cell");
        }
        if t == 26 {
            // next to the player they are placed (cake 92, repeater 93, comparator 149, pot 140, cauldron 118, brewing stand 117)
            for (i, id) in [92, 93, 149, 140, 118, 117].into_iter().enumerate() {
                assert_eq!(w.get_block(px + 2, py, pz - 3 + i as i32), id, "item {i} next to the player");
            }
        }
        if t == 44 {
            assert_eq!(w.get_block(px, py, pz), 44, "the slab in the player's cell is not merged");
        }
        if t == 48 {
            assert_eq!(w.get_block_metadata(px, py, pz), 3, "the snow layers in the player's cell are not stacked");
        }
        if t == 52 {
            assert_eq!(w.get_block(px - 3, py, pz), 43, "the slab next to the player merges");
        }
    }
    eprintln!("npplace: {total} packets in 70 ticks identical");
}
