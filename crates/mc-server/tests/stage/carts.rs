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
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "cart" | "cartitem" | "cartname" | "cartreload") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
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
