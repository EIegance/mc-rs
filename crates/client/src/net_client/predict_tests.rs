//! `PlayerEntity.interact` / `attack` on the client's own copy of the target (`predict.rs`), against the vanilla methods.

use super::entities::Entities;
use super::predict::synced_type;
use mc_core::chunk::Chunk;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::world::World;
use mc_jvm::JString;
use mc_net::packets::{SyncedEntry, SyncedValue};

const BUCKET: i32 = 325;
const MILK_BUCKET: i32 = 335;
const BOWL: i32 = 281;
const MUSHROOM_STEW: i32 = 282;
const SHEARS: i32 = 359;
const LEAD: i32 = 420;
const NAME_TAG: i32 = 421;
const SADDLE: i32 = 329;
const DYE: i32 = 351;
const GOLDEN_APPLE: i32 = 322;
const SPAWN_EGG: i32 = 383;

fn world() -> World {
    let mut w = World::new(true);
    w.is_multiplayer = true;
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in 0..40 {
        for z in 0..40 {
            w.set_block_with_metadata(x, 3, z, 1, 0, 0);
        }
    }
    w
}

fn body(w: &mut World, creative: bool) -> Box<PlayerEntity> {
    let mut b = crate::survival::make_body(w, "Player", (8, 63, 8), creative);
    b.base.network_id = 1;
    b
}

fn entry(id: i32, value: SyncedValue) -> Option<Vec<Option<SyncedEntry>>> {
    Some(vec![Some(SyncedEntry { type_: synced_type(&value), id, value: Some(value), dirty: true })])
}

fn table() -> Entities {
    let mut e = Entities::new();
    e.own_id = Some(1);
    e
}

fn held(b: &PlayerEntity) -> Option<(i32, i32, i32)> {
    b.inventory.items[b.selected_slot as usize].as_ref().map(|s| (s.id, s.size, s.metadata))
}

fn put(b: &mut PlayerEntity, id: i32, size: i32, meta: i32) {
    let sel = b.selected_slot as usize;
    b.inventory.items[sel] = Some(ItemStack::new(id, size, meta));
}

fn data_byte(e: &Entities, id: i32, idx: i32) -> i32 {
    match e.map[&id].data.get(&idx) {
        Some(SyncedValue::Byte(b)) => *b as i32,
        _ => 0,
    }
}

const AT: (i32, i32, i32) = (8 * 32, 4 * 32, 8 * 32);

#[test]
fn a_bucket_on_a_cow_is_milked_and_the_click_is_taken() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 92, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    put(&mut b, BUCKET, 1, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((MILK_BUCKET, 1, 0)), "the last bucket is replaced");
    // a stack of two: one milk bucket in another slot, one bucket left
    let mut b = body(&mut w, false);
    put(&mut b, BUCKET, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((BUCKET, 1, 0)));
    assert!(b.inventory.items.iter().flatten().any(|s| s.id == MILK_BUCKET), "the milk went into the inventory");
    // creative: not milked, and the empty bucket is used in the air instead
    let mut b = body(&mut w, true);
    put(&mut b, BUCKET, 1, 0);
    assert!(!e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((BUCKET, 1, 0)));
}

#[test]
fn milk_that_does_not_fit_makes_no_item_in_the_clients_world() {
    // CowEntity.interactMob: `if (!inventory.addItem(milk)) player.dropItem(milk)`; the client player's `spawnItem` is empty
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 92, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    for s in b.inventory.items.iter_mut() {
        *s = Some(ItemStack::new(1, 64, 0));
    }
    put(&mut b, BUCKET, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((BUCKET, 1, 0)));
    assert_eq!(w.entities().filter(|x| matches!(x, Entity::Item(i) if i.stack.id == MILK_BUCKET)).count(), 0);
}

#[test]
fn feeding_an_animal_uses_the_item_up_and_starts_a_love_that_shows_hearts() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 90, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    put(&mut b, 391, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((391, 1, 0)));
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert_eq!(m.in_love, 600);
    // in love already: not taken again (the carrot is then used in the air)
    assert!(!e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((391, 1, 0)));
    // the timer counts down on the client's tick and a heart rises every tenth tick
    let mut hearts = 0;
    for _ in 0..100 {
        hearts += e.tick(&mut w).iter().filter(|p| p.name == "heart").count();
    }
    assert_eq!(hearts, 10);
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert_eq!(m.in_love, 500);
    // a data packet (a rebuild) keeps the love
    e.merge(7, &entry(0, SyncedValue::Byte(0)));
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert_eq!(m.in_love, 500);
    // a calf cannot be fed; a creative player keeps the whole stack
    assert!(e.add_mob(8, 90, AT, 0, 0, 0, &entry(12, SyncedValue::Int(-24000))));
    let mut b = body(&mut w, false);
    put(&mut b, 391, 2, 0);
    assert!(!e.predict_interact(&mut w, &mut b, 8));
    assert!(e.add_mob(9, 90, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, true);
    put(&mut b, 391, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 9));
    assert_eq!(held(&b), Some((391, 2, 0)));
}

#[test]
fn shears_on_a_sheep_wear_but_the_click_is_not_taken() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 91, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    put(&mut b, SHEARS, 1, 0);
    assert!(!e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((SHEARS, 1, 1)), "worn by one; the shearing (the wool, the flag) is the server's");
    assert_eq!(data_byte(&e, 7, 16) & 16, 0);
    // a sheared sheep or a lamb: no wear
    assert!(e.add_mob(8, 91, AT, 0, 0, 0, &entry(16, SyncedValue::Byte(16))));
    assert!(e.add_mob(9, 91, AT, 0, 0, 0, &entry(12, SyncedValue::Int(-100))));
    for id in [8, 9] {
        assert!(!e.predict_interact(&mut w, &mut b, id));
    }
    assert_eq!(held(&b), Some((SHEARS, 1, 1)));
}

#[test]
fn a_dye_colours_a_sheep_at_once_and_stays_until_the_server_says_otherwise() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 91, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    // red dye (item damage 1) is colour 14
    put(&mut b, DYE, 3, 1);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((DYE, 2, 1)));
    assert_eq!(data_byte(&e, 7, 16) & 15, 14);
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert!(matches!(m.living.loot, mc_core::entity::Loot::Sheep { color: 14, .. }));
    // the same colour again: used (true) but nothing is spent
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((DYE, 2, 1)));
    // a creative player's stack is whole
    let mut b = body(&mut w, true);
    put(&mut b, DYE, 3, 2);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((DYE, 3, 2)));
    // a pig takes no dye
    assert!(e.add_mob(8, 90, AT, 0, 0, 0, &None));
    assert!(!e.predict_interact(&mut w, &mut b, 8));
}

#[test]
fn a_saddle_goes_on_a_pig_by_click_and_by_blow() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 90, AT, 0, 0, 0, &None));
    assert!(e.add_mob(8, 90, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    put(&mut b, SADDLE, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((SADDLE, 1, 0)));
    assert_eq!(data_byte(&e, 7, 16), 1);
    // already saddled: true, nothing spent
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((SADDLE, 1, 0)));
    // SaddleItem.attack: a blow saddles the other pig, and the last saddle leaves the hand
    e.predict_attack(&mut w, &mut b, 8);
    assert_eq!(data_byte(&e, 8, 16), 1);
    assert_eq!(held(&b), None);
}

#[test]
fn a_name_tag_names_a_mob_and_a_lead_ties_it_and_unties_it() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 91, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    let mut tag = ItemStack::new(NAME_TAG, 2, 0);
    let mut display = mc_core::nbt::NbtCompound::new();
    display.put("Name", mc_core::nbt::Nbt::String(JString::from("Dolly")));
    let mut root = mc_core::nbt::NbtCompound::new();
    root.put("display", mc_core::nbt::Nbt::Compound(display));
    tag.nbt = Some(root);
    let sel = b.selected_slot as usize;
    b.inventory.items[sel] = Some(tag);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b).map(|h| h.1), Some(1));
    let Some(SyncedValue::Str(n)) = e.map[&7].data.get(&10) else { panic!("name") };
    assert_eq!(n.to_string(), "Dolly");
    // a tag without a name is nothing
    put(&mut b, NAME_TAG, 1, 0);
    assert!(!e.predict_interact(&mut w, &mut b, 7));
    // the lead: tied (one lead less), and a second click unties
    put(&mut b, LEAD, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((LEAD, 1, 0)));
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert!(m.living.leashed && m.living.leash_holder_nid == 1);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    let Entity::PathMob(m) = &e.map[&7].entity else { unreachable!() };
    assert!(!m.living.leashed);
    assert_eq!(held(&b), Some((LEAD, 1, 0)), "the lead item comes from the server");
    // no lead on a monster, a creative player keeps the stack
    assert!(e.add_mob(8, 50, AT, 0, 0, 0, &None));
    assert!(!e.predict_interact(&mut w, &mut b, 8));
    let mut b = body(&mut w, true);
    put(&mut b, LEAD, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((LEAD, 2, 0)));
}

#[test]
fn a_bowl_on_a_mooshroom_and_a_golden_apple_on_a_zombie_villager() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 96, AT, 0, 0, 0, &None));
    let mut b = body(&mut w, false);
    put(&mut b, BOWL, 1, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((MUSHROOM_STEW, 1, 0)));
    put(&mut b, BOWL, 3, 0);
    assert!(e.predict_interact(&mut w, &mut b, 7));
    assert_eq!(held(&b), Some((BOWL, 2, 0)));
    assert!(b.inventory.items.iter().flatten().any(|s| s.id == MUSHROOM_STEW));
    // a zombie that is not a weak villager does not take the apple
    assert!(e.add_mob(8, 54, AT, 0, 0, 0, &entry(13, SyncedValue::Byte(1))));
    put(&mut b, GOLDEN_APPLE, 1, 0);
    assert!(!e.predict_interact(&mut w, &mut b, 8));
}

#[test]
fn what_answers_true_is_decided_by_the_class() {
    let mut w = world();
    let mut e = table();
    let mut b = body(&mut w, false);
    put(&mut b, 260, 1, 0);
    assert!(e.add_mob(1, 120, AT, 0, 0, 0, &None));
    assert!(e.add_mob(2, 120, AT, 0, 0, 0, &entry(12, SyncedValue::Int(-100))));
    assert!(e.add_object(3, 1, AT, 0, 0, (0, 0, 0), 0));
    assert!(e.add_object(4, 10, AT, 0, 0, (0, 0, 0), 1));
    assert!(e.add_object(5, 10, AT, 0, 0, (0, 0, 0), 3));
    assert!(e.add_object(6, 71, AT, 0, 0, (0, 0, 0), 0));
    assert!(e.add_mob(8, 91, AT, 0, 0, 0, &None));
    let answers: Vec<bool> = [1, 2, 3, 4, 5, 6, 8].iter().map(|&id| e.predict_interact(&mut w, &mut b, id)).collect();
    // an adult villager (its trades), a calf villager, a boat, a chest cart, a TNT cart, an item frame, a sheep with an apple
    assert_eq!(answers, vec![true, false, true, true, false, true, false]);
    assert_eq!(held(&b), Some((260, 1, 0)), "nothing is spent");
    // a villager takes a spawn egg too (PassiveEntity.interactMob), a calf as well
    put(&mut b, SPAWN_EGG, 1, 0);
    assert!(e.predict_interact(&mut w, &mut b, 2));
}

#[test]
fn a_blow_wears_the_tool_and_a_sprint_ends_on_a_cart() {
    let mut w = world();
    let mut e = table();
    assert!(e.add_mob(7, 91, AT, 0, 0, 0, &None));
    assert!(e.add_object(5, 10, AT, 0, 0, (0, 0, 0), 0));
    let mut b = body(&mut w, false);
    put(&mut b, 267, 1, 0);
    e.predict_attack(&mut w, &mut b, 7);
    assert_eq!(held(&b), Some((267, 1, 1)), "a sword wears by 1");
    put(&mut b, 257, 1, 0);
    e.predict_attack(&mut w, &mut b, 7);
    assert_eq!(held(&b), Some((257, 1, 2)), "a pickaxe by 2");
    put(&mut b, 290, 1, 0);
    e.predict_attack(&mut w, &mut b, 7);
    assert_eq!(held(&b), Some((290, 1, 0)), "a hoe not at all");
    // a mob takes no knockback and the sprint goes on (`takeDamage` is false on a client)
    World::player_set_sprinting(&mut b, true);
    put(&mut b, 267, 1, 0);
    b.base.velocity_x = 1.0;
    e.predict_attack(&mut w, &mut b, 7);
    assert!(b.base.sprinting);
    assert_eq!(b.base.velocity_x, 1.0);
    // a cart answers `takeDamage` with true: knocked back along the yaw, the player's sprint and motion are cut; no wear on a cart
    e.predict_attack(&mut w, &mut b, 5);
    assert!(!b.base.sprinting);
    assert!((b.base.velocity_x - 0.6).abs() < 1e-9);
    let v = e.map[&5].entity.base();
    assert!(v.velocity_y > 0.09 && v.velocity_x.abs() < 1e-6 && (v.velocity_z - 0.5).abs() < 1e-6, "{:?}", (v.velocity_x, v.velocity_y, v.velocity_z));
    assert_eq!(held(&b), Some((267, 1, 1)), "the sword wore once, on the sheep");
    // no sprint, no knockback
    let before = e.map[&5].entity.base().velocity_z;
    e.predict_attack(&mut w, &mut b, 5);
    assert_eq!(e.map[&5].entity.base().velocity_z, before);
    // a creative player's tools do not wear
    let mut b = body(&mut w, true);
    put(&mut b, 267, 1, 0);
    e.predict_attack(&mut w, &mut b, 7);
    assert_eq!(held(&b), Some((267, 1, 0)));
}

/// DESYNC-6: with `bp_cart_stacking` a minecart in hand is used up by a click on a cart that sits on a rail (the server puts a new cart on it);
/// with the switch off, off the rail or in creative nothing is spent.
#[test]
fn a_minecart_in_hand_is_used_up_on_a_cart_on_a_rail_with_the_switch_on() {
    use mc_backports::{Backports, Feature};
    let mut w = world();
    let mut e = table();
    assert!(e.add_object(5, 10, AT, 0, 0, (0, 0, 0), 0));
    let mut b = body(&mut w, false);
    put(&mut b, 328, 3, 0);
    // switch off: a rideable cart is entered, the item stays
    assert!(e.predict_interact(&mut w, &mut b, 5));
    assert_eq!(held(&b), Some((328, 3, 0)));
    w.backports = Backports::none().with(Feature::CartStacking, true);
    // on, but no rail under the cart
    assert!(e.predict_interact(&mut w, &mut b, 5));
    assert_eq!(held(&b), Some((328, 3, 0)));
    w.set_block_with_metadata(8, 4, 8, 66, 0, 0);
    assert!(e.predict_interact(&mut w, &mut b, 5));
    assert_eq!(held(&b), Some((328, 2, 0)));
    // creative keeps the stack
    let mut c = body(&mut w, true);
    put(&mut c, 328, 3, 0);
    assert!(e.predict_interact(&mut w, &mut c, 5));
    assert_eq!(held(&c), Some((328, 3, 0)));
}

/// DESYNC-6: with `bp_leads` a lead in hand is tied to a boat (one used up), the holder's click unties it.
#[test]
fn a_lead_is_used_up_on_a_boat_with_the_switch_on_and_the_holders_click_unties_it() {
    use mc_backports::{Backports, Feature};
    let mut w = world();
    let mut e = table();
    assert!(e.add_object(3, 1, AT, 0, 0, (0, 0, 0), 0));
    let mut b = body(&mut w, false);
    put(&mut b, LEAD, 2, 0);
    assert!(e.predict_interact(&mut w, &mut b, 3));
    assert_eq!(held(&b), Some((LEAD, 2, 0)), "off: 1.6.4's boat has no lead");
    w.backports = Backports::none().with(Feature::Leads, true);
    assert!(e.predict_interact(&mut w, &mut b, 3));
    assert_eq!(held(&b), Some((LEAD, 1, 0)));
    let Some(Entity::Boat(bt)) = e.map.get(&3).map(|r| &r.entity) else { panic!("a boat") };
    assert!(bt.leashed && bt.leash_holder_nid == 1);
    // the holder's click unties it, no lead comes back here (the server gives the drop)
    assert!(e.predict_interact(&mut w, &mut b, 3));
    assert_eq!(held(&b), Some((LEAD, 1, 0)));
    let Some(Entity::Boat(bt)) = e.map.get(&3).map(|r| &r.entity) else { panic!("a boat") };
    assert!(!bt.leashed);
}
