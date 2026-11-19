//! ST-6: every mob's vanilla drop table drops what the 1.6.4 code drops, with the mob's Random in the same state afterwards.
use crate::world::*;
use crate::biome_layer::WorldGeneratorType;
use crate::chunk::Chunk;
use crate::entity::{Entity, Loot, MobKind};
use crate::loot::LootRegistry;
use mc_content::loot::{WorldLoot, VANILLA};
use std::sync::Arc;

fn world(overrides: bool) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(7, WorldGeneratorType::Default, false, Arc::new(mc_worldgen_config::GenConfig::default()))));
    w.seed_unpinned(7);
    w.chunks.insert((0, 0), Chunk::empty(0, 0));
    if overrides {
        // every vanilla table as a pack's own table replacing it: the registry path, not the test switch
        let mut wl = WorldLoot::default();
        for (id, _, _) in VANILLA {
            let t = crate::loot::vanilla::build(id).expect("a vanilla table");
            let own = format!("v:{}", id.rsplit('/').next().unwrap());
            wl.replaces.insert(id.to_string(), own.clone());
            wl.tables.insert(own, t);
        }
        let (reg, problems) = LootRegistry::build(&wl);
        assert!(problems.is_empty(), "{problems:?}");
        w.set_loot(Some(Arc::new(reg)));
    }
    w
}

type Drops = (Vec<(i32, i32, i32)>, (i64, f64, bool));

/// The drops (in the order the item entities were made) and the mob's Random afterwards.
fn drops(w: &mut World, loot: Loot, htype: i32, seed: i64, by_player: bool, looting: i32, burning: bool) -> Drops {
    let mut m = w.new_animal(if matches!(loot, Loot::Horse) { MobKind::Horse } else { MobKind::Zombie }, 1.5, 70.0, 1.5);
    m.living.loot = loot;
    if let Some(h) = m.living.horse.as_mut() {
        h.htype = htype;
    }
    m.living.random = mc_jvm::JavaRandom::new(seed);
    m.base.on_fire_timer = if burning { 100 } else { 0 };
    let seen = w.entity_map.values().map(|e| e.base().id).max().unwrap_or(0);
    w.living_drops(&m.base, &m.living, by_player, looting);
    let mut items: Vec<(u64, (i32, i32, i32))> = w
        .entity_map
        .values()
        .filter_map(|e| match e {
            Entity::Item(i) if i.base.id > seen => Some((i.base.id, (i.stack.id, i.stack.size, i.stack.metadata))),
            _ => None,
        })
        .collect();
    items.sort();
    (items.into_iter().map(|i| i.1).collect(), m.living.random.state())
}

#[test]
fn every_mob_table_drops_what_the_1_6_4_code_drops() {
    let kinds = [
        (Loot::Chicken, 0),
        (Loot::Pig { saddled: false }, 0),
        (Loot::Pig { saddled: true }, 0),
        (Loot::Cow, 0),
        (Loot::Sheep { sheared: false, color: 11 }, 0),
        (Loot::Sheep { sheared: true, color: 11 }, 0),
        (Loot::Zombie, 0),
        (Loot::Pigman, 0),
        (Loot::Skeleton, 0),
        (Loot::Creeper, 0),
        (Loot::Spider, 0),
        (Loot::Squid, 0),
        (Loot::Slime { size: 1 }, 0),
        (Loot::Slime { size: 2 }, 0),
        (Loot::MagmaCube { size: 1 }, 0),
        (Loot::MagmaCube { size: 4 }, 0),
        (Loot::Enderman, 0),
        (Loot::Ghast, 0),
        (Loot::Blaze, 0),
        (Loot::WitherSkeleton, 0),
        (Loot::IronGolem, 0),
        (Loot::SnowGolem, 0),
        (Loot::Wither, 0),
        (Loot::Witch, 0),
        (Loot::Horse, 0),
        (Loot::Horse, 1),
        (Loot::Horse, 2),
        (Loot::Horse, 3),
        (Loot::Horse, 4),
    ];
    let (mut vanilla, mut tables) = (world(false), world(true));
    let mut total = 0;
    for (loot, htype) in kinds {
        assert!(crate::loot::vanilla::entity_table_id(&loot).is_some_and(|id| tables.loot_table(id).is_some()), "{loot:?} has a table");
        for seed in 0..60i64 {
            for (by_player, looting, burning) in [(false, 0, false), (true, 0, false), (true, 1, true), (true, 3, false), (false, 2, true)] {
                let s = seed.wrapping_mul(0x2545_F491_4F6C_DD1D).wrapping_add(11);
                let a = drops(&mut vanilla, loot.clone(), htype, s, by_player, looting, burning);
                let b = drops(&mut tables, loot.clone(), htype, s, by_player, looting, burning);
                assert_eq!(a, b, "{loot:?} type {htype} seed {seed} player {by_player} looting {looting} burning {burning}");
                total += a.0.len();
            }
        }
    }
    assert!(total > 2000, "{total} items dropped in all");
}

/// A pack's table replaces the 1.6.4 drops of a mob: here a zombie that always drops two diamonds, one by one, with no draw of its Random.
#[test]
fn a_pack_table_replaces_a_mobs_drops() {
    use mc_content::loot::{Entry, Func, FuncKind, LootTable, Num, Pool};
    let mut e = Entry::item("diamond", 1);
    e.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(2.0), add: false, max_per_looting: 0 }));
    let table = LootTable { kind: "minecraft:entity".into(), replaces: vec!["minecraft:entities/zombie".into()], drop_singly: true, pools: vec![Pool { entries: vec![e], ..Pool::default() }], ..LootTable::default() };
    let mut wl = WorldLoot::default();
    wl.replaces.insert("minecraft:entities/zombie".into(), "p:rich".into());
    wl.tables.insert("p:rich".into(), table);
    let (reg, problems) = LootRegistry::build(&wl);
    assert!(problems.is_empty(), "{problems:?}");
    let mut w = world(false);
    w.set_loot(Some(Arc::new(reg)));
    let (items, state) = drops(&mut w, Loot::Zombie, 0, 99, true, 0, false);
    assert_eq!(items, vec![(264, 1, 0), (264, 1, 0)]);
    assert_eq!(state, mc_jvm::JavaRandom::new(99).state(), "a fixed count draws nothing");
    // a mob the pack does not replace keeps its 1.6.4 drops
    let mut plain = world(false);
    let (a, _) = drops(&mut w, Loot::Creeper, 0, 5, true, 0, false);
    let (b, _) = drops(&mut plain, Loot::Creeper, 0, 5, true, 0, false);
    assert_eq!(a, b);
}

/// A burning pig drops cooked meat through the smelt function, a pig on its own does not.
#[test]
fn the_pig_table_cooks_when_burning() {
    let mut w = world(true);
    let (raw, _) = drops(&mut w, Loot::Pig { saddled: false }, 0, 3, false, 0, false);
    let (cooked, _) = drops(&mut w, Loot::Pig { saddled: false }, 0, 3, false, 0, true);
    assert!(!raw.is_empty() && raw.iter().all(|i| i.0 == 319), "{raw:?}");
    assert_eq!(raw.len(), cooked.len());
    assert!(cooked.iter().all(|i| i.0 == 320), "{cooked:?}");
}

// ---------------------------------------------------------------------------------------------------------------- the rest of a death

use crate::world::mobs::Attacker;
use mc_content::loot::LootTable;

/// What a mob's whole death gives: the item entities in the order they were made, the experience orbs (their amounts), the mob's and the
/// world's Random afterwards, and the damage of the equipment left on the body.
type Death = (Vec<(i32, i32, i32)>, Vec<i32>, (i64, f64, bool), (i64, f64, bool), Vec<Option<i32>>);

#[allow(clippy::too_many_arguments)]
fn death(w: &mut World, kind: MobKind, wither_skeleton: bool, equip: bool, seed: i64, hit: bool, looting: i32, skeleton_killer: bool) -> Death {
    use crate::item::ItemStack;
    let mut m = w.new_animal(kind, 1.5, 70.0, 1.5);
    if wither_skeleton {
        m.living.loot = Loot::WitherSkeleton;
    }
    m.living.random = mc_jvm::JavaRandom::new(seed);
    m.living.player_hit_timer = if hit { 60 } else { 0 };
    if equip {
        // a sword and a helmet that drop by chance (worn down first), leggings that always drop, boots that never do
        m.living.equipment[0] = Some(ItemStack::new(267, 1, 0));
        m.living.drop_chances[0] = 0.5;
        m.living.equipment[4] = Some(ItemStack::new(306, 1, 0));
        m.living.drop_chances[4] = 0.5;
        m.living.equipment[2] = Some(ItemStack::new(300, 1, 0));
        m.living.drop_chances[2] = 2.0;
        m.living.equipment[1] = Some(ItemStack::new(301, 1, 0));
        m.living.drop_chances[1] = 0.0;
    }
    let killer = skeleton_killer.then(|| {
        let sk = w.new_animal(MobKind::Skeleton, 3.5, 70.0, 3.5);
        let id = w.add_entity_id(Entity::PathMob(Box::new(sk))).expect("the skeleton is added");
        Attacker { id, x: 3.5, y: 70.0, z: 3.5, player: false, living: true, looting: 0 }
    });
    let seen = w.entity_map.values().map(|e| e.base().id).max().unwrap_or(0);
    let table = w.mob_table(&m.living);
    // the places of `living_die`: the main drops, the extras, (the status) and the end; later the experience
    w.living_drops(&m.base, &m.living, hit, looting);
    w.living_death_extras(&m.base, &mut m.living, table.as_ref(), hit, looting);
    w.living_death_final(&m.base, &mut m.living, table.as_ref(), killer, hit, looting);
    for _ in 0..20 {
        w.living_tick_post_death_xp(&mut m.base, &mut m.living, true);
    }
    let mut items: Vec<(u64, (i32, i32, i32))> = Vec::new();
    let mut orbs: Vec<(u64, i32)> = Vec::new();
    for e in w.entity_map.values() {
        match e {
            Entity::Item(i) if i.base.id > seen => items.push((i.base.id, (i.stack.id, i.stack.size, i.stack.metadata))),
            Entity::XpOrb(o) if o.base.id > seen => orbs.push((o.base.id, o.xp)),
            _ => {}
        }
    }
    items.sort();
    orbs.sort();
    let worn = m.living.equipment.iter().map(|e| e.as_ref().map(|s| s.metadata)).collect();
    (items.into_iter().map(|i| i.1).collect(), orbs.into_iter().map(|o| o.1).collect(), m.living.random.state(), w.random.state(), worn)
}

/// The must-have: with the vanilla tables (each as a pack's own table replacing it) a mob's whole death - main drops, equipment, rare drop,
/// music disc and experience - is what the 1.6.4 code gives, with the mob's and the world's Random in the same state afterwards.
#[test]
fn the_whole_death_through_the_tables_is_the_1_6_4_death() {
    let kinds = [
        (MobKind::Zombie, false),
        (MobKind::ZombiePigman, false),
        (MobKind::Skeleton, false),
        (MobKind::Skeleton, true),
        (MobKind::Creeper, false),
        (MobKind::Spider, false),
        (MobKind::CaveSpider, false),
        (MobKind::Slime, false),
        (MobKind::MagmaCube, false),
        (MobKind::Enderman, false),
        (MobKind::Ghast, false),
        (MobKind::Blaze, false),
        (MobKind::Witch, false),
        (MobKind::Wither, false),
        (MobKind::Chicken, false),
        (MobKind::Pig, false),
        (MobKind::Cow, false),
        (MobKind::MushroomCow, false),
        (MobKind::Sheep, false),
        (MobKind::Squid, false),
        (MobKind::Horse, false),
        (MobKind::IronGolem, false),
        (MobKind::SnowGolem, false),
    ];
    let (mut vanilla, mut tables) = (world(false), world(true));
    let (mut rare, mut discs, mut orbs_seen, mut worn_seen, mut equipment_seen) = (0, 0, 0, 0, 0);
    for (kind, wither_skeleton) in kinds {
        for seed in 0..80i64 {
            for (equip, hit, looting, skeleton) in [(false, false, 0, false), (false, true, 0, true), (true, true, 0, false), (true, true, 2, true), (true, false, 3, false), (false, true, 3, false)] {
                let s = seed.wrapping_mul(0x2545_F491_4F6C_DD1D).wrapping_add(5);
                let a = death(&mut vanilla, kind, wither_skeleton, equip, s, hit, looting, skeleton);
                let b = death(&mut tables, kind, wither_skeleton, equip, s, hit, looting, skeleton);
                assert_eq!(a, b, "{kind:?} wither skeleton {wither_skeleton} seed {seed} equip {equip} hit {hit} looting {looting} skeleton {skeleton}");
                rare += a.0.iter().filter(|i| matches!(i.0, 265 | 391 | 392 | 266 | 397)).count();
                discs += a.0.iter().filter(|i| (2256..=2267).contains(&i.0)).count();
                equipment_seen += a.0.iter().filter(|i| matches!(i.0, 267 | 306 | 300)).count();
                worn_seen += a.4.iter().flatten().filter(|d| **d > 0).count();
                orbs_seen += a.1.len();
            }
        }
    }
    assert!(rare > 20 && discs > 20 && equipment_seen > 1000 && worn_seen > 100 && orbs_seen > 1000, "rare {rare} discs {discs} equipment {equipment_seen} worn {worn_seen} orbs {orbs_seen}");
}

fn world_with(json: &str, replaces: &str) -> World {
    let table = LootTable::parse(json.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    let mut wl = WorldLoot::default();
    wl.replaces.insert(replaces.into(), "p:mine".into());
    wl.tables.insert("p:mine".into(), table);
    let (reg, problems) = LootRegistry::build(&wl);
    assert!(problems.is_empty(), "{problems:?}");
    let mut w = world(false);
    w.set_loot(Some(Arc::new(reg)));
    w
}

/// A replaced zombie table that has no rare pool drops no iron, carrot or potato, and no equipment; its experience stays the zombie's own.
#[test]
fn a_replaced_zombie_table_without_the_extras_drops_no_iron() {
    let mut w = world_with(
        r#"{"type":"minecraft:entity","drop_singly":true,"pools":[{"entries":[{"type":"minecraft:item","name":"minecraft:diamond"}]}]}"#,
        "minecraft:entities/zombie",
    );
    let mut vanilla = world(false);
    let (mut ours, mut vanilla_rare) = (0, 0);
    for seed in 0..600i64 {
        let (items, orbs, ..) = death(&mut w, MobKind::Zombie, false, true, seed, true, 3, false);
        assert!(items.iter().all(|i| i.0 == 264), "{items:?}");
        ours += items.len();
        assert!(orbs.iter().sum::<i32>() >= 5, "a zombie's own experience: {orbs:?}");
        let (v, ..) = death(&mut vanilla, MobKind::Zombie, false, true, seed, true, 3, false);
        vanilla_rare += v.iter().filter(|i| matches!(i.0, 265 | 391 | 392)).count();
    }
    assert!(vanilla_rare > 5, "the 1.6.4 zombie drops iron now and then ({vanilla_rare})");
    assert_eq!(ours, 600, "one diamond a kill, nothing else");
}

/// A pack can give a mob its own rare drop, experience and music disc.
#[test]
fn a_pack_edits_the_rare_drop_the_experience_and_the_disc() {
    let json = r#"{"type":"minecraft:entity","drop_singly":true,
      "experience": 7,
      "pools":[
        {"stage":"extras","conditions":[{"condition":"minecraft:killed_by_player"},{"condition":"minecraft:rare_drop","bound":1,"threshold":1}],
         "entries":[{"type":"minecraft:item","name":"minecraft:diamond"}]},
        {"stage":"final","conditions":[{"condition":"minecraft:killed_by_skeleton"}],
         "entries":[{"type":"minecraft:item","name":"minecraft:emerald"}]}]}"#;
    let mut w = world_with(json, "minecraft:entities/zombie");
    // always a diamond after a player hit, an emerald when a skeleton killed it; seven experience after a player hit only
    let (items, orbs, ..) = death(&mut w, MobKind::Zombie, false, false, 4, true, 0, false);
    assert_eq!(items, vec![(264, 1, 0)]);
    assert_eq!(orbs.iter().sum::<i32>(), 7);
    let (items, orbs, ..) = death(&mut w, MobKind::Zombie, false, false, 4, false, 0, true);
    assert_eq!(items, vec![(388, 1, 0)]);
    assert!(orbs.is_empty(), "no player hit it: no experience");
    // a mob that table does not cover keeps its 1.6.4 death: the creeper's disc and experience
    let (items, orbs, ..) = death(&mut w, MobKind::Creeper, false, false, 9, true, 0, true);
    assert!(items.iter().any(|i| (2256..=2267).contains(&i.0)));
    assert!(orbs.iter().sum::<i32>() >= 5);
}

/// A table without a final pool takes the creeper's disc away; the experience can follow a slime's size.
#[test]
fn a_creeper_table_without_the_disc_and_a_slime_experience_by_size() {
    let mut w = world_with(r#"{"type":"minecraft:entity","pools":[]}"#, "minecraft:entities/creeper");
    for seed in 0..50i64 {
        let (items, ..) = death(&mut w, MobKind::Creeper, false, false, seed, true, 0, true);
        assert!(items.is_empty(), "{items:?}");
    }
    let mut w = world_with(r#"{"type":"minecraft:entity","experience":{"state":"slime_size"},"pools":[]}"#, "minecraft:entities/slime");
    let (_, orbs, ..) = death(&mut w, MobKind::Slime, false, false, 3, true, 0, false);
    assert!(orbs.iter().sum::<i32>() >= 1);
}
