//! ST-6: every mob's vanilla drop table drops what the 1.6.4 code drops, with the mob's Random in the same state afterwards.
use super::*;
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
