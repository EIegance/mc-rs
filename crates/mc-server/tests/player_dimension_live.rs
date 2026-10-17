//! Q2: a player changing dimension on a live server (nether portal there and back, the End's entrance, the End's exit portal and a
//! death in the End), driven by a scripted client that follows the vanilla client's rules for the packets that matter here: a
//! position packet every tick from where it believes it is, the answer to every position packet (13) of the server with an
//! echo, a respawn packet (9) puts it in a new world at once, the credits (game event 4) end with `ClientStatus 1`.
//! No golden: the server's packets are pinned by the oracle tests `portal`, `endenter`, `nethertransfer*`; this checks that the
//! loop with a client that behaves like the original goes on (no panic, the player ends up where it should with chunks around it).

mod common;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

/// What the original client knows of itself between the server's packets.
struct Client {
    name: String,
    seen: usize,
    x: f64,
    min_y: f64,
    z: f64,
    dimension: i32,
    teleports: usize,
    respawns: Vec<i32>,
    credits: bool,
    credits_ticks: Option<i32>,
    leaving: bool,
    deaths: usize,
    chunk_packets: usize,
    respawn_sent: bool,
}

fn be_f64(b: &[u8], at: usize) -> f64 {
    f64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

impl Client {
    fn new(server: &mut Server, idx: usize, x: f64, min_y: f64, z: f64) -> Self {
        Client { name: server.net().players[idx].name.clone(), seen: 0, x, min_y, z, dimension: 0, teleports: 0, respawns: vec![], credits: false, credits_ticks: None, leaving: false, deaths: 0, chunk_packets: 0, respawn_sent: false }
    }

    /// The client's tick: reads what the server sent since, then sends the position packet.
    fn tick(&mut self, server: &mut Server) {
        // (a respawn moves the player to the end of the list)
        let Some(idx) = server.net().players.iter().position(|p| p.name == self.name) else {
            let gone: Vec<_> = server.net().departed.iter().map(|d| (d.name.clone(), d.sent.iter().filter(|s| s.id == 255).map(|s| String::from_utf8_lossy(s.bytes.as_deref().unwrap_or(&[])).to_string()).collect::<Vec<_>>())).collect();
            panic!("{} is not connected; departed: {gone:?}", self.name);
        };
        let sent = server.net().players[idx].sent.clone();
        let mut out: Vec<Vec<u8>> = vec![];
        for s in &sent[self.seen..] {
            match s.id {
                13 => {
                    let b = s.bytes.as_ref().expect("a teleport packet is small");
                    let (x, d1, d2, z) = (be_f64(b, 0), be_f64(b, 8), be_f64(b, 16), be_f64(b, 24));
                    let (min_y, eye) = if d1 < d2 { (d1, d2) } else { (d2, d1) };
                    self.x = x;
                    self.min_y = min_y;
                    self.z = z;
                    self.teleports += 1;
                    // the echo: x, minY, stance, z, yaw, pitch, onGround
                    let mut p = vec![13u8];
                    for v in [x, min_y, eye, z] {
                        p.extend_from_slice(&v.to_be_bytes());
                    }
                    p.extend_from_slice(&b[32..40]);
                    p.push(0);
                    out.push(p);
                }
                9 => {
                    self.leaving = false;
                    let b = s.bytes.as_ref().expect("a respawn packet is small");
                    let dim = i32::from_be_bytes(b[0..4].try_into().unwrap());
                    self.dimension = dim;
                    self.respawns.push(dim);
                }
                51 | 56 => {
                    self.chunk_packets += 1;
                }
                8 => {
                    // PlayerHealth: the death screen's Respawn follows a health of 0
                    let b = s.bytes.as_ref().expect("a health packet");
                    if f32::from_be_bytes(b[0..4].try_into().unwrap()) <= 0.0 {
                        out.push(vec![205, 1]);
                        self.deaths += 1;
                    }
                }
                70 => {
                    let b = s.bytes.as_ref().expect("a game event");
                    if b[0] == 4 {
                        self.credits = true;
                        self.credits_ticks = Some(0);
                        self.leaving = true;
                    }
                }
                _ => {}
            }
        }
        self.seen = sent.len();
        let t = server.net().ticks + 1;
        // the credits end (or Escape): `ClientStatus 1`
        if let Some(n) = self.credits_ticks.as_mut() {
            *n += 1;
            if *n == 30 && !self.respawn_sent {
                self.respawn_sent = true;
                out.push(vec![205, 1]);
            }
        }
        for p in out {
            server.queue_incoming(idx, t, p);
        }
        // a client that plays follows the physics: it stands where the server has it (its fall is the server's)
        let dim = server.net().players[idx].dim;
        let eid = server.net().players[idx].eid;
        let read = |w: &mc_core::world::World| match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => Some((p.base.x, p.base.shape.min_y, p.base.z, p.base.on_ground)),
            _ => None,
        };
        let at = match dim {
            0 => read(&server.world),
            -1 => server.with_nether(|w| read(w)),
            _ => server.with_end(|w| read(w)),
        };
        let on_ground = match at {
            Some((x, y, z, g)) if !self.leaving => {
                (self.x, self.min_y, self.z) = (x, y, z);
                g
            }
            _ => true,
        };
        let mut p = vec![11u8];
        for v in [self.x, self.min_y, self.min_y + 1.62, self.z] {
            p.extend_from_slice(&v.to_be_bytes());
        }
        p.push(on_ground as u8);
        server.queue_incoming(idx, t, p);
    }
}

fn server_with_portal() -> (Server, usize, (i32, i32, i32)) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.enable_end(3, 78, 0x5DEECE7, 300);
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("alice");
    let eid = server.net().players[idx].eid;
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    };
    (server, idx, (px, py, pz))
}

fn build_portal(server: &mut Server, cx: i32, py: i32, cz: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        let fill = |w: &mut mc_core::world::World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, id: i32| {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        w.set_block_with_metadata(x, y, z, id, 0, 2);
                    }
                }
            }
        };
        fill(w, cx - 4, py - 3, cz - 3, cx + 5, py + 8, cz + 3, 0);
        fill(w, cx - 4, py - 3, cz - 3, cx + 5, py - 1, cz + 3, 1);
        fill(w, cx, py - 1, cz, cx + 1, py - 1, cz, 49);
        fill(w, cx - 1, py, cz, cx - 1, py + 2, cz, 49);
        fill(w, cx + 2, py, cz, cx + 2, py + 2, cz, 49);
        fill(w, cx, py + 3, cz, cx + 1, py + 3, cz, 49);
        fill(w, cx, py, cz, cx + 1, py + 2, cz, 90);
    });
}

fn dim_of(server: &mut Server, idx: usize) -> i32 {
    server.net().players[idx].dim
}

fn named(server: &mut Server, name: &str) -> usize {
    server.net().players.iter().position(|p| p.name == name).expect("connected")
}

#[test]
fn a_player_walks_through_a_nether_portal_and_back_with_a_vanilla_like_client() {
    let (mut server, idx, (px, py, pz)) = server_with_portal();
    let (cx, cz) = (px, pz + 3);
    build_portal(&mut server, cx, py, cz);
    server.tick();
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, cx as f64 + 1.0, py as f64, cz as f64 + 0.5, 0.0, 0.0);
    let mut c = Client::new(&mut server, idx, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
    let mut arrived = None;
    for tick in 0..400 {
        c.tick(&mut server);
        server.tick();
        if dim_of(&mut server, idx) == -1 && arrived.is_none() {
            arrived = Some(tick);
        }
    }
    eprintln!("nether: arrived at tick {arrived:?}, client dimension {} respawns {:?} teleports {} chunk packets {}", c.dimension, c.respawns, c.teleports, c.chunk_packets);
    assert!(arrived.is_some(), "the player reached the Nether");
    assert_eq!(c.dimension, -1);
    // the chunk it stands in is loaded in the Nether
    let eid = server.net().players[idx].eid;
    let (x, z) = server.with_nether(|w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.z),
        _ => panic!("the player is in the Nether"),
    });
    assert!(server.with_nether(|w| w.has_chunk((x.floor() as i32) >> 4, (z.floor() as i32) >> 4)));
}

/// The platform of the End, a completed end portal under the player (3 x 3 blocks of id 119 at the feet).
fn end_portal_at(server: &mut Server, dim: i32, x: i32, y: i32, z: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_in_at(dim, t, |w| {
        // (`EndPortalBlock.onBlockAdded` removes the block outside the overworld unless the dragon was defeated)
        w.end_portal_force_place = true;
        for dx in -1..=1 {
            for dz in -1..=1 {
                w.set_block_with_metadata(x + dx, y - 1, z + dz, 1, 0, 2);
                w.set_block_with_metadata(x + dx, y, z + dz, 119, 0, 2);
                for h in 1..4 {
                    w.set_block_with_metadata(x + dx, y + h, z + dz, 0, 0, 2);
                }
            }
        }
    });
}

#[test]
fn a_player_enters_the_end_leaves_by_the_exit_portal_and_comes_back_with_a_vanilla_like_client() {
    let (mut server, idx, (px, py, pz)) = server_with_portal();
    end_portal_at(&mut server, 0, px, py, pz);
    server.tick();
    let mut c = Client::new(&mut server, idx, px as f64 + 0.5, py as f64, pz as f64 + 0.5);
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, px as f64 + 0.5, py as f64, pz as f64 + 0.5, 0.0, 0.0);
    for _ in 0..40 {
        c.tick(&mut server);
        server.tick();
    }
    eprintln!("end: dim {} client {} respawns {:?} teleports {} chunks {}", dim_of(&mut server, idx), c.dimension, c.respawns, c.teleports, c.chunk_packets);
    assert_eq!(dim_of(&mut server, idx), 1);
    assert_eq!(c.dimension, 1);
    for _ in 0..40 {
        c.tick(&mut server);
        server.tick();
    }
    // the way out: a portal under the player in the End
    let eid = server.net().players[idx].eid;
    let (ex, ey, ez) = server.with_end(|w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the End"),
    });
    end_portal_at(&mut server, 1, ex, ey, ez);
    for _ in 0..100 {
        if c.credits {
            break;
        }
        c.tick(&mut server);
        server.tick();
    }
    // (the respawn is at the world spawn, where the first portal stands: it goes before the player is back)
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for dx in -1..=1 {
            for dz in -1..=1 {
                w.set_block_with_metadata(px + dx, py, pz + dz, 0, 0, 2);
            }
        }
    });
    for _ in 0..100 {
        c.tick(&mut server);
        server.tick();
    }
    eprintln!("exit: dim {} client {} respawns {:?} credits {} chunks {}", dim_of(&mut server, idx), c.dimension, c.respawns, c.credits, c.chunk_packets);
    assert!(c.credits, "game event 4 (the credits) was sent");
    assert_eq!(dim_of(&mut server, idx), 0);
    assert_eq!(c.dimension, 0);
    let eid = server.net().players[idx].eid;
    assert!(matches!(server.world.entity_map.get(&eid), Some(Entity::Player(p)) if p.living.health > 0.0));
}

#[test]
fn a_player_dying_in_the_end_respawns_in_the_overworld_with_a_vanilla_like_client() {
    let (mut server, idx, (px, py, pz)) = server_with_portal();
    end_portal_at(&mut server, 0, px, py, pz);
    server.tick();
    let mut c = Client::new(&mut server, idx, px as f64 + 0.5, py as f64, pz as f64 + 0.5);
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, px as f64 + 0.5, py as f64, pz as f64 + 0.5, 0.0, 0.0);
    for _ in 0..80 {
        c.tick(&mut server);
        server.tick();
    }
    assert_eq!(dim_of(&mut server, idx), 1);
    let t = server.net().ticks + 1;
    assert!(server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..10 {
        c.tick(&mut server);
        server.tick();
    }
    // the death screen's Respawn
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    for _ in 0..100 {
        c.tick(&mut server);
        server.tick();
    }
    eprintln!("death: dim {} client {} respawns {:?} chunks {}", dim_of(&mut server, idx), c.dimension, c.respawns, c.chunk_packets);
    assert_eq!(dim_of(&mut server, idx), 0);
    assert_eq!(c.dimension, 0);
    assert_eq!(c.respawns, vec![1, 0]);
}

/// The players alice and bob standing in the End (their files say dimension 1), three blocks apart.
fn server_with_two_players_in_the_end() -> (Server, usize, usize, std::path::PathBuf) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let spawn = world.spawn_point;
    let dir = std::env::temp_dir().join(format!("mc-q2-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    for (name, x) in [("alice", 99.5), ("bob", 101.5)] {
        let mut p = world.new_server_player(name, spawn, 16, 0);
        p.base.dimension = 1;
        mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, 50.0, 0.5, 0.0, 0.0);
        let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
        std::fs::write(dir.join("players").join(format!("{name}.dat")), mc_core::compression::gzip_compress(&raw)).unwrap();
    }
    let mut server = Server::new(world, 3, 20, 4);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.enable_end(3, 78, 0x5DEECE7, 300);
    server.net().player_dir = Some(dir.join("players"));
    server.net().arbitrary_attr_hashes = true;
    let a = server.login("alice");
    let b = server.login("bob");
    // (nobody arrived by a portal, so nothing built the obsidian platform: a floor to stand on)
    let t = server.net().ticks + 1;
    server.world_edit_in_at(1, t, |w| {
        for x in 94..=108 {
            for z in -4..=4 {
                w.set_block_with_metadata(x, 49, z, 49, 0, 2);
                for y in 50..54 {
                    w.set_block_with_metadata(x, y, z, 0, 0, 2);
                }
            }
        }
    });
    (server, a, b, dir)
}

#[test]
fn the_others_see_a_player_leave_the_end_by_the_exit_portal() {
    let (mut server, a, b, dir) = server_with_two_players_in_the_end();
    assert_eq!((dim_of(&mut server, a), dim_of(&mut server, b)), (1, 1));
    let mut ca = Client::new(&mut server, a, 99.5, 50.0, 0.5);
    let mut cb = Client::new(&mut server, b, 101.5, 50.0, 0.5);
    for _ in 0..40 {
        ca.tick(&mut server);
        cb.tick(&mut server);
        server.tick();
    }
    let alice_nid = server.net().players[a].network_id;
    let bob_seen_before = server.net().players[b].sent.len();
    // a portal under alice
    end_portal_at(&mut server, 1, 99, 50, 0);
    for _ in 0..120 {
        ca.tick(&mut server);
        cb.tick(&mut server);
        server.tick();
    }
    assert!(ca.credits, "alice got the credits");
    let a = named(&mut server, "alice");
    let b = named(&mut server, "bob");
    assert_eq!(dim_of(&mut server, a), 0, "alice answered and is in the overworld");
    // bob was told to forget alice (packet 29: a count byte, then the ids)
    let told = server.net().players[b].sent[bob_seen_before..].iter().any(|s| {
        s.id == 29 && s.bytes.as_ref().is_some_and(|by| by.len() >= 5 && (0..by[0] as usize).any(|i| i32::from_be_bytes(by[1 + 4 * i..5 + 4 * i].try_into().unwrap()) == alice_nid))
    });
    assert!(told, "bob was told alice was removed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Play in the Nether after the portal (the vanilla client of the report went on playing there): the player is put at places round the
/// arrival (a stone cell in the middle of whatever the generator made), every kind of Nether chunk is generated and populated, the
/// monsters spawn and come for it; nothing in the server may panic.
#[test]
fn a_player_plays_in_the_nether_after_the_portal() {
    let (mut server, idx, (px, py, pz)) = server_with_portal();
    let (cx, cz) = (px, pz + 3);
    build_portal(&mut server, cx, py, cz);
    server.world.spawn_monsters = true;
    server.tick();
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, cx as f64 + 1.0, py as f64, cz as f64 + 0.5, 0.0, 0.0);
    let mut c = Client::new(&mut server, idx, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
    for _ in 0..200 {
        c.tick(&mut server);
        server.tick();
        if dim_of(&mut server, idx) == -1 {
            break;
        }
    }
    assert_eq!(dim_of(&mut server, idx), -1);
    server.with_nether(|w| {
        w.spawn_monsters = true;
        w.spawn_animals = true;
        w.do_mob_spawning = true;
    });
    for k in 0..12i32 {
        let angle = k as f64 * std::f64::consts::FRAC_PI_6;
        let (x, z) = ((300.0 * angle.cos()) as i32, (300.0 * angle.sin()) as i32);
        let t = server.net().ticks + 1;
        server.world_edit_in_at(-1, t, |w| {
            for dx in -2..=2 {
                for dz in -2..=2 {
                    w.set_block_with_metadata(x + dx, 39, z + dz, 87, 0, 2);
                    for h in 0..4 {
                        w.set_block_with_metadata(x + dx, 40 + h, z + dz, 0, 0, 2);
                    }
                }
            }
        });
        let t = server.net().ticks + 1;
        server.teleport_player_at(idx, t, x as f64 + 0.5, 40.0, z as f64 + 0.5, 0.0, 0.0);
        c.x = x as f64 + 0.5;
        c.min_y = 40.0;
        c.z = z as f64 + 0.5;
        for _ in 0..150 {
            c.tick(&mut server);
            server.tick();
        }
        eprintln!("nether soak {k}: ({x}, {z}) dim {} deaths {}", dim_of(&mut server, idx), c.deaths);
    }
}
