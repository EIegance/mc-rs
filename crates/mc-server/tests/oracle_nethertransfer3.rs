//! Differential test (D228): every other kind of entity through a nether portal (`nethertransfer3`: ScenarioNethertransfer3). A
//! snowball, an ender pearl, a splash potion, an experience bottle, an egg and an arrow fly into the overworld portal (a throwable's
//! ray hits the portal block: `onPortalCollision`, no impact) and an experience orb, a boat, a minecart, a firework rocket and a
//! falling block are made in it. The ones with a base tick change dimension in the tick after they touched it (`Entity.changeDimension`:
//! the old object added to the Nether, placed by the `PortalForcer`, a copy from its NBT, the rest of the old object's tick in the
//! Nether); the entities of both worlds, the Nether's additions and every packet the player is sent match the original's
//! (oracle/golden/worldnethertransfer3.golden).

mod common;
use common::nether::run_nether;
use mc_core::entity::Entity;

#[test]
fn nethertransfer3_matches_oracle() {
    let mut kinds = std::collections::BTreeSet::new();
    let mut portal_blocks = 0;
    let (total, in_nether) = run_nether("worldnethertransfer3.golden", 330, &["built", "found", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached", "cached"], &mut |run, t| {
        // the end portal blocks the probe set in the Nether took themselves away (`EndPortalBlock.onAdded`), as the original's did
        for r in run.records.iter().filter(|r| r.op == "nblock" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let got = run.server.with_nether(|w| w.get_block(r.v(1).i(), r.v(2).i(), r.v(3).i()));
            assert_eq!(got, r.v(4).i(), "tick {t}: the block the end portal block left");
            portal_blocks += 1;
        }
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                if !e.base().removed {
                    kinds.insert(match e {
                        Entity::Thrown(t) => format!("thrown {:?}", t.kind),
                        Entity::Arrow(_) => "arrow".to_string(),
                        Entity::XpOrb(_) => "orb".to_string(),
                        Entity::Boat(_) => "boat".to_string(),
                        Entity::Minecart(_) => "minecart".to_string(),
                        Entity::Firework(_) => "firework".to_string(),
                        Entity::FallingBlock(_) => "falling".to_string(),
                        _ => continue,
                    });
                }
            }
        });
    });
    assert_eq!(portal_blocks, 2);
    eprintln!("nethertransfer3: kinds seen in the Nether {kinds:?}");
    for k in ["thrown Snowball", "thrown EnderPearl", "thrown Potion", "thrown XpBottle", "arrow", "orb", "boat", "minecart", "firework"] {
        assert!(kinds.contains(k), "no {k} reached the Nether: {kinds:?}");
    }
    assert!(!kinds.contains("falling"), "a falling block has no base tick: it stays");
    eprintln!("nethertransfer3: {total} packets in 330 ticks identical ({in_nether} ticks in the Nether)");
}
