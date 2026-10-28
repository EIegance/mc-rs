//! WG-D5, protocol v2 through a real server and a real client: a tall world (-128..512) over the in-process link. The player is
//! teleported to y 300 and y -50, receives the band sections of its vertical window there, and the client's world has the blocks to
//! collide with. A client that never negotiated (an old Rust client) and a vanilla-bounds world are served the v1 packets only.

use super::*;
use mc_core::entity::Aabb;
use mc_core::worldgen_ext::WorldBounds;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

const STONE: i32 = 1;
const PLATFORM_HIGH: i32 = 299;
const FLOOR_DEEP: i32 = -52;

struct Game {
    server: IntegratedServer,
    remote: Remote,
    world: World,
    at: Option<(f64, f64, f64, f64, f32, f32)>,
    events: Vec<Event>,
}

impl Game {
    /// A world of the given bounds (`None`: vanilla), a client that does (not) list the v2 channel, logged in. Stone platforms at y 299 and
    /// -52 around (8, 8) are written into the server's world before the player joins.
    fn open(tmp: &std::path::Path, bounds: Option<WorldBounds>, proto2_off: bool) -> Game {
        let pipe = MemoryPipe::new();
        let mut cfg = host_config(tmp);
        cfg.view_distance = 3;
        cfg.worldgen = Some("vanilla".into());
        cfg.worldgen_bounds = bounds;
        let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        server.host.server.net().cheats = true;
        if let Some(b) = bounds {
            assert_eq!(server.host.server.world.bounds(), b);
            let w = &mut server.host.server.world;
            // (WG-D8: the deep band is generated now; these tests are about the window, so they keep the deep band empty and write their own floor)
            w.set_deep_fill(mc_core::world::DeepFill::Air);
            for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                assert!(w.set_block_with_metadata(x, PLATFORM_HIGH, z, STONE, 0, 3));
                assert!(w.set_block_with_metadata(x, FLOOR_DEEP, z, STONE, 0, 3));
            }
        }
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        remote.proto2_off = proto2_off;
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        Game { server, remote, world: live_client_world(), at: None, events: Vec::new() }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            if let Some((x, eye_y, feet_y, z, yaw, pitch)) = self.at {
                self.remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
            }
            self.server.step();
            for e in self.remote.tick(&mut self.world) {
                if let Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } = e {
                    self.at = Some((x, eye_y, feet_y, z, yaw, pitch));
                }
                self.events.push(e);
            }
        }
    }

    fn tp(&mut self, y: i32) {
        self.remote.send_chat(&format!("/tp McLocal 8 {y} 8"));
        self.run(30);
        let (_, eye, feet, _, _, _) = self.at.expect("a teleport reached the client");
        assert!((feet - y as f64).abs() < 1.0, "the server put the player at y {y}, the client got {feet} (eye {eye})");
    }

    fn client_block(&mut self, x: i32, y: i32, z: i32) -> i32 {
        self.world.get_block(x, y, z)
    }

    fn client_has_section(&self, sy: i32) -> bool {
        self.world.chunk(0, 0).is_some_and(|c| c.section_at(sy << 4).is_some())
    }

    fn count(&self, id: u8) -> u32 {
        self.remote.packets_in.get(&id).copied().unwrap_or(0)
    }

    fn v2_packets(&self) -> u32 {
        (240..=247u8).map(|id| self.count(id)).sum()
    }

    fn server_player_y(&mut self) -> f64 {
        let net = self.server.host.server.net();
        let eid = net.players[0].eid;
        match self.server.host.server.world.entity_map.get(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => p.base.y,
            _ => panic!("the player"),
        }
    }

    fn finish(mut self) {
        self.remote.disconnect();
        self.server.step();
        self.server.step();
        self.server.shutdown();
    }
}

/// The negotiation, the vertical send window and what the client can collide with, from a surface player to y 300, y -50 and back.
#[test]
fn a_player_moving_vertically_in_a_tall_world_gets_and_drops_band_sections_and_collides_with_them() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            g.tp(80);
            g.run(10);
            // the surface: negotiated, the high band is there (the platform at 299 is in the section 18), the deep band is out of reach
            assert_eq!(g.remote.proto2, Some(WorldBounds::TALL));
            assert_eq!(g.world.bounds(), WorldBounds::TALL, "the client's world has the server's bounds");
            let p = g.server.host.server.net().players[0].v2.is_active_for(WorldBounds::TALL);
            assert!(p, "the server saw the echo");
            assert!(g.client_has_section(18) && g.client_block(8, PLATFORM_HIGH, 8) == STONE, "the high band reached a surface player");
            assert!(!g.client_has_section(-4) && g.client_block(8, FLOOR_DEEP, 8) == 0, "the deep floor is too far below a surface player");
            assert!(g.count(240) > 0, "as band sections");
            // y 300: standing on the platform (its top face is y 300)
            g.tp(300);
            assert!(g.server_player_y() >= 299.0);
            assert_eq!(g.client_block(8, PLATFORM_HIGH, 8), STONE);
            let feet_on_it = Aabb::new(8.2, 300.0, 8.2, 8.8, 301.8, 8.8);
            let sunk_in = Aabb::new(8.2, 299.9, 8.2, 8.8, 301.7, 8.8);
            for (name, w) in [("client", &mut g.world), ("server", &mut g.server.host.server.world)] {
                assert!(w.get_block_collisions(&feet_on_it).is_empty(), "{name}: standing on the platform touches nothing");
                assert_eq!(w.get_block_collisions(&sunk_in).len(), 1, "{name}: a body 0.1 into the platform collides with it");
                let hit = w.ray_trace((8.5, 305.5, 8.5), (8.5, 295.5, 8.5)).expect("the ray from above meets the platform");
                assert_eq!((hit.x, hit.y, hit.z, hit.face), (8, PLATFORM_HIGH, 8, 1), "{name}: the top face of the block at 299");
            }
            // y -50: the high band is dropped, the deep floor (-52, top face at -51) comes
            g.tp(-50);
            assert!(g.server_player_y() <= -49.0);
            assert!(g.count(241) > 0, "the high band was unloaded");
            assert!(!g.client_has_section(18) && g.client_block(8, PLATFORM_HIGH, 8) == 0, "the high band left the window");
            assert!(g.client_has_section(-4) && g.client_block(8, FLOOR_DEEP, 8) == STONE, "the deep floor is in the window");
            let on_floor = Aabb::new(8.2, -51.0, 8.2, 8.8, -49.2, 8.8);
            let in_floor = Aabb::new(8.2, -51.1, 8.2, 8.8, -49.3, 8.8);
            for (name, w) in [("client", &mut g.world), ("server", &mut g.server.host.server.world)] {
                assert!(w.get_block_collisions(&on_floor).is_empty(), "{name}: standing on the deep floor touches nothing");
                assert_eq!(w.get_block_collisions(&in_floor).len(), 1, "{name}: sinking into the deep floor collides");
            }
            // back on the surface: the deep sections go again (past the keep distance), the high band returns
            g.tp(80);
            assert!(!g.client_has_section(-4) && g.client_block(8, FLOOR_DEEP, 8) == 0, "the deep band left the window");
            assert!(g.client_has_section(18), "the high band came back");
            // a block change in the band reaches the client: one row, a few rows, then so many that the sections are sent whole
            g.tp(300);
            let before = (g.count(242), g.count(243), g.count(240));
            {
                let w = &mut g.server.host.server.world;
                assert!(w.set_block_with_metadata(3, 302, 4, 57, 0, 3));
            }
            g.run(3);
            assert_eq!(g.client_block(3, 302, 4), 57);
            assert_eq!(g.count(242), before.0 + 1, "one change is a BlockChangeV2");
            {
                let w = &mut g.server.host.server.world;
                for i in 0..5 {
                    assert!(w.set_block_with_metadata(3 + i, 303, 4, 41, 0, 3));
                }
                // (one of them below the core band's top: a core row in the same tick goes the old way)
                assert!(w.set_block_with_metadata(2, 250, 4, 41, 0, 3));
            }
            g.run(3);
            assert_eq!((0..5).map(|i| g.client_block(3 + i, 303, 4)).collect::<Vec<_>>(), vec![41; 5]);
            assert_eq!(g.client_block(2, 250, 4), 41, "the core row came by the v1 packet");
            assert_eq!(g.count(243), before.1 + 1, "five changes of one column are a BlocksChangeV2");
            {
                let w = &mut g.server.host.server.world;
                for x in 0..16 {
                    for z in 0..5 {
                        assert!(w.set_block_with_metadata(x, 310, z, 42, 0, 3));
                    }
                }
            }
            g.run(3);
            assert!(g.count(240) > before.2, "80 changes are sent as the whole section");
            for (x, z) in [(0, 0), (15, 4), (7, 2)] {
                assert_eq!(g.client_block(x, 310, z), 42);
            }
            assert_eq!(g.client_block(0, 310, 5), 0);
            // breaking it again
            {
                let w = &mut g.server.host.server.world;
                assert!(w.set_block_with_metadata(3, 302, 4, 0, 0, 3));
            }
            g.run(3);
            assert_eq!(g.client_block(3, 302, 4), 0);
            // the client's way back: a dig at y 302 is a DigV2 and the server reads it (the build limit refuses it: D3), a place likewise
            let dug = g.count(244);
            g.remote.send_dig(0, 3, 302, 4, 1);
            g.remote.send_use(3, 302, 4, 1, &None, (0.5, 0.5, 0.5));
            g.run(3);
            let _ = dug;
            assert!(g.events.iter().all(|e| !matches!(e, Event::Disconnected(_))), "the server accepts the v2 input of a negotiated client");
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A client that never lists the channel (an old Rust client) in a tall world: the core band as before, not one v2 packet, and a
/// band row never lands in the core band through a truncated y.
#[test]
fn an_old_client_in_a_tall_world_gets_the_core_band_and_no_v2_packet() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), true);
            g.tp(80);
            g.run(10);
            assert_eq!(g.remote.proto2, None);
            assert_eq!(g.world.bounds(), WorldBounds::VANILLA);
            assert_eq!(g.v2_packets(), 0);
            assert!(!g.server.host.server.net().players[0].v2.registered);
            assert!(g.world.chunk(0, 0).is_some_and(|c| c.ext.is_none()));
            g.tp(300);
            assert!(g.server_player_y() >= 299.0, "the server still moves the old client");
            {
                let w = &mut g.server.host.server.world;
                // 300 & 255 = 44: a v1 packet would put this block there
                assert!(w.set_block_with_metadata(3, 300, 4, 57, 0, 3));
                assert!(w.set_block_with_metadata(3, -100, 4, 57, 0, 3));
                for x in 0..16 {
                    for z in 0..5 {
                        assert!(w.set_block_with_metadata(x, 310, z, 42, 0, 3));
                    }
                }
            }
            g.run(5);
            assert_eq!(g.v2_packets(), 0);
            for y in [44, 156, 54, 38] {
                assert!(![57, 42].contains(&g.client_block(3, y, 4)), "no block was written at y {y}");
            }
            assert!(![57, 42].contains(&g.client_block(3, 310 & 255, 2)), "nor at the rows of the big change");
            assert_eq!(g.client_block(3, 300, 4), 0);
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A vanilla-bounds world: a client that lists the channel hears nothing about it and gets the very packets of one that does not.
#[test]
fn a_vanilla_bounds_world_sends_the_same_packets_to_a_v2_client_and_an_old_one() {
    let mut seen = Vec::new();
    for proto2_off in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let mut g = Game::open(tmp.path(), None, proto2_off);
        g.tp(80);
        g.run(10);
        assert_eq!(g.remote.proto2, None);
        assert_eq!(g.v2_packets(), 0);
        assert_eq!(g.world.bounds(), WorldBounds::VANILLA);
        assert!(g.world.chunk(0, 0).is_some_and(|c| c.ext.is_none()));
        let reg = g.server.host.server.net().players[0].v2.registered;
        assert_eq!(reg, !proto2_off, "the client's REGISTER is the only difference");
        seen.push(g.remote.packets_in.clone());
        g.finish();
    }
    assert_eq!(seen[0], seen[1], "the same packets, id by id");
}

/// Edge cases that could crash: a client that disconnects with sections sent, a player teleported far while sections are on their way, and a
/// second login after the first (the state of the old connection is gone).
#[test]
fn leaving_and_teleporting_with_sections_in_flight_does_not_break_the_window() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            g.run(5);
            // the chunks are still arriving while the player is sent up and down
            g.remote.send_chat("/tp McLocal 8 300 8");
            g.run(2);
            g.remote.send_chat("/tp McLocal 8 -60 8");
            g.run(2);
            g.remote.send_chat("/tp McLocal 8 400 8");
            g.run(40);
            assert!(g.client_has_section(18));
            let sent: u32 = g.server.host.server.net().players[0].v2.sent_count((0, 0));
            assert!(sent > 0);
            // far horizontally: the columns the player left are forgotten with their chunks
            g.remote.send_chat("/tp McLocal 800 300 800");
            g.run(40);
            assert_eq!(g.server.host.server.net().players[0].v2.sent_count((0, 0)), 0, "a column out of view has no record");
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Every cell of the box: the client's block light and sky light against the server's.
fn light_diffs(g: &mut Game, y0: i32, y1: i32) -> Vec<(i32, i32, i32, char, i32, i32)> {
    use mc_core::world::LightType;
    let mut out = Vec::new();
    for y in y0..y1 {
        for x in 0..16 {
            for z in 0..16 {
                for (name, t) in [('B', LightType::Block), ('S', LightType::Sky)] {
                    let s = g.server.host.server.world.get_light(t, x, y, z);
                    let c = g.world.get_light(t, x, y, z);
                    if s != c {
                        out.push((x, y, z, name, s, c));
                    }
                }
            }
        }
    }
    out
}

/// WG-D5b: the light of band rows reaches the client. A torch in a deep cave (its air spills light into the empty section above), a torch
/// placed and taken away afterwards, and a roof over the high band's sky: the client's light is the server's, cell by cell.
#[test]
fn the_light_of_band_sections_is_the_servers() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            use mc_core::world::LightType;
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            {
                // a torch on the deep floor (-52): its light fills the room and goes up into the empty sections above
                let w = &mut g.server.host.server.world;
                assert!(w.set_block_with_metadata(8, -51, 8, 50, 5, 3));
                assert_eq!(w.get_light(LightType::Block, 8, -51, 8), 14);
                assert_eq!(w.get_light(LightType::Block, 8, -40, 8), 3, "the server lights the empty section above");
            }
            g.tp(-50);
            g.run(10);
            assert_eq!(g.world.get_light(LightType::Block, 8, -51, 8), 14, "the torch's own cell");
            assert_eq!(g.world.get_light(LightType::Block, 9, -51, 8), 13);
            assert_eq!(g.world.get_light(LightType::Block, 8, -40, 8), 3, "the empty section above the torch's");
            let d = light_diffs(&mut g, -64, -32);
            assert!(d.is_empty(), "deep band light differs from the server's in {} cells, first {:?}", d.len(), &d[..d.len().min(8)]);
            // a torch placed later
            {
                let w = &mut g.server.host.server.world;
                assert!(w.set_block_with_metadata(3, -51, 3, 50, 5, 3));
            }
            g.run(5);
            assert_eq!(g.client_block(3, -51, 3), 50);
            let d = light_diffs(&mut g, -64, -32);
            assert!(d.is_empty(), "after a placed torch: {} cells differ, first {:?}", d.len(), &d[..d.len().min(8)]);
            // ... and taken away
            {
                let w = &mut g.server.host.server.world;
                assert!(w.set_block_with_metadata(8, -51, 8, 0, 0, 3));
            }
            g.run(5);
            let d = light_diffs(&mut g, -64, -32);
            assert!(d.is_empty(), "after a removed torch: {} cells differ, first {:?}", d.len(), &d[..d.len().min(8)]);
            // the high band: sky light under a roof placed over open sky
            g.tp(300);
            {
                let w = &mut g.server.host.server.world;
                for x in 6..11 {
                    for z in 6..11 {
                        assert!(w.set_block_with_metadata(x, 310, z, 1, 0, 3));
                    }
                }
            }
            g.run(5);
            let d = light_diffs(&mut g, 296, 330);
            assert!(d.is_empty(), "high band: {} cells differ, first {:?}", d.len(), &d[..d.len().min(8)]);
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}
