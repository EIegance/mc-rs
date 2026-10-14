//! Differential test (D208): the commands that act on a player - give (the thrown stack, the item's English name), xp, effect,
//! enchant, clear, spawnpoint, tp and playsound - through the chat packet (oracle/golden/worldcmds2.golden, ScenarioCmds2). Every
//! packet of both connections and every entity's state match the original's; `item_names` gives the name of every item the
//! original does.

mod common;
mod stage;

#[test]
fn cmds2_matches_oracle() {
    stage::run_stage("worldcmds2.golden", 110, "cmds2", |_run, _t| {});
}

#[test]
fn item_display_names_match_oracle() {
    let run = common::start("worldcmds2.golden");
    let mut n = 0;
    for r in run.records.iter().filter(|r| r.op == "iname") {
        let (id, meta) = (r.v(0).i(), r.v(1).i());
        let want = String::from_utf16(r.units(2)).expect("a name");
        assert_eq!(mc_server::item_names::display_name(id, meta), want, "the name of item {id}:{meta}");
        n += 1;
    }
    assert!(n > 700, "{n} names");
    eprintln!("item names: {n} identical");
}
