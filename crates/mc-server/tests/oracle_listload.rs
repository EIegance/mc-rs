//! Differential test (S4): the dedicated server's list files (oracle/golden/worldlistload.golden, ScenarioListload). The probe writes
//! odd hand-edited `ops.txt` / `white-list.txt` / `banned-players.txt` / `banned-ips.txt` files and builds a `DedicatedPlayerManager` over
//! them, which reads and rewrites them (blank lines are names, case and padding go, dates are parsed leniently, an expired ban goes, the
//! rest is written in `HashSet` / `HashMap` order with the original's date format) and answers `canLogin` for names and addresses with
//! the white list off and on. The files it left and every answer match the original's.

mod common;

use mc_server::Net;

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

#[test]
fn list_files_load_and_save_like_the_original() {
    let records = mc_golden::load("worldlistload.golden");
    let dir = std::env::temp_dir().join(format!("mc-listload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for r in records.iter().filter(|r| r.op == "seedfile") {
        std::fs::write(dir.join(String::from_utf16(r.units(0)).unwrap()), r.bytes(1)).unwrap();
    }
    let mut net = Net::new(10, 20, 16);
    net.files_dir = Some(dir.clone());
    net.init_lists();
    let mut compared = 0;
    let mut logins = 0;
    let mut seen_files = 0;
    for r in &records {
        match r.op.as_str() {
            "file" => {
                let name = String::from_utf16(r.units(1)).unwrap();
                seen_files += 1;
                // (the last record repeats ops.txt: the files are what the constructor left)
                let have = std::fs::read(dir.join(&name)).map(|b| latin1(&b)).unwrap_or("<missing>".to_string());
                assert_eq!(common::mask_dates(&have), common::mask_dates(&latin1(r.bytes(2))), "{name}");
                compared += 1;
            }
            "login" => {
                net.enforce_whitelist = r.v(0).i() == 1;
                let name = String::from_utf16(r.units(1)).unwrap();
                let ip = String::from_utf16(r.units(2)).unwrap();
                let want = String::from_utf16(r.units(3)).unwrap();
                let have = net.can_login(&ip, &name).unwrap_or("null".to_string());
                assert_eq!(have, want, "canLogin({ip}, {name:?}) with the white list {}", if net.enforce_whitelist { "on" } else { "off" });
                logins += 1;
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(seen_files, 5);
    eprintln!("listload: {compared} files and {logins} login answers identical");
}
