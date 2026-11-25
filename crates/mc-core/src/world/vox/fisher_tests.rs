//! VOX fisher tests (`fisher.rs`): the spot on the bank, the walk, the cast and the bobber on the water, the day's catch into the pocket, the fallback to the
//! station without water, the save of the day's catch, two fishermen on two spots, the pocket that is full.

use super::fisher::{day_quota, fish_today, MAX_SPOTS, MIN_REACH};
use super::nbt::{vox_from_nbt, vox_to_nbt};
use super::schedule::count_item;
use super::walk_tests::{at, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::fishing::{self as fx, state};
use crate::vox_ext::types::act;
use crate::vox_ext::{VoxParts, VoxVillager};

const JOB: [i32; 3] = [2, 61, 0];

fn cfg0() -> VoxConfig {
    // (day 0 is a full moon: the plain day here, as in `kids_tests.rs`)
    VoxConfig { schedule_offset: 0, moon_full_watch: false, moon_rest_day: false, ..Default::default() }
}

/// A pond of water sources at y 59..=60 over x 6..=14, z -6..=6 (the flat world's stone dug out); the bank is x 5 (and z -7, z 7, x 15).
fn pond(w: &mut World) {
    for x in 6..=14 {
        for z in -6..=6 {
            for y in 59..=60 {
                put(w, x, y, z, 9, 0);
            }
        }
    }
}

/// A fisherman of `level` with its station at `JOB`, standing at `(x, z)`, `inv` in its pocket.
fn fisher(w: &mut World, level: i32, x: f64, z: f64, inv: Vec<ItemStack>) -> u64 {
    if w.player_ids.is_empty() {
        onlooker(w);
    }
    put(w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Fisherman.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Fisherman;
    v.job = Some(JOB);
    v.locked = true;
    v.level = level;
    v.inventory = inv;
    // (day 0 counts as evaluated: the runs start at 2000, inside the dawn window, and the tests set the report themselves)
    v.eval_day = 0;
    spawn(w, x, z, v)
}

/// Runs tick by tick from `from` until `done` holds (at most `ticks`); the tick it held at.
fn run_until(w: &mut World, from: i64, ticks: i64, mut done: impl FnMut(&World) -> bool) -> Option<i64> {
    for t in from..from + ticks {
        run(w, t, 1);
        if done(w) {
            return Some(t);
        }
    }
    None
}

/// A player far from the pond: with no player at all the entities stop ticking after 1200 calls (`ServerWorld.idleTimeout`).
fn onlooker(w: &mut World) {
    let mut p = w.new_server_player("fisher", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 40.0, 61.0, 40.0, 0.0, 0.0);
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((40.0, 61.0, 40.0));
}

#[test]
fn vox_fisher_finds_the_bank_facing_open_water_and_keeps_its_spots_apart() {
    let mut w = flat(cfg0());
    pond(&mut w);
    let spots = w.vox_fish_scan(JOB);
    assert!(!spots.is_empty() && spots.len() <= MAX_SPOTS, "{spots:?}");
    // the bank nearest the station, facing east over the pond, the surface at 60
    assert_eq!((spots[0].stand, spots[0].dir, spots[0].water_y), ([5, 61, 0], [1, 0], 60), "{spots:?}");
    assert!(spots[0].reach >= MIN_REACH && spots[0].open, "open water in front: {:?}", spots[0]);
    for (i, a) in spots.iter().enumerate() {
        for b in &spots[i + 1..] {
            assert!((a.stand[0] - b.stand[0]).pow(2) + (a.stand[2] - b.stand[2]).pow(2) >= 9, "spots 3 blocks apart: {a:?} {b:?}");
        }
    }
    // a puddle (two cells) is no fishing water, and dry land has none
    let mut puddle = flat(cfg0());
    put(&mut puddle, 6, 60, 0, 9, 0);
    put(&mut puddle, 7, 60, 0, 9, 0);
    assert!(puddle.vox_fish_scan(JOB).is_empty());
    let mut dry = flat(cfg0());
    assert!(dry.vox_fish_scan(JOB).is_empty());
}

#[test]
fn vox_fisher_a_pier_over_the_water_is_a_spot() {
    let mut w = flat(cfg0());
    pond(&mut w);
    // a wall two blocks high round the pond: no bank to stand on
    for z in -6..=6 {
        for x in [5, 15] {
            put(&mut w, x, 61, z, 1, 0);
            put(&mut w, x, 62, z, 1, 0);
        }
    }
    for x in 6..=14 {
        for z in [-7, 7] {
            put(&mut w, x, 61, z, 1, 0);
            put(&mut w, x, 62, z, 1, 0);
        }
    }
    assert!(w.vox_fish_scan(JOB).is_empty(), "walled in");
    // planks at the level above the water (y 61) out over x 6..=7 at z 0: the fisherman stands on them at 62
    for x in 6..=7 {
        put(&mut w, x, 61, 0, 5, 0);
    }
    let spots = w.vox_fish_scan(JOB);
    assert!(spots.iter().any(|s| s.stand == [7, 62, 0] && s.water_y == 60), "the pier's end: {spots:?}");
}

#[test]
fn vox_fisher_walks_to_the_bank_casts_into_the_water_and_brings_in_the_days_catch() {
    let mut w = flat(cfg0());
    w.log_sounds = true;
    pond(&mut w);
    let id = fisher(&mut w, 1, 2.5, 1.5, vec![]);
    let (mut floated, mut on_water, mut faced, mut rod, mut bit) = (false, false, false, false, false);
    let done = run_until(&mut w, 2000, 5000, |w| {
        let v = vox_of(w, id);
        let h = fx::unpack(v.hook);
        if h.state == state::FLOAT {
            floated = true;
            let p = at(w, id);
            let (cx, cz) = ((p.0 + h.off.0).floor() as i32, (p.2 + h.off.2).floor() as i32);
            on_water |= (6..=14).contains(&cx) && (-6..=6).contains(&cz) && (p.1 + h.off.1 - 60.0).abs() < 1.0;
            faced |= v.activity == act::WORK && h.fishing && dist(p, 5.5, 0.5) <= 1.0;
            if let Entity::PathMob(m) = &w.entity_map[&id] {
                rod |= m.living.equipment[0].as_ref().is_some_and(|s| s.id == 346);
            }
        }
        bit |= h.state == state::BITE;
        v.work_day == 0
    });
    let v = vox_of(&w, id);
    assert!(done.is_some(), "the day's catch is in within 5000 ticks: fish {} hook {:?}", fish_today(&v, 0), fx::unpack(v.hook));
    assert!(floated && on_water, "the bobber floated on the pond");
    assert!(faced && rod, "it stood on the bank in the fishing stance with the rod in hand");
    assert!(bit, "a fish bit");
    let quota = day_quota(&cfg0(), 1, 0, JOB, 0);
    assert_eq!(quota, 2);
    assert!((quota..=quota + 1).contains(&fish_today(&v, 0)), "the day's catch (a big one lands one more): {}", fish_today(&v, 0));
    assert!(count_item(&v.inventory, 350) >= quota, "the catch is in the pocket as cooked fish: {:?}", v.inventory);
    assert_eq!(v.hook, 0, "the line is wound up");
    let sound = |n: &str| w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name, .. } if crate::villager_sound::split(name).1 == n));
    assert!(sound("random.bow") && sound("liquid.splash") && sound("random.splash"), "the cast, the bobber landing and the bite are heard");
    // (VOX-SND: the fisher's sounds are the Work slider's, never heard under a plain name)
    assert!(w.heard.iter().all(|e| !matches!(e, EntityEvent::Sound { name: "random.bow" | "liquid.splash" | "random.splash", .. })), "{:?}", w.heard);
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name, .. } if crate::villager_sound::kind_of(name) == Some(crate::villager_sound::Kind::Work))));
    // the catch is in: no more fishing today, it works at its station (where the store takes the catch on)
    let back = run_until(&mut w, done.unwrap() + 1, 600, |w| dist(at(w, id), 2.5, 0.5) <= 4.5 && vox_of(w, id).activity == act::WORK);
    assert!(back.is_some(), "back at the station");
    assert_eq!(fx::unpack(vox_of(&w, id).hook), fx::Hook::default(), "no bobber at the station");
}

#[test]
fn vox_fisher_pushed_aside_leaves_the_bobber_where_it_floats() {
    let mut w = flat(cfg0());
    pond(&mut w);
    let id = fisher(&mut w, 1, 2.5, 1.5, vec![]);
    let floating = |w: &World| fx::unpack(vox_of(w, id).hook).state == state::FLOAT;
    let t = run_until(&mut w, 2000, 4000, floating).expect("the bobber is out");
    let bobber = |w: &World| {
        let (p, h) = (at(w, id), fx::unpack(vox_of(w, id).hook));
        (p.0 + h.off.0, p.2 + h.off.2)
    };
    let before = bobber(&w);
    // another villager shoves him one block along the bank (inside `LEAVE2`: he stays and fishes on)
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let (x, y, z) = (m.base.x, m.base.y, m.base.z);
        m.base.set_position(x, y, z + 1.0);
    }
    run(&mut w, t + 1, 2);
    let h = fx::unpack(vox_of(&w, id).hook);
    assert!(matches!(h.state, state::FLOAT | state::BITE), "still fishing: {h:?}");
    let after = bobber(&w);
    assert!((after.0 - before.0).abs() <= 0.2 && (after.1 - before.1).abs() <= 0.2, "the bobber stays on its water: {before:?} -> {after:?}");
}

#[test]
fn vox_fisher_without_a_spot_works_at_its_station_as_before() {
    let mut w = flat(cfg0());
    let id = fisher(&mut w, 1, 0.5, 0.5, vec![]);
    let mut at_work = false;
    for t in 2000..2600 {
        run(&mut w, t, 1);
        let v = vox_of(&w, id);
        assert_eq!(v.hook, 0, "never a bobber at {t}");
        at_work |= v.activity == act::WORK && dist(at(&w, id), 2.5, 0.5) <= 4.5;
    }
    assert!(at_work, "it works at its station");
    let f = w.vox.as_ref().unwrap().rt.fishing.get(&id).expect("the empty list is remembered");
    assert!(f.spots.is_empty() && f.cur.is_none() && f.day == 0, "{f:?}");
}

#[test]
fn vox_fisher_the_station_makes_up_only_what_the_rod_did_not_catch() {
    // one fish caught with the rod today, then no water (drained): the station's production adds the rest of the day's catch, no more
    let mut w = flat(cfg0());
    let id = fisher(&mut w, 1, 2.5, 0.5, vec![]);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let v = std::sync::Arc::make_mut(m.vil.vox.as_mut().unwrap());
        (v.fish, v.fish_day) = (1, 0);
        v.report = vec![NeedReport { need: Need::RoleBasic, state: NeedState::Met, hint: 0, have: 40, want: 32 }];
    }
    let done = run_until(&mut w, 2000, 1500, |w| vox_of(w, id).work_day == 0);
    assert!(done.is_some(), "the station's work day ran");
    let v = vox_of(&w, id);
    assert_eq!(count_item(&v.inventory, 350), day_quota(&cfg0(), 1, 0, JOB, 0) - 1, "{:?}", v.inventory);
}

#[test]
fn vox_fisher_the_days_catch_survives_a_save_and_the_bobber_does_not() {
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Fisherman;
    (v.fish, v.fish_day) = (3, 7);
    v.hook = fx::pack(state::BITE, true, (3.0, -0.5, 0.0));
    let back = vox_from_nbt(&vox_to_nbt(&v)).expect("reads");
    assert_eq!((back.fish, back.fish_day, back.hook), (3, 7, 0));
    assert_eq!((fish_today(&back, 7), fish_today(&back, 8)), (3, 0), "the count is the day's");
    // none caught: no key is written
    assert!(vox_to_nbt(&VoxVillager::fresh(0)).get("Fish").is_none());
}

#[test]
fn vox_fisher_a_reload_in_the_middle_of_the_fishing_casts_again_and_gives_no_second_catch() {
    let mut w = flat(cfg0());
    pond(&mut w);
    let id = fisher(&mut w, 2, 2.5, 1.5, vec![]);
    let quota = day_quota(&cfg0(), 2, 0, JOB, 0);
    let first = run_until(&mut w, 2000, 4000, |w| fish_today(&vox_of(w, id), 0) >= 1).expect("a first catch");
    // the reload: the record goes through its NBT (the bobber is not saved), the runtime state is gone
    let caught = fish_today(&vox_of(&w, id), 0);
    let back = vox_from_nbt(&vox_to_nbt(&vox_of(&w, id))).expect("reads");
    assert_eq!(back.hook, 0);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.vox = Some(share(back));
    }
    w.vox.as_mut().unwrap().rt.fishing.clear();
    assert_eq!(fish_today(&vox_of(&w, id), 0), caught, "the day's catch so far survives");
    let mut cast_again = false;
    let done = run_until(&mut w, first + 1, 5000, |w| {
        cast_again |= fx::unpack(vox_of(w, id).hook).state == state::FLOAT;
        vox_of(w, id).work_day == 0
    });
    assert!(cast_again, "it walked back to a spot and cast again");
    assert!(done.is_some(), "the day's catch is in");
    let n = fish_today(&vox_of(&w, id), 0);
    assert!((quota..=quota + 1).contains(&n), "one day's catch, not two: {n} of {quota}");
}

#[test]
fn vox_fisher_two_fishermen_take_two_spots() {
    let mut w = flat(cfg0());
    pond(&mut w);
    let a = fisher(&mut w, 1, 2.5, 1.5, vec![]);
    let b = fisher(&mut w, 1, 2.5, -0.5, vec![]);
    run(&mut w, 2000, 400);
    let rt = &w.vox.as_ref().unwrap().rt;
    let stand = |id: u64| rt.fishing.get(&id).and_then(|f| f.cur.and_then(|i| f.spots.get(i))).map(|s| s.stand);
    let (sa, sb) = (stand(a), stand(b));
    assert!(sa.is_some() && sb.is_some() && sa != sb, "{sa:?} {sb:?}");
}

/// VOX places P5: the spot a fisherman uses is its `Shore` place in the table of the places, and it keeps it while the goal is stopped (as `cur` did).
#[test]
fn vox_fisher_places_p5_the_spot_in_use_is_a_shore_place() {
    use super::super::places::Kind;
    let mut w = flat(cfg0());
    pond(&mut w);
    let a = fisher(&mut w, 1, 2.5, 1.5, vec![]);
    let b = fisher(&mut w, 1, 2.5, -0.5, vec![]);
    run(&mut w, 2000, 400);
    let rt = &w.vox.as_ref().unwrap().rt;
    let stand = |id: u64| rt.fishing.get(&id).and_then(|f| f.cur.and_then(|i| f.spots.get(i))).map(|s| s.stand);
    for id in [a, b] {
        assert_eq!(rt.places.slots.held_by(id, Kind::Shore), vec![stand(id).expect("a spot")], "the spot in use is the held place");
    }
    // (a fisherman that has no list any more holds no spot)
    w.vox.as_mut().unwrap().rt.fishing.remove(&a);
    w.place_slot_release(a, Kind::Shore);
    assert!(w.vox.as_ref().unwrap().rt.places.slots.held_by(a, Kind::Shore).is_empty());
    assert_eq!(w.vox.as_ref().unwrap().rt.places.slots.held_by(b, Kind::Shore).len(), 1);
}

#[test]
fn vox_fisher_a_full_pocket_drops_the_catch_at_its_feet() {
    let mut w = flat(cfg0());
    pond(&mut w);
    let slots = w.vox.as_ref().unwrap().cfg.food_inventory_slots;
    let full: Vec<ItemStack> = (0..slots).map(|i| ItemStack::new(1000 + i, 64, 0)).collect();
    let id = fisher(&mut w, 1, 2.5, 1.5, full);
    let done = run_until(&mut w, 2000, 5000, |w| fish_today(&vox_of(w, id), 0) >= 1);
    assert!(done.is_some(), "a catch");
    // (the dropped item joins the world with the tick's spawns)
    run(&mut w, done.unwrap() + 1, 5);
    assert_eq!(count_item(&vox_of(&w, id).inventory, 350), 0, "the pocket had no room");
    let dropped = w.entity_map.values().any(|e| matches!(e, Entity::Item(it) if it.stack.id == 350 && dist((it.base.x, it.base.y, it.base.z), 5.5, 0.5) <= 2.0));
    assert!(dropped, "the fish lies at the fisherman's feet");
}

#[test]
fn vox_fisher_off_with_the_work_package_off() {
    let cfg = VoxConfig { parts: VoxParts { work: false, ..Default::default() }, ..cfg0() };
    let mut w = flat(cfg);
    pond(&mut w);
    let id = fisher(&mut w, 1, 2.5, 1.5, vec![]);
    run(&mut w, 2000, 600);
    assert_eq!(vox_of(&w, id).hook, 0);
    assert!(w.vox.as_ref().unwrap().rt.fishing.is_empty(), "no spot is looked for");
}

#[test]
fn vox_fisher_the_walk_to_the_shore_carries_the_rod_and_the_phase_is_work_class() {
    use super::schedule::{PHASE_FISH, PHASE_WORK};
    assert_eq!(super::show::phase_intent(PHASE_FISH, false, false), crate::vox_ext::types::intent::TO_WORK);
    assert_eq!(super::show::phase_intent(PHASE_FISH, false, true), crate::vox_ext::types::intent::TO_WORK, "rain does not send it to shelter");
    assert_eq!(super::rules::class(PHASE_FISH), super::rules::class(PHASE_WORK));
    assert_eq!(super::rules::commit_ticks(PHASE_FISH, false), 0);
}
