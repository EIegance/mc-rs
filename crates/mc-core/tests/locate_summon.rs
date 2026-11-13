//! COMMANDS (`modern_commands`): the core halves of `/locate` and `/summon` that need no server: the Nether's fortress, a world without a chunk
//! source, a tag that does not fit.

use mc_core::entity::Entity;
use mc_core::nbt::{Nbt, NbtCompound};
use mc_core::structure::StartKind;
use mc_core::world::{ChunkSource, World};

fn nether() -> World {
    let mut world = World::new(false);
    world.dimension = -1;
    world.source = Some(Box::new(ChunkSource::new_nether(42)));
    world
}

#[test]
fn the_nether_has_fortresses_and_no_villages() {
    let mut w = nether();
    let f = w.locate_structure(StartKind::Fortress, &[], 0, 0, 100).expect("a fortress within 1600 blocks");
    assert_eq!((f.0 - 8) % 16, 0, "the middle of a chunk: {f:?}");
    assert_eq!(w.locate_structure(StartKind::Fortress, &[], 0, 0, 100), Some(f), "the same answer twice");
    assert!(w.locate_structure(StartKind::Village, &[], 0, 0, 100).is_none());
    assert!(w.locate_structure(StartKind::Stronghold, &[], 0, 0, 100).is_none(), "the Nether knows no stronghold");
    // a radius of 0 chunks looks at the chunk itself only
    let (cx, cz) = (f.0 >> 4, f.2 >> 4);
    assert_eq!(w.locate_structure(StartKind::Fortress, &[], f.0, f.2, 0), Some(f));
    let _ = (cx, cz);
}

#[test]
fn the_overworld_has_no_fortress_and_a_world_without_a_source_finds_nothing() {
    let started = mc_core::server::start_with(5, mc_core::biome_layer::WorldGeneratorType::Default, true);
    let mut w = started.world;
    assert!(w.locate_structure(StartKind::Fortress, &[], 0, 0, 100).is_none());
    let mut bare = World::new(false);
    assert!(bare.locate_structure(StartKind::Village, &[], 0, 0, 10).is_none());
    assert!(bare.locate_biome(&[1], 0, 0, 100).is_none());
}

#[test]
fn a_biome_search_finds_the_cell_it_stands_in_and_respects_the_radius() {
    let started = mc_core::server::start_with(5, mc_core::biome_layer::WorldGeneratorType::Default, true);
    let mut w = started.world;
    let here = w.source.as_mut().unwrap().generator.biome_source.get_noise_biomes(100, -50, 1, 1)[0];
    let at = w.locate_biome(&[here], 400, -200, 8).expect("the cell itself");
    assert!((at.0 - 400).abs() <= 8 && (at.1 + 200).abs() <= 8, "{at:?}");
    // a radius too small for the nearest ocean
    let far = w.locate_biome(&[0], 400, -200, 0);
    if let Some((x, z)) = far {
        assert!((x - 400).abs() <= 4 && (z + 200).abs() <= 4);
    }
    // biome 8 (Hell) is not in the overworld at all
    assert!(w.locate_biome(&[8], 0, 0, 600).is_none());
}

#[test]
fn summon_entity_merges_tags_and_refuses_what_does_not_fit() {
    let started = mc_core::server::start_with(5, mc_core::biome_layer::WorldGeneratorType::Default, true);
    let mut w = started.world;
    let (sx, _, sz) = w.spawn_point;
    let (x, z) = (sx as f64 + 0.5, sz as f64 + 0.5);
    let mut tags = NbtCompound::new();
    tags.put("CustomName", Nbt::String(mc_jvm::JString::from("Rex")));
    // an int Health is converted to what the mob keeps
    tags.put("Health", Nbt::Int(7));
    let id = w.summon_entity("Wolf", x, 90.0, z, &tags).expect("a wolf");
    match &w.entity_map[&id] {
        Entity::PathMob(m) => {
            assert_eq!(m.living.custom_name.to_string_lossy(), "Rex");
            assert_eq!(m.living.health, 7.0);
        }
        other => panic!("{other:?}"),
    }
    assert!(w.summon_entity("Nothing", x, 90.0, z, &NbtCompound::new()).unwrap_err().contains("cannot summon"));
    // a tag of the wrong kind for a field the entity reads
    let mut bad = NbtCompound::new();
    bad.put("OnGround", Nbt::String(mc_jvm::JString::from("yes")));
    assert!(w.summon_entity("Pig", x, 90.0, z, &bad).is_err());
    // a spot in a chunk that is not loaded
    assert!(w.summon_entity("Pig", 20_000_000.5, 90.0, 20_000_000.5, &NbtCompound::new()).unwrap_err().contains("not loaded"));
    // every name of the table makes an entity
    for name in mc_core::world::summon::ENTITY_NAMES {
        assert_eq!(mc_core::world::summon::entity_save_id(name), Some(*name));
        assert_eq!(mc_core::world::summon::entity_save_id(&format!("Minecraft:{}", name.to_uppercase())), Some(*name));
    }
    for (alias, save) in mc_core::world::summon::ENTITY_ALIASES {
        assert_eq!(mc_core::world::summon::entity_save_id(alias), Some(*save), "{alias}");
        assert!(mc_core::world::summon::ENTITY_NAMES.contains(save), "{alias}: {save} is a shown name");
        assert!(!mc_core::world::summon::ENTITY_NAMES.contains(alias), "an alias is never a shown name");
    }
    // every shown name is in the 1.6.4 `EntityList` (`Entities.register` in the reference: the names of its three tables), and no shown name is modern
    const ENTITY_LIST_1_6_4: &[&str] = &[
        "Item", "XPOrb", "LeashKnot", "Painting", "Arrow", "Snowball", "Fireball", "SmallFireball", "ThrownEnderpearl", "EyeOfEnderSignal", "ThrownPotion",
        "ThrownExpBottle", "ItemFrame", "WitherSkull", "PrimedTnt", "FallingSand", "FireworksRocketEntity", "Boat", "MinecartRideable", "MinecartChest",
        "MinecartFurnace", "MinecartTNT", "MinecartHopper", "MinecartSpawner", "Mob", "Monster", "Creeper", "Skeleton", "Spider", "Giant", "Zombie", "Slime",
        "Ghast", "PigZombie", "Enderman", "CaveSpider", "Silverfish", "Blaze", "LavaSlime", "EnderDragon", "WitherBoss", "Bat", "Witch", "Pig", "Sheep", "Cow",
        "Chicken", "Squid", "Wolf", "MushroomCow", "SnowMan", "Ozelot", "VillagerGolem", "EntityHorse", "Villager", "EnderCrystal",
    ];
    for name in mc_core::world::summon::ENTITY_NAMES {
        assert!(ENTITY_LIST_1_6_4.contains(name), "{name} is not an entity of 1.6.4");
    }
    assert!(!mc_core::world::summon::ENTITY_NAMES.iter().any(|n| n.contains('_') && n.chars().all(|c| !c.is_uppercase())));
    assert_eq!(mc_core::world::summon::entity_save_id("PigZombie"), Some("PigZombie"));
    assert_eq!(mc_core::world::summon::entity_save_id("nothing"), None);
}
