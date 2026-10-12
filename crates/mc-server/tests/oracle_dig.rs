//! Differential test: the first player digs a grass block with its hand (start, an arm swing every tick, finish), then
//! starts on another position and gives up, while a second player (joined at tick 40) watches; both connections' packet
//! streams match the original's (oracle/golden/worlddig.golden, PlayerProbe "dig").

mod common;
use common::*;

#[test]
fn dig_matches_oracle() {
    let mut run = start("worlddig.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let stats = run.records.iter().find(|r| r.op == "statmined").expect("statmined").clone();
    for b in 0..256 {
        let want = stats.v(b).i();
        assert_eq!(mc_server::interact::mined_stat(b as i32).unwrap_or(-1), want, "Stats.BLOCKS_MINED[{b}]");
    }
    let dig = run.records.iter().find(|r| r.op == "digblock").expect("digblock").clone();
    let (bx, by, bz) = (dig.v(0).i(), dig.v(1).i(), dig.v(2).i());
    assert_eq!(run.server.world.get_block(bx, by, bz), dig.v(3).i(), "the block to dig");
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let mut second = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            second = Some(run.server.login_at("probe2", t));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some(i) = second {
            let sent2 = run.server.net().players[i].sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert_eq!(run.server.world.get_block(bx, by, bz), 0, "the block was mined");
    eprintln!("dig: {total} packets in 160 ticks identical");
}
