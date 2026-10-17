//! Differential test (P13): more kinds of entity through a nether portal (`portalents`: ScenarioPortalents). A cow, a sheep, a
//! villager, a wolf, a horse, a bat, a mooshroom, an ocelot, a snow golem, an iron golem, a chest minecart with two stacks, a TNT
//! minecart, a furnace minecart and a hopper minecart are made in the overworld portal, which nobody is near: each touches it in its
//! first tick and changes dimension in the next (`Entity.changeDimension`: the old object added to the Nether, placed by the
//! `PortalForcer`, a copy made from its NBT). The entities of both worlds, the Nether's additions and every packet the player in the
//! Nether is sent match the original's (oracle/golden/worldportalents.golden).

mod common;
use common::nether::run_nether;
use mc_core::entity::Entity;

#[test]
fn portalents_matches_oracle() {
    let mut kinds = std::collections::BTreeSet::new();
    let (total, in_nether) = run_nether("worldportalents.golden", 330, &["built", "found", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                if e.base().removed {
                    continue;
                }
                kinds.insert(match e {
                    Entity::PathMob(m) => format!("{:?}", m.kind),
                    Entity::Bat(_) => "Bat".to_string(),
                    Entity::Minecart(m) => format!("cart {}", m.variant),
                    _ => continue,
                });
            }
        });
    });
    eprintln!("portalents: kinds seen in the Nether {kinds:?}");
    for k in ["Cow", "Sheep", "Villager", "Wolf", "Horse", "Bat", "MushroomCow", "Ocelot", "SnowGolem", "IronGolem", "cart 1", "cart 2", "cart 3", "cart 5"] {
        assert!(kinds.contains(k), "no {k} reached the Nether: {kinds:?}");
    }
    eprintln!("portalents: {total} packets in 330 ticks identical ({in_nether} ticks in the Nether)");
}
