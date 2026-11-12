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
        Game::open_view(tmp, bounds, proto2_off, 3)
    }

    fn open_view(tmp: &std::path::Path, bounds: Option<WorldBounds>, proto2_off: bool, view: i32) -> Game {
        let pipe = MemoryPipe::new();
        let mut cfg = host_config(tmp);
        cfg.view_distance = view;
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

    /// [`Game::open`] with the world's own Deep (the generated rows under the bedrock layer, no platforms written), a viewer range of 3.
    fn open_real(tmp: &std::path::Path) -> Game {
        let pipe = MemoryPipe::new();
        let mut cfg = host_config(tmp);
        cfg.view_distance = 3;
        cfg.worldgen = Some("vanilla".into());
        cfg.worldgen_bounds = Some(WorldBounds::TALL);
        let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        server.host.server.net().cheats = true;
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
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
        // (the `ClientWorld` of a login, `game::remote::client_world`)
        let mut world = live_client_world();
        world.is_multiplayer = true;
        world.log_changes = false;
        world.item_random = Some(mc_jvm::JavaRandom::new(7));
        Game { server, remote, world, at: None, events: Vec::new() }
    }

    /// One game tick of the client's world beside [`Game::run`]: the clock and the block entities' tick (`Game::tick`'s `world.time += 1`, `client_tick_block_entities`).
    fn run_ticking(&mut self, n: usize) {
        for _ in 0..n {
            self.run(1);
            self.world.time += 1;
            self.world.client_tick_block_entities();
        }
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            if let Some((x, eye_y, feet_y, z, yaw, pitch)) = self.at {
                self.remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
            }
            self.server.step();
            // (the game's own order: the items the server told about fall and slide between its packets, `game/remote.rs`)
            self.remote.entities.tick_items(&mut self.world);
            for e in self.remote.tick(&mut self.world) {
                if let Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } = e {
                    self.at = Some((x, eye_y, feet_y, z, yaw, pitch));
                }
                self.events.push(e);
            }
            // (a delayed link, `set_lag`: what is due crosses at the end of the tick)
            self.server.pipe().lag_step();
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

/// DEEP-BLOCK-LAG: placing and breaking 20 blocks, one a tick, over a link with a 100 ms ping (1 tick each way), at y 100 (the core band, v1 packets) and
/// on a floor at y -52 (the Deep, v2 packets) with a torch next to the row (so every block changes light too). The light of a band used to go as a whole
/// section, blocks included: it reached the client after the next blocks were placed (and broken) and put the old ones back. Now no block of the
/// client's own is ever reverted, the client's blocks equal the server's when it settles, and the Deep sends about the packets the surface does.
#[test]
fn placing_and_breaking_fast_over_a_laggy_link_never_reverts_a_newer_change_in_the_deep() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut counts = Vec::new();
            for floor in [100, FLOOR_DEEP] {
                let tmp = tempfile::tempdir().unwrap();
                let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
                {
                    let w = &mut g.server.host.server.world;
                    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                        w.set_block_with_metadata(x, floor, z, STONE, 0, 3);
                        for y in floor + 1..floor + 6 {
                            w.set_block_with_metadata(x, y, z, 0, 0, 3);
                        }
                    }
                    // a torch next to the row
                    assert!(w.set_block_with_metadata(7, floor + 1, 9, 50, 5, 3));
                }
                g.tp(floor + 2);
                g.remote.send_chat("/gamemode 1");
                g.run(5);
                {
                    let net = g.server.host.server.net();
                    net.players[0].teleported = true;
                    let eid = net.players[0].eid;
                    if let Some(mc_core::entity::Entity::Player(p)) = g.server.host.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[p.selected_slot as usize] = Some(mc_core::item::ItemStack::new(STONE, 64, 0));
                    } else {
                        panic!("the player");
                    }
                }
                g.run(10);
                let cells: Vec<(i32, i32)> = (10..=12).flat_map(|z| (5..=11).map(move |x| (x, z))).take(20).collect();
                let item = Some(mc_core::item::ItemStack::new(STONE, 1, 0));
                g.server.pipe().set_lag(1);
                let before: std::collections::BTreeMap<u8, u32> = [52u8, 53, 240, 242, 243, 249].iter().map(|&id| (id, g.count(id))).collect();
                for breaking in [false, true] {
                    for (i, &(x, z)) in cells.iter().enumerate() {
                        let (y, want) = (floor + 1, if breaking { 0 } else { STONE });
                        // the client's own change at once (the prediction), the packet on its way
                        g.world.set_block_with_metadata(x, y, z, want, 0, 3);
                        if breaking {
                            g.remote.send_dig(0, x, y, z, 1);
                        } else {
                            g.remote.send_use(x, floor, z, 1, &item, (0.5, 1.0, 0.5));
                        }
                        g.run(1);
                        for &(px, pz) in &cells[..=i] {
                            assert_eq!(
                                g.client_block(px, y, pz),
                                want,
                                "floor {floor}, {}: the block at ({px}, {y}, {pz}) was put back after block {i}",
                                if breaking { "breaking" } else { "placing" }
                            );
                        }
                    }
                    g.run(12);
                    for &(x, z) in &cells {
                        let (s, c) = (g.server.host.server.world.get_block(x, floor + 1, z), g.client_block(x, floor + 1, z));
                        assert_eq!(s, if breaking { 0 } else { STONE }, "floor {floor}: the server did the change at ({x}, {z})");
                        assert_eq!(c, s, "floor {floor}: the client's world is the server's at ({x}, {z})");
                    }
                }
                // (the Deep's light is the server's by BandLight; the core band's is each side's own relight, as in vanilla)
                let d = if floor < 0 { light_diffs(&mut g, floor - 2, floor + 8) } else { Vec::new() };
                assert!(d.is_empty(), "floor {floor}: light differs in {} cells, first {:?}", d.len(), &d[..d.len().min(6)]);
                let delta: std::collections::BTreeMap<u8, u32> = before.iter().map(|(&id, &n)| (id, g.count(id) - n)).collect();
                eprintln!("floor {floor}: packets during 40 changes at 100 ms: {delta:?}");
                counts.push(delta);
                g.finish();
            }
            let (surface, deep) = (&counts[0], &counts[1]);
            assert_eq!(deep[&240], 0, "no whole section is sent for a block change in the Deep");
            assert!(deep[&242] + deep[&243] > 0 && surface[&52] + surface[&53] > 0);
            // (the v1 counts hold the world's own noise besides the 40 changes; the Deep answers a click with about the packets the surface does, as BlockChangeV2)
            let (s, d) = (surface[&52] + surface[&53], deep[&242] + deep[&243]);
            assert!(s >= 100 && (80..=3 * 40).contains(&d), "block packets: surface {s}, Deep {d} for 40 changes");
            assert!(deep[&249] <= 4 * 40, "light packets: {}", deep[&249]);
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

/// WG-D9: random edits across the band edges (y 255 | 256, -1 | 0, the world's floor and ceiling) while the player moves up and down: whatever sections the
/// client holds after the protocol-v2 sync are cell for cell what the server holds (block and metadata), and it holds the ones around the player.
#[test]
fn a_random_edit_stream_across_the_band_edges_leaves_the_client_store_equal_to_the_server() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }
    const STATIC_BLOCKS: [i32; 14] = [0, 1, 3, 4, 5, 7, 12, 13, 20, 24, 41, 45, 89, 98];
    const ROWS: [i32; 20] = [-128, -127, -113, -112, -17, -16, -2, -1, 0, 1, 15, 16, 254, 255, 256, 257, 272, 400, 510, 511];
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            // (`WG_FUZZ_CLIENT_SEED` / `WG_FUZZ_CLIENT_STEPS` for a longer hunt)
            let mut rng = Rng(std::env::var("WG_FUZZ_CLIENT_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0xD9));
            let steps: i32 = std::env::var("WG_FUZZ_CLIENT_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(28);
            let mut checked_cells = 0u64;
            let mut held_band_sections = 0u32;
            let mut changes_sent = 0u32;
            let mut in_flight = 0u64;
            for step in 0..steps {
                // the player goes somewhere new every other step (the vertical window moves)
                if step % 2 == 0 {
                    let y = [80, 300, -50, 200, 400, -100, 260, -10][rng.next(8) as usize];
                    g.tp(y);
                }
                // 1 to 90 edits: a few rows of one column (a BlocksChangeV2), or scattered, or enough for a section to go whole
                let n = [1, 3, 8, 40, 90][rng.next(5) as usize];
                let before = (240..=247u8).map(|id| g.count(id)).sum::<u32>();
                {
                    let w = &mut g.server.host.server.world;
                    for _ in 0..n {
                        let (x, z) = (rng.next(16) as i32, rng.next(16) as i32);
                        let y = if rng.next(4) == 0 { rng.next(640) as i32 - 128 } else { ROWS[rng.next(ROWS.len() as u64) as usize] };
                        let id = [0, 0, 1, 4, 5, 20, 41, 89][rng.next(8) as usize];
                        w.set_block_with_metadata(x, y, z, id, 0, 3);
                    }
                }
                g.run(26);
                changes_sent += (240..=247u8).map(|id| g.count(id)).sum::<u32>() - before;
                // the server's cells in every section the client should hold (the core band's, and the band sections the server sent), now ...
                let mut snap: Vec<(i32, i32, i32, i32, i32)> = Vec::new();
                for cx in -3..=3 {
                    for cz in -3..=3 {
                        let Some(c) = g.world.chunk(cx, cz) else { continue };
                        // (what the server sent and has not dropped; the client may hold more - empty sections its light writes made - which prove nothing)
                        let sent: Vec<i32> = (-8..32).filter(|&sy| !(0..16).contains(&sy) && g.server.host.server.net().players[0].v2.has_section((cx, cz), sy)).collect();
                        for &sy in &sent {
                            assert!(c.section_at(sy << 4).is_some(), "step {step}: the server sent section {sy} of ({cx},{cz}) and the client has none");
                        }
                        let held: Vec<i32> = (0..16).filter(|&sy| c.section_at(sy << 4).is_some()).chain(sent).collect();
                        for sy in held {
                            if !(0..16).contains(&sy) {
                                held_band_sections += 1;
                            }
                            for i in 0..4096 {
                                let (x, y, z) = (cx * 16 + (i & 15), sy * 16 + (i >> 8), cz * 16 + ((i >> 4) & 15));
                                let w = &mut g.server.host.server.world;
                                snap.push((x, y, z, w.get_block(x, y, z), w.get_block_metadata(x, y, z)));
                            }
                        }
                    }
                }
                // ... and the client's, a few ticks later: a cell the server changed in between (a fluid, a falling block that landed, leaves) is in flight
                // - it is a tick behind by design - and not compared; every other cell must be what the server has
                g.run(3);
                for (x, y, z, sb, sm) in snap {
                    let w = &mut g.server.host.server.world;
                    if (w.get_block(x, y, z), w.get_block_metadata(x, y, z)) != (sb, sm) {
                        in_flight += 1;
                        continue;
                    }
                    let (cb, cm) = (g.world.get_block(x, y, z), g.world.get_block_metadata(x, y, z));
                    // (growing blocks - leaves, cane, crops, saplings, cactus - change their metadata without a packet in vanilla, flag 4 of `setBlockMetadata`:
                    // the id is compared for them, the metadata for the blocks the fuzz and the generator leave alone)
                    let (cm, sm) = if STATIC_BLOCKS.contains(&sb) { (cm, sm) } else { (0, 0) };
                    if (cb, cm) != (sb, sm) {
                        let (cx, cz, sy) = (x >> 4, z >> 4, y >> 4);
                        let server_thinks = g.server.host.server.net().players[0].v2.has_section((cx, cz), sy);
                        let py = g.server_player_y();
                        panic!("step {step}: the client has {cb}:{cm} at ({x},{y},{z}), the server {sb}:{sm}; the player is at y {py:.1}, the server thinks the client has section {sy} of ({cx},{cz}): {server_thinks}");
                    }
                    checked_cells += 1;
                }
            }
            assert!(held_band_sections > 20 && checked_cells > 100_000 && changes_sent > 10, "the fuzz really compared band sections ({held_band_sections} held, {checked_cells} cells, {changes_sent} v2 packets)");
            eprintln!("client store == server: {checked_cells} cells in {held_band_sections} band section views, {changes_sent} v2 packets; {in_flight} cells were in flight (changed by the server during the 3 ticks) and not compared");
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

/// DEEP-EXPOSED-VIEW: a shaft through the surface and the bedrock into the Deep. A surface player whose client asked for the deep view has the Deep
/// sections under the opening (and in the columns next to it); one that did not, and one over a world with no opening, gets none. The opening closing
/// again takes them away.
#[test]
fn an_opening_through_the_bedrock_sends_the_deep_under_it_to_a_client_that_asked_for_it() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut counts = Vec::new();
            for (hole, ask) in [(false, true), (true, false), (true, true), (false, false)] {
                let tmp = tempfile::tempdir().unwrap();
                let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
                g.remote.deep_view_force = Some(ask);
                if hole {
                    let w = &mut g.server.host.server.world;
                    // the shaft: 3 x 3 at (7..=9, 7..=9), from the sky down to y -20, a stone floor under it
                    for (x, z) in (7..=9).flat_map(|x| (7..=9).map(move |z| (x, z))) {
                        for y in (-20..=310).rev() {
                            w.set_block_with_metadata(x, y, z, 0, 0, 3);
                        }
                        w.set_block_with_metadata(x, -21, z, STONE, 0, 3);
                    }
                    // (a stone in the next column's Deep, so that it has a section to send)
                    w.set_block_with_metadata(20, -25, 8, STONE, 0, 3);
                    let h = w.chunk(0, 0).unwrap().height_map[(8 << 4 | 8) as usize];
                    assert!(h < 0, "the column is open down to the Deep: height {h}");
                }
                g.tp(80);
                g.run(40);
                assert_eq!(g.remote.proto2, Some(WorldBounds::TALL));
                let deep = (-3..0).any(|sy| g.client_has_section(sy));
                let neighbour = (-3..0).any(|sy| g.world.chunk(1, 0).is_some_and(|c| c.section_at(sy << 4).is_some()));
                if hole && ask {
                    assert!(g.client_has_section(-2) && g.client_block(8, -21, 8) == STONE, "the shaft's floor is there");
                    assert!(neighbour, "the column next to the shaft's has its sections too (a wall may stand in it)");
                    assert!(!g.client_has_section(-4), "not the whole Deep: only to one section under the floor");
                    // the opening closes: the sections go
                    {
                        let w = &mut g.server.host.server.world;
                        for (x, z) in (7..=9).flat_map(|x| (7..=9).map(move |z| (x, z))) {
                            for y in -5..=5 {
                                w.set_block_with_metadata(x, y, z, 7, 0, 3);
                            }
                        }
                    }
                    g.run(60);
                    assert!(!g.client_has_section(-2), "a closed bedrock sends no Deep: it was dropped");
                } else {
                    assert!(!deep, "hole {hole}, asked {ask}: nothing of the Deep reaches a surface player");
                }
                counts.push(g.count(240));
                g.finish();
            }
            // (no opening: asking changes nothing - the same band packets as a client that did not ask)
            assert_eq!(counts[0], counts[3], "no opening, no extra band packet: {counts:?}");
            assert!(counts[2] > counts[0], "the opening cost its sections: {counts:?}");
            assert!(counts[2] - counts[1] <= 27, "a few packets: the sections under the opening, {counts:?}");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// DEEP-ENTITIES: the server tells a player about the items and orbs of the Deep round him (the tracker looks at chunk columns), but the Deep
/// sections come in the vertical window only (64 blocks): the client had nothing under an item 80 blocks below it, so its copy of the item
/// (the client moves items and orbs between the server's packets) fell through air, and the server's packets - a nil move every 60 ticks for
/// an item at rest - put it back each time. Now what the client has no rows for does not move.
#[test]
fn an_item_and_an_orb_in_deep_rows_the_client_has_not_been_sent_stay_where_the_server_has_them() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            const DEEP_FLOOR: i32 = -125;
            const HIGH_UP: i32 = -32;
            {
                let w = &mut g.server.host.server.world;
                for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                    assert!(w.set_block_with_metadata(x, HIGH_UP, z, STONE, 0, 3));
                    assert!(w.set_block_with_metadata(x, DEEP_FLOOR, z, STONE, 0, 3));
                }
            }
            g.tp(HIGH_UP + 1);
            g.run(40);
            assert!(!g.client_has_section(-8), "the floor 90 blocks down is out of the window (the test's premise)");
            assert!(g.client_has_section(-2), "the platform the player stands on is in it");
            let (item, orb) = {
                let w = &mut g.server.host.server.world;
                let mut it = mc_core::entity::ItemEntity::new(8.5, f64::from(DEEP_FLOOR) + 1.5, 8.5, mc_core::item::ItemStack::new(280, 1, 0));
                it.velocity_set = true;
                let a = w.add_entity_id(mc_core::entity::Entity::Item(it)).expect("the chunk is loaded");
                let b = w.add_entity_id(mc_core::entity::Entity::XpOrb(mc_core::entity::XpOrbEntity::new(9.5, f64::from(DEEP_FLOOR) + 1.5, 9.5, 3, 5))).expect("the chunk is loaded");
                (a, b)
            };
            // (the server's own copies rest on the floor at -124)
            g.run(250);
            let server_y = |g: &Game, id: u64| g.server.host.server.world.entity_map.get(&id).map(|e| e.base().y);
            let (sy_item, sy_orb) = (server_y(&g, item).expect("the item is in the server's world"), server_y(&g, orb).expect("the orb is in the server's world"));
            assert!(sy_item > f64::from(DEEP_FLOOR), "the server's item rests on the floor: {sy_item}");
            // (the client's copies of THESE two, by the server's network ids: a surface item of the generated world, a drop of a decaying leaf, is
            // another entity and is where it falls)
            let nid = |g: &Game, id: u64| g.server.host.server.world.entity_map.get(&id).map(|e| e.base().network_id).expect("the entity is in the server's world");
            let mut seen = (false, false);
            if let Some(r) = g.remote.entities.map.get(&nid(&g, item)) {
                seen.0 = true;
                let y = r.entity.base().y;
                assert!(matches!(r.entity, mc_core::entity::Entity::Item(_)));
                assert!((y - sy_item).abs() < 0.4, "the client's item is at {y}, the server's at {sy_item}");
            }
            if let Some(r) = g.remote.entities.map.get(&nid(&g, orb)) {
                seen.1 = true;
                let y = r.entity.base().y;
                assert!(matches!(r.entity, mc_core::entity::Entity::XpOrb(_)));
                assert!((y - sy_orb).abs() < 0.4, "the client's orb is at {y}, the server's at {sy_orb}");
            }
            assert_eq!(seen, (true, true), "the client knows both");
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// DEEP-SLOW-CHUNKS: a fast fall from y 80 to y -60 (4 blocks a tick, as `/tp` steps) and the ticks the far Deep takes to arrive after the landing, with
/// the window of before (`legacy_window`: 8 columns a tick, the far ring only below y -16) and now (16 a tick, the ring started by the fall).
#[test]
fn a_fast_fall_into_the_deep_has_the_far_deep_sooner() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut ticks = Vec::new();
            for legacy in [true, false] {
                let tmp = tempfile::tempdir().unwrap();
                let mut g = Game::open_view(tmp.path(), Some(WorldBounds::TALL), false, 8);
                g.server.host.server.world.set_deep_fill(mc_core::world::DeepFill::Stone);
                g.tp(80);
                g.run(60);
                g.server.host.server.net().players[0].v2.legacy_window = legacy;
                let deep_columns = |g: &Game| g.world.chunk_map().values().filter(|c| c.section_at(-4 << 4).is_some()).count();
                assert!(deep_columns(&g) < 30, "the surface player has only the near Deep: {}", deep_columns(&g));
                // the fall: a /tp a tick, 4 blocks each
                let mut y = 80;
                while y > -60 {
                    y -= 4;
                    g.remote.send_chat(&format!("/tp McLocal 8 {y} 8"));
                    g.run(1);
                }
                let loaded = g.world.chunk_map().len();
                let mut waited = 0;
                while deep_columns(&g) + 4 < loaded && waited < 400 {
                    g.run(1);
                    waited += 1;
                }
                eprintln!("[fall] legacy {legacy}: {} of {loaded} columns have the Deep {waited} ticks after the landing", deep_columns(&g));
                assert!(waited < 400, "the whole ring arrives");
                ticks.push(waited);
                g.finish();
            }
            assert!(ticks[1] < ticks[0], "the far Deep is there sooner after the fall (before {} ticks, now {}): {ticks:?}", ticks[0], ticks[1]);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// DEEP-ENTITIES (the user's "TNT that goes up and down" and "laggy ghost items" near y 0): a primed TNT dropped from y 10 to the Deep and items
/// that start at y 2, -2 and -40 (an explosion's: thrown up) are followed by the client as they are by the server - the client's y is within
/// a block of the server's every tick and never jumps up while the server's falls - across y 0 and down to a floor at y -60. The client lifted
/// every entity that a move packet left a hair into a block to y 0 (`setPositionAndRotation2`'s `d3` started at 0), so a landing item went up
/// to y 0.125 and fell again.
#[test]
fn falling_tnt_and_thrown_items_below_zero_are_followed_by_the_client_as_at_the_surface() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let tmp = tempfile::tempdir().unwrap();
            let mut g = Game::open(tmp.path(), Some(WorldBounds::TALL), false);
            {
                let w = &mut g.server.host.server.world;
                for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                    assert!(w.set_block_with_metadata(x, -60, z, STONE, 0, 3));
                    // (the platform of `Game::open` at -52 is in the way of the shaft)
                    if !(6..=10).contains(&x) || !(6..=10).contains(&z) {
                        continue;
                    }
                    for y in -59..=40 {
                        w.set_block_with_metadata(x, y, z, 0, 0, 3);
                    }
                }
            }
            g.remote.send_chat("/tp McLocal 13 -59 13");
            g.run(40);
            assert!(g.at.is_some_and(|a| (a.2 + 59.0).abs() < 1.0), "the player stands on the platform at -60");
            let ids: Vec<u64> = {
                let w = &mut g.server.host.server.world;
                let mut v = Vec::new();
                let mut t = mc_core::entity::PrimedTntEntity::new(8.5, 10.0, 8.5);
                t.fuse = 400;
                v.push(w.add_entity_id(mc_core::entity::Entity::PrimedTnt(t)).expect("the chunk is loaded"));
                for (k, y) in [2.0, -2.0, -40.0].into_iter().enumerate() {
                    let mut it = mc_core::entity::ItemEntity::new(7.5 + k as f64, y, 7.5 + k as f64, mc_core::item::ItemStack::new(280 + k as i32, 1, 0));
                    it.velocity_set = true;
                    it.base.velocity_y = 0.2;
                    it.base.velocity_x = 0.05;
                    v.push(w.add_entity_id(mc_core::entity::Entity::Item(it)).expect("the chunk is loaded"));
                }
                v
            };
            let nids: Vec<i32> = ids.iter().map(|id| g.server.host.server.world.entity_map[id].base().network_id).collect();
            let mut last: Vec<Option<f64>> = vec![None; 4];
            for tick in 0..90 {
                g.run(1);
                for k in 0..4 {
                    let Some(sy) = g.server.host.server.world.entity_map.get(&ids[k]).map(|e| e.base().y) else { continue };
                    let Some(cy) = g.remote.entities.map.get(&nids[k]).map(|r| r.entity.base().y) else { continue };
                    if tick > 4 {
                        // (a primed TNT falls 2 blocks a tick at the end: the server's updates come every 10 ticks, the client is a tick behind)
                        let slack = if k == 0 { 2.6 } else { 1.0 };
                        assert!((cy - sy).abs() < slack, "entity {k}, tick {tick}: the client has it at {cy}, the server at {sy}");
                        if let Some(prev) = last[k] {
                            assert!(cy - prev < 0.5, "entity {k}, tick {tick}: the client's y jumped up from {prev} to {cy} (server {sy})");
                        }
                    }
                    last[k] = Some(cy);
                }
            }
            assert!(last.iter().all(|l| l.is_some()), "the client knew all four");
            for (k, l) in last.iter().enumerate().skip(1) {
                assert!(l.unwrap() < -58.0 && l.unwrap() > -60.0, "item {k} lies on the platform: {l:?}");
            }
            g.finish();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// One placement of [`deep_beacon_scene`]: the column, the beacon's row, how the column above and under it is built, the item placed.
#[derive(Clone, Copy, Debug)]
struct BeaconCase {
    x: i32,
    z: i32,
    by: i32,
    /// "real": the column as generated (a gold block under the cell); "shaft": the cells up to -1 cleared (the bedrock layer stays over it);
    /// "bedrock": bedrock at -1 and clear under it; "open": a 3 x 3 shaft from the beacon's row to y 255, through the bedrock layer, open to the
    /// sky (the user's shaft at -5034, -6263); "pyramid": "open" with a gold layer 3 x 3 and an iron layer 5 x 5 under the beacon.
    variant: &'static str,
    item: i32,
}

/// DEEP-BEACON-HANG: beacons (a torch, glowstone) placed in the Deep through the client's own path: its `useOn` prediction in its world, the click
/// to the server, the server's block change and block entity packet, then `ticks` client ticks (the beacon measures its pyramid at tick 80 / 160).
/// The whole run ends in 240 s or it is the hang. The player stands next to each case first (the server refuses a click out of reach, and the
/// client's block goes back). Returns, for each case, the block the client and the server hold in the cell, and the precipitation height of
/// the column as the client's world (its rain) and the server's (its weather tick) read it, and what a plain scan of the server's column says it is.
fn deep_beacon_scene(cases: Vec<BeaconCase>, ticks: usize) -> Vec<(BeaconCase, i32, i32, i32, i32, i32)> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let r = std::panic::catch_unwind(move || {
                let tmp = tempfile::tempdir().unwrap();
                let mut g = Game::open_real(tmp.path());
                {
                    let w = &mut g.server.host.server.world;
                    // the pocket the player stands in (x 1..3, z 1..3, rows -6..-3)
                    for x in 1..4 {
                        for z in 1..4 {
                            for y in -6..-2 {
                                w.set_block_with_metadata(x, y, z, 0, 0, 3);
                            }
                        }
                    }
                    for c in &cases {
                        let BeaconCase { x, z, by, variant, .. } = *c;
                        let open = variant == "open" || variant == "pyramid";
                        if open {
                            for dx in -1..=1 {
                                for dz in -1..=1 {
                                    for y in by..=255 {
                                        w.set_block_with_metadata(x + dx, y, z + dz, 0, 0, 3);
                                    }
                                }
                            }
                        }
                        w.set_block_with_metadata(x, by - 1, z, 41, 0, 3);
                        w.set_block_with_metadata(x, by, z, 0, 0, 3);
                        match variant {
                            "shaft" => {
                                for y in by + 1..=-1 {
                                    w.set_block_with_metadata(x, y, z, 0, 0, 3);
                                }
                            }
                            "bedrock" => {
                                for y in by + 1..=-2 {
                                    w.set_block_with_metadata(x, y, z, 0, 0, 3);
                                }
                                if by < -1 {
                                    w.set_block_with_metadata(x, -1, z, 7, 0, 3);
                                }
                            }
                            "pyramid" => {
                                for dx in -2..=2 {
                                    for dz in -2..=2 {
                                        w.set_block_with_metadata(x + dx, by - 2, z + dz, 42, 0, 3);
                                        if dx.abs() <= 1 && dz.abs() <= 1 {
                                            w.set_block_with_metadata(x + dx, by - 1, z + dz, 41, 0, 3);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                g.remote.send_chat("/gamemode 1");
                g.run(3);
                g.tp(-5);
                g.run(10);
                let mut body = g.world.new_server_player("McLocal", (2, -5, 2), 0, 0);
                body.base.eye_height = 1.62;
                body.base.set_position(2.5, -5.0, 2.5);
                let mut out = Vec::new();
                for c in &cases {
                    let BeaconCase { x, z, by, variant, item } = *c;
                    {
                        let net = g.server.host.server.net();
                        net.players[0].teleported = true;
                        let eid = net.players[0].eid;
                        if let Some(mc_core::entity::Entity::Player(p)) = g.server.host.server.world.entity_map.get_mut(&eid) {
                            p.inventory.items[p.selected_slot as usize] = Some(mc_core::item::ItemStack::new(item, 64, 0));
                        }
                    }
                    g.remote.send_chat(&format!("/tp McLocal {} {} {}", f64::from(x) + 1.5, by.max(-120), f64::from(z) + 0.5));
                    g.run(30);
                    eprintln!("case {c:?}: the client has the gold block: {}", g.client_block(x, by - 1, z));
                    let mut stack = mc_core::item::ItemStack::new(item, 64, 0);
                    let shape = body.base.shape;
                    let took = g.world.client_item_use_on(&mut body, &mut stack, x, by - 1, z, 1, (0.5, 1.0, 0.5), &[], &[shape], &[]);
                    eprintln!("  took {took}, client block now {}", g.world.get_block(x, by, z));
                    g.remote.send_use(x, by - 1, z, 1, &Some(mc_core::item::ItemStack::new(item, 64, 0)), (0.5, 1.0, 0.5));
                    g.run_ticking(ticks);
                    let (client, server) = (g.client_block(x, by, z), g.server.host.server.world.get_block(x, by, z));
                    eprintln!("  client {client} server {server} ({variant})");
                    // (what the weather of the column asks: a walk that never ended here was the hang, `precipitation_tests`)
                    let (h_client, h_server) = (g.world.get_precipitation_height(x, z), g.server.host.server.world.get_precipitation_height(x, z));
                    // (one above the highest block that blocks movement or is liquid, -1 for none: the cells above the shaft may have filled with water)
                    let scan = (-127..256)
                        .rev()
                        .find(|&y| {
                            let id = g.server.host.server.world.get_block(x, y, z);
                            id != 0 && {
                                let m = mc_core::block::by_id(id).expect("registered").material.props();
                                m.blocks_movement || m.liquid
                            }
                        })
                        .map_or(-1, |y| y + 1);
                    eprintln!("  precipitation height: client {h_client}, server {h_server}, scan {scan}");
                    out.push((*c, client, server, h_client, h_server, scan));
                    // and broken again
                    g.world.set_block_with_metadata(x, by, z, 0, 0, 3);
                    g.remote.send_dig(0, x, by, z, 1);
                    g.run_ticking(5);
                }
                g.finish();
                out
            });
            let _ = tx.send(r.ok());
        })
        .unwrap();
    match rx.recv_timeout(std::time::Duration::from_secs(240)) {
        Ok(Some(v)) => v,
        Ok(None) => panic!("the scene panicked"),
        Err(e) => panic!("the client's placing did not end in 240 s: that is the hang ({e:?})"),
    }
}

/// DEEP-BEACON-HANG: a beacon (and a torch, a glowstone block) in a Deep column as generated, with the shaft up to the bedrock cleared and with bedrock
/// at -1; rows -1, -2, -3 and -14..-17.
#[test]
fn a_beacon_placed_in_the_deep_by_the_client_ends() {
    let rows = [-2, -3, -17];
    let mut cases = Vec::new();
    for (i, &by) in rows.iter().enumerate() {
        for (j, variant) in ["real", "shaft", "bedrock"].into_iter().enumerate() {
            for (k, &item) in [138, 89, 50].iter().enumerate() {
                if item == 138 || by == -2 {
                    cases.push(BeaconCase { x: 6 + i as i32, z: 6 + (j * 3 + k) as i32, by, variant, item });
                }
            }
        }
    }
    let out = deep_beacon_scene(cases, 100);
    // (a cell of the Deep may fill with water meanwhile: only what the server has kept is compared)
    let kept: Vec<_> = out.iter().filter(|o| o.2 == o.0.item).collect();
    assert!(kept.len() * 2 >= out.len(), "most placements were kept by the server: {out:?}");
    assert!(kept.iter().all(|o| o.1 == o.0.item), "the client holds what the server kept: {out:?}");
}

/// DEEP-BEACON-HANG: the user's column, a 3 x 3 shaft with a ladder from the surface through the bedrock layer into the Deep, a beacon at its bottom
/// (open to the sky: the real sky is asked, the beam runs 256 blocks up), with and without a pyramid.
#[test]
fn a_beacon_at_the_bottom_of_an_open_shaft_in_the_deep_ends() {
    let mut cases = Vec::new();
    for (i, &by) in [-2, -1, -3, -14, -17].iter().enumerate() {
        for (j, variant) in ["open", "pyramid"].into_iter().enumerate() {
            cases.push(BeaconCase { x: 10 + 6 * i as i32, z: 10 + 8 * j as i32, by, variant, item: 138 });
        }
    }
    let out = deep_beacon_scene(cases, 170);
    // (the beacon is the highest block of its open column: the rain lands one above it, at -1 for the row -2 that hung the game)
    let kept: Vec<_> = out.iter().filter(|o| o.2 == o.0.item).collect();
    assert!(kept.len() >= 6, "most beacons were kept by the server: {out:?}");
    for &&(c, client, _, h_client, h_server, scan) in &kept {
        assert_eq!(client, c.item, "{c:?}");
        assert_eq!((h_client, h_server), (scan, scan), "{c:?}");
    }
    assert!(kept.iter().any(|o| o.5 == o.0.by + 1), "at least one beacon is the top of its column: {out:?}");
}
