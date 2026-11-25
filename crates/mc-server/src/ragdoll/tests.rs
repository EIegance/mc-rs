//! RAGDOLL V2 on the server: the stream to the owner and the viewers that listed the channel (an older client is sent nothing and stays), late
//! viewers, the switch, fall damage from the body's fall, the get-up rule, a dead player's body until the respawn, the mob corpse odds.

use crate::handler::with_player;
use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_net::packets::CustomPayload;
use mc_net::ragdoll_channel as ch;
use mc_net::{In, JString, Out, Packet};

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().ragdoll_physics = true;
    server.net().arbitrary_attr_hashes = true;
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn send_channel(s: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
    s.tick();
}

fn up(s: &mut Server, idx: usize, m: ch::Up) {
    send_channel(s, idx, ch::CHANNEL, ch::encode_up(m));
}

/// The `MCRS|Ragdoll` messages the server sent to `idx` (the list is emptied).
fn got(s: &mut Server, idx: usize) -> Vec<ch::Down> {
    let sent = std::mem::take(&mut s.net().players[idx].sent);
    sent.iter()
        .filter(|p| p.id == 250)
        .filter_map(|p| {
            let mut c = CustomPayload::default();
            c.read(&mut In::new(p.bytes.as_ref().expect("kept"))).unwrap();
            (c.channel.to_string_lossy() == ch::CHANNEL).then(|| ch::decode_down(c.data.as_deref().unwrap()).expect("a well-formed message"))
        })
        .collect()
}

fn ends(v: &[ch::Down]) -> usize {
    v.iter().filter(|m| matches!(m, ch::Down::End { .. })).count()
}

fn poses(v: &[ch::Down]) -> usize {
    v.iter().filter(|m| matches!(m, ch::Down::Pose { .. })).count()
}

/// Players A (listed), B (listed) and C (an older client: no `REGISTER`), near each other.
fn three() -> (Server, usize, usize, usize, i32) {
    let mut s = server();
    let a = s.login("Alice");
    let b = s.login("Bob");
    let c = s.login("Carol");
    send_channel(&mut s, a, "REGISTER", b"MCRS|Ragdoll".to_vec());
    send_channel(&mut s, b, "REGISTER", b"MCRS|Ragdoll".to_vec());
    for _ in 0..5 {
        s.tick();
    }
    let nid = s.net().players[a].network_id;
    for i in [a, b, c] {
        // (a real client confirmed its login position with its first move; a collapse before that is refused)
        s.net().players[i].teleported = true;
        got(&mut s, i);
    }
    (s, a, b, c, nid)
}

fn eid_of(s: &mut Server, idx: usize) -> u64 {
    s.net().players[idx].eid
}

/// Puts player `idx` at `y` (feet) above its own column, no spawn protection, food that neither heals nor starves.
fn lift(s: &mut Server, idx: usize, dy: f64) {
    let eid = eid_of(s, idx);
    s.with_net(|_n, w| {
        with_player(w, eid, |_w, p| {
            let (x, y, z, yaw, pitch) = (p.base.x, p.base.y + dy, p.base.z, p.base.yaw, p.living.pitch);
            mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch);
            p.spawn_protection_ticks = 0;
            p.food_level = 17;
        })
    });
}

fn health(s: &mut Server, idx: usize) -> f32 {
    let eid = eid_of(s, idx);
    match s.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.living.health,
        _ => -1.0,
    }
}

#[test]
fn a_collapse_streams_to_the_owner_and_the_listed_viewer_and_an_older_client_stays() {
    let (mut s, a, b, c, nid) = three();
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..5 {
        s.tick();
    }
    let (ga, gb, gc) = (got(&mut s, a), got(&mut s, b), got(&mut s, c));
    assert!(poses(&ga) >= 3, "the owner gets its own body: {}", ga.len());
    assert!(poses(&gb) >= 3, "the viewer gets the body");
    assert!(gc.is_empty(), "an older client is sent nothing");
    assert!(matches!(&gb[0], ch::Down::Pose { entity, parts, .. } if *entity == nid && parts.len() == 6));
    assert_eq!(s.net().players.len(), 3, "nobody is kicked");
    assert!(s.net().ragdolls.contains_key(&nid));
}

#[test]
fn the_switch_off_starts_nothing() {
    let (mut s, a, b, _c, _) = three();
    s.net().ragdoll_physics = false;
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    assert!(s.net().ragdolls.is_empty());
    assert!(got(&mut s, b).is_empty());
}

#[test]
fn a_late_viewer_gets_the_body_when_it_lists_the_channel() {
    let (mut s, a, _b, c, nid) = three();
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..3 {
        s.tick();
    }
    got(&mut s, c);
    send_channel(&mut s, c, "REGISTER", b"MCRS|Ragdoll".to_vec());
    let gc = got(&mut s, c);
    assert!(gc.iter().any(|m| matches!(m, ch::Down::Pose { entity, .. } if *entity == nid)), "{gc:?}");
}

#[test]
fn a_fall_of_ten_blocks_as_a_ragdoll_takes_vanilla_fall_damage() {
    let (mut s, a, _b, _c, _) = three();
    lift(&mut s, a, 10.0);
    let before = health(&mut s, a);
    up(&mut s, a, ch::Up::Collapse);
    let mut low = before;
    for _ in 0..300 {
        s.tick();
        low = low.min(health(&mut s, a));
    }
    let lost = before - low;
    // vanilla: ceil(10 - 3) = 7 from the feet; the torso falls about as far
    assert!((5.0..=9.0).contains(&lost), "fall damage {lost}");
}

#[test]
fn a_get_up_while_falling_is_queued_and_at_rest_is_at_once() {
    let (mut s, a, _b, _c, nid) = three();
    lift(&mut s, a, 12.0);
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    got(&mut s, a);
    up(&mut s, a, ch::Up::GetUp);
    // (the message is handled after the bodies' tick: the flag shows in the next pose)
    s.tick();
    let g = got(&mut s, a);
    assert_eq!(ends(&g), 0, "falling: queued");
    assert!(g.iter().any(|m| matches!(m, ch::Down::Pose { flags, .. } if flags & ch::FLAG_GET_UP_QUEUED != 0)));
    let mut ended = false;
    for _ in 0..400 {
        s.tick();
        if ends(&got(&mut s, a)) > 0 {
            ended = true;
            break;
        }
    }
    assert!(ended, "the queued get-up happens once the body rests");
    assert!(!s.net().ragdolls.contains_key(&nid));
    // on the ground: collapse, wait until it rests, then the press ends it at once
    for _ in 0..30 {
        s.tick();
    }
    // (the get-up teleported the player: the client confirms it with its next move)
    s.net().players[a].teleported = true;
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..200 {
        s.tick();
    }
    got(&mut s, a);
    up(&mut s, a, ch::Up::GetUp);
    assert_eq!(ends(&got(&mut s, a)), 1, "resting: at once");
}

#[test]
fn a_player_who_dies_limp_stays_a_body_until_the_respawn() {
    let (mut s, a, b, _c, nid) = three();
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    let eid = eid_of(&mut s, a);
    s.with_net(|_n, w| {
        with_player(w, eid, |w, p| {
            p.spawn_protection_ticks = 0;
            w.player_take_damage(p, mc_core::world::mining::PlayerDamage::OutOfWorld, 1000.0);
        })
    });
    for _ in 0..60 {
        s.tick();
    }
    assert!(s.net().ragdolls.contains_key(&nid), "the dead body stays");
    assert!(s.world.entity_map.contains_key(&eid), "its entity stays");
    got(&mut s, b);
    s.with_net(|n, w| n.respawn(w, a, false));
    s.tick();
    assert!(!s.net().ragdolls.contains_key(&nid), "the respawn removes it");
    assert!(!s.world.ragdoll_hold.contains(&eid));
}

/// A cow (a peaceful world removes a zombie at once; the animals are allowed) next to player `a`, dead as from `a`'s blow, the dice thrown with the odds set: whether it
/// became a corpse.
fn kill_zombie(odds: u32) -> (Server, u64, bool) {
    let (mut s, a, _b, _c, _) = three();
    s.net().ragdoll_mob_odds = odds;
    // (vanilla removes every animal of a server with spawn-animals off; nothing spawns naturally: do_mob_spawning stays off)
    s.world.spawn_animals = true;
    s.tick();
    let pe = eid_of(&mut s, a);
    let zid = s.with_net(|_n, w| {
        let (x, y, z) = match w.entity_map.get(&pe) {
            Some(Entity::Player(p)) => (p.base.x + 1.0, p.base.y, p.base.z),
            _ => unreachable!(),
        };
        let mut m = w.new_animal(MobKind::Cow, x, y, z);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        m.living.health = 1.0;
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added")
    });
    s.tick();
    assert!(matches!(s.world.entity_map.get(&zid), Some(Entity::PathMob(_))), "the cow is in the world");
    // the death a player's blow gives (`living_die`: dead, then its dice), without the combat's own rules
    s.with_net(|_n, w| {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&zid) {
            m.living.health = 0.0;
            m.living.dead = true;
            m.living.player_hit_timer = 100;
        }
        let hit = w.ragdoll_death_dice(zid);
        assert_eq!(hit, odds > 0, "the dice (odds {odds}, world odds {})", w.ragdoll_mob_odds);
    });
    s.tick();
    assert!(s.world.ragdoll_corpses_new.is_empty(), "the server took the new corpses");
    assert!(s.world.entity_map.contains_key(&zid), "the dead cow is still there");
    let corpse = s.net().ragdolls.values().any(|r| r.eid == zid);
    (s, zid, corpse)
}

#[test]
fn the_mob_corpse_odds_one_always_and_zero_never() {
    let (_s, _z, corpse) = kill_zombie(1);
    assert!(corpse, "odds 1: always");
    let (mut s, z, corpse) = kill_zombie(0);
    assert!(!corpse, "odds 0: never");
    for _ in 0..25 {
        s.tick();
    }
    assert!(!s.world.entity_map.contains_key(&z), "the vanilla death: gone after 20 ticks");
}

#[test]
fn a_corpse_rests_then_goes() {
    let (mut s, z, corpse) = kill_zombie(1);
    assert!(corpse);
    for _ in 0..40 {
        s.tick();
    }
    assert!(s.world.entity_map.contains_key(&z), "held past the vanilla 20 ticks");
    for _ in 0..(super::CORPSE_MAX + 30) {
        s.tick();
    }
    assert!(!s.world.entity_map.contains_key(&z), "removed after it rested");
    assert!(s.net().ragdolls.values().all(|r| r.eid != z));
    assert!(!s.world.ragdoll_hold.contains(&z));
}

#[test]
fn a_teleport_ends_the_body() {
    let (mut s, a, b, _c, nid) = three();
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    got(&mut s, b);
    s.with_net(|n, w| n.handler_teleport(w, a, 100.5, 80.0, 100.5, 0.0, 0.0));
    assert!(!s.net().ragdolls.contains_key(&nid));
    s.tick();
}

#[test]
fn a_held_corpse_is_saved_at_its_19th_death_tick() {
    let (mut s, z, corpse) = kill_zombie(1);
    assert!(corpse);
    for _ in 0..40 {
        s.tick();
    }
    let e = s.world.entity_map.get(&z).expect("held").clone();
    let n = mc_core::entity_nbt::write_entity_riding(&s.world, &e).expect("saved");
    assert!(matches!(n.get("DeathTime"), Some(mc_core::nbt::Nbt::Short(19))), "{:?}", n.get("DeathTime"));
}

#[test]
fn the_dice_one_is_always_and_zero_never_over_many_mobs() {
    let mut s = server();
    s.world.ragdoll_mob_odds = 1;
    assert!((1..200u64).all(|id| s.world.ragdoll_death_dice(id)));
    s.world.ragdoll_mob_odds = 0;
    assert!((1000..1200u64).all(|id| !s.world.ragdoll_death_dice(id)));
    s.world.ragdoll_mob_odds = 10;
    let hits = (5000..15000u64).filter(|&id| s.world.ragdoll_death_dice(id)).count();
    assert!((800..1200).contains(&hits), "about 1 in 10: {hits}");
}

/// A limp player kicked for idling (`player-idle-timeout` > 0; a limp player sends no actions): the kick runs before the bodies' tick, whose
/// player entity is still in the map. Alive or dead, the body ends without a panic.
#[test]
fn an_idle_kick_of_a_limp_player_frees_the_body_without_a_panic() {
    for dead in [false, true] {
        let (mut s, a, b, _c, nid) = three();
        up(&mut s, a, ch::Up::Collapse);
        s.tick();
        let eid = eid_of(&mut s, a);
        if dead {
            s.with_net(|_n, w| {
                with_player(w, eid, |w, p| {
                    p.spawn_protection_ticks = 0;
                    w.player_take_damage(p, mc_core::world::mining::PlayerDamage::OutOfWorld, 1000.0);
                })
            });
            s.tick();
        }
        assert!(s.net().ragdolls.contains_key(&nid));
        got(&mut s, b);
        s.net().idle_timeout = 1;
        s.net().players[a].last_action_ms = 1;
        s.tick();
        s.tick();
        assert!(!s.net().ragdolls.contains_key(&nid), "dead {dead}: the body is freed");
        assert!(!s.world.ragdoll_hold.contains(&eid), "dead {dead}: not held");
        assert!(s.net().players.iter().all(|p| p.eid != eid), "dead {dead}: the player is kicked");
    }
}

#[test]
fn a_disconnect_of_a_limp_player_does_not_panic() {
    let (mut s, a, _b, _c, nid) = three();
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    s.with_net(|n, w| n.disconnect(w, a, "bye"));
    for _ in 0..3 {
        s.tick();
    }
    assert!(!s.net().ragdolls.contains_key(&nid));
}
