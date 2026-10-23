//! ENCH-3: the `RustEnch` repair history of an item survives the item codec of the window packets (Packet 103 / 104 / 107
//! carry `writeItem` / `readItem`): encode, decode, read the state back, and again after a second operation.

use mc_core::ench_ext::repair::RepairState;
use mc_core::item::ItemStack;
use mc_core::nbt::NamedCompound;
use mc_net::{In, NetItem, Out};

fn net_item(s: &ItemStack) -> NetItem {
    NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: s.nbt.clone().map(|c| NamedCompound { name: c.name.clone(), compound: c }) }
}

fn stack_of(n: NetItem) -> ItemStack {
    ItemStack { id: n.id, size: n.size, metadata: n.metadata, nbt: n.nbt.map(|c| c.compound) }
}

fn round_trip(s: &ItemStack) -> ItemStack {
    let mut o = Out::new();
    o.item(&Some(net_item(s))).unwrap();
    stack_of(In::new(&o.buf).item().unwrap().expect("an item"))
}

#[test]
fn repair_state_survives_the_item_packet_codec() {
    let st = RepairState { repair_debt: 2_147_483_647, merge_debt: 3_000_000, merge_count: 3 };
    let mut stack = ItemStack::new(278, 1, 17);
    st.write(&mut stack);
    let back = round_trip(&stack);
    assert_eq!(RepairState::read(&back), st);
    // a later operation on the decoded copy, and a second trip
    let mut again = back.copy();
    let mut s2 = RepairState::read(&again);
    s2.add_repair_debt(5);
    s2.write(&mut again);
    assert_eq!(RepairState::read(&round_trip(&again)), s2);
    // an item that never had the history stays tag-free on the wire
    let plain = round_trip(&ItemStack::new(278, 1, 0));
    assert!(plain.nbt.is_none());
    assert_eq!(RepairState::read(&plain), RepairState::default());
}
