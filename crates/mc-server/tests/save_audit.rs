//! SAVE-AUDIT 6 / 3: a player's file is replaced in one step (no window without `NAME.dat`, no temporary file left), an unreadable file is
//! kept as `.corrupt` before the next save replaces it, and a process that lost the world's `session.lock` writes no player file.

use mc_core::biome_layer::WorldGeneratorType;
use mc_server::Server;
use std::path::PathBuf;

fn server(tag: &str) -> (Server, PathBuf) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let dir = std::env::temp_dir().join(format!("mc-save-audit-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    let mut server = Server::new(world, 3, 20, 4);
    server.net().player_dir = Some(dir.join("players"));
    (server, dir)
}

#[test]
fn a_player_save_replaces_the_file_whole_and_leaves_no_temporary() {
    let (mut server, dir) = server("replace");
    let dat = dir.join("players").join("alice.dat");
    // an older save of the same player
    std::fs::write(&dat, b"old bytes that are not a player").unwrap();
    server.login("alice");
    // (an unreadable file: kept)
    assert_eq!(std::fs::read(dir.join("players").join("alice.dat.corrupt")).unwrap(), b"old bytes that are not a player");
    server.save_players();
    let bytes = std::fs::read(&dat).unwrap();
    let root = mc_core::nbt::read_compressed(&bytes).expect("the saved player file is a whole gzip NBT file");
    assert!(root.compound.get("Pos").is_some());
    assert!(!dir.join("players").join("alice.dat.tmp").exists());
    // saved again: replaced, still whole
    server.save_players();
    assert!(mc_core::nbt::read_compressed(&std::fs::read(&dat).unwrap()).is_ok());
    assert!(!dir.join("players").join("alice.dat.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_process_that_lost_the_session_lock_writes_no_player_file() {
    let (mut server, dir) = server("lock");
    server.login("bob");
    mc_core::session_lock::acquire(&dir);
    server.save_players();
    let dat = dir.join("players").join("bob.dat");
    assert!(dat.exists(), "the owner saves");
    std::fs::remove_file(&dat).unwrap();
    // another process opens the world later
    let mine = mc_core::session_lock::read_token(&dir).unwrap();
    std::fs::write(dir.join("session.lock"), (mine + 3).to_be_bytes()).unwrap();
    server.save_players();
    assert!(!dat.exists(), "the old owner writes nothing");
    mc_core::session_lock::release(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// SAVE-LOAD-FIX M2: a player file that exists but cannot be read (a directory stands in for a file a scanner holds) is not a new player.
#[test]
fn an_unreadable_player_file_refuses_the_login_and_is_never_written() {
    let (mut server, dir) = server("unreadable");
    let dat = dir.join("players").join("carol.dat");
    std::fs::create_dir(&dat).unwrap();
    let reason = server.net().can_login("127.0.0.1", "carol").expect("the login is refused");
    assert!(reason.contains("could not be read"), "{reason}");
    // another player is not affected
    assert!(server.net().can_login("127.0.0.1", "dave").is_none());
    // a login that happens anyway (a memory connection) starts without data but writes nothing over the real file
    server.login("carol");
    std::fs::remove_dir(&dat).unwrap();
    server.save_players();
    assert!(!dat.exists(), "the unreadable file is never replaced by this session's data");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A missing file is a new player (nothing refused, and it is written at the save).
#[test]
fn a_missing_player_file_is_a_new_player() {
    let (mut server, dir) = server("missing");
    assert!(server.net().can_login("127.0.0.1", "erin").is_none());
    server.login("erin");
    server.save_players();
    assert!(dir.join("players").join("erin.dat").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// SAVE-FIX-D F10: a gzip-valid player file whose NBT is not a player (here an empty compound) no longer crashes the login: the player
/// starts fresh and the file is kept; a second bad file does not overwrite the first copy (`.corrupt.1`).
#[test]
fn a_gzip_valid_file_that_is_not_a_player_logs_in_fresh_and_keeps_every_copy() {
    let (mut server, dir) = server("wrongtag");
    let players = dir.join("players");
    let not_a_player = mc_core::compression::gzip_compress(&[0x0A, 0, 0, 0]);
    std::fs::write(players.join("fay.dat"), &not_a_player).unwrap();
    server.login("fay");
    assert_eq!(std::fs::read(players.join("fay.dat.corrupt")).unwrap(), not_a_player);
    // the next save replaces the file; a second damaged file is kept next to the first copy
    server.save_players();
    assert!(mc_core::nbt::read_compressed(&std::fs::read(players.join("fay.dat")).unwrap()).unwrap().compound.get("Pos").is_some());
    std::fs::write(players.join("fay.dat"), b"second bad file").unwrap();
    server.login("fay");
    assert_eq!(std::fs::read(players.join("fay.dat.corrupt")).unwrap(), not_a_player, "the first copy stays");
    assert_eq!(std::fs::read(players.join("fay.dat.corrupt.1")).unwrap(), b"second bad file");
    let _ = std::fs::remove_dir_all(&dir);
}
