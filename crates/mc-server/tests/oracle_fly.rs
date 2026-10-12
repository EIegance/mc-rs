//! Differential test: the player flies east for 70 ticks (3 blocks a tick, bobbing, turning) and the connection handles
//! its movement packets; packets, positions and the player state match the original (worldfly.golden).

mod common;
use common::*;
use mc_core::entity::Entity;

/// The mobs the chunk population makes are not ported as entities yet: their tracker packets (spawn, data, attributes,
/// velocity, moves, teleports, head angles, events, removal) are left out.
const MOB_TRACKER: [u8; 1] = [38];

/// The entities the original makes that the port has: the rest ends the comparison one tick before they appear.
const SUPPORTED: [&str; 6] = ["Pig", "Sheep", "Cow", "Chicken", "FallingSand", "Item"];

#[test]
fn fly_north_matches_oracle() {
    fly("worldflyn.golden");
}

#[test]
fn fly_matches_oracle() {
    fly("worldfly.golden");
}

#[test]
fn fly_west_matches_oracle() {
    fly("worldflyw.golden");
}

#[test]
#[ignore = "unloading a chunk with entities needs their NBT (save and reload)"]
fn fly_south_matches_oracle() {
    fly("worldflys.golden");
}

fn fly(file: &str) {
    let mut run = start(file);
    // the client packets, queued for the tick they are read at
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &MOB_TRACKER);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 400);
    // up to the tick before the first entity the port does not have is added
    let first_unported = run
        .records
        .iter()
        .filter(|r| r.op == "entadd")
        .find(|r| match &r.tokens[2] {
            mc_golden::Token::Word(w) => w != "null" && !SUPPORTED.contains(&w.as_str()),
            _ => false,
        })
        .map(|r| r.v(0).i());
    let ticks = first_unported.map_or(states.len(), |t| (t as usize - 1).min(states.len()));
    eprintln!("{file}: comparing {ticks} ticks (first unported entity at {first_unported:?})");
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        set_identities(&mut run, k);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run.server.tick()));
        if let Err(e) = r {
            eprintln!("entities added: {:?}", run.server.world.entity_add_log.iter().take(60).collect::<Vec<_>>());
            std::panic::resume_unwind(e);
        }
        let s = &states[k];
        {
            let want: Vec<i32> = run.records.iter().filter(|r| r.op == "trackorder" && r.v(0).i() == t).flat_map(|r| (1..r.tokens.len()).map(move |j| r.v(j).i())).collect();
            let have = run.server.net().entity_map.order();
            assert_eq!(have, want, "tick {t}: the tracker's entity order");
        }
        match &run.server.world.entity_map[&run.eid] {
            Entity::Player(p) => {
                let have: Vec<u64> = vec![
                    p.base.x.to_bits(),
                    p.base.y.to_bits(),
                    p.base.z.to_bits(),
                    p.base.yaw.to_bits() as u64,
                    p.living.pitch.to_bits() as u64,
                    p.base.velocity_x.to_bits(),
                    p.base.velocity_y.to_bits(),
                    p.base.velocity_z.to_bits(),
                    p.base.fall_distance.to_bits() as u64,
                    p.base.on_ground as u64,
                    p.living.health.to_bits() as u64,
                    p.food_level as u64,
                    p.saturation.to_bits() as u64,
                    p.exhaustion.to_bits() as u64,
                ];
                let want: Vec<u64> = vec![
                    s.v(1).d_bits(),
                    s.v(2).d_bits(),
                    s.v(3).d_bits(),
                    s.v(4).f_bits() as u64,
                    s.v(5).f_bits() as u64,
                    s.v(7).d_bits(),
                    s.v(8).d_bits(),
                    s.v(9).d_bits(),
                    s.v(10).f_bits() as u64,
                    s.v(11).z() as u64,
                    s.v(12).f_bits() as u64,
                    s.v(13).i() as u64,
                    s.v(14).f_bits() as u64,
                    s.v(15).f_bits() as u64,
                ];
                let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "onGround", "health", "food", "saturation", "exhaustion"];
                for i in 0..have.len() {
                    assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
                }
            }
            _ => unreachable!(),
        }
        assert_eq!(run.server.net().players[run.idx].pending_chunks.len() as i32, s.v(6).i(), "tick {t}: pending chunks");
        check_world(&mut run, k);
        compare(&mut run, t, &MOB_TRACKER);
        total += want_for(&run.records, t).len();
    }
    eprintln!("{file}: {total} packets in {ticks} ticks identical");
}
