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
    let (mut server, dir) = server(&"replace");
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
    let (mut server, dir) = server(&"lock");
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
