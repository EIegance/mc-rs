//! VOX-FIGHT-POLISH: the post-land review of the combat rebuild (`U:/mcwt/reports/review-combat-rebuild-1124.md`), one test per fix. The board's own rules
//! (#2, #7) are tested in `board.rs`.

use super::combat_tests::{guard_at, parts, run, village_world, zombie_at};
use super::*;

const NIGHT: i64 = 13_000;

/// A guard of level 3 on duty with a sword, at (x, z).
fn armed(w: &mut World, post: [i32; 3], x: f64, z: f64) -> u64 {
    let g = guard_at(w, post, x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = crate::vox_ext::types::duty::ON;
        m.living.equipment[0] = Some(ItemStack::new(272, 1, 0));
    }
    g
}

pub(super) fn creeper_at(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Creeper, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

/// #1: the guards of a quiet village (no monster in its box: on no board) do not rebuild the boards at every pick: at most once a scan period.
#[test]
fn polish_a_quiet_village_rebuilds_no_board_at_every_pick() {
    let mut w = village_world();
    for i in 0..4 {
        armed(&mut w, [-12 + 3 * i, 61, -24], 0.5 + 2.0 * f64::from(i), 0.5, );
    }
    // (a zombie far outside the village: monsters exist, none in the village's box)
    zombie_at(&mut w, 200.5, 0.5);
    run(&mut w, NIGHT, 60);
    let r = w.vox.as_ref().unwrap().rt.combat.refreshes;
    assert!(r <= 7, "4 guards, 60 ticks: at most one refresh a scan period, got {r}");
}

/// #3: a guard never strikes a creeper, whatever is in its hand (the user's rule, 2026-11-21).
#[test]
fn polish_a_guard_never_strikes_a_creeper() {
    let mut w = village_world();
    let g = armed(&mut w, [-12, 61, -24], 0.5, 0.5);
    let c = creeper_at(&mut w, 1.5, 0.5);
    let z = zombie_at(&mut w, -0.5, 0.5);
    let (e, mut l, ..) = parts(&w, g);
    assert!(!w.vox_villager_try_damage(&e, &mut l, c), "no blow on a creeper");
    let hp = |w: &World, id: u64| match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => m.living.health,
        _ => 0.0,
    };
    assert_eq!(hp(&w, c), 20.0);
    assert!(w.vox_villager_try_damage(&e, &mut l, z), "a zombie still takes the blow");
    assert!(hp(&w, z) < 20.0);
}

/// #4: a guard with no target steps out of a lit fuse whatever its schedule goal does (the step out was only at the top of that goal's tick).
#[test]
fn polish_a_guard_without_its_schedule_goal_steps_out_of_a_lit_fuse() {
    let mut w = village_world();
    let g = armed(&mut w, [-12, 61, -24], 0.5, 0.5);
    let c = creeper_at(&mut w, 3.5, 0.5);
    // (the menace scan registers the creeper)
    run(&mut w, NIGHT - NIGHT % 10, 1);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        m.living.creeper_dir = 1;
    }
    let (e, l, _, mut nav, ax) = parts(&w, g);
    nav.path = None;
    assert!(w.vox_fuse_step_out(&e, &l, &mut nav, &ax), "the guard backs off the lit creeper");
    assert!(nav.path.is_some(), "on its way out");
    // (an unlit one: the step out of a fight is for a lit fuse only)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        m.living.creeper_dir = -1;
    }
    let (e, l, _, mut nav, ax) = parts(&w, g);
    assert!(!w.vox_fuse_step_out(&e, &l, &mut nav, &ax));
}

/// #6: boards are no older than a scan period, and the scan clears them when it stops (the guards part switched off live).
#[test]
fn polish_boards_go_when_the_scan_stops() {
    let mut w = village_world();
    let g = armed(&mut w, [-12, 61, -24], 0.5, 0.5);
    zombie_at(&mut w, 10.5, 0.5);
    run(&mut w, NIGHT, 21);
    assert!(w.vox_board_of(g).is_some(), "the guard is on its village's board");
    // (an old board is no board)
    let (at, built) = (w.time, w.vox.as_ref().unwrap().rt.combat.boards_at);
    w.vox.as_mut().unwrap().rt.combat.boards_at = at - super::menace::SCAN_EVERY - 1;
    assert!(w.vox_board_of(g).is_none(), "a stale board");
    w.vox.as_mut().unwrap().rt.combat.boards_at = built;
    w.vox.as_mut().unwrap().rt.menace.off = true;
    run(&mut w, NIGHT + 21, 20);
    assert!(w.vox.as_ref().unwrap().rt.combat.boards.is_empty(), "no scan, no boards");
}

/// #2: a bow guard the board pulls to a creeper beyond its detection range (user 2026-11-23: the nearest bow guard at any distance) takes it once and keeps it
/// (it was taken and dropped every 3 ticks, a path search each time).
#[test]
fn polish_a_bow_guard_pulled_beyond_its_range_keeps_the_creeper() {
    use super::fletcher::{ARROW, BOW};
    let mut w = village_world();
    let post = [-30, 61, -24];
    let g = armed(&mut w, post, -30.5, 0.5);
    {
        let v = w.vox.as_mut().unwrap();
        v.store_put(post, Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
        v.store_put(post, Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
    }
    let c = creeper_at(&mut w, 15.5, 0.5);
    run(&mut w, NIGHT, 40);
    let tgt = |w: &World| match w.entity_map.get(&g) {
        Some(Entity::PathMob(m)) => m.mob.attack_target,
        _ => None,
    };
    let s0 = w.vox.as_ref().unwrap().rt.combat.searches;
    let mut kept = 0;
    for t in 40..100 {
        run(&mut w, NIGHT + t, 1);
        kept += i32::from(tgt(&w) == Some(c));
    }
    let s = w.vox.as_ref().unwrap().rt.combat.searches - s0;
    assert!(kept >= 58, "the creeper stays its target: {kept} of 60 ticks");
    assert!(s <= 2, "no search loop: {s} searches in 60 ticks");
}

/// Audit 1124 M2: a bow guard that has lost its kit (out of arrows, off duty) lets its creeper target go at once: a creeper never gets the sword.
#[test]
fn polish_a_guard_out_of_arrows_drops_its_creeper_target() {
    let mut w = village_world();
    let g = armed(&mut w, [-12, 61, -24], 0.5, 0.5);
    let c = creeper_at(&mut w, 8.5, 0.5);
    let set_kit = |w: &mut World, on: bool| {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
            let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
            if on {
                v.flags |= crate::vox_ext::types::flag::ARCHER;
            } else {
                v.flags &= !crate::vox_ext::types::flag::ARCHER;
            }
            m.mob.attack_target = Some(c);
        }
    };
    let keep = |w: &mut World| {
        let (e, mut l, m, nav, ax) = parts(w, g);
        let mut blind = 0;
        w.vox_guard_target_keep(&e, &mut l, &m, &nav, &ax, &mut blind)
    };
    w.time = NIGHT;
    set_kit(&mut w, true);
    assert!(keep(&mut w), "with the kit it keeps the creeper (a bow target)");
    // the arrows run out: the flag goes, the next check drops it
    set_kit(&mut w, false);
    assert!(!keep(&mut w), "no kit: the creeper target goes");
}
