//! A player's attributes through `players/NAME.dat` (the save/load audit): the modifiers a status effect put on the attack damage
//! attribute (Strength, Weakness) and the attribute's base are written, read back by the next login, and written again.
//! `read_player` used to leave them in the `LivingBase` a mob uses, so a player who drank Strength and logged out came back with
//! the effect running and no attack bonus (and the next save lost the modifier).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{attribute_value, EffectInstance};
use mc_core::entity_nbt::{read_player, write_player, zero_uuids};
use mc_core::nbt::{Nbt, NbtCompound};

fn attributes(n: &NbtCompound) -> String {
    let mut n = n.copy();
    zero_uuids(&mut n);
    format!("{:?}", n.get("Attributes"))
}

#[test]
fn strength_and_weakness_survive_a_relog() {
    let mut w = mc_core::server::start_with(3, WorldGeneratorType::Default, true).world;
    let spawn = w.spawn_point;
    for (effect, amplifier) in [(5, 1), (18, 0)] {
        let mut p = w.new_server_player("alice", spawn, 16, 0);
        w.player_add_effect(&mut p, EffectInstance { id: effect, duration: 600, amplifier, ambient: false, permanent: false });
        let damage = attribute_value(p.attack_base, &p.attack_mods);
        assert_ne!(damage, 1.0, "effect {effect} changes the attack damage");
        let saved = write_player(&p);
        let mut q = w.new_server_player("alice", spawn, 16, 0);
        read_player(&mut q, &saved).expect("the data reads");
        assert_eq!(attribute_value(q.attack_base, &q.attack_mods), damage, "effect {effect}: the attack damage after the login");
        assert_eq!(attributes(&write_player(&q)), attributes(&saved), "effect {effect}: written again");
    }
}

#[test]
fn the_attack_damage_base_is_kept() {
    let mut w = mc_core::server::start_with(3, WorldGeneratorType::Default, true).world;
    let spawn = w.spawn_point;
    let p = w.new_server_player("alice", spawn, 16, 0);
    let mut saved = write_player(&p);
    // the attribute list of the file with another base for the attack damage
    let Some(Nbt::List(list)) = saved.get_mut("Attributes") else { panic!("attributes") };
    for e in list.elements.iter_mut() {
        if let Nbt::Compound(c) = e {
            if c.get_string("Name").is_some_and(|n| n.to_string() == "generic.attackDamage") {
                c.put("Base", Nbt::Double(4.5));
            }
        }
    }
    let mut q = w.new_server_player("alice", spawn, 16, 0);
    read_player(&mut q, &saved).expect("the data reads");
    assert_eq!(q.attack_base, 4.5);
    assert_eq!(attributes(&write_player(&q)), attributes(&saved));
}
