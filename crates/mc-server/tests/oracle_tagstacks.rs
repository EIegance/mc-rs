//! Differential test (T1): stacks with tags where the server compares them (`tagstacks`: ScenarioTagstacks). Pickups of item
//! entities while the inventory holds a stack of the same item with the same / another / no tag (rockets, stars, renamed
//! stone, skulls with an owner, name tags, a written book, enchanted swords, nearly full stacks), hoppers moving such stacks into
//! chests (the same tag, another tag, none, size-1 swords, rockets that fill a slot), a dropper feeding a hopper, a hopper
//! sucking up item entities, all the containers broken in the end (their contents scatter with their tags), right-clicks with a
//! tagged item in hand (`ItemStack.matches` against the client's copy decides whether a slot packet follows), and the bat spawn
//! egg (on a block, on water, dispensed). Both connections, every entity's state and NBT, the player's NBT every tick and its
//! save data match the original's (oracle/golden/worldtagstacks.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::block_entity::BlockEntity as B;
use mc_core::entity::Entity;

#[test]
fn tagstacks_match_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            // item entities with tagged stacks: itemnbt i:tick d:x d:y d:z <ItemStack.writeNbt>
            for r in run.records.iter().filter(|r| r.op == "itemnbt" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let c = mc_core::nbt::read(r.bytes(4)).expect("a compound").compound;
                let stack = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a stack");
                let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), stack);
                assert!(run.server.add_entity_at(Entity::Item(it), t));
            }
            // stacks with tags in containers: csetn i:tick i:x i:y i:z i:slot <ItemStack.writeNbt>
            for r in run.records.iter().filter(|r| r.op == "csetn" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i() as usize);
                let c = mc_core::nbt::read(r.bytes(5)).expect("a compound").compound;
                let stack = mc_core::chunk::read_item_stack_pub(&c).expect("a stack");
                let inv: &mut [Option<mc_core::item::ItemStack>] = match run.server.world.get_block_entity(x, y, z) {
                    Some(B::Chest(c)) => &mut c.inventory,
                    Some(B::Dispenser(d)) | Some(B::Dropper(d)) => &mut d.inventory,
                    Some(B::Hopper(h)) => &mut h.inventory,
                    other => panic!("not a container: {other:?}"),
                };
                inv[slot] = stack;
            }
            // a dispenser's own Random, `new Random()` in vanilla, pinned to a seed
            for r in run.records.iter().filter(|r| r.op == "dpin" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                match run.server.world.get_block_entity(r.v(1).i(), r.v(2).i(), r.v(3).i()) {
                    Some(B::Dispenser(d)) | Some(B::Dropper(d)) => d.random = Some(mc_jvm::JavaRandom::new(r.v(4).l())),
                    other => panic!("not a dispenser: {other:?}"),
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldtagstacks.golden", 380, "tagstacks", hooks);
}
