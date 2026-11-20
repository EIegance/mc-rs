//! `Entity::clone_from` (the entity tick's scratch copy reuses a mob's buffers) gives exactly the state `clone` gives, whatever
//! the scratch held before: the Debug text of every field is compared on live mobs, ticked in a world, with scratch copies
//! of other mobs and of older states (more or fewer goals, modifiers, path nodes than the source).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{AttrMod, Entity, MobKind};
use mc_core::server;

#[test]
fn clone_from_equals_clone_on_ticking_mobs() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    for x in -12..=12 {
        for z in -12..=12 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
        }
    }
    let kinds = [
        MobKind::Zombie,
        MobKind::Wolf,
        MobKind::Pig,
        MobKind::Chicken,
        MobKind::Sheep,
        MobKind::Creeper,
        MobKind::Skeleton,
        MobKind::Spider,
        MobKind::Cow,
        MobKind::Zombie,
    ];
    for (i, kind) in kinds.iter().enumerate() {
        let mut m = world.new_animal(*kind, -8.5 + 2.0 * i as f64, 200.0, 0.5);
        for k in 0..(i % 4) {
            m.living.speed_mods.push(AttrMod { name: mc_jvm::JString(format!("mod {i} {k} with a longer name").encode_utf16().collect()), amount: 0.25, operation: (k % 3) as i32, id: (i as i64, k as i64) });
        }
        world.add_entity_id(Entity::PathMob(Box::new(m))).expect("the mob is added");
    }
    // older states and other mobs as scratch copies
    let mut stale: Vec<Entity> = Vec::new();
    let mut compared = 0;
    for tick in 0..120 {
        world.tick_entities();
        let now: Vec<Entity> = world.entity_map.values().cloned().collect();
        for e in &now {
            let want = format!("{:?}", e.clone());
            for s in stale.iter().filter(|s| std::mem::discriminant(*s) == std::mem::discriminant(e)) {
                let mut got = s.clone();
                got.clone_from(e);
                assert_eq!(format!("{got:?}"), want, "tick {tick}");
                compared += 1;
            }
        }
        if tick % 7 == 0 {
            stale = now;
        } else {
            stale.extend(now.into_iter().take(3));
            stale.truncate(40);
        }
    }
    assert!(compared > 1000, "{compared} comparisons");
}

/// The tick's working copy takes a mob's heavy fields (goals, navigation, attribute modifiers) and leaves the map's entity hollow ones:
/// the copy is exactly the mob, the husk cannot be read, and handing the fields back (a panicking tick) gives the mob whole again.
#[test]
fn the_working_copy_takes_the_heavy_fields_and_hands_them_back() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let mut m = world.new_animal(MobKind::Zombie, 0.5, 200.0, 0.5);
    m.living.speed_mods.push(AttrMod { name: mc_jvm::JString::from("speed"), amount: 0.25, operation: 1, id: (1, 2) });
    m.living.attack_mods.push(AttrMod { name: mc_jvm::JString::from("attack"), amount: 1.5, operation: 0, id: (3, 4) });
    let mut other = world.new_animal(MobKind::Pig, 3.5, 200.0, 0.5);
    other.living.health_mods.push(AttrMod { name: mc_jvm::JString::from("old"), amount: 2.0, operation: 0, id: (5, 6) });
    let want = format!("{m:?}");
    let mut src = m.clone();
    // a scratch copy that held another mob's state
    let mut scratch = m.clone();
    scratch.clone_from(&other);
    scratch.clone_light(&src);
    scratch.exchange_heavy(&mut src);
    assert_eq!(format!("{scratch:?}"), want, "the working copy is the mob");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| src.goals.goals.len())).is_err(), "the husk's goals are not readable");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| src.living.speed_mods.len())).is_err(), "the husk's modifiers are not readable");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| src.nav.speed)).is_err(), "the husk's navigation is not readable");
    // the light fields of the husk are the mob's
    assert_eq!(src.base.x, m.base.x);
    assert_eq!(src.living.health, m.living.health);
    src.exchange_heavy(&mut scratch);
    assert_eq!(format!("{src:?}"), want, "handed back");
}
