//! Differential test: the first player chats (plain text, characters Gson escapes, runs of whitespace); the second one,
//! joined at tick 40, sends 11 messages in one tick and is kicked for spam; both connections' packet streams match the
//! original's (oracle/golden/worldchat.golden, PlayerProbe "chat").

mod common;
use common::*;

#[test]
fn chat_matches_oracle() {
    let mut run = start("worldchat.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 100);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert!(run.server.net().players.len() == 1, "the second player was kicked");
    eprintln!("chat: {total} packets in 100 ticks identical");
}
