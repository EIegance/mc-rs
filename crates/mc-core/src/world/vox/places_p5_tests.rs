//! VOX places P5 tests: the counted places (`places_slots.rs`) behave like the three maps they replaced: one farmer per field cell with a claim that runs out, one fisherman per
//! spot while it is in the world, at most `PLAY_CAP` children per place and hop. Nothing of the seat service moves (a field claim leaves the bell seat alone).

use super::super::places::{AnchorKey, Claim, Kind, Prio};
use super::super::places_slots::{SlotKey, FIELD_TICKS};
use super::big_tests::{bell, cfg0, villager};
use super::super::walk_tests::flat;
use super::*;
use crate::vox_ext::kids::PLAY_CAP;

fn key(kind: Kind, at: [i32; 3], epoch: u64) -> SlotKey {
    SlotKey { kind, at, epoch }
}

#[test]
fn field_one_farmer_per_cell_the_claim_runs_out_and_a_release_frees_it() {
    let mut w = flat(cfg0());
    let (a, b) = (villager(&mut w, 1.5, 1.5, Prof::Farmer), villager(&mut w, 3.5, 1.5, Prof::Farmer));
    let cell = key(Kind::Field, [5, 60, 5], 0);
    assert!(w.place_slot_claim(a, cell, 1));
    assert!(!w.place_slot_claim(b, cell, 1), "the cell is taken");
    assert!(w.place_slot_claim(a, cell, 1), "the owner renews its claim");
    w.place_slot_release(a, Kind::Field);
    assert!(w.place_slot_claim(b, cell, 1), "freed by the release");
    // (the claim runs out without a release, also when the owner is still in the world)
    assert!(!w.place_slot_claim(a, cell, 1));
    w.time += FIELD_TICKS - 1;
    assert!(!w.place_slot_claim(a, cell, 1), "one tick short of the end");
    w.time += 1;
    assert!(w.place_slot_claim(a, cell, 1), "ran out: the other farmer takes it");
}

#[test]
fn field_a_farmer_holds_one_cell_at_a_time_and_release_at_names_the_cell() {
    let mut w = flat(cfg0());
    let a = villager(&mut w, 1.5, 1.5, Prof::Farmer);
    let (c1, c2) = (key(Kind::Field, [5, 60, 5], 0), key(Kind::Field, [6, 60, 5], 0));
    assert!(w.place_slot_claim(a, c1, 1));
    assert!(w.place_slot_claim(a, c2, 1));
    let slots = &w.vox.as_ref().unwrap().rt.places.slots;
    assert_eq!(slots.held_by(a, Kind::Field), vec![[6, 60, 5]]);
    // (letting go of the cell it left changes nothing)
    w.place_slot_release_at(a, c1);
    assert_eq!(w.vox.as_ref().unwrap().rt.places.slots.held_by(a, Kind::Field), vec![[6, 60, 5]]);
    w.place_slot_release_at(a, c2);
    assert!(w.vox.as_ref().unwrap().rt.places.slots.held_by(a, Kind::Field).is_empty());
    assert!(w.vox.as_ref().unwrap().rt.places.slots.is_empty(), "an empty place is not kept");
}

#[test]
fn field_claim_leaves_the_bell_seat_alone() {
    let mut w = flat(cfg0());
    bell(&mut w);
    let a = villager(&mut w, 1.5, 1.5, Prof::Farmer);
    let heart = AnchorKey { kind: Kind::Ring, at: [0, 61, 0] };
    let before = w.place_claim(super::super::plaza::plaza_key([0, 61, 0]), a, heart, Prio::Social, 0, 0);
    assert!(matches!(before, Claim::Seat { .. }), "{before:?}");
    assert!(w.place_slot_claim(a, key(Kind::Field, [5, 60, 5], 0), 1));
    assert!(matches!(w.place_of(a), Some((k, Claim::Seat { .. })) if k.kind == Kind::Ring), "the seat is still held");
}

#[test]
fn shore_is_held_while_the_fisherman_is_in_the_world_and_not_by_a_gone_one() {
    let mut w = flat(cfg0());
    let (a, b) = (villager(&mut w, 1.5, 1.5, Prof::Fisherman), villager(&mut w, 3.5, 1.5, Prof::Fisherman));
    let spot = key(Kind::Shore, [5, 60, 0], 0);
    assert!(w.place_slot_claim(a, spot, 1));
    assert!(w.place_slot_held(b, spot) && !w.place_slot_held(a, spot), "held by the other one only");
    assert_eq!(w.place_slots_held_by_others(b, Kind::Shore), vec![[5, 60, 0]]);
    assert!(w.place_slots_held_by_others(a, Kind::Shore).is_empty());
    // (no ticks pass: a fishing spot has no time limit)
    w.time += 100_000;
    assert!(w.place_slot_held(b, spot));
    // (a fisherman that is not in the world holds nothing: its spot is free for the next one)
    let gone = key(Kind::Shore, [9, 60, 0], 0);
    assert!(w.place_slot_claim(777_777, gone, 1));
    assert!(!w.place_slot_held(b, gone));
    assert!(w.place_slots_held_by_others(b, Kind::Shore).contains(&[5, 60, 0]) && !w.place_slots_held_by_others(b, Kind::Shore).contains(&[9, 60, 0]));
    assert!(w.place_slot_claim(b, gone, 1));
}

#[test]
fn play_at_most_eight_per_place_and_hop_each_child_counts_once() {
    let mut w = flat(cfg0());
    let place = |epoch| key(Kind::Play, [3, 60, 3], epoch);
    for i in 0..u64::from(PLAY_CAP) {
        // (children that are not in the world count too, as the old count did)
        assert!(w.place_slot_claim(900_000 + i, place(7), PLAY_CAP), "child {i}");
    }
    assert!(!w.place_slot_claim(900_100, place(7), PLAY_CAP), "the ninth wanders");
    assert!(w.place_slot_claim(900_003, place(7), PLAY_CAP), "a child that has a place keeps it");
    assert!(w.place_slot_claim(900_100, place(8), PLAY_CAP), "the next hop is a fresh count");
    assert!(w.place_slot_claim(900_100, key(Kind::Play, [9, 60, 3], 7), PLAY_CAP), "another place of the same hop");
}

#[test]
fn slots_without_vox_answer_like_the_old_maps() {
    let mut w = World::new(true);
    assert!(w.vox.is_none());
    assert!(w.place_slot_claim(1, key(Kind::Field, [0, 60, 0], 0), 1), "no vox: a farm claim is granted (the old map's early return)");
    assert!(!w.place_slot_held(1, key(Kind::Shore, [0, 60, 0], 0)));
    assert!(w.place_slots_held_by_others(1, Kind::Shore).is_empty());
    w.place_slot_release(1, Kind::Field);
}

#[test]
fn slots_are_pruned_when_the_table_grows_and_runs_out_claims_go() {
    let mut w = flat(cfg0());
    let a = villager(&mut w, 1.5, 1.5, Prof::Farmer);
    for i in 0..600u64 {
        // (one farmer per cell: each claim is by another id, so none is released by its owner's next claim)
        w.place_slot_claim(10_000 + i, key(Kind::Field, [i as i32, 60, 9], 0), 1);
    }
    assert!(w.vox.as_ref().unwrap().rt.places.slots.len() >= 600);
    w.time += FIELD_TICKS + 1;
    w.place_slot_claim(a, key(Kind::Field, [0, 60, 20], 0), 1);
    assert!(w.vox.as_ref().unwrap().rt.places.slots.len() < 10, "the claims that ran out are dropped");
}
