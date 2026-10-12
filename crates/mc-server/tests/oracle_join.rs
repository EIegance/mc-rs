//! Differential test: a player joins and 300 server ticks run; the packets the connection receives (tick, id, length,
//! hash of the bytes) match the original's (oracle/golden/worldjoin.golden, PlayerProbe).

mod common;
use common::*;

#[test]
fn join_matches_oracle() {
    let mut run = start("worldjoin.golden");
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    eprintln!("join: {total} packets in 300 ticks identical");
}
