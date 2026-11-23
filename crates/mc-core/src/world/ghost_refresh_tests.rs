//! SRV-TICK-PKG2 (5): `refresh_ghost_players` (one walk of the ghosts for all the players of other dimensions) leaves the ghosts as the calls of
//! `refresh_ghost_player`, one per player, did.

use super::*;
use crate::entity::{Entity, MobKind, PlayerEntity};

fn player(w: &mut World, name: &str, nid: i32, x: f64) -> PlayerEntity {
    let mut p = w.new_server_player(name, (0, 64, 0), 0, 0);
    p.base.network_id = nid;
    p.base.x = x;
    p
}

/// A world whose ghosts are: two bodies of the player with network id 1 (one removed: a dead player's), one of 2, one of 3, one of 4 (nobody
/// is told about it) and two pigs.
fn world_with_ghosts() -> World {
    let mut w = World::new(false);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut next = 5000u64;
    let mut bury_player = |w: &mut World, name: &str, nid: i32, removed: bool| {
        let mut p = player(w, name, nid, 1.0);
        p.base.removed = removed;
        next += 1;
        w.bury(next, &Entity::Player(Box::new(p)));
    };
    bury_player(&mut w, "one", 1, false);
    bury_player(&mut w, "one-dead", 1, true);
    bury_player(&mut w, "two", 2, false);
    bury_player(&mut w, "three", 3, false);
    bury_player(&mut w, "four", 4, false);
    for i in 0..2 {
        let m = w.new_animal(MobKind::Pig, 0.5, 64.0, 0.5);
        w.bury(6000 + i, &Entity::PathMob(Box::new(m)));
    }
    w
}

fn state(w: &World) -> Vec<(u64, i32, bool, f64)> {
    let mut v: Vec<_> = w.ghosts.iter().map(|(&id, e)| (id, e.base().network_id, e.base().removed, e.base().x)).collect();
    v.sort_by_key(|t| t.0);
    v
}

#[test]
fn one_walk_gives_the_ghosts_what_one_call_per_player_gave() {
    let mut scratch = World::new(false);
    for cx in -1..=1 {
        for cz in -1..=1 {
            scratch.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    // the players as they are in the other dimensions now (x tells them apart); network id 2 is given twice, then 1 and 3 once each, and 9 has no ghost
    let list: Vec<(i32, Entity)> = [(2, 20.0), (1, 10.0), (2, 21.0), (3, 30.0), (9, 90.0)]
        .iter()
        .map(|&(nid, x)| (nid, Entity::Player(Box::new(player(&mut scratch, "away", nid, x)))))
        .collect();
    let mut one_by_one = world_with_ghosts();
    for (nid, e) in &list {
        one_by_one.refresh_ghost_player(*nid, e);
    }
    let mut together = world_with_ghosts();
    let refs: Vec<(i32, &Entity)> = list.iter().map(|(n, e)| (*n, e)).collect();
    together.refresh_ghost_players(&refs);
    assert_eq!(state(&together), state(&one_by_one));
    // and the walk did change ghosts: the live bodies of 1, 2 and 3 (the later 2 wins), not the dead one, 4 or the pigs
    let after = state(&together);
    let x_of = |id: u64| after.iter().find(|t| t.0 == id).unwrap().3;
    assert_eq!((x_of(5001), x_of(5002), x_of(5003), x_of(5004), x_of(5005)), (10.0, 1.0, 21.0, 30.0, 1.0));
    // nothing to refresh with: nothing changes
    let mut none = world_with_ghosts();
    none.refresh_ghost_players(&[]);
    assert_eq!(state(&none), state(&world_with_ghosts()));
}
