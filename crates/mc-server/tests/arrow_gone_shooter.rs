//! An arrow whose shooter is gone (a skeleton that died, despawned or was unloaded while the arrow flew) still hits: vanilla's arrow
//! keeps the shooter object, so the damage source and the knockback use its last position. The port used to panic ("an arrow whose
//! shooter is gone is not ported"; found by the mc_bot soak, D222).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{ArrowEntity, Entity};
use mc_server::Server;

#[test]
fn an_arrow_whose_shooter_is_gone_hits_a_player() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let bob = server.login("bob");
    for _ in 0..100 {
        server.tick();
    }
    let beid = server.net().players[bob].eid;
    let (x, y, z) = match server.world.entity_map.get(&beid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.shape.min_y, p.base.z),
        _ => panic!("the player"),
    };
    // the shooter left the world 5 blocks away
    let skeleton = Entity::PathMob(Box::new(server.world.new_animal(mc_core::entity::MobKind::Skeleton, x + 5.0, y, z)));
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(skeleton, t));
    let ghost = *server.world.entity_map.iter().find(|(_, e)| matches!(e, Entity::PathMob(_))).map(|(k, _)| k).expect("the skeleton");
    server.world.entities_to_remove.push(ghost);
    for _ in 0..2 {
        server.tick();
    }
    assert!(!server.world.entity_map.contains_key(&ghost), "the shooter is gone");
    let mut a = ArrowEntity::new(x, y + 2.5, z, server.world.entity_randoms);
    a.dispense(0.0, -1.0, 0.0, 1.5, 0.0);
    a.shooter = Some(ghost);
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(Entity::Arrow(a), t));
    for _ in 0..10 {
        server.tick();
    }
    let arrows: Vec<(f64, f64, f64, bool)> = server.world.entity_map.values().filter_map(|e| if let Entity::Arrow(a) = e { Some((a.base.x, a.base.y, a.base.z, a.in_ground)) } else { None }).collect();
    match server.world.entity_map.get(&beid) {
        Some(Entity::Player(p)) => assert!(p.living.health < 20.0, "the arrow hit: player at {x} {y} {z}, health {} arrows {:?}", p.living.health, arrows),
        _ => panic!("the player"),
    }
}
