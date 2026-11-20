//! `World::tick_sandbox` (P1): the single-player sandbox's world tick holds the player for `tickEntities` as well, so
//! `MobEntity.checkDespawn` works (a squid beyond 128 blocks goes at once). Without players in the list nothing despawns, which
//! is what the sandbox did and why a new world's ocean filled with squid (and every other natural spawn stayed).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_core::world::{ChunkSource, World};

fn squid_at(w: &mut World, x: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Squid, x, 50.0, 0.0);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 50.0, 0.0, 0.0, 0.0);
    assert!(w.add_entity(Entity::PathMob(Box::new(m))));
    *w.entity_order.last().expect("added")
}

/// One sandbox tick of a fresh world with a squid 140 blocks away and one 10 blocks away: whether each is still there.
fn tick_with(players: Vec<(f64, f64, f64)>) -> (bool, bool) {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, false)));
    w.do_mob_spawning = false;
    // (an entity ticks only with the chunks around it loaded: 2 each way)
    for cx in (-2..=2).chain(6..=10) {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    let (far, near) = (squid_at(&mut w, 140.0), squid_at(&mut w, 10.0));
    w.tick_sandbox(players);
    // (`tick_server` ran too: the overworld's clock)
    assert_eq!(w.time, 1, "the world's tick ran");
    let alive = |w: &World, id: u64| w.entity_map.get(&id).is_some_and(|e| !e.base().removed);
    (alive(&w, far), alive(&w, near))
}

#[test]
fn the_sandbox_tick_despawns_mobs_far_from_the_player() {
    assert_eq!(tick_with(Vec::new()), (true, true), "no player: no despawn");
    assert_eq!(tick_with(vec![(0.0, 64.0, 0.0)]), (false, true), "the far squid despawns at once, the near one stays");
}
