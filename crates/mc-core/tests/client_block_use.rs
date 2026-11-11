//! INTERACT-AUDIT (2026-10-24, `check_interact_audit.py` `hand_door_wood`, `hand_gate`, `hand_trapdoor`, `hand_repeater`, `hand_comparator`,
//! `tool_flower_pot`): `ClientPlayerInteractionManager.useBlock` runs the clicked block's own `use` on the client's world before the packet goes
//! out. The blocks whose `use` has no `isMultiplayer` guard change at once (the original's client shows a door open the tick it is clicked); the
//! guarded ones (lever, note block, containers, bed, cauldron, jukebox, fence) answer true and change nothing.

use mc_core::chunk::Chunk;
use mc_core::entity::PlayerEntity;
use mc_core::item::ItemStack;
use mc_core::world::World;

fn client() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    let b = w.new_server_player("t", (6, 64, 8), 0, 0);
    (w, b)
}

fn set(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    w.set_block_with_metadata(x, y, z, id, meta, 3);
}

#[test]
fn a_wooden_door_trapdoor_and_gate_flip_at_once_an_iron_door_does_not() {
    let (mut w, mut b) = client();
    set(&mut w, 8, 64, 8, 64, 0);
    set(&mut w, 8, 65, 8, 64, 8);
    w.client_block_use(8, 65, 8, 0.0, &mut b);
    assert_eq!((w.get_block_metadata(8, 64, 8), w.get_block_metadata(8, 65, 8)), (4, 8), "the upper half's click flips the lower half");
    w.client_block_use(8, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(8, 64, 8), 0);
    set(&mut w, 10, 64, 8, 71, 0);
    set(&mut w, 10, 65, 8, 71, 8);
    w.client_block_use(10, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(10, 64, 8), 0, "IronDoor: use answers true and does nothing");
    set(&mut w, 12, 64, 8, 96, 3);
    w.client_block_use(12, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(12, 64, 8), 7);
    set(&mut w, 14, 64, 8, 107, 0);
    w.client_block_use(14, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(14, 64, 8) & 4, 4);
    w.client_block_use(14, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(14, 64, 8) & 4, 0);
    assert!(w.heard.is_empty(), "the six-argument playSound is silent in a client's world");
}

#[test]
fn the_guarded_uses_change_nothing_on_the_client() {
    let (mut w, mut b) = client();
    // lever (meta 5: on the floor), note block, chest, cauldron
    set(&mut w, 8, 64, 8, 69, 5);
    set(&mut w, 9, 64, 8, 25, 0);
    set(&mut w, 10, 64, 8, 54, 2);
    set(&mut w, 11, 64, 8, 118, 0);
    for x in 8..=11 {
        let before = (w.get_block(x, 64, 8), w.get_block_metadata(x, 64, 8));
        w.client_block_use(x, 64, 8, 0.0, &mut b);
        assert_eq!((w.get_block(x, 64, 8), w.get_block_metadata(x, 64, 8)), before, "block at x {x}");
    }
}

#[test]
fn a_button_a_repeater_and_a_comparator_go_on_at_once() {
    let (mut w, mut b) = client();
    set(&mut w, 8, 64, 8, 1, 0);
    set(&mut w, 7, 64, 8, 77, 1);
    w.client_block_use(7, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(7, 64, 8), 9, "pressed");
    w.client_block_use(7, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(7, 64, 8), 9, "a pressed button stays");
    set(&mut w, 10, 64, 8, 93, 1);
    for want in [5, 9, 13, 1] {
        w.client_block_use(10, 64, 8, 0.0, &mut b);
        assert_eq!(w.get_block_metadata(10, 64, 8), want);
    }
    set(&mut w, 12, 64, 8, 149, 0);
    w.client_block_use(12, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block_metadata(12, 64, 8) & 4, 4, "subtract mode");
}

#[test]
fn tnt_with_flint_and_steel_goes_at_once_and_wears_the_flint() {
    let (mut w, mut b) = client();
    set(&mut w, 8, 64, 8, 46, 0);
    let sel = b.selected_slot as usize;
    b.inventory.items[sel] = Some(ItemStack::new(259, 1, 0));
    w.client_block_use(8, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block(8, 64, 8), 0, "the block is removed (the primed entity is the server's)");
    assert_eq!(b.inventory.items[sel].as_ref().map(|s| (s.id, s.metadata)), Some((259, 1)));
    assert_eq!(w.entities().count(), 0);
    // anything else in hand: nothing happens (the click falls through to the block item / the air use)
    set(&mut w, 10, 64, 8, 46, 0);
    b.inventory.items[sel] = Some(ItemStack::new(280, 1, 0));
    w.client_block_use(10, 64, 8, 0.0, &mut b);
    assert_eq!(w.get_block(10, 64, 8), 46);
}

#[test]
fn a_cake_feeds_only_a_hungry_player_and_a_pot_takes_one_plant() {
    let (mut w, mut b) = client();
    set(&mut w, 8, 64, 8, 92, 0);
    w.client_block_use(8, 64, 8, 0.0, &mut b);
    assert_eq!((b.food_level, w.get_block_metadata(8, 64, 8)), (20, 0), "a full player eats nothing");
    b.food_level = 10;
    w.client_block_use(8, 64, 8, 0.0, &mut b);
    assert_eq!((b.food_level, w.get_block_metadata(8, 64, 8)), (12, 1));
    // the flower pot: a poppy (38) goes in, one less in the hand; a full pot and a creative player's hand keep theirs
    set(&mut w, 10, 64, 8, 140, 0);
    let sel = b.selected_slot as usize;
    b.inventory.items[sel] = Some(ItemStack::new(38, 3, 0));
    w.client_block_use(10, 64, 8, 0.0, &mut b);
    assert_eq!((w.get_block_metadata(10, 64, 8), b.inventory.items[sel].as_ref().map(|s| s.size)), (1, Some(2)));
    w.client_block_use(10, 64, 8, 0.0, &mut b);
    assert_eq!(b.inventory.items[sel].as_ref().map(|s| s.size), Some(2), "a filled pot takes nothing");
    set(&mut w, 12, 64, 8, 140, 0);
    b.abilities.creative_mode = true;
    w.client_block_use(12, 64, 8, 0.0, &mut b);
    assert_eq!((w.get_block_metadata(12, 64, 8), b.inventory.items[sel].as_ref().map(|s| s.size)), (1, Some(2)));
}

/// The extension `modern-trapdoors`: the client's world predicts the placement the server decides (no ghost block): the check that lets the
/// click out and the `useOn` on its own world agree with the server's rule; with the option off both are vanilla's (the top face refuses).
#[test]
fn a_client_predicts_modern_trapdoors_like_the_server_and_vanilla_when_off() {
    for modern in [true, false] {
        let (mut w, mut b) = client();
        w.modern_trapdoors = modern;
        b.base.yaw = 180.0;
        let trap = ItemStack::new(96, 5, 0);
        // the top face of the stone floor (y 63 is its top layer): the cell above is y 64
        assert_eq!(w.client_block_item_on_place(&trap, 8, 63, 8, 1, &[]), modern, "the check for the top face");
        let mut st = trap.clone();
        w.client_item_use_on(&mut b, &mut st, 8, 63, 8, 1, (0.5, 1.0, 0.5), &[], &[], &[]);
        if modern {
            assert_eq!((w.get_block(8, 64, 8), w.get_block_metadata(8, 64, 8)), (96, 1), "bottom half, hinge on the far side from a player looking along -z");
            assert_eq!(st.size, 4);
        } else {
            assert_eq!(w.get_block(8, 64, 8), 0);
            assert_eq!(st.size, 5);
        }
    }
}
