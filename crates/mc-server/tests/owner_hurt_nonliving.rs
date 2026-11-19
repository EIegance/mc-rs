//! `LivingEntity.setLastAttackedMob(entity)` keeps only a `LivingEntity`: a player punching a boat, a minecart or a fireball
//! (or a crystal, a dragon part) leaves the last attacked mob null. The port used to store the entity's id, and the owner's tamed
//! wolf (`OwnerHurtGoal`) then panicked ("an alive target has a body") within a few ticks of the punch.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_server::Server;

#[test]
fn a_tamed_wolf_ignores_its_owner_punching_a_non_living_entity() {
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
    let mut wolf = server.world.new_animal(MobKind::Wolf, x + 2.0, y, z + 2.0);
    wolf.tame.tamed = true;
    wolf.tame.owner = "bob".into();
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(Entity::PathMob(Box::new(wolf)), t));
    for kind in 0..3 {
        // a boat, a minecart and a fireball: none is a LivingEntity
        let target = match kind {
            0 => server.world.new_boat(x + 1.0, y, z),
            1 => server.world.new_minecart(0, x + 1.0, y, z),
            _ => {
                let mut f = mc_core::entity::FireballEntity::new(false, server.world.entity_randoms);
                f.base.set_position(x + 1.0, y + 1.0, z);
                Entity::Fireball(f)
            }
        };
        let target_id = server.world.add_entity_id(target).expect("the target is added");
        for _ in 0..3 {
            server.tick();
        }
        // the owner punches it, then the wolf's goals run
        mc_server::handler::with_player(&mut server.world, beid, |w, p| w.player_attack(p, target_id));
        match server.world.entity_map.get(&beid) {
            Some(Entity::Player(p)) => {
                assert_eq!(p.living.last_attacked_mob, None, "kind {kind} is not a LivingEntity: the last attacked mob is null");
                assert!(p.living.last_attack_time > 0, "the time is still set");
            }
            _ => panic!("the player"),
        }
        for _ in 0..40 {
            server.tick();
        }
    }
}
