//! `Entity.canAvoidTraps()` (P20, the plates' rule): a bat is the one entity a wooden plate (`PressurePlateBlock.calculateOutputSignal`:
//! "the first entity that cannot avoid traps") and a tripwire (`TripwireBlock.updateOutputState`) ignore - a bat roosting in the cell of
//! either presses nothing, a zombie in the same place presses both. Not a differential test (the oracle scenario `plateplayer` has the
//! player walk over them; a roosting bat cannot be placed by the stage driver): the reference is the decompiled source named above.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_server::Server;

#[test]
fn a_roosting_bat_presses_neither_a_wooden_plate_nor_a_string_but_a_zombie_presses_both() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let bob = server.login("bob");
    for _ in 0..100 {
        server.tick();
    }
    let beid = server.net().players[bob].eid;
    let (px, pz) = match server.world.entity_map.get(&beid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player"),
    };
    let (bx, by, bz) = (px + 6, 150, pz + 6);
    // four cells in the air: a stone floor under, a stone ceiling over (a bat roosts under a solid block, the sun does not burn the zombie)
    // rows: z = bz (bats), z = bz + 3 (zombies); columns: x = bx (wooden plate 72), x = bx + 3 (tripwire 132)
    for (dz, who) in [(0, "bat"), (3, "zombie")] {
        for (dx, block, meta) in [(0, 72, 0), (3, 132, 2)] {
            let (x, z) = (bx + dx, bz + dz);
            // (a string over no floor is suspended - `TripwireBlock.onBlockAdded` - and half a block high: the 0.1 over the cell's floor a roosting
            // bat hangs at is inside its shape, not in the 3/32 of a string on a floor)
            if !(who == "bat" && block == 132) {
                server.world.set_block_with_metadata(x, by - 1, z, 1, 0, 2);
            }
            server.world.set_block_with_metadata(x, by + 1, z, 1, 0, 2);
            server.world.set_block_with_metadata(x, by, z, block, meta, 2);
            let t = server.net().ticks + 1;
            let e = match who {
                "bat" => Entity::Bat(server.world.new_bat(x as f64 + 0.5, by as f64 + 0.1, z as f64 + 0.5)),
                _ => Entity::PathMob(Box::new(server.world.new_animal(MobKind::Zombie, x as f64 + 0.5, by as f64, z as f64 + 0.5))),
            };
            assert!(server.add_entity_at(e, t), "the {who} at {x} {z}");
        }
    }
    for _ in 0..3 {
        server.tick();
    }
    let meta = |server: &mut Server, dx: i32, dz: i32| server.world.get_block_metadata(bx + dx, by, bz + dz);
    assert_eq!(server.world.get_block(bx, by, bz), 72, "the plate is still there");
    assert_eq!(meta(&mut server, 0, 0), 0, "a roosting bat does not press a wooden plate");
    assert_eq!(meta(&mut server, 3, 0) & 2, 2, "the string over no floor is suspended (half a block high)");
    assert_eq!(meta(&mut server, 3, 0) & 1, 0, "a roosting bat does not press a tripwire");
    assert_eq!(meta(&mut server, 0, 3), 1, "a zombie presses a wooden plate");
    assert_eq!(meta(&mut server, 3, 3) & 1, 1, "a zombie presses a tripwire");
}
