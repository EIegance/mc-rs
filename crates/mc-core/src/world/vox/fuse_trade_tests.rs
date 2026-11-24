//! VOX-FUSE-TRADE: a lit creeper fuse within blast range wins over the trade / look-at-customer goals (the stopped branch vox-combat-mustfix found a guard with a
//! customer standing at a lit fuse). Guards step out and come back; an ordinary villager with a customer flees too.

use super::combat_tests::{guard_at, run, village_world, villager_at};
use super::defend_tests::{mob, monster, target_of};
use super::menace_tests::NIGHT;
use super::walk_tests::at;
use super::*;
use crate::entity::Goal;

const FAR: f64 = -20.5;

fn armed(w: &mut World, post: [i32; 3], x: f64, z: f64) -> u64 {
    let g = guard_at(w, post, x, z, 3, None);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        v.duty = crate::vox_ext::types::duty::ON;
        m.living.equipment[0] = Some(ItemStack::new(272, 1, 0));
    }
    g
}

fn hold(w: &mut World, id: u64, x: f64, z: f64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
    }
}

/// The creeper stays lit (the fuse never runs out: the scene is about the step out).
fn lit(w: &mut World, c: u64, x: f64, z: f64) {
    hold(w, c, x, z);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        m.living.creeper_dir = 1;
        m.living.creeper_fuse = Some(5);
    }
}

fn set_customer(w: &mut World, who: u64, customer: Option<u64>) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&who) {
        m.vil.customer = customer;
    }
}

fn goal_active(w: &World, id: u64, f: impl Fn(&Goal) -> bool) -> bool {
    mob(w, id).is_some_and(|m| m.goals.active.iter().any(|&i| f(&m.goals.goals[i].1)))
}

/// A guard with no target, a customer far off (the look-at-customer goal runs, no trade stop): a lit fuse 4 blocks away still sends it out of KEEP_HISS, and when the
/// creeper is gone it is back at its post.
#[test]
fn fusetrade_a_guard_with_a_far_customer_steps_out_of_a_lit_fuse_and_comes_back() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed(&mut w, [2, 61, -4], 0.5, -2.5);
    let far = villager_at(&mut w, FAR, 12.5, false, [-20, 61, 14]);
    set_customer(&mut w, g, Some(far));
    run(&mut w, NIGHT - 20, 20);
    let (cx, cz) = (4.5, -2.5);
    let c = monster(&mut w, MobKind::Creeper, cx, 61.0, cz, false);
    let mut looked = false;
    for t in 0..80 {
        set_customer(&mut w, g, Some(far));
        hold(&mut w, far, FAR, 12.5);
        lit(&mut w, c, cx, cz);
        run(&mut w, NIGHT + t, 1);
        looked |= goal_active(&w, g, |g| matches!(g, Goal::LookAtEntity { class: crate::entity::LookClass::Customer, .. }));
        assert_ne!(target_of(&w, g), Some(c), "a swordsman never takes a creeper");
    }
    assert!(looked, "the look-at-customer goal ran (the scene is the one the goal could pin)");
    let p = at(&w, g);
    let d = (p.0 - cx).hypot(p.2 - cz);
    assert!(d >= super::menace::KEEP_HISS - 0.5, "out of the lit fuse's range with a customer: {d:.1}");
    // the creeper is gone: the guard comes back to where it stood
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&c) {
        m.base.removed = true;
    }
    set_customer(&mut w, g, None);
    run(&mut w, NIGHT + 80, 300);
    let p = at(&w, g);
    assert!((p.0 - cx).hypot(p.2 - cz) < d, "it left the cell the fuse sent it to: {p:?}");
}

/// The same with the customer next to the guard (the trade stop goal runs, within 4 blocks).
#[test]
fn fusetrade_a_guard_with_a_customer_beside_it_steps_out_of_a_lit_fuse() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let g = armed(&mut w, [2, 61, -4], 0.5, -2.5);
    let cu = villager_at(&mut w, -0.5, -2.5, false, [-20, 61, 14]);
    set_customer(&mut w, g, Some(cu));
    run(&mut w, NIGHT - 20, 20);
    let (cx, cz) = (4.5, -2.5);
    let c = monster(&mut w, MobKind::Creeper, cx, 61.0, cz, false);
    let mut stopped = false;
    for t in 0..80 {
        set_customer(&mut w, g, Some(cu));
        hold(&mut w, cu, -0.5, -2.5);
        lit(&mut w, c, cx, cz);
        run(&mut w, NIGHT + t, 1);
        stopped |= goal_active(&w, g, |g| matches!(g, Goal::StopFollowingCustomer));
    }
    assert!(stopped, "the trade stop goal ran");
    let p = at(&w, g);
    let d = (p.0 - cx).hypot(p.2 - cz);
    assert!(d >= super::menace::KEEP_HISS - 0.5, "out of the lit fuse's range beside its customer: {d:.1}");
}

/// An ordinary villager with a customer beside it flees a lit creeper (the trade stop goal does not pin it in the blast).
#[test]
fn fusetrade_a_villager_with_a_customer_flees_a_lit_fuse() {
    let mut w = village_world();
    w.ambient_darkness = 11;
    let v = villager_at(&mut w, 0.5, -2.5, false, [-20, 61, 14]);
    let cu = villager_at(&mut w, -0.5, -2.5, false, [-20, 61, 15]);
    set_customer(&mut w, v, Some(cu));
    run(&mut w, NIGHT - 20, 20);
    let (cx, cz) = (3.5, -2.5);
    let c = monster(&mut w, MobKind::Creeper, cx, 61.0, cz, false);
    for t in 0..80 {
        set_customer(&mut w, v, Some(cu));
        hold(&mut w, cu, -0.5, -2.5);
        lit(&mut w, c, cx, cz);
        run(&mut w, NIGHT + t, 1);
    }
    let p = at(&w, v);
    let d = (p.0 - cx).hypot(p.2 - cz);
    assert!(d >= 7.0, "out of the blast with a customer: {d:.1}");
}
