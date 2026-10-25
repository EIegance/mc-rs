//! INTERACT-AUDIT (2026-10-24, `check_interact_audit.py` `tool_map_block`, `tool_map_air`): `EmptyMapItem.startUsing` also runs on the CLIENT's
//! world (`ClientPlayerInteractionManager.useItem` stores the stack it hands back), so the filled map is in the hand the tick of the click and the
//! hand dips once; the server's slot packet then brings the same map. The server's `useItem` puts a creative player's old size and damage back,
//! the client's does not.

use mc_core::item::ItemStack;
use mc_core::world::World;

fn client() -> (World, mc_core::entity::PlayerEntity) {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    let b = w.new_server_player("t", (6, 64, 8), 0, 0);
    (w, b)
}

#[test]
fn the_last_empty_map_becomes_a_filled_map_numbered_by_the_clients_own_count() {
    let (mut w, mut b) = client();
    b.inventory.items[0] = Some(ItemStack::new(395, 1, 0));
    assert!(w.client_use_empty_map(&mut b));
    let held = b.inventory.items[0].as_ref().expect("the filled map");
    assert_eq!((held.id, held.size, held.metadata), (358, 1, 0));
    // a second map of the client gets the next number
    b.inventory.items[0] = Some(ItemStack::new(395, 1, 0));
    w.client_use_empty_map(&mut b);
    assert_eq!(b.inventory.items[0].as_ref().map(|s| s.metadata), Some(1));
}

#[test]
fn a_stack_of_empty_maps_loses_one_and_the_filled_map_goes_to_another_slot() {
    let (mut w, mut b) = client();
    b.inventory.items[0] = Some(ItemStack::new(395, 3, 0));
    assert!(w.client_use_empty_map(&mut b));
    assert_eq!(b.inventory.items[0].as_ref().map(|s| (s.id, s.size)), Some((395, 2)));
    let filled = b.inventory.items.iter().flatten().find(|s| s.id == 358).expect("the map was added");
    assert_eq!((filled.size, filled.metadata), (1, 0));
}

#[test]
fn a_creative_client_does_not_get_the_servers_restored_size() {
    let (mut w, mut b) = client();
    b.abilities.creative_mode = true;
    b.inventory.items[0] = Some(ItemStack::new(395, 3, 0));
    w.client_use_empty_map(&mut b);
    // (the server's `useItem` would put the size 3 back; the client keeps what `startUsing` left)
    assert_eq!(b.inventory.items[0].as_ref().map(|s| (s.id, s.size)), Some((395, 2)));
}
