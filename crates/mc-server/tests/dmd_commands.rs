//! DMD-3 (Dynamic Mob Difficulty): `/mobdifficulty` through the server's own command runner. Exempt add / remove / list rewrite the
//! file's `exempt.players` line in place (every other byte kept), the list survives a restart, names are case-insensitive, a non-operator
//! is refused, `info` reports the level and bonuses, `reload` re-reads the file (epoch bumped; an invalid file keeps the old config), and
//! with the extension off the command answers that it is off.

use mc_core::entity::Entity;
use mc_server::commands::Source;
use mc_server::dmd_config_file::{self, FILE_NAME};
use mc_server::host::{Host, HostConfig};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dmdcmd-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Opens the integrated world of `dir`; with the extension on, the parameter file is loaded (written on first use) as the host does.
fn open(dir: &Path, on: bool) -> Host {
    let mut hc = HostConfig::integrated(dir.join("world"), "dmdcmd", 0, 0, dir.to_path_buf());
    if on {
        let loaded = dmd_config_file::load_or_create(&dir.join(FILE_NAME)).expect("the file loads");
        hc.mob_difficulty = Some(Arc::new(loaded.config));
    }
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    host
}

/// Runs a console command and returns the lines it printed.
fn console(host: &mut Host, line: &str) -> Vec<String> {
    host.server.net().console_lines.clear();
    mc_server::console::run(&mut host.server, line, 0);
    host.server.net().console_lines.clone()
}

/// Runs a command as the player on connection `conn`; returns how many times it ran.
fn as_player(host: &mut Host, conn: u32, line: &str) -> i32 {
    host.server.with_net(|net, world| net.run_command(world, &Source::Player(conn), line))
}

fn epoch(host: &Host) -> u32 {
    host.server.world.dmd.as_ref().expect("the extension is on").epoch
}

fn file_text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(FILE_NAME)).expect("the parameter file")
}

#[test]
fn with_the_extension_off_the_command_is_unknown_and_creates_nothing() {
    let tmp = Temp::new("off");
    let mut host = open(&tmp.0, false);
    let lines = console(&mut host, "mobdifficulty exempt list");
    assert_eq!(lines.len(), 1, "{lines:?}");
    // (the test server has no language file: a message is its key; an off extension's command is unknown)
    assert!(lines[0].contains("commands.generic.notFound"), "{lines:?}");
    assert!(console(&mut host, "mobdifficulty reload")[0].contains("commands.generic.notFound"));
    assert!(host.server.world.dmd.is_none() && host.server.net().dmd_file.is_none());
    drop(host);
    assert!(!tmp.0.join(FILE_NAME).exists(), "an off server never creates the file");
}

#[test]
fn exempt_add_list_and_remove_each_answer_and_rewrite_only_the_exempt_line() {
    let tmp = Temp::new("subcommands");
    let mut host = open(&tmp.0, true);
    let before = file_text(&tmp.0);
    assert_eq!(console(&mut host, "mobdifficulty exempt list"), ["No player is exempt from dynamic mob difficulty"]);

    assert_eq!(console(&mut host, "mobdifficulty exempt add Bob"), ["Exempted Bob from dynamic mob difficulty"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt add alice"), ["Exempted alice from dynamic mob difficulty"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt list"), ["Exempt players (2): alice, bob"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt add ALICE"), ["ALICE is already exempt"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt remove Carol"), ["Carol is not exempt"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt remove bob"), ["bob is no longer exempt from dynamic mob difficulty"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt list"), ["Exempt players (1): alice"]);
    assert_eq!(console(&mut host, "mobdifficulty exempt remove alice"), ["alice is no longer exempt from dynamic mob difficulty"]);

    // usage lines for the malformed forms
    for bad in ["mobdifficulty", "mobdifficulty exempt", "mobdifficulty exempt add", "mobdifficulty exempt add a b", "mobdifficulty info a b", "mobdifficulty reload now", "mobdifficulty nope"] {
        let lines = console(&mut host, bad);
        assert_eq!(lines.len(), 1, "{bad}: {lines:?}");
        assert!(lines[0].starts_with("Usage: /mobdifficulty"), "{bad}: {lines:?}");
    }
    assert!(console(&mut host, "mobdifficulty exempt add a,b")[0].contains("not a valid username"));

    // the file is the same as before, with the one line rewritten at the end (the list is empty again)
    assert_eq!(file_text(&tmp.0), before, "an empty list writes back the default line");
    console(&mut host, "mobdifficulty exempt add dave");
    let text = file_text(&tmp.0);
    assert_eq!(text, before.replacen("\nexempt.players=\n", "\nexempt.players=dave\n", 1), "only the exempt line changed");
}

#[test]
fn the_exempt_list_survives_a_restart_and_the_comments_stay() {
    let tmp = Temp::new("persist");
    let mut host = open(&tmp.0, true);
    let before = file_text(&tmp.0);
    console(&mut host, "mobdifficulty exempt add Zed");
    console(&mut host, "mobdifficulty exempt add amy");
    let after = file_text(&tmp.0);
    assert_eq!(after, before.replacen("\nexempt.players=\n", "\nexempt.players=amy,zed\n", 1), "sorted, lower-cased, in place");
    assert!(after.contains("# Dynamic Mob Difficulty parameters"), "the header survives");
    host.save(false);
    drop(host);

    let mut again = open(&tmp.0, true);
    assert!(again.server.world.dmd.as_ref().unwrap().is_exempt("AMY") && again.server.world.dmd.as_ref().unwrap().is_exempt("zed"));
    assert_eq!(console(&mut again, "mobdifficulty exempt list"), ["Exempt players (2): amy, zed"]);
    console(&mut again, "mobdifficulty exempt remove amy");
    assert_eq!(file_text(&tmp.0), before.replacen("\nexempt.players=\n", "\nexempt.players=zed\n", 1));
}

#[test]
fn a_non_operator_is_refused_and_an_operator_is_not() {
    let tmp = Temp::new("ops");
    let mut host = open(&tmp.0, true);
    let before = file_text(&tmp.0);
    let idx = host.server.login("carol");
    let conn = host.server.net().players[idx].conn;
    assert_eq!(as_player(&mut host, conn, "mobdifficulty exempt add carol"), 0, "refused");
    assert_eq!(as_player(&mut host, conn, "mobdifficulty reload"), 0, "refused");
    assert!(!host.server.world.dmd.as_ref().unwrap().is_exempt("carol"));
    assert_eq!(file_text(&tmp.0), before, "the file is untouched");

    console(&mut host, "op carol");
    assert_eq!(as_player(&mut host, conn, "mobdifficulty exempt add carol"), 1, "an operator may");
    assert!(host.server.world.dmd.as_ref().unwrap().is_exempt("carol"));
    assert!(file_text(&tmp.0).contains("\nexempt.players=carol\n"));
}

#[test]
fn info_reports_the_level_and_the_bonuses_and_an_exempt_player_is_level_zero() {
    let tmp = Temp::new("info");
    let mut host = open(&tmp.0, true);
    let idx = host.server.login("alice");
    let eid = host.server.net().players[idx].eid;
    host.server.with_net(|_, world| {
        let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) else { panic!("no player") };
        p.xp_level = 30;
    });
    let line = &console(&mut host, "mobdifficulty info alice")[0];
    assert!(line.starts_with("alice: level 30, speed +") && line.contains(", damage +") && line.contains("detection +"), "{line}");
    assert!(line.ends_with("unlocked: tracking, parkour, aim"), "level 30 unlocks tracking, parkour and the skeleton aim: {line}");

    console(&mut host, "mobdifficulty exempt add alice");
    assert_eq!(
        console(&mut host, "mobdifficulty info ALICE"),
        ["alice: level 0 (exempt), speed +0.0 %, damage +0.0 %, detection +0.0 blocks, unlocked: none"]
    );
    // an offline name is no player: one error line, no report
    let lines = console(&mut host, "mobdifficulty info nobody");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(!lines[0].contains("level"), "{lines:?}");
}

#[test]
fn reload_reads_the_file_bumps_the_epoch_and_an_invalid_file_keeps_the_old_config() {
    let tmp = Temp::new("reload");
    let mut host = open(&tmp.0, true);
    let e0 = epoch(&host);
    let cfg0 = host.server.net().dmd_config.clone().expect("the config");

    // a hand edit of the exempt line, then reload
    let text = file_text(&tmp.0).replacen("\nexempt.players=\n", "\nexempt.players=dave\n", 1);
    std::fs::write(tmp.0.join(FILE_NAME), text).unwrap();
    assert!(!host.server.world.dmd.as_ref().unwrap().is_exempt("dave"), "not yet read");
    assert_eq!(console(&mut host, "mobdifficulty reload"), ["Reloaded mob-difficulty.properties"]);
    assert!(host.server.world.dmd.as_ref().unwrap().is_exempt("dave"));
    assert!(host.server.with_net_in(-1, |_, w| w.dmd.as_ref().unwrap().is_exempt("dave")), "the Nether too");
    assert_eq!(epoch(&host), e0 + 1, "every mob re-applies");
    assert!(!Arc::ptr_eq(&cfg0, host.server.net().dmd_config.as_ref().unwrap()));

    // an invalid value: the error lines, the old config and epoch kept
    let cfg1 = host.server.net().dmd_config.clone().unwrap();
    std::fs::write(tmp.0.join(FILE_NAME), "level.cap=notanumber\n").unwrap();
    let lines = console(&mut host, "mobdifficulty reload");
    assert!(!lines.is_empty() && lines.iter().all(|l| l.contains(FILE_NAME)), "{lines:?}");
    assert_eq!(epoch(&host), e0 + 1);
    assert!(Arc::ptr_eq(&cfg1, host.server.net().dmd_config.as_ref().unwrap()));
    assert!(host.server.world.dmd.as_ref().unwrap().is_exempt("dave"), "the old list kept");
}

#[test]
fn an_exemption_change_bumps_the_epoch_in_the_runtime_too() {
    let tmp = Temp::new("epoch");
    let mut host = open(&tmp.0, true);
    let e0 = epoch(&host);
    console(&mut host, "mobdifficulty exempt add erin");
    assert_eq!(epoch(&host), e0 + 1);
    assert!(host.server.world.dmd.as_ref().unwrap().is_exempt("erin"));
    assert_eq!(host.server.net().dmd_config.as_ref().unwrap().exempt_players, ["erin"]);
}
