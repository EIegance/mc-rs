//! Differential test: a player joins and 300 server ticks run; the packets the connection receives (tick, id, length,
//! hash of the bytes) match the original's (oracle/golden/worldjoin.golden, PlayerProbe).

use mc_core::biome_layer::WorldGeneratorType;
use mc_golden::load;
use mc_server::Server;

const TICK_LCG: i32 = 0x5DEECE6;
const TICK_SOUND_COOLDOWN: i32 = 300;
const KEEPALIVE_SEED: i64 = 4711;

/// The entity tracker's packets are not ported yet: spawn, velocity, move, teleport, entity data, attributes.
const TRACKER: [u8; 6] = [23, 28, 31, 34, 40, 44];

#[test]
fn join_matches_oracle() {
    let records = load("worldjoin.golden");
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let generated = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom").v(0).l();
    assert_eq!(world.random.internal_seed(), generated, "World.random after generation");
    world.random_tick_lcg = TICK_LCG;
    world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
    world.init_weather_and_darkness();
    let warm = records.iter().find(|r| r.op == "circwarm").expect("circwarm").v(0).i();
    for _ in 0..warm {
        world.tick_server();
    }
    assert_eq!(world.random.internal_seed(), records.iter().find(|r| r.op == "seedwarm").unwrap().v(0).l(), "World.random after the warm-up");
    // as the probe: every entity from generation (the warm-up's drops) is gone; the entity counter and Math.random()
    // are reset before the player is made
    world.entity_order.clear();
    world.entity_map.clear();
    world.entity_sections.clear();
    world.item_spawns.clear();
    world.item_serial = 0;
    world.tnt_serial = 0;
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(4242);
    let info = records.iter().find(|r| r.op == "playerinfo").expect("playerinfo");
    world.next_network_id = info.v(0).i();
    let mut server = Server::new(world, 10, 20, 16);
    server.net().keepalive_random = mc_jvm::JavaRandom::new(KEEPALIVE_SEED);
    let idx = server.login("probe");
    assert_eq!(server.world.random.internal_seed(), records.iter().find(|r| r.op == "seedlogin").unwrap().v(0).l(), "World.random after the login");
    // the player: network id, position, entity Randoms made
    let eid = server.net().players[idx].eid;
    match &server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => {
            assert_eq!(p.base.network_id, info.v(0).i(), "network id");
            assert_eq!(p.base.x.to_bits(), info.v(1).d_bits(), "x");
            assert_eq!(p.base.y.to_bits(), info.v(2).d_bits(), "y");
            assert_eq!(p.base.z.to_bits(), info.v(3).d_bits(), "z");
        }
        _ => unreachable!(),
    }
    assert_eq!(server.world.entity_randoms, info.v(4).i() as i64, "entity Randoms made");

    let want_for = |t: i32| -> Vec<(u8, usize, i64, Option<Vec<u8>>)> {
        let mut out = Vec::new();
        let mut it = records.iter().filter(|r| (r.op == "sent" || r.op == "sentx") && r.v(0).i() == t).peekable();
        // `sent` lines come with a `sentx` line (the bytes) when short, right after
        while let Some(r) = it.next() {
            if r.op == "sent" {
                let id = r.v(1).i() as u8;
                let bytes = it.peek().filter(|n| n.op == "sentx" && n.v(1).i() == id as i32).map(|n| n.bytes(2).to_vec());
                if bytes.is_some() {
                    it.next();
                }
                out.push((id, r.v(2).i() as usize, r.v(3).l(), bytes));
            }
        }
        out
    };
    let compare = |server: &mut Server, t: i32| {
        let mine: Vec<_> = server.net().players[idx]
            .sent
            .iter()
            .filter(|s| s.tick == t && !TRACKER.contains(&s.id))
            .map(|s| (s.id, s.len, s.hash, s.bytes.clone()))
            .collect();
        let want: Vec<_> = want_for(t).into_iter().filter(|w| !TRACKER.contains(&w.0)).collect();
        if mine.len() != want.len() || mine.iter().zip(&want).any(|(a, b)| (a.0, a.1, a.2) != (b.0, b.1, b.2)) {
            let show = |v: &[(u8, usize, i64, Option<Vec<u8>>)]| {
                v.iter().take(40).map(|(id, len, h, b)| format!("{id}/{len}/{h}{}", b.as_ref().map(|b| format!(" {}", mc_net::hex(b))).unwrap_or_default())).collect::<Vec<_>>().join("\n  ")
            };
            panic!("tick {t}: packets differ\n want ({}):\n  {}\n have ({}):\n  {}", want.len(), show(&want), mine.len(), show(&mine));
        }
    };
    compare(&mut server, 0);
    let states: Vec<_> = records.iter().filter(|r| r.op == "tickstate").collect();
    let orders: Vec<_> = records.iter().filter(|r| r.op == "tickorder").collect();
    let ticks = states.len();
    assert_eq!(ticks, 300);
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        let o = orders[k];
        server.world.identity_override = Some(
            (0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect(),
        );
        server.tick();
        let s = states[k];
        assert_eq!(server.world.random.internal_seed(), s.v(2).l(), "tick {t}: World.random");
        assert_eq!(server.world.scheduled_ticks().count() as i32, s.v(3).i(), "tick {t}: pending scheduled ticks");
        assert_eq!(server.world.random_tick_lcg, s.v(4).i(), "tick {t}: randomTickLCG");
        compare(&mut server, t);
        total += want_for(t).len();
    }
    eprintln!("join: {total} packets in 300 ticks identical (the tracker's excluded)");
}
