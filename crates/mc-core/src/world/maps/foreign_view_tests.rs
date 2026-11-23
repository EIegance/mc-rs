//! SRV-TICK-PKG2 (5): a player of another dimension is seen by `tickHolder` through a [`MapPlayerView`] (what it reads, not a copy of the
//! whole player): the map's holders and decorations come out as with the player itself, and the server keeps a view only for a player some
//! map has a holder for.

use super::*;

const KEY: i32 = 0;

fn players(w: &mut World) -> (PlayerEntity, PlayerEntity) {
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    let mut a = w.new_server_player("alice", (0, 64, 0), 0, 0);
    let mut b = w.new_server_player("bob", (0, 64, 0), 0, 0);
    a.base.id = 101;
    b.base.id = 202;
    a.base.network_id = 11;
    b.base.network_id = 22;
    a.base.dimension = 0;
    (a, b)
}

fn map_item() -> ItemStack {
    ItemStack::new(FILLED_MAP, 1, KEY)
}

/// A world with the map, alice (here) holding it, and bob as a holder; bob is either in the world's entity map (`away` false) or only a view.
type Outcome = (Vec<(u64, i32)>, Vec<(String, MapDecoration)>);

fn tick(away: bool, bob: &PlayerEntity, alice: &PlayerEntity) -> Outcome {
    let mut w = World::new(false);
    let mut d = MapData::new();
    d.dimension = 0;
    w.maps.insert(KEY, d);
    w.entity_map.insert(alice.base.id, Entity::Player(Box::new(alice.clone())));
    if away {
        w.foreign_map_players = vec![MapPlayerView::of(bob)];
    } else {
        w.entity_map.insert(bob.base.id, Entity::Player(Box::new(bob.clone())));
    }
    w.maps.get_mut(&KEY).unwrap().holders.push(MapHolder::new(bob.base.id, bob.base.network_id));
    w.map_tick_holder(None, KEY, alice.base.id, &map_item(), None);
    let d = &w.maps[&KEY];
    (d.holders.iter().map(|h| (h.player, h.nid)).collect(), d.decorations.clone())
}

#[test]
fn a_holder_in_another_dimension_is_seen_as_the_player_itself_is() {
    let mut w = World::new(false);
    let (mut alice, bob) = players(&mut w);
    let slot = alice.held_idx();
    alice.inventory.items[slot] = Some(map_item());
    let mut seen = 0;
    for carries in [false, true] {
        for in_armour in [false, true] {
            for removed in [false, true] {
                for dimension in [0, -1] {
                    let mut b = bob.clone();
                    b.base.dimension = dimension;
                    b.base.removed = removed;
                    b.base.x = 20.0;
                    b.base.z = -35.5;
                    b.base.yaw = 77.0;
                    if carries {
                        if in_armour {
                            b.inventory.armor[1] = Some(map_item());
                        } else {
                            b.inventory.items[3] = Some(map_item());
                        }
                    } else {
                        // (another item, and the map's id with another damage: neither is the held map)
                        b.inventory.items[0] = Some(ItemStack::new(FILLED_MAP, 1, KEY + 5));
                        b.inventory.items[1] = Some(ItemStack::new(1, 1, KEY));
                    }
                    let here = tick(false, &b, &alice);
                    let away = tick(true, &b, &alice);
                    assert_eq!(away, here, "carries {carries} in armour {in_armour} removed {removed} dimension {dimension}");
                    seen += here.1.len();
                }
            }
        }
    }
    // the cases did add decorations (the comparison is not of empty lists only)
    assert!(seen > 0);
}

#[test]
fn only_a_player_some_map_has_a_holder_for_is_asked_about() {
    let mut w = World::new(false);
    let (alice, bob) = players(&mut w);
    let mut d = MapData::new();
    d.dimension = 0;
    w.maps.insert(KEY, d);
    assert!(!w.map_has_holder(bob.base.id, bob.base.network_id), "no holder yet");
    w.maps.get_mut(&KEY).unwrap().holders.push(MapHolder::new(bob.base.id, bob.base.network_id));
    assert!(w.map_has_holder(bob.base.id, bob.base.network_id));
    assert!(!w.map_has_holder(bob.base.id, bob.base.network_id + 1), "the network id says who it is");
    assert!(!w.map_has_holder(alice.base.id, alice.base.network_id));
    assert!(!World::new(false).map_has_holder(bob.base.id, bob.base.network_id), "no map");
}
