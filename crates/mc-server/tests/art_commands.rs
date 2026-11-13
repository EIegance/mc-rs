//! ART-MANAGE M1: the `art` console commands through the server's own command runner (`docs/extensions/custom-art/MANAGE-PLAN.md` section 2): list / info / delete /
//! restore / purge / limit / ban / unban / reload, the `[art] saved` line after each change, the files the Server Manager re-reads (`index.json`, `players.json`), the
//! operator check, and the answer of a server with Custom Art off.

use mc_net::art_channel::{self as ch, Kind, Meta};
use mc_server::art_net::{ArtConfig, ArtState};
use mc_server::art_store::{blob_path, trash_path, write_blob, Row};
use mc_server::commands::Source;
use mc_server::host::{Host, HostConfig};
use mc_server::properties::ServerProperties;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-artcmd-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NOW: u64 = 1_800_000_000;
const PAINTING: Meta = Meta::Painting { w: 2, h: 1, px: 16 };
const DISC: Meta = Meta::Disc { seconds: 30, signal: 7 };

fn open(dir: &Path, on: bool) -> Host {
    let hc = HostConfig::integrated(dir.join("world"), "artcmd", 0, 0, dir.to_path_buf());
    let mut host = Host::open(hc, |_, _| {}).expect("the world opens");
    host.server.net().net_mode = false;
    if on {
        let mut art = ArtState::open(dir.join("art"), ArtConfig::default()).expect("the store opens");
        art.clock = Some(NOW);
        host.server.net().art = art;
    }
    host
}

fn console(host: &mut Host, line: &str) -> Vec<String> {
    host.server.net().console_lines.clear();
    mc_server::console::run(&mut host.server, line, 0);
    host.server.net().console_lines.clone()
}

fn as_player(host: &mut Host, conn: u32, line: &str) -> i32 {
    host.server.with_net(|net, world| net.run_command(world, &Source::Player(conn), line))
}

fn hash_of(seed: u8) -> String {
    ch::hex(&ch::sha256(&[seed]))
}

/// Stores a file of 10 bytes (blob on disk) owned by `owners`.
fn seed(host: &mut Host, seed: u8, owners: &[&str], meta: Meta, created: u64, title: &str) -> String {
    let art = &mut host.server.net().art;
    let hash = hash_of(seed);
    let kind = meta.kind();
    let dir = art.store().unwrap().dir().to_path_buf();
    write_blob(&dir, &hash, kind, &[seed; 10]).unwrap();
    let mut row = Row::new(hash.clone(), meta, owners[0], created, 10, title.to_string());
    row.owners = owners.iter().map(|s| s.to_string()).collect();
    art.store_mut().unwrap().add(row).unwrap();
    hash
}

fn index(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join("art").join("index.json")).unwrap()).unwrap()
}

fn players(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join("art").join("players.json")).unwrap()).unwrap()
}

#[test]
fn with_custom_art_off_every_art_command_is_unknown() {
    let tmp = Temp::new("off");
    let mut host = open(&tmp.0, false);
    for line in ["art list", "art delete abcdef", "art ban bob", "art reload"] {
        let out = console(&mut host, line);
        assert_eq!(out.len(), 1, "{line}: {out:?}");
        assert!(out[0].contains("commands.generic.notFound"), "{line}: {out:?}");
    }
    assert!(!tmp.0.join("art").exists(), "nothing was created");
}

#[test]
fn list_shows_each_player_with_usage_and_limits_and_the_store_total() {
    let tmp = Temp::new("list");
    let mut host = open(&tmp.0, true);
    assert_eq!(console(&mut host, "art list"), ["[art] total files=0 bytes=0/2147483648 trash_files=0 trash_bytes=0 players=0"]);
    let p = seed(&mut host, 1, &["alice", "bob"], PAINTING, 100, "Sunset");
    seed(&mut host, 2, &["alice"], DISC, 200, "Song");
    seed(&mut host, 3, &["bob"], PAINTING, 300, "Hills over the lake");
    console(&mut host, "art limit carol discs 2 5");
    console(&mut host, "art ban dave");
    let out = console(&mut host, "art list");
    assert_eq!(
        out,
        [
            "[art] player name=alice paintings=1/100 painting_bytes=10/33554432 discs=1/20 disc_bytes=10/134217728 uploads=on",
            "[art] player name=bob paintings=2/100 painting_bytes=20/33554432 discs=0/20 disc_bytes=0/134217728 uploads=on",
            "[art] player name=carol paintings=0/100 painting_bytes=0/33554432 discs=0/2 disc_bytes=0/5242880 uploads=on",
            "[art] player name=dave paintings=0/100 painting_bytes=0/33554432 discs=0/20 disc_bytes=0/134217728 uploads=off",
            "[art] total files=3 bytes=30/2147483648 trash_files=0 trash_bytes=0 players=4",
        ]
    );
    // one player: the player line, then the files, newest first
    let out = console(&mut host, "art list BOB");
    assert_eq!(out.len(), 3, "{out:?}");
    assert!(out[0].starts_with("[art] player name=bob "));
    assert_eq!(out[1], format!("[art] file hash={} kind=painting size=2x1 bytes=10 state=live created=300 owners=bob title=Hills over the lake", hash_of(3)));
    assert_eq!(out[2], format!("[art] file hash={p} kind=painting size=2x1 bytes=10 state=live created=100 owners=alice,bob title=Sunset"));
    let out = console(&mut host, "art list nobody");
    assert_eq!(out.len(), 1, "a player with nothing: just the line");
    assert!(console(&mut host, "art list bad-name")[0].contains("not a valid username"));
}

#[test]
fn info_takes_a_full_hash_or_a_unique_prefix() {
    let tmp = Temp::new("info");
    let mut host = open(&tmp.0, true);
    let h = seed(&mut host, 1, &["alice"], DISC, 5, "Song");
    let want = format!("[art] file hash={h} kind=disc size=30s bytes=10 state=live created=5 owners=alice title=Song");
    assert_eq!(console(&mut host, &format!("art info {h}")), vec![want.clone()]);
    assert_eq!(console(&mut host, &format!("art info {}", h[..8].to_uppercase())), vec![want]);
    assert!(console(&mut host, &format!("art info {}", &h[..5]))[0].contains("not a file hash"));
    assert!(console(&mut host, "art info 0123456789abcdef")[0].contains("No stored file starts with"));
    assert!(console(&mut host, &format!("art info {}", "0".repeat(64)))[0].contains("No stored file"));
}

#[test]
fn delete_restore_and_purge_move_files_through_the_trash_and_each_change_logs_saved() {
    let tmp = Temp::new("trash");
    let mut host = open(&tmp.0, true);
    let h = seed(&mut host, 1, &["alice", "bob"], PAINTING, 100, "Sunset");
    let dir = tmp.0.join("art");
    let blob = blob_path(&dir, &h, Kind::Painting).unwrap();
    let trash = trash_path(&dir, &h, Kind::Painting).unwrap();

    // a player's delete of a shared file: the file stays for the other owner
    assert_eq!(console(&mut host, &format!("art delete {h} alice")), [format!("[art] deleted hash={h} owner=alice remaining=1 trashed=0"), "[art] saved".into()]);
    assert_eq!(index(&tmp.0)["files"][0]["owners"], serde_json::json!(["bob"]));
    assert!(blob.exists());
    assert!(console(&mut host, &format!("art delete {h} alice"))[0].contains("does not own"), "no longer an owner");
    // the last owner: trash
    assert_eq!(console(&mut host, &format!("art delete {h} BOB")), [format!("[art] deleted hash={h} owner=bob remaining=0 trashed=1"), "[art] saved".into()]);
    assert!(!blob.exists() && trash.exists());
    let f = &index(&tmp.0)["files"][0];
    assert_eq!((f["state"].clone(), f["removed_at"].clone(), f["removed_by"].clone()), ("removed".into(), NOW.into(), "bob".into()));
    assert_eq!(index(&tmp.0)["version"], 2);
    assert!(console(&mut host, &format!("art info {h}"))[0].contains(&format!("state=removed created=100 owners=bob removed_at={NOW} removed_by=bob")));
    // restore
    assert_eq!(console(&mut host, &format!("art restore {h}")), [format!("[art] restored hash={h} owners=1"), "[art] saved".into()]);
    assert!(blob.exists() && !trash.exists());
    assert!(console(&mut host, &format!("art restore {h}"))[0].contains("is not in the trash"));
    // an operator's removal takes it from everybody
    assert_eq!(console(&mut host, &format!("art delete {h}")), [format!("[art] deleted hash={h} by=#server trashed=1"), "[art] saved".into()]);
    assert!(console(&mut host, &format!("art delete {h}"))[0].contains("already in the trash"));
    assert!(console(&mut host, "art list").last().unwrap().contains("trash_files=1 trash_bytes=10 players=1"));
    // purge: nothing is old enough yet, then 30 days on, then all / one hash
    assert_eq!(console(&mut host, "art purge"), ["[art] purged count=0 bytes=0"]);
    host.server.net().art.clock = Some(NOW + 30 * 86_400);
    assert_eq!(console(&mut host, "art purge"), ["[art] purged count=1 bytes=10", "[art] saved"]);
    assert!(!trash.exists());
    assert!(index(&tmp.0)["files"].as_array().unwrap().is_empty());
    let a = seed(&mut host, 2, &["alice"], PAINTING, 1, "A");
    let b = seed(&mut host, 3, &["alice"], DISC, 1, "B");
    console(&mut host, &format!("art delete {a}"));
    console(&mut host, &format!("art delete {b}"));
    assert!(console(&mut host, &format!("art purge {}", hash_of(9)))[0].contains("No stored file"));
    assert!(console(&mut host, "art purge 000000")[0].contains("No stored file"));
    let c = seed(&mut host, 4, &["alice"], PAINTING, 1, "C");
    assert!(console(&mut host, &format!("art purge {c}"))[0].contains("is not in the trash"), "a live file cannot be purged");
    assert_eq!(console(&mut host, &format!("art purge {a}")), ["[art] purged count=1 bytes=10", "[art] saved"]);
    assert_eq!(console(&mut host, "art purge all"), ["[art] purged count=1 bytes=10", "[art] saved"]);
    assert_eq!(index(&tmp.0)["files"].as_array().unwrap().len(), 1, "only the live file is left");
}

#[test]
fn limit_ban_and_unban_write_players_json_and_take_effect() {
    let tmp = Temp::new("limits");
    let mut host = open(&tmp.0, true);
    assert_eq!(console(&mut host, "art limit Eve paintings 200 64"), ["[art] limit name=Eve kind=paintings count=200 mb=64", "[art] saved"]);
    assert_eq!(console(&mut host, "art limit eve discs unlimited 256"), ["[art] limit name=eve kind=discs count=unlimited mb=256", "[art] saved"]);
    assert_eq!(console(&mut host, "art ban EVE"), ["[art] ban name=EVE uploads=off", "[art] saved"]);
    let p = players(&tmp.0);
    assert_eq!(p["players"]["eve"]["paintings"], serde_json::json!({"count": 200, "mb": 64}));
    assert_eq!(p["players"]["eve"]["discs"], serde_json::json!({"count": null, "mb": 256}));
    assert_eq!(p["players"]["eve"]["uploads_off"], true);
    let list = console(&mut host, "art list");
    assert_eq!(list[0], "[art] player name=eve paintings=0/200 painting_bytes=0/67108864 discs=0/unlimited disc_bytes=0/268435456 uploads=off");
    assert!(!host.server.net().art.hello(&mc_server::art_net::Who { conn: 1, name: "EVE", op: false }).may_upload);
    // back to the defaults
    assert_eq!(console(&mut host, "art limit eve paintings default"), ["[art] limit name=eve kind=paintings count=default mb=default", "[art] saved"]);
    assert_eq!(console(&mut host, "art unban eve"), ["[art] ban name=eve uploads=on", "[art] saved"]);
    assert!(players(&tmp.0)["players"]["eve"].get("paintings").is_none());
    assert_eq!(players(&tmp.0)["players"]["eve"]["uploads_off"], false);
    console(&mut host, "art limit eve discs default");
    assert!(players(&tmp.0)["players"].as_object().unwrap().is_empty(), "an entry with nothing in it is dropped");
    // bad input: a usage line or a message, nothing written
    for (line, part) in [
        ("art", "Usage: art"),
        ("art nope", "Usage: art"),
        ("art limit eve paintings", "Usage: art"),
        ("art limit eve sounds 1 1", "not a kind of art"),
        ("art limit eve paintings many 1", "not a number"),
        ("art limit eve paintings 1 99999999999999999", "too large"),
        ("art limit ev!l paintings 1 1", "not a valid username"),
        ("art ban", "Usage: art"),
        ("art ban a b", "Usage: art"),
        ("art unban x/y", "not a valid username"),
    ] {
        let out = console(&mut host, line);
        assert_eq!(out.len(), 1, "{line}: {out:?}");
        assert!(out[0].contains(part), "{line}: {out:?}");
    }
    assert!(players(&tmp.0)["players"].as_object().unwrap().is_empty());
}

#[test]
fn reload_rereads_the_ca_keys_and_the_player_table_while_running() {
    let tmp = Temp::new("reload");
    let mut host = open(&tmp.0, true);
    assert!(console(&mut host, "art reload")[0].contains("no server.properties"), "a server without the file");
    let props = tmp.0.join("server.properties");
    std::fs::write(&props, "ca-max-paintings=50\nca-trash-days=3\nmotd=hi\n").unwrap();
    host.server.net().properties = Some(ServerProperties::load(&props).unwrap());
    assert_eq!(console(&mut host, "art reload"), ["[art] reloaded"]);
    let cfg = host.server.net().art.cfg.clone();
    assert_eq!((cfg.max_paintings, cfg.trash_days, cfg.max_discs), (50, 3, 20), "the keys of the file; the rest are the defaults");
    assert_eq!(std::fs::read_to_string(&props).unwrap(), "ca-max-paintings=50\nca-trash-days=3\nmotd=hi\n", "the file is not touched");
    // the file changes on disk (the Server Manager edited it, not the console), then a reload
    std::fs::write(&props, "ca-max-paintings=70\n").unwrap();
    std::fs::write(tmp.0.join("art").join("players.json"), r#"{"version":1,"players":{"zed":{"uploads_off":true}}}"#).unwrap();
    assert_eq!(console(&mut host, "art reload"), ["[art] reloaded"]);
    assert_eq!(host.server.net().art.cfg.max_paintings, 70);
    assert_eq!(host.server.net().art.cfg.trash_days, 30, "a key that is gone is the default again");
    assert!(console(&mut host, "art list").iter().any(|l| l.contains("name=zed") && l.ends_with("uploads=off")));
    // a broken table: an error line, the settings stay
    std::fs::write(&props, "ca-max-paintings=90\n").unwrap();
    std::fs::write(tmp.0.join("art").join("players.json"), "oops").unwrap();
    assert!(console(&mut host, "art reload")[0].contains("players.json"));
    assert_eq!(host.server.net().art.cfg.max_paintings, 70);
}

#[test]
fn a_non_operator_is_refused_and_an_operator_is_not() {
    let tmp = Temp::new("ops");
    let mut host = open(&tmp.0, true);
    let idx = host.server.login("carol");
    let conn = host.server.net().players[idx].conn;
    assert_eq!(as_player(&mut host, conn, "art ban carol"), 0, "refused");
    assert_eq!(as_player(&mut host, conn, "art list"), 0, "refused");
    assert!(!tmp.0.join("art").join("players.json").exists(), "nothing was written");
    console(&mut host, "op carol");
    assert_eq!(as_player(&mut host, conn, "art ban carol"), 1, "an operator may");
    assert!(players(&tmp.0)["players"]["carol"]["uploads_off"].as_bool().unwrap());
}

#[test]
fn art_mine_is_every_players_own_while_the_rest_of_art_stays_for_operators() {
    let tmp = Temp::new("mine");
    let mut host = open(&tmp.0, true);
    seed(&mut host, 1, &["carol"], PAINTING, 1, "x");
    let idx = host.server.login("carol");
    let conn = host.server.net().players[idx].conn;
    assert_eq!(as_player(&mut host, conn, "art mine"), 1, "a player without the operator level may");
    assert_eq!(as_player(&mut host, conn, "/art MINE"), 1);
    assert_eq!(as_player(&mut host, conn, "art list"), 0, "the rest is refused");
    assert_eq!(as_player(&mut host, conn, "art mine carol"), 0, "only the bare form is open to everybody");
    // the console says it has no art of its own
    assert!(console(&mut host, "art mine")[0].contains("art list <player>"));
    // with Custom Art off the command does not exist
    let off = Temp::new("mine_off");
    let mut host = open(&off.0, false);
    let idx = host.server.login("carol");
    let conn = host.server.net().players[idx].conn;
    assert_eq!(as_player(&mut host, conn, "art mine"), 0);
}

#[test]
fn an_operator_is_shown_unlimited_while_ca_ops_unlimited_is_on() {
    let tmp = Temp::new("opsunlimited");
    let mut host = open(&tmp.0, true);
    seed(&mut host, 1, &["boss"], PAINTING, 1, "x");
    console(&mut host, "op boss");
    let out = console(&mut host, "art list");
    assert_eq!(out[0], "[art] player name=boss paintings=1/unlimited painting_bytes=10/unlimited discs=0/unlimited disc_bytes=0/unlimited uploads=on");
}
