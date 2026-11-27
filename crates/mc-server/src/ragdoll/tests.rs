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

// ---- audit 2026-11-24, the should-fix items ----

fn pos_of(s: &mut Server, idx: usize) -> [f64; 3] {
    let eid = eid_of(s, idx);
    match s.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => [p.base.x, p.base.y, p.base.z],
        _ => panic!("no player entity"),
    }
}

/// Collapse player `a` where it stands and wait until its body rests.
fn lie_down(s: &mut Server, a: usize, nid: i32) {
    up(s, a, ch::Up::Collapse);
    for _ in 0..250 {
        s.tick();
    }
    assert!(s.net().ragdolls[&nid].body.settled(), "the body rests");
}

/// One tick with a move packet from player `idx` (a real client sends one every tick: the player's own tick runs with it, which is where the
/// suffocation check and the gravity of its entity are).
fn tick_with_move(s: &mut Server, idx: usize) {
    s.tick();
    s.with_net(|n, w| {
        let mv = crate::handler::MoveIn { x: 0.0, min_y: 0.0, z: 0.0, y: 0.0, yaw: 0.0, pitch: 0.0, on_ground: false, has_pos: false, has_angles: false };
        n.handle_player_move(w, idx, &mv);
    });
}

/// A 5 x 5 slab of stone at the cell just over `feet` (a 1-high gap under it).
fn slab_over(s: &mut Server, feet: [f64; 3]) {
    let y = (feet[1] + 0.1).floor() as i32 + 1;
    for dx in -2..=2 {
        for dz in -2..=2 {
            s.world.set_block_with_metadata(feet[0].floor() as i32 + dx, y, feet[2].floor() as i32 + dz, 1, 0, 2);
        }
    }
}

/// S1: the standing box at the body's lowest point has its eyes in a block; a limp player does not suffocate.
#[test]
fn a_body_under_a_low_ceiling_does_not_suffocate_the_limp_player() {
    let (mut s, a, _b, _c, nid) = three();
    lift(&mut s, a, 0.0);
    lie_down(&mut s, a, nid);
    let f = pos_of(&mut s, a);
    let eye_cell = (f[1] + 1.62).floor() as i32;
    s.world.set_block_with_metadata(f[0].floor() as i32, eye_cell, f[2].floor() as i32, 1, 0, 2);
    let before = health(&mut s, a);
    for _ in 0..60 {
        tick_with_move(&mut s, a);
    }
    assert!(s.net().ragdolls.contains_key(&nid));
    assert!(health(&mut s, a) >= before, "no suffocation while limp: {} -> {}", before, health(&mut s, a));
}

/// S2: the body lies in a gap where no standing player fits: the get-up puts the player at the last spot that fitted, not into the gap.
#[test]
fn a_get_up_from_a_slit_goes_to_the_last_free_spot() {
    let (mut s, a, _b, _c, nid) = three();
    lie_down(&mut s, a, nid);
    let f = pos_of(&mut s, a);
    slab_over(&mut s, f);
    for _ in 0..100 {
        s.tick();
    }
    let safe = [f[0] + 6.5, f[1], f[2] + 0.5];
    s.net().ragdolls.get_mut(&nid).expect("limp").safe = safe;
    got(&mut s, a);
    up(&mut s, a, ch::Up::GetUp);
    assert_eq!(ends(&got(&mut s, a)), 1, "the body ended");
    let p = pos_of(&mut s, a);
    assert!((p[0] - safe[0]).abs() < 1e-6 && (p[2] - safe[2]).abs() < 1e-6, "stands at the free spot {safe:?}, not in the slit {f:?}: {p:?}");
}

/// S3: a quit while limp saves the player at the last spot that fitted, with no fall in progress.
#[test]
fn a_limp_player_who_quits_is_saved_where_a_player_fits() {
    let (mut s, a, _b, _c, nid) = three();
    let dir = std::env::temp_dir().join(format!("mc-ragdoll-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    s.net().player_dir = Some(dir.join("players"));
    lift(&mut s, a, 12.0);
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..5 {
        s.tick();
    }
    let f = pos_of(&mut s, a);
    let safe = [f[0] + 4.5, f[1] + 3.0, f[2] + 0.5];
    s.net().ragdolls.get_mut(&nid).expect("limp").safe = safe;
    let eid = eid_of(&mut s, a);
    s.with_net(|_n, w| with_player(w, eid, |_w, p| p.base.fall_distance = 7.0));
    let tick = s.net().ticks;
    s.lost_connection(a, tick);
    let bytes = std::fs::read(dir.join("players").join("Alice.dat")).expect("saved");
    let root = mc_core::nbt::read_compressed(&bytes).expect("a whole file");
    let pos = root.compound.get_list("Pos").expect("Pos");
    let d = |i: usize| match &pos.elements[i] {
        mc_core::nbt::Nbt::Double(x) => *x,
        _ => panic!("a double"),
    };
    assert!((d(0) - safe[0]).abs() < 1e-6 && (d(2) - safe[2]).abs() < 1e-6, "saved at {:?}, not at the body {f:?}", [d(0), d(1), d(2)]);
    assert!(matches!(root.compound.get("FallDistance"), Some(mc_core::nbt::Nbt::Float(x)) if *x == 0.0), "no fall saved");
    let _ = std::fs::remove_dir_all(&dir);
}

/// S4: the player's own tick gives its entity gravity while the body is airborne; the entity's velocity stays the knock-back alone.
#[test]
fn the_entity_of_a_falling_body_keeps_no_gravity_velocity() {
    let (mut s, a, _b, _c, _nid) = three();
    lift(&mut s, a, 40.0);
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..12 {
        tick_with_move(&mut s, a);
    }
    let eid = eid_of(&mut s, a);
    let vy = match s.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.base.velocity_y,
        _ => panic!("no entity"),
    };
    assert!(vy.abs() < 0.01, "velocity_y {vy}");
}

/// S5: a damage without knock-back (fire: the velocity is little or gravity's 0.08) does not kick a resting body; a real knock-back does.
#[test]
fn only_a_knock_back_kicks_a_resting_body() {
    let (mut s, a, _b, _c, nid) = three();
    lie_down(&mut s, a, nid);
    let eid = eid_of(&mut s, a);
    let hit = |s: &mut Server, v: [f64; 3]| {
        s.with_net(|_n, w| {
            with_player(w, eid, |_w, p| {
                (p.base.velocity_x, p.base.velocity_y, p.base.velocity_z) = (v[0], v[1], v[2]);
                p.base.velocity_dirty = true;
            })
        });
        s.with_net(|n, w| {
            let rd = n.ragdolls.get_mut(&nid).expect("limp");
            crate::Net::ragdoll_pushes(w, rd);
        });
    };
    hit(&mut s, [0.0, -0.078, 0.0]);
    assert!(s.net().ragdolls[&nid].body.settled(), "a fire's tick does not wake the body");
    hit(&mut s, [0.4, 0.1, 0.0]);
    assert!(!s.net().ragdolls[&nid].body.settled(), "a knock-back kicks it");
}

/// S7: a collapse before the player confirmed a teleport is refused (the limp client would never confirm it).
#[test]
fn a_collapse_before_the_teleport_is_confirmed_is_refused() {
    let (mut s, a, _b, _c, nid) = three();
    s.net().players[a].teleported = false;
    up(&mut s, a, ch::Up::Collapse);
    s.tick();
    assert!(!s.net().ragdolls.contains_key(&nid), "refused");
    s.net().players[a].teleported = true;
    up(&mut s, a, ch::Up::Collapse);
    assert!(s.net().ragdolls.contains_key(&nid), "confirmed: allowed");
}

/// S8: the walkers that bump a body come from the section lists (the spectators are in no area query: they do not push a body).
#[test]
fn a_walker_bumps_a_resting_body_but_a_spectator_does_not() {
    for spectator in [false, true] {
        let (mut s, a, b, _c, nid) = three();
        lie_down(&mut s, a, nid);
        let beid = eid_of(&mut s, b);
        // (B stands at the body's torso: the bumps of the settling ticks may have thrown the body away from where all three spawned)
        let t = s.net().ragdolls[&nid].body.torso();
        s.with_net(|n, w| n.handler_teleport(w, b, t[0], t[1] - 0.3, t[2], 0.0, 0.0));
        s.with_net(|_n, w| {
            with_player(w, beid, |_w, p| {
                // (B walked 0.3 this tick)
                p.base.prev_x = p.base.x - 0.3;
                if spectator {
                    p.game_mode = 3;
                }
            })
        });
        s.with_net(|n, w| {
            let rd = n.ragdolls.get_mut(&nid).expect("limp");
            crate::Net::ragdoll_pushes(w, rd);
        });
        let moved = !s.net().ragdolls[&nid].body.settled();
        assert_eq!(moved, !spectator, "spectator {spectator}");
    }
}

// ---- PT22-RAG (0.7.22 playtest) ----

fn stride_seed(vel: [f32; 3]) -> ch::Seed {
    let mut angles = [[0.0f32; 3]; ch::PARTS];
    angles[2] = [-0.6, 0.0, 0.0];
    angles[3] = [0.6, 0.0, 0.0];
    angles[4] = [0.7, 0.0, 0.0];
    angles[5] = [-0.7, 0.0, 0.0];
    ch::Seed { yaw: 0.0, vel, angles }
}

/// R1: a collapse that carries the pose and the speed starts there: the body runs on where a standing collapse stays.
#[test]
fn a_collapse_with_the_walk_carries_the_speed_and_the_pose() {
    let run = |m: ch::Up| {
        let (mut s, a, _b, _c, nid) = three();
        let from = pos_of(&mut s, a);
        up(&mut s, a, m);
        let first = s.net().ragdolls[&nid].body.frame(4).1;
        for _ in 0..6 {
            s.tick();
        }
        let to = pos_of(&mut s, a);
        ((to[0] - from[0]).hypot(to[2] - from[2]), first)
    };
    let (standing, rest_q) = run(ch::Up::Collapse);
    let (walking, walk_q) = run(ch::Up::CollapseFrom(stride_seed([0.0, 0.0, 0.3])));
    assert!(walking > standing + 0.5, "walking {walking}, standing {standing}");
    let dot: f32 = rest_q.iter().zip(&walk_q).map(|(x, y)| x * y).sum();
    assert!(dot.abs() < 0.99, "the right leg's turn is the stride's, not the standing one: {rest_q:?} {walk_q:?}");
}

/// R1: what a client may claim as its speed is what a player can do.
#[test]
fn the_speed_a_collapse_claims_is_limited() {
    let v = super::seed_vel([5.0, -9.0, 0.0]);
    assert!((v[0] - 1.0).abs() < 1e-9 && v[1] == -4.0 && v[2] == 0.0, "{v:?}");
    assert_eq!(super::seed_vel([0.0, 6.0, 0.0])[1], 1.0);
    assert_eq!(super::seed_vel([f64::NAN, 0.0, 0.0]), [0.0; 3]);
    assert_eq!(super::seed_vel([0.2, -0.0784, -0.1]), [0.2, -0.0784, -0.1], "a walk is passed on as it is");
}

/// R1: a mob's walk cycle as the model's angles: standing still has none, a walk swings the limbs against each other, the zombie holds its arms up.
#[test]
fn a_biped_pose_has_the_walk_cycle_and_the_zombie_arms() {
    let still = super::biped_angles(3.0, 0.0, 0.0, 0.0, false);
    assert!(still.iter().flatten().all(|a| *a == 0.0));
    let walk = super::biped_angles(1.0, 1.0, 15.0, -5.0, false);
    assert!((walk[4][0] + walk[5][0]).abs() < 1e-6 && walk[4][0].abs() > 0.5, "the legs swing against each other");
    assert!((walk[2][0] + walk[3][0]).abs() < 1e-6, "and the arms");
    assert!((walk[0][1] - 15f32.to_radians()).abs() < 1e-6 && (walk[0][0] + 5f32.to_radians()).abs() < 1e-6, "the head's turn");
    let zombie = super::biped_angles(1.0, 1.0, 0.0, 0.0, true);
    assert!(zombie[2][0] < -1.0 && zombie[3][0] < -1.0, "both arms up");
}

/// R7: a landing is heard (the step sound of the block), quietly and not on every tick.
#[test]
fn a_landing_makes_a_few_quiet_sounds() {
    let (mut s, a, _b, _c, _nid) = three();
    lift(&mut s, a, 6.0);
    up(&mut s, a, ch::Up::Collapse);
    for _ in 0..160 {
        s.tick();
    }
    let sounds = s.net().players[a].sent.iter().filter(|p| p.id == 62).count();
    assert!(sounds >= 1, "the landing is heard");
    assert!(sounds <= 160 / 4 + 1, "rate limited: {sounds}");
}

/// R6: a body dropped from a height into a pool keeps falling (no stop above the water) and ends in it; the entity is where the body is.
#[test]
fn a_body_dropped_into_a_pool_falls_into_the_water() {
    let (mut s, a, _b, _c, nid) = three();
    let f = pos_of(&mut s, a);
    let (bx, by, bz) = (f[0].floor() as i32, f[1].floor() as i32, f[2].floor() as i32);
    for dx in -4..=4 {
        for dz in -4..=4 {
            for y in by - 4..by {
                s.world.set_block_with_metadata(bx + dx, y, bz + dz, 9, 0, 2);
            }
        }
    }
    for _ in 0..40 {
        s.tick();
    }
    lift(&mut s, a, 25.0);
    up(&mut s, a, ch::Up::Collapse);
    let mut ys = Vec::new();
    for _ in 0..140 {
        s.tick();
        let Some(rd) = s.net().ragdolls.get(&nid) else { break };
        let (t, feet) = (rd.body.torso(), rd.body.feet());
        let e = pos_of(&mut s, a);
        assert!((e[1] - feet[1]).abs() < 0.6 && (e[0] - feet[0]).abs() < 0.6, "the entity {e:?} is where the body is {feet:?}");
        ys.push(t[1]);
    }
    let surface = by as f64;
    let mut still = 0;
    for w in ys.windows(2) {
        if w[1] > surface + 2.0 && (w[0] - w[1]).abs() < 0.02 {
            still += 1;
            assert!(still < 3, "the body hangs above the water: {ys:?}");
        } else {
            still = 0;
        }
    }
    let last = *ys.last().expect("ticks");
    assert!(last < surface + 0.8 && last > surface - 4.0, "the torso is in the water: {last} (surface {surface}): {ys:?}");
}

/// A flood of undecodable messages fills the player's window like any other: a real collapse in the same tick is dropped, not decoded.
#[test]
fn undecodable_messages_count_against_the_rate_window() {
    let (mut s, a, _b, _c, nid) = three();
    let t = s.net().ticks + 1;
    for _ in 0..1000 {
        s.queue_incoming(a, t, raw(&CustomPayload { channel: JString::from(ch::CHANNEL), size: 1, data: Some(vec![9]) }));
    }
    s.queue_incoming(a, t, raw(&CustomPayload { channel: JString::from(ch::CHANNEL), size: 0, data: Some(ch::encode_up(ch::Up::Collapse)) }));
    s.tick();
    assert!(!s.net().ragdolls.contains_key(&nid), "the window was full before the collapse");
    assert_eq!(s.net().ragdoll_rate[&nid].1, super::RATE_LIMIT);
}

/// A departed player's per-player records are dropped with its connection; the achievement record only when the player directory keeps it.
#[test]
fn forget_conn_drops_the_per_player_records() {
    let mut s = server();
    let a = s.login("Alice");
    let (conn, nid) = (s.net().players[a].conn, s.net().players[a].network_id);
    for dir in [Some(std::path::PathBuf::from("players-unused")), None] {
        let n = s.net();
        n.player_dir = dir.clone();
        n.former_eids.insert(1001, conn);
        n.former_eids.insert(1002, conn);
        n.former_eids.insert(1003, conn + 1);
        n.ragdoll_rate.insert(nid, (0, 1, false));
        n.achievement_records.insert("Alice".into(), [5].into_iter().collect());
        n.forget_conn(conn, nid, "Alice");
        assert_eq!(n.former_eids.len(), 1, "only another connection's entry stays");
        assert!(!n.ragdoll_rate.contains_key(&nid));
        assert_eq!(n.achievement_records.contains_key("Alice"), dir.is_none(), "kept only without a player directory");
        n.former_eids.clear();
        n.achievement_records.clear();
    }
}

/// N respawns, then the connection closes: the entity ids the respawns replaced are forgotten with the departed player.
#[test]
fn respawns_then_a_disconnect_leave_no_former_eids() {
    let mut s = server();
    let a = s.login("Alice");
    let conn = s.net().players[a].conn;
    for _ in 0..3 {
        let i = s.net().players.iter().position(|p| p.conn == conn).expect("still online");
        s.with_net(|n, w| n.respawn(w, i, false));
        s.tick();
    }
    assert_eq!(s.net().former_eids.len(), 3);
    let i = s.net().players.iter().position(|p| p.conn == conn).expect("still online");
    let t = s.net().ticks;
    s.lost_connection(i, t);
    assert_eq!(s.net().former_eids.len(), 3, "the departed player's packets may still need the old ids");
    s.net().drop_departed(conn);
    assert!(s.net().former_eids.is_empty());
    assert!(s.net().departed.is_empty());
}
