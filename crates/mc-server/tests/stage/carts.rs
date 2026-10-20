//! The minecart records of the D194 chest-minecart scenario (`ScenarioCartchest`): `cart i:tick i:variant d:x d:y d:z` (a
//! minecart put on the stage), `cartitem i:tick i:cart i:slot i:id i:count i:damage i:n (i:ench i:level){n}`, `cartname
//! i:tick i:cart i:slot u:<name>` and `cartreload i:tick` (every minecart written, removed and made again from its NBT).

use crate::common::*;
use mc_core::entity::Entity;
use std::cell::RefCell;

thread_local! {
    /// The entity ids of the minecarts the scenario made, in order.
    static CARTS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// Replays this tick's minecart records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "cart" | "cartitem" | "cartname" | "cartreload" | "cartfuel" | "cartvel" | "cartcname" | "cartitemat" | "cartreloadall" | "cartmeta" | "cartput" | "cartsp" | "spawnernbt" | "spwfill") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            // a box of blocks set in order (`spwfill i:tick x0 y0 z0 x1 y1 z1 i:id i:meta`, the probe's D172.fill; flags 2; COV4)
            "spwfill" => {
                let (x0, y0, z0, x1, y1, z1, id, meta) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i());
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        for z in z0..=z1 {
                            set_block_at(run, t, x, y, z, id, meta, 2);
                        }
                    }
                }
            }
            // a spawner minecart's spawner read from its tag as the original's readNbt did (`cartsp i:tick i:cart hex(tag)`; COV4)
            "cartsp" => {
                let id = CARTS.with(|c| c.borrow()[r.v(1).i() as usize]);
                let root = mc_core::nbt::read(r.bytes(2)).expect("the spawner's tag");
                let mut s = mc_core::block_entity::MobSpawner::default();
                mc_core::chunk::read_spawner_nbt(&mut s, &root.compound).expect("a spawner tag");
                let Some(Entity::Minecart(m)) = run.server.world.entity_map.get_mut(&id) else { panic!("the spawner minecart") };
                m.spawner = Some(s);
            }
            // a spawner block's tag read into its block entity (`spawnernbt i:tick i:x i:y i:z hex(tag)`; the block itself is a cartput)
            "spawnernbt" => {
                let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
                let root = mc_core::nbt::read(r.bytes(4)).expect("the spawner's tag");
                let (be, bx, by, bz) = mc_core::chunk::block_entity_from_nbt(&root.compound).expect("a spawner");
                assert_eq!((bx, by, bz), (x, y, z));
                run.server.world_edit_at(t, |w| w.set_block_entity(x, y, z, be));
            }
            "cart" => {
                let e = run.server.world.new_minecart(r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                assert!(run.server.add_entity_at(e, t));
                let id = *run.server.world.entity_order.last().expect("the new minecart");
                CARTS.with(|c| c.borrow_mut().push(id));
            }
            "cartitem" => {
                let id = CARTS.with(|c| c.borrow()[r.v(1).i() as usize]);
                let mut st = mc_core::item::ItemStack::new(r.v(3).i(), r.v(4).i(), r.v(5).i());
                for k in 0..r.v(6).i() as usize {
                    mc_core::enchant::add_enchantment(&mut st, r.v(7 + 2 * k).i(), r.v(8 + 2 * k).i());
                }
                let Some(Entity::Minecart(m)) = run.server.world.entity_map.get_mut(&id) else { panic!("the minecart") };
                m.items[r.v(2).i() as usize] = Some(st);
            }
            "cartname" => {
                let id = CARTS.with(|c| c.borrow()[r.v(1).i() as usize]);
                let Some(Entity::Minecart(m)) = run.server.world.entity_map.get_mut(&id) else { panic!("the minecart") };
                let st = m.items[r.v(2).i() as usize].as_mut().expect("the stack to name");
                mc_core::anvil::set_name(st, &String::from_utf16(r.units(3)).expect("a name"));
            }
            // a furnace cart's fuel and push set by the probe (`cartfuel i:tick i:networkId i:fuel d:pushX d:pushZ`)
            "cartfuel" => {
                let nid = r.v(1).i();
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the furnace cart");
                let Some(Entity::Minecart(m)) = run.server.world.entity_map.get_mut(&id) else { panic!("the minecart") };
                m.fuel = r.v(2).i();
                m.push_x = r.v(3).d();
                m.push_z = r.v(4).d();
            }
            // a minecart's velocity set by the probe (`cartvel i:tick i:networkId d:vx d:vy d:vz`; no velocity packet)
            "cartvel" => {
                let nid = r.v(1).i();
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the minecart");
                let b = run.server.world.entity_map.get_mut(&id).expect("the minecart").base_mut();
                b.velocity_x = r.v(2).d();
                b.velocity_y = r.v(3).d();
                b.velocity_z = r.v(4).d();
            }
            // a minecart's custom name (`cartcname i:tick i:cart u:name`)
            "cartcname" => {
                let id = CARTS.with(|c| c.borrow()[r.v(1).i() as usize]);
                let Some(Entity::Minecart(m)) = run.server.world.entity_map.get_mut(&id) else { panic!("the minecart") };
                m.custom_name = Some(String::from_utf16(r.units(2)).expect("a name"));
            }
            // a block's metadata set with `setBlockMetadata` (`cartmeta i:tick i:x i:y i:z i:meta i:flags`; D241)
            "cartmeta" => {
                let (x, y, z, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
                run.server.world_edit_at(t, |w| {
                    w.set_block_metadata(x, y, z, meta, flags);
                });
            }
            // a block set after the tick's other cart records, in file order (`cartput i:tick i:x i:y i:z i:id i:meta i:flags`; D241)
            "cartput" => {
                let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
                run.server.world_edit_at(t, |w| {
                    w.set_block_with_metadata(x, y, z, id, meta, flags);
                });
            }
            // an item entity (`cartitemat i:tick d:x d:y d:z i:id i:count i:meta`)
            "cartitemat" => {
                let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                assert!(run.server.add_entity_at(Entity::Item(it), t));
            }
            // every minecart of the world written, removed and made again (`cartreloadall i:tick`)
            "cartreloadall" => {
                let ids: Vec<u64> = run
                    .server
                    .world
                    .entity_order
                    .iter()
                    .copied()
                    .filter(|id| matches!(run.server.world.entity_map.get(id), Some(Entity::Minecart(m)) if !m.base.removed))
                    .collect();
                for id in ids {
                    let nbt = mc_core::entity_nbt::write_entity(&run.server.world.entity_map[&id]).expect("a minecart is saved");
                    run.server.world.entity_map.get_mut(&id).expect("the minecart").base_mut().removed = true;
                    let fresh = run.server.world.read_entity(&nbt).expect("the minecart is read back");
                    run.server.world_edit_at(t, |w| {
                        w.add_existing_entity(fresh).expect("the minecart is added");
                    });
                }
            }
            _ => {
                let ids: Vec<u64> = CARTS.with(|c| c.borrow().clone());
                for (k, id) in ids.into_iter().enumerate() {
                    let nbt = mc_core::entity_nbt::write_entity(&run.server.world.entity_map[&id]).expect("a minecart is saved");
                    run.server.world.entity_map.get_mut(&id).expect("the minecart").base_mut().removed = true;
                    let fresh = run.server.world.read_entity(&nbt).expect("the minecart is read back");
                    // (read_entity took the network id and the Random: the constructor's part)
                    let mut new_id = 0;
                    run.server.world_edit_at(t, |w| new_id = w.add_existing_entity(fresh).expect("the minecart is added"));
                    CARTS.with(|c| c.borrow_mut()[k] = new_id);
                }
            }
        }
    }
}
