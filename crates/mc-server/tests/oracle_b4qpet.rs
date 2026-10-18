//! Differential test (B4): a tamed wolf and its owner and the portals
//! (`b4qpet`: ScenarioB4qpet). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qpet.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qpet_matches_oracle() {
    let (mut tamed, mut in_nether, mut sat) = (false, false, false);
    let seen = run_dims("worldb4qpet.golden", 280, &mut |_run, _t| {}, &mut |run, _t| {
        let wolves = |w: &mc_core::world::World| w.entity_map.values().filter_map(|e| match e { mc_core::entity::Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Wolf && !m.base.removed => Some((m.tame.tamed, m.tame.sitting)), _ => None }).collect::<Vec<_>>();
        let ow = wolves(&run.server.world);
        tamed |= ow.iter().any(|w| w.0);
        sat |= ow.iter().any(|w| w.0 && w.1);
        in_nether |= run.server.with_nether(|w| !wolves(w).is_empty());
    });
    eprintln!("b4qpet: tamed {tamed}, sat {sat}, a wolf in the Nether {in_nether}");
    assert!(tamed, "the wolf was never tamed");
    eprintln!("b4qpet: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qpet: {} packets in 280 ticks identical", seen.packets);
}
