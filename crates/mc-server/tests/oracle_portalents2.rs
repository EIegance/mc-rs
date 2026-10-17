//! Differential test (P13b): what `oracle_portalents` left out, through a nether portal (`portalents2`: ScenarioPortalents2). A pig with
//! health 0 (a mob in its death throes is not `isAlive()`: only the copy made from its NBT arrives, at the scaled position, and the
//! forcer does not place it), a fishing bobber of the player's with `inPortal` set (no registry key: no copy; the old object is added
//! to the Nether, placed by the forcer, ticks there once with the player as its thrower, and is removed) and a pig pushed into the
//! portal block by a piston's head. The entities of both worlds, the Nether's additions and every packet the player in the Nether is
//! sent match the original's (oracle/golden/worldportalents2.golden).

mod common;
use common::nether::{player_of, run_nether};

#[test]
fn portalents2_matches_oracle() {
    let mut adds: std::collections::BTreeMap<&'static str, usize> = Default::default();
    let mut held_rod = false;
    let mut overworld_bobbers = 0;
    // the portal forcer: the player's arrival builds the Nether portal and finds it; the bobber and the piston's pig are placed from its
    // cache (the dying pig is not placed at all)
    let (total, in_nether) = run_nether("worldportalents2.golden", 250, &["built", "found", "cached", "cached"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for (_, kind) in &w.entity_add_log {
                *adds.entry(kind).or_default() += 1;
            }
        });
        // (the bobber the player cast in the Nether touches its portal by itself and arrives in the overworld the tick after)
        overworld_bobbers = overworld_bobbers.max(run.server.world.entity_add_log.iter().filter(|e| e.1 == "Bobber").count());
        let p = player_of(run);
        held_rod |= p.inventory.items[p.selected_slot as usize].as_ref().is_some_and(|s| s.id == 346);
    });
    eprintln!("portalents2: additions to the Nether by kind {adds:?}, rod held {held_rod}");
    assert!(held_rod, "the player holds the fishing rod");
    // (the one the probe made there, and the one that arrived from the Nether)
    assert_eq!(overworld_bobbers, 2, "the bobber that touched the Nether portal is added to the overworld");
    // the bobber made in the overworld portal (the old object added to the Nether, no copy) and the one made in the Nether
    assert_eq!(adds.get("Bobber"), Some(&2), "bobbers added to the Nether");
    // the dying pig arrives as its copy only; the pig the piston pushed: the old object and its copy
    assert_eq!(adds.get("PathMob"), Some(&3), "pigs added to the Nether");
    eprintln!("portalents2: {total} packets in 250 ticks identical ({in_nether} ticks in the Nether)");
}
