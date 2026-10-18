//! Differential test (S4): the files the list commands leave (oracle/golden/worldlists.golden, ScenarioLists). A console script of `op`, `deop`,
//! `whitelist add / remove / on / off / reload`, `ban`, `ban-ip`, `pardon`, `pardon-ip` (and a second player made an operator and banned): after
//! each group `ops.txt` (lower-cased names in `HashSet` order), `white-list.txt` (names as typed), `banned-players.txt` and `banned-ips.txt` (the
//! header and each ban in order, the dates masked) and `server.properties` (the `white-list` line) are what the original's are.

mod common;
mod stage;

use mc_server::properties::ServerProperties;

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

#[test]
fn list_commands_leave_the_originals_files() {
    let dir = std::env::temp_dir().join(format!("mc-lists-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let setup_dir = dir.clone();
    let check_dir = dir.clone();
    let mut compared = 0;
    stage::run_stage_with(
        "worldlists.golden",
        60,
        "lists",
        move |run| {
            let net = run.server.net();
            net.files_dir = Some(setup_dir);
            net.init_lists();
            // the properties the server had after its start-up reads (the first record of the file)
            let r = run.records.iter().find(|r| r.op == "file" && String::from_utf16(r.units(1)).unwrap() == "server.properties").expect("the properties record");
            let props = ServerProperties::from_text(r.bytes(2)).expect("the properties");
            run.server.net().properties = Some(props);
        },
        |run, t| {
            let next = t + 1;
            let recs: Vec<_> = run.records.iter().filter(|r| r.op == "file" && r.v(0).i() == next).cloned().collect();
            for r in recs {
                let name = String::from_utf16(r.units(1)).unwrap();
                // (the properties: the lines as a set - their order is the Hashtable's, which the properties module checks against the JDK;
                // the table here was filled from the file, not from the reads of the start-up)
                let lines_sorted = |t: &str| {
                    let mut v: Vec<String> = t.lines().filter(|l| !l.starts_with('#')).map(|l| l.to_string()).collect();
                    v.sort();
                    v.join("\n")
                };
                let (have, want) = if name == "server.properties" {
                    let text = run.server.net().properties.as_ref().expect("properties").store_text(0);
                    (lines_sorted(&text), lines_sorted(&latin1(r.bytes(2))))
                } else {
                    (
                        common::mask_dates(&std::fs::read(check_dir.join(&name)).map(|b| latin1(&b)).unwrap_or("<missing>".to_string())),
                        common::mask_dates(&latin1(r.bytes(2))),
                    )
                };
                assert_eq!(have, want, "after tick {t}: {name}");
                compared += 1;
            }
        },
    );
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("lists: {compared} file records identical");
}
