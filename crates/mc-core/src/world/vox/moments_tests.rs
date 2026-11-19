//! VOX alpha 4, A4-2 tests: the show of a level reached or lost (flag set by the dawn evaluation, played the first time a player is within 24 blocks).

use super::walk_tests::{flat, run, spawn, vox_of};
use super::*;
use crate::vox_ext::types::flag;
use crate::vox_ext::VoxVillager;

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("moments", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

fn villager_with(f: i32) -> VoxVillager {
    let mut v = VoxVillager::fresh(-1);
    v.prof = Prof::Farmer;
    v.level = 3;
    v.flags = f;
    v
}

fn statuses(w: &World, status: i8) -> usize {
    w.entity_events.iter().filter(|e| matches!(e, EntityEvent::Status { status: s, .. } if *s == status)).count()
}

fn sounds(w: &World, name: &str) -> usize {
    w.entity_events.iter().filter(|e| matches!(e, EntityEvent::Sound { name: n, .. } if crate::villager_sound::split(n).1 == name)).count()
}

#[test]
fn a_level_up_waits_for_a_player_within_24_blocks_then_bursts_once_with_a_quiet_chime() {
    let mut w = flat(VoxConfig::default());
    let id = spawn(&mut w, 2.5, 2.5, villager_with(flag::LEVEL_UP_SHOW));
    w.log_changes = true;
    // (tick 5000 is day 0, past the dawn: no evaluation clears the flag)
    run(&mut w, 5000, 60);
    assert!(vox_of(&w, id).flags & flag::LEVEL_UP_SHOW != 0 && statuses(&w, 14) == 0, "nobody to see it");
    player(&mut w, 40.5, 2.5);
    run(&mut w, 5060, 60);
    assert!(vox_of(&w, id).flags & flag::LEVEL_UP_SHOW != 0 && statuses(&w, 14) == 0, "a player 38 blocks away is too far");
    player(&mut w, 20.5, 2.5);
    run(&mut w, 5120, 60);
    assert_eq!(vox_of(&w, id).flags & (flag::LEVEL_UP_SHOW | flag::LEVEL_DOWN_SHOW), 0);
    assert_eq!((statuses(&w, 14), statuses(&w, 13)), (3, 0));
    assert_eq!(sounds(&w, "random.orb"), 1);
    run(&mut w, 5180, 100);
    assert_eq!((statuses(&w, 14), sounds(&w, "random.orb")), (3, 1), "once");
}

#[test]
fn a_level_down_frowns_with_a_no_and_moments_off_shows_nothing() {
    let mut w = flat(VoxConfig::default());
    let id = spawn(&mut w, 2.5, 2.5, villager_with(flag::LEVEL_DOWN_SHOW));
    player(&mut w, 8.5, 2.5);
    w.log_changes = true;
    run(&mut w, 5000, 60);
    assert_eq!((statuses(&w, 13), statuses(&w, 14), sounds(&w, "mob.villager.no")), (3, 0, 1));
    assert_eq!(vox_of(&w, id).flags & flag::LEVEL_DOWN_SHOW, 0);
    let mut w = flat(VoxConfig { events_moments: false, ..VoxConfig::default() });
    let id = spawn(&mut w, 2.5, 2.5, villager_with(flag::LEVEL_UP_SHOW));
    player(&mut w, 8.5, 2.5);
    w.log_changes = true;
    run(&mut w, 5000, 60);
    assert_eq!(statuses(&w, 14) + statuses(&w, 13), 0);
    assert!(vox_of(&w, id).flags & flag::LEVEL_UP_SHOW != 0);
}
