//! Differential test (parity read redstone F1): the box a tripwire string tests for entities. `TripwireBlock.updateOutputState`
//! reads the block's shared bounds (the constructor's 0..0.15625 unless a ray trace stored another string's shape), not the
//! string's own metadata shape: an item resting on a 2-layer snow beside a ground string presses it (the string's own 0..0.094 box
//! would miss), an item on a 4-layer snow beside a suspended string does not (its own 0..0.5 box would catch it)
//! (oracle/golden/worldtripwireshape.golden, ScenarioTripwireshape). Packets, hook metadata and every entity's state match.

mod common;
use common::*;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;

#[test]
fn tripwire_shape_matches_oracle() {
    let mut run = start("worldtripwireshape.golden");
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
    // the first hook (x +1, meta 3) of each row, in record order: the ground string, the suspended one, the control
    let hooks: Vec<(i32, i32, i32)> =
        run.records.iter().filter(|r| r.op == "wfill" && r.v(7).i() == 131 && r.v(8).i() == 3).map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(hooks.len(), 3);
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), r.v(8).i(), r.v(9).i());
                    }
                }
            }
        }
        for r in run.records.iter().filter(|r| r.op == "twitem" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let mut it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), ItemStack::new(1, 1, 0));
            // the probe zeroed the velocity after the constructor (the draws are still made when it is added)
            it.base.velocity_y = 0.0;
            it.velocity_set = true;
            assert!(run.server.add_entity_at(Entity::Item(it), t));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    // what the scenario is about: row 1 pressed (hook powered, bit 8), row 2 not, the control pressed
    let powered: Vec<bool> = hooks.iter().map(|&(x, y, z)| run.server.world.get_block_metadata(x, y, z) & 8 != 0).collect();
    for &(x, y, z) in &hooks {
        let w = &mut run.server.world;
        eprintln!("row z {z}: hooks {} {}, strings {} {} {}", w.get_block_metadata(x, y, z), w.get_block_metadata(x + 4, y, z), w.get_block_metadata(x + 1, y, z), w.get_block_metadata(x + 2, y, z), w.get_block_metadata(x + 3, y, z));
    }
    assert_eq!(powered, vec![true, false, true], "hook states (ground string on snow, suspended string on snow, control)");
    eprintln!("tripwireshape: {total} packets in {ticks} ticks identical");
}
