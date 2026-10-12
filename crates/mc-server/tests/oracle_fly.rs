//! Differential test: the player flies east for 70 ticks (3 blocks a tick, bobbing, turning) and the connection handles
//! its movement packets; packets, positions and the player state match the original (worldfly.golden).

mod common;
use common::*;
use mc_core::entity::Entity;

/// The mobs the chunk population makes are not ported as entities yet: their tracker packets (spawn, data, attributes,
/// velocity, moves, teleports, head angles, events, removal) are left out.
const MOB_TRACKER: [u8; 12] = [23, 24, 28, 29, 31, 32, 33, 34, 35, 38, 40, 44];

#[test]
fn fly_matches_oracle() {
    let mut run = start("worldfly.golden");
    // the client packets, queued for the tick they are read at
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &MOB_TRACKER);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    let ticks = states.len();
    assert_eq!(ticks, 400);
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        set_identities(&mut run, k);
        run.server.tick();
        let s = &states[k];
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
    eprintln!("fly: {total} packets in 400 ticks identical");
}
