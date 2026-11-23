//! PERF O4: the dense client entity table behaves as the `BTreeMap<i32, RemoteEntity>` it replaced: lookups by id, the walk in id order, slots that
//! are reused, and the tick's checked-out entity (absent to everything until it is put back).

use super::*;
use std::collections::BTreeMap;

fn mob(e: &mut Entities, id: i32) {
    assert!(e.add_mob(id, 90, ((id % 8) * 64 + 16, 70 * 32, (id / 8) * 64 + 16), 0, 0, 0, &None));
}

fn ids(e: &Entities) -> Vec<i32> {
    e.map.keys().copied().collect()
}

#[test]
fn ids_come_back_in_order_whatever_order_they_joined_in() {
    let mut e = Entities::new();
    for id in [5, 3, 9, 1, 7, 100, -2] {
        mob(&mut e, id);
    }
    assert_eq!(ids(&e), vec![-2, 1, 3, 5, 7, 9, 100]);
    assert_eq!(e.map.values().map(|r| r.id).collect::<Vec<_>>(), ids(&e));
    assert_eq!(e.map.iter().map(|(k, r)| (*k, r.id)).collect::<Vec<_>>(), ids(&e).iter().map(|&k| (k, k)).collect::<Vec<_>>());
    assert_eq!(e.map.len(), 7);
    assert_eq!(e.map.get(&9).map(|r| r.id), Some(9));
    assert_eq!(e.map[&100].id, 100);
    assert!(e.map.get(&4).is_none() && !e.map.contains_key(&4));
}

#[test]
fn a_removed_id_can_be_added_again_and_keeps_its_place_in_the_order() {
    let mut e = Entities::new();
    for id in [1, 2, 3, 4] {
        mob(&mut e, id);
    }
    e.remove(2);
    assert_eq!(ids(&e), vec![1, 3, 4]);
    assert!(e.map.get(&2).is_none());
    mob(&mut e, 2);
    assert_eq!(ids(&e), vec![1, 2, 3, 4]);
    // the respawned id joined the world last: it is drawn last, and walked in id order
    assert_eq!(e.draw_order().last().map(|r| r.id), Some(2));
    e.remove(1);
    e.remove(4);
    e.remove(3);
    e.remove(2);
    assert!(e.map.is_empty() && ids(&e).is_empty());
    mob(&mut e, 8);
    assert_eq!(ids(&e), vec![8]);
}

#[test]
fn a_checked_out_entity_is_absent_until_it_is_put_back() {
    let mut e = Entities::new();
    for id in [1, 2, 3] {
        mob(&mut e, id);
    }
    let r = e.map.take(&2).expect("the entity");
    assert!(e.map.get(&2).is_none() && e.map.get_mut(&2).is_none() && !e.map.contains_key(&2));
    assert_eq!(ids(&e), vec![1, 3]);
    assert_eq!(e.map.len(), 2);
    assert_eq!(e.map.values().count(), 2);
    assert!(e.map.take(&2).is_none(), "nothing to take twice");
    assert!(e.map.remove(&2).is_none(), "removing what is out is a no-op, as for a map");
    // (a neighbour added or removed meanwhile does not disturb the place)
    mob(&mut e, 4);
    e.remove(1);
    assert!(e.map.put(2, r).is_none());
    assert_eq!(ids(&e), vec![2, 3, 4]);
    assert_eq!(e.map.len(), 3);
    assert_eq!(e.map[&2].id, 2);
}

#[test]
fn inserting_over_a_checked_out_id_fills_the_slot_and_over_a_live_one_replaces_it() {
    let mut e = Entities::new();
    mob(&mut e, 1);
    mob(&mut e, 2);
    let out = e.map.take(&1).unwrap();
    assert!(e.map.insert(1, *out).is_none());
    assert_eq!(ids(&e), vec![1, 2]);
    let again = e.map.remove(&1).unwrap();
    assert!(e.map.insert(1, again).is_none());
    let twice = e.map.get(&1).map(|r| r.seq);
    mob(&mut e, 1);
    assert_ne!(e.map.get(&1).map(|r| r.seq), twice, "the add replaced the entity");
    assert_eq!(e.map.len(), 2);
    e.map.clear();
    assert!(e.map.is_empty() && e.map.get(&1).is_none() && e.map.values().next().is_none());
}

/// A model run: the same operations on a `BTreeMap<i32, u64>` (id -> seq) and on the table, the walks equal after each one.
#[test]
fn a_random_run_matches_a_btree_map() {
    let mut e = Entities::new();
    let mut model: BTreeMap<i32, u64> = BTreeMap::new();
    let mut held: Vec<(i32, Box<super::entities::RemoteEntity>)> = Vec::new();
    let mut rng = 0x2545F4914F6CDD1Du64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for step in 0..4000 {
        let id = (next() % 60) as i32 - 5;
        match next() % 5 {
            0 | 1 => {
                // (an add replaces the entity of the id; a held one is back in its place by the add)
                mob(&mut e, id);
                model.insert(id, e.map[&id].seq);
                held.retain(|(h, _)| *h != id);
            }
            2 => {
                e.remove(id);
                model.remove(&id);
                held.retain(|(h, _)| *h != id);
            }
            3 => {
                if let Some(r) = e.map.take(&id) {
                    held.push((id, r));
                    model.remove(&id);
                }
            }
            _ => {
                if let Some(k) = held.iter().position(|_| true) {
                    let (hid, r) = held.swap_remove(k);
                    let seq = r.seq;
                    if e.map.put(hid, r).is_none() {
                        model.insert(hid, seq);
                    }
                }
            }
        }
        assert_eq!(ids(&e), model.keys().copied().collect::<Vec<_>>(), "step {step}");
        assert_eq!(e.map.len(), model.len(), "step {step}");
        for (k, seq) in &model {
            assert_eq!(e.map.get(k).map(|r| r.seq), Some(*seq), "step {step}");
        }
    }
}

#[test]
fn the_tick_keeps_every_entity_and_its_order() {
    let mut w = World::new(true);
    for cx in -1..3 {
        for cz in -1..3 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut e = Entities::new();
    for id in [9, 2, 40, 7] {
        mob(&mut e, id);
    }
    for _ in 0..5 {
        e.tick(&mut w);
        assert_eq!(ids(&e), vec![2, 7, 9, 40]);
        assert_eq!(e.map.len(), 4);
    }
    assert_eq!(e.tick_box_ids_for_test(), vec![2, 7, 9, 40]);
}

/// CPU audit 1123 #7: the reused seq order gives what a fresh sort gives, through adds, removals, re-adds, hidden flips and the tick's check-out.
#[test]
fn the_memoised_draw_order_equals_a_fresh_sort_under_random_changes() {
    let mut e = Entities::new();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    let fresh = |e: &Entities| {
        let mut v: Vec<(u64, i32)> = e.map.values().filter(|r| !r.hidden).map(|r| (r.seq, r.id)).collect();
        v.sort_unstable();
        v.into_iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert!(e.draw_order().is_empty(), "an empty table");
    for step in 0..600 {
        match rnd(6) {
            0 | 1 => mob(&mut e, (rnd(40) as i32) - 5),
            2 => e.remove((rnd(40) as i32) - 5),
            3 => {
                let ids: Vec<i32> = e.map.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[rnd(ids.len() as u64) as usize];
                    e.map.get_mut(&id).unwrap().hidden ^= true;
                }
            }
            4 => {
                // the tick's check-out of one entity, drawn while out and put back
                let ids: Vec<i32> = e.map.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[rnd(ids.len() as u64) as usize];
                    let r = e.map.take(&id).unwrap();
                    let _ = e.draw_order();
                    e.map.put(id, r);
                }
            }
            _ => e.own_joined(),
        }
        let got: Vec<i32> = e.draw_order().iter().map(|r| r.id).collect();
        assert_eq!(got, fresh(&e), "step {step}");
    }
}
