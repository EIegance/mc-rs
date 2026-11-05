//! The backports of BP-1 on a world (`bp_ext`): the silk touch drop of a huge mushroom, the tool speeds and the hoe's wear, the death message of a named
//! tamed pet. With the set empty (a world's default) every one of them is 1.6.4's.

use super::*;
use crate::entity::{DamageFlags, Entity, MobKind};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

fn world(b: Backports) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = b;
    w
}

#[test]
fn silk_touch_on_a_huge_mushroom_gives_the_cap_or_the_stem() {
    let on = world(Backports::all());
    let off = world(Backports::none());
    // the cap blocks (99 brown, 100 red) of any look give the all-skin cap, the stem sides and the all-stem the stem
    for (id, meta, want) in [(99, 0, 14), (99, 5, 14), (100, 14, 14), (100, 3, 14), (99, 10, 15), (100, 10, 15), (99, 15, 15)] {
        assert_eq!(on.silk_touch_drop(id, meta), (id, 1, want), "{id}:{meta}");
        assert_eq!(off.silk_touch_drop(id, meta), (id, 1, 0), "1.6.4: damage 0, {id}:{meta}");
    }
    // another switch alone does not change it, and other blocks are untouched
    let other = world(Backports::none().with(Feature::HoeSpeed, true));
    assert_eq!(other.silk_touch_drop(99, 5), (99, 1, 0));
    assert_eq!(on.silk_touch_drop(18, 2), (18, 1, 2));
}

#[test]
fn the_mushroom_items_have_subtypes_only_while_the_switch_is_on() {
    crate::bp_ext::mushroom::set_subtypes(false);
    let vanilla = |id| {
        let p = crate::item::by_id(id).unwrap();
        (p.max_stack_size, p.max_damage, p.has_custom_data)
    };
    let (v99, v100) = (vanilla(99), vanilla(100));
    assert!(!v99.2 && !v100.2);
    crate::bp_ext::mushroom::set_subtypes(true);
    let (o99, o100) = (vanilla(99), vanilla(100));
    crate::bp_ext::mushroom::set_subtypes(false);
    assert_eq!((o99.0, o99.1, o100.0, o100.1), (v99.0, v99.1, v100.0, v100.1), "only the subtype flag differs");
    assert!(o99.2 && o100.2);
    assert!(!vanilla(99).2, "back to 1.6.4's item");
}

#[test]
fn tool_speeds_come_from_the_world_and_the_set_is_empty_by_default() {
    let on = world(Backports::all());
    let off = world(Backports::none());
    // leaves 18, sponge 19, hay 170 for the hoe; the ladder 65 for the axe
    for block in [18, 19, 170] {
        assert_eq!(on.tool_for(292, block), (6.0, false));
        assert_eq!(off.tool_for(292, block), (1.0, false));
    }
    assert_eq!(on.tool_for(293, 18).0, 8.0);
    assert_eq!(on.tool_for(294, 19).0, 12.0);
    assert_eq!(on.tool_for(290, 170).0, 2.0);
    assert_eq!(on.tool_for(258, 65), (6.0, false));
    assert_eq!(off.tool_for(258, 65), (1.0, false));
    // what 1.6.4 had is the same with them on
    assert_eq!(on.tool_for(257, 1), crate::tool_table::tool_for(257, 1));
    assert_eq!(on.tool_for(258, 17), crate::tool_table::tool_for(258, 17));
    assert_eq!(on.tool_for(292, 1), (1.0, false));
}

#[test]
fn a_player_digs_leaves_faster_with_a_hoe_and_the_hoe_wears() {
    let mut on = world(Backports::all());
    let mut off = world(Backports::none());
    let mut speeds = Vec::new();
    for w in [&mut on, &mut off] {
        let mut p = w.new_server_player("digger", (0, 64, 0), 0, 2);
        let sel = p.selected_slot as usize;
        p.inventory.items[sel] = Some(ItemStack::new(292, 1, 0));
        p.base.on_ground = true;
        speeds.push(w.player_mining_speed_of(&p, 18));
        let (used, broken) = w.held_item_mine_block(&mut p, 18);
        let wear = p.inventory.items[sel].as_ref().unwrap().metadata;
        speeds.push(if used { 1.0 } else { 0.0 });
        speeds.push(wear as f32);
        assert!(!broken);
    }
    // iron hoe on leaves: 6 times 1.6.4's hand speed, one damage per leaf block; 1.6.4: neither
    assert_eq!(speeds[0] / speeds[3], 6.0);
    assert_eq!((speeds[1], speeds[2]), (1.0, 1.0));
    assert_eq!((speeds[4], speeds[5]), (0.0, 0.0));
}

fn pet(w: &mut World, kind: MobKind, name: &str, owner: &str, tamed: bool) -> u64 {
    let mut m = w.new_animal(kind, 0.5, 70.0, 0.5);
    m.base.id = 7000;
    if kind == MobKind::Horse {
        let h = m.living.horse.as_mut().unwrap();
        h.set_flag(2, tamed);
        h.owner = owner.to_string();
    } else {
        m.tame.tamed = tamed;
        m.tame.owner = owner.to_string();
    }
    m.living.custom_name = mc_jvm::JString::from(name);
    m.living.health = 3.0;
    // (a baby drops nothing: the test world has no loot state)
    m.living.baby = true;
    w.entity_map.insert(7000, Entity::PathMob(m));
    7000
}

/// Hits the pet with `amount` (a killing blow) the way the world does: the entity out of the map, then back.
fn hit(w: &mut World, id: u64, flags: DamageFlags, attacker: Option<mobs::Attacker>, amount: f32) {
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!("no pet") };
    m.living.damage_flags = flags;
    World::living_take_damage_from(w, &mut m.base, &mut m.living, amount, flags.out_of_world, false, None, attacker);
    w.entity_map.insert(id, Entity::PathMob(m));
    w.tell_pet_owners();
}

fn told(w: &World) -> Vec<(&'static str, &'static str, &'static str, Option<&'static str>)> {
    w.entity_events
        .iter()
        .filter_map(|e| match e {
            EntityEvent::PetDeath { owner, key, name, attacker } => Some((*owner, *key, *name, *attacker)),
            _ => None,
        })
        .collect()
}

fn zombie_attack() -> Option<mobs::Attacker> {
    Some(mobs::Attacker { id: 9000, x: 3.5, y: 70.0, z: 0.5, player: false, living: true, looting: 0 })
}

#[test]
fn a_named_tamed_pet_that_dies_tells_its_owner() {
    for (kind, label) in [(MobKind::Wolf, "wolf"), (MobKind::Ocelot, "cat"), (MobKind::Horse, "horse")] {
        let mut w = world(Backports::all());
        w.log_changes = true;
        w.acting_names.push((9000, "Zombie"));
        let id = pet(&mut w, kind, "Rex", "Alice", true);
        hit(&mut w, id, DamageFlags::default(), zombie_attack(), 50.0);
        assert_eq!(told(&w), [("Alice", "death.attack.mob", "Rex", Some("Zombie"))], "{label}: slain by a zombie");
    }
    // a fire: no attacker in the message
    let mut w = world(Backports::all());
    w.log_changes = true;
    let id = pet(&mut w, MobKind::Wolf, "Rex", "Alice", true);
    hit(&mut w, id, DamageFlags::FIRE, None, 50.0);
    assert_eq!(told(&w), [("Alice", "death.attack.onFire", "Rex", None)]);
}

#[test]
fn an_unnamed_or_untamed_pet_or_the_switch_off_says_nothing() {
    for (b, name, tamed, owner) in [
        (Backports::all(), "", true, "Alice"),
        (Backports::all(), "Rex", false, "Alice"),
        (Backports::all(), "Rex", true, ""),
        (Backports::none(), "Rex", true, "Alice"),
        (Backports::none().with(Feature::HoeSpeed, true), "Rex", true, "Alice"),
    ] {
        let mut w = world(b);
        w.log_changes = true;
        w.acting_names.push((9000, "Zombie"));
        let id = pet(&mut w, MobKind::Wolf, name, owner, tamed);
        hit(&mut w, id, DamageFlags::default(), zombie_attack(), 50.0);
        assert!(told(&w).is_empty(), "{name:?} {tamed} {owner:?}");
        assert!(w.pet_deaths.is_empty(), "nothing is left waiting");
    }
    // a named tamed pet that merely gets hurt tells nobody
    let mut w = world(Backports::all());
    w.log_changes = true;
    let id = pet(&mut w, MobKind::Wolf, "Rex", "Alice", true);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.living.health = 20.0;
    }
    hit(&mut w, id, DamageFlags::default(), None, 1.0);
    assert!(told(&w).is_empty());
}

/// The stonecutter (200, hardness 3.5) and the observer (203, hardness 3.0) are stone to the tools (`Material.rock`): `ItemPickaxe` mines them at its tier
/// speed and `canHarvestBlock` is true for any pickaxe; by hand the speed is 1 at the slow rate (/100) and nothing is harvested. The inverted daylight
/// detector (205) follows the daylight detector (151).
#[test]
fn stonecutter_and_observer_mine_like_stone_with_a_pickaxe() {
    let w0 = world(Backports::all());
    // wood 2, stone 4, iron 6, diamond 8, gold 12 (EnumToolMaterial.efficiency)
    let tiers = [(270, 2.0f32), (274, 4.0), (257, 6.0), (278, 8.0), (285, 12.0)];
    for (block, hardness) in [(200, 3.5f32), (203, 3.0f32)] {
        let mut w = world(Backports::all());
        let mut p = w.new_server_player("miner", (0, 64, 0), 0, 2);
        p.base.on_ground = true;
        let sel = p.selected_slot as usize;
        assert_eq!(crate::block::by_id(block).unwrap().mining_time, hardness);
        for (pick, tier) in tiers {
            p.inventory.items[sel] = Some(ItemStack::new(pick, 1, 0));
            assert_eq!(w0.tool_for(pick, block), (tier, true), "pickaxe {pick} on {block}");
            assert_eq!(w.player_mining_speed_of(&p, block), tier / hardness / 30.0f32, "pickaxe {pick} on {block}");
            assert!(World::player_can_mine_with(p.inventory.items[sel].as_ref(), block));
        }
        // Efficiency III on an iron pickaxe adds 3 * 3 + 1
        let mut eff = ItemStack::new(257, 1, 0);
        crate::enchant::add_enchantment(&mut eff, 32, 3);
        p.inventory.items[sel] = Some(eff);
        assert_eq!(w.player_mining_speed_of(&p, block), (6.0f32 + 10.0f32) / hardness / 30.0f32);
        // by hand: slow and no harvest
        p.inventory.items[sel] = None;
        assert_eq!(w.player_mining_speed_of(&p, block), 1.0f32 / hardness / 100.0f32);
        assert!(!World::player_can_mine_with(None, block));
        // a shovel does not harvest it
        p.inventory.items[sel] = Some(ItemStack::new(256, 1, 0));
        assert!(!World::player_can_mine_with(p.inventory.items[sel].as_ref(), block));
        // the same speed as stone with the same pickaxe
        assert_eq!(w0.tool_for(257, block), crate::tool_table::tool_for(257, 1));
    }
    // the inverted detector digs as the daylight detector does
    assert_eq!(w0.tool_for(258, 205), crate::tool_table::tool_for(258, 151));
    assert_eq!(w0.tool_for(271, 205), crate::tool_table::tool_for(271, 151));
    // the glass blocks and the rose have no tool
    for block in [201, 202, 204] {
        assert_eq!(w0.tool_for(257, block), (1.0, false));
    }
}

#[test]
fn a_bed_digs_at_the_axe_speed_with_the_switch_and_by_hand_without() {
    // hardness 0.2 (1.6.4 and modern); a bed needs no tool to drop: by hand 1 / 0.2 / 30 (6 ticks), a wood axe 2 (3 ticks), an iron axe 6 (1 tick);
    // without the switch an axe is no tool on a bed and digs by hand
    let hardness = crate::block::by_id(26).expect("the bed").mining_time;
    assert_eq!(hardness, 0.2f32);
    for (on, held, tier, ticks) in [
        (true, None, 1.0f32, 6u32),
        (true, Some(271), 2.0, 3),
        (true, Some(258), 6.0, 1),
        (false, None, 1.0, 6),
        (false, Some(271), 1.0, 6),
        (false, Some(258), 1.0, 6),
    ] {
        let mut w = world(if on { Backports::all() } else { Backports::none() });
        let mut p = w.new_server_player("digger", (0, 64, 0), 0, 2);
        p.base.on_ground = true;
        let sel = p.selected_slot as usize;
        p.inventory.items[sel] = held.map(|id| ItemStack::new(id, 1, 0));
        let speed = w.player_mining_speed_of(&p, 26);
        assert_eq!(speed, tier / hardness / 30.0f32, "on {on} held {held:?}");
        assert_eq!((1.0f32 / speed).round() as u32, ticks, "ticks on {on} held {held:?}");
        assert!(World::player_can_mine_with(p.inventory.items[sel].as_ref(), 26), "the bed drops for any hand");
    }
}
