//! SPECTATOR (`spectator-mode`, game mode 3) on a server: the mode exists only with the switch; the body flies always and goes through
//! blocks; it is invisible to the players who are not spectators; it breaks, places, picks up and triggers nothing; it takes damage only
//! from the void; the mode is saved with the player and a world without the switch reads it as survival.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, ItemEntity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::world::mining::PlayerDamage;
use mc_net::packets::CustomPayload;
use mc_net::{In, Packet};
use mc_server::Server;

const SPECTATOR: i32 = 3;

fn new_server(on: bool) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().spectator_mode = on;
    server
}

/// A stone floor (y 69) with air over it around (8, 70, 8).
fn floor(server: &mut Server) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for x in 0..32 {
            for z in 0..32 {
                for y in 60..80 {
                    w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                }
            }
        }
    });
}

fn put(server: &mut Server, idx: usize, x: f64, z: f64) {
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, x, 70.0, z, 0.0, 0.0);
    server.net().players[idx].teleported = true;
}

/// Two players, alice (0) and bob (1), three blocks apart on the floor, each with the other tracked, logs cleared.
fn stage(on: bool) -> (Server, usize, usize) {
    let mut server = new_server(on);
    let alice = server.login("alice");
    let bob = server.login("bob");
    // (the watcher sees a chunk only when its view has sent it: 150 ticks fill it, as the fix-traveller tests do)
    for _ in 0..150 {
        server.tick();
    }
    floor(&mut server);
    for i in [alice, bob] {
        server.net().players[i].sent.clear();
    }
    put(&mut server, alice, 8.5, 8.5);
    put(&mut server, bob, 11.5, 8.5);
    // (the clients' position packets move the chunk maps' centres to where the players stand now)
    send(&mut server, alice, move_packet(8.5, 70.0, 8.5));
    send(&mut server, bob, move_packet(11.5, 70.0, 8.5));
    // (the teleports make the trackers forget the old places and take the players on again where they stand)
    for _ in 0..40 {
        server.tick();
    }
    let (a, b) = (nid(&mut server, alice), nid(&mut server, bob));
    assert!(spawned(&mut server, bob, a) || !removed(&mut server, bob).contains(&a), "bob tracks alice");
    assert!(spawned(&mut server, alice, b) || !removed(&mut server, alice).contains(&b), "alice tracks bob");
    for i in [alice, bob] {
        server.net().players[i].sent.clear();
    }
    (server, alice, bob)
}

fn set_mode(server: &mut Server, idx: usize, mode: i32) {
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, mode);
    server.tick();
}

fn send(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

/// A `REGISTER` of the player listing `channels`.
fn register(server: &mut Server, idx: usize, channels: &[&str]) {
    let data = mc_net::ench_channel::register_list(channels);
    let p = CustomPayload { channel: mc_net::JString::from("REGISTER"), size: data.len() as i32, data: Some(data) };
    let mut o = mc_net::Out::new();
    p.write(&mut o).unwrap();
    let mut bytes = vec![250u8];
    bytes.extend_from_slice(&o.buf);
    send(server, idx, bytes);
}

fn with_body<R>(server: &mut Server, idx: usize, f: impl FnOnce(&mut PlayerEntity) -> R) -> R {
    let eid = server.net().players[idx].eid;
    match server.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => f(p),
        _ => panic!("the player is in the overworld"),
    }
}

fn mode_of(server: &mut Server, idx: usize) -> i32 {
    with_body(server, idx, |p| p.game_mode)
}

fn nid(server: &mut Server, idx: usize) -> i32 {
    server.net().players[idx].network_id
}

/// `PlayerMovePosition` (11): the feet at (x, y, z).
fn move_packet(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut pkt = vec![11u8];
    for v in [x, y, y + 1.62, z] {
        pkt.extend_from_slice(&v.to_be_bytes());
    }
    pkt.push(0);
    pkt
}

/// `PlayerHandAction` (14).
fn hand_packet(action: u8, x: i32, y: i32, z: i32, face: u8) -> Vec<u8> {
    let mut b = vec![14, action];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face);
    b
}

/// `PlayerUse` (15): a click on `face` of the block at (x, y, z) with a stone in hand.
fn place_packet(x: i32, y: i32, z: i32, face: u8) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face);
    b.extend(1i16.to_be_bytes());
    b.push(1);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b.extend([8, 8, 8]);
    b
}

/// The packets of this id the player was sent (their bytes).
fn sent(server: &mut Server, idx: usize, id: u8) -> Vec<Vec<u8>> {
    server.net().players[idx].sent.iter().filter(|s| s.id == id).map(|s| s.bytes.clone().expect("kept")).collect()
}

/// The entity ids the player was told to forget (packet 29).
fn removed(server: &mut Server, idx: usize) -> Vec<i32> {
    sent(server, idx, 29)
        .iter()
        .flat_map(|b| (0..b[0] as usize).map(move |i| i32::from_be_bytes([b[1 + 4 * i], b[2 + 4 * i], b[3 + 4 * i], b[4 + 4 * i]])))
        .collect()
}

/// Whether the player was sent the spawn packet (20) of the entity `n`.
fn spawned(server: &mut Server, idx: usize, n: i32) -> bool {
    sent(server, idx, 20).iter().any(|b| b.len() >= 4 && i32::from_be_bytes([b[0], b[1], b[2], b[3]]) == n)
}

/// How many movement packets about any entity (31 to 35) the player was sent.
fn entity_moves(server: &mut Server, idx: usize) -> usize {
    (31..=35).map(|id| sent(server, idx, id).len()).sum()
}

#[test]
fn the_mode_exists_only_with_the_switch() {
    for (on, want) in [(true, SPECTATOR), (false, 0)] {
        let (mut server, alice, _) = stage(on);
        set_mode(&mut server, alice, SPECTATOR);
        assert_eq!(mode_of(&mut server, alice), want, "switch {on}");
        assert_eq!(with_body(&mut server, alice, |p| p.base.no_clip), on);
        assert_eq!(server.net().spectators, if on { vec!["alice".to_string()] } else { vec![] });
    }
}

#[test]
fn the_commands_take_spectator_sp_and_3_with_the_switch_and_refuse_them_without() {
    for line in ["gamemode spectator alice", "gamemode sp alice", "gamemode 3 alice", "gamemode SPECTATOR alice"] {
        let (mut server, alice, _) = stage(true);
        let t = server.net().ticks + 1;
        mc_server::console::run(&mut server, line, t);
        server.tick();
        assert_eq!(mode_of(&mut server, alice), SPECTATOR, "{line}");
        // and back
        let t = server.net().ticks + 1;
        mc_server::console::run(&mut server, "gamemode survival alice", t);
        server.tick();
        assert_eq!(mode_of(&mut server, alice), 0);
        assert!(!with_body(&mut server, alice, |p| p.base.no_clip || p.abilities.flying || p.abilities.invulnerable));
    }
    let (mut server, alice, _) = stage(false);
    for line in ["gamemode spectator alice", "gamemode sp alice", "gamemode 3 alice"] {
        let t = server.net().ticks + 1;
        mc_server::console::run(&mut server, line, t);
        server.tick();
        assert_eq!(mode_of(&mut server, alice), 0, "{line}: vanilla refuses it");
    }
}

#[test]
fn a_spectator_flies_always_and_the_client_is_told() {
    let (mut server, alice, _) = stage(true);
    set_mode(&mut server, alice, SPECTATOR);
    let a = with_body(&mut server, alice, |p| p.abilities.clone());
    assert!(a.allow_flying && a.flying && a.invulnerable && !a.may_build && !a.creative_mode);
    assert!(sent(&mut server, alice, 70).iter().any(|b| b[0] == 3 && b[1] == 3), "game event 3 carries the mode");
    let abilities = sent(&mut server, alice, 202);
    assert!(!abilities.is_empty(), "the abilities were sent");
    // the mode of a login and of a respawn is on the wire too
    assert_eq!(mc_net::packets::GameMode::by_id(3).id(), 3);
}

#[test]
fn the_default_game_mode_command_makes_the_next_player_a_spectator() {
    let (mut server, _, _) = stage(true);
    let t = server.net().ticks + 1;
    mc_server::console::run(&mut server, "defaultgamemode spectator", t);
    let carol = server.login("carol");
    server.tick();
    assert_eq!(mode_of(&mut server, carol), SPECTATOR);
    assert!(server.net().spectators.contains(&"carol".to_string()));
}

#[test]
fn a_spectator_is_invisible_to_players_who_are_not_one() {
    let (mut server, alice, bob) = stage(true);
    let a = nid(&mut server, alice);
    set_mode(&mut server, alice, SPECTATOR);
    assert!(removed(&mut server, bob).contains(&a), "bob is told to forget alice");
    server.net().players[bob].sent.clear();
    // alice flies about: nothing of it reaches bob
    for i in 0..10 {
        send(&mut server, alice, move_packet(8.5 + i as f64 * 0.5, 71.0, 8.5));
    }
    assert_eq!(entity_moves(&mut server, bob), 0, "no movement packet");
    assert!(!spawned(&mut server, bob, a));
    // bob becomes a spectator: he sees alice now
    set_mode(&mut server, bob, SPECTATOR);
    assert!(spawned(&mut server, bob, a), "a spectator sees the other spectator");
    // alice comes back: bob (still a spectator) keeps seeing her, and she no longer sees him
    let b = nid(&mut server, bob);
    server.net().players[bob].sent.clear();
    server.net().players[alice].sent.clear();
    set_mode(&mut server, alice, 0);
    assert!(!removed(&mut server, bob).contains(&a));
    assert!(removed(&mut server, alice).contains(&b), "alice is told to forget the spectator");
    // bob comes back too: both see each other
    server.net().players[alice].sent.clear();
    set_mode(&mut server, bob, 0);
    assert!(spawned(&mut server, alice, b), "bob is shown to alice again");
    server.net().players[bob].sent.clear();
    set_mode(&mut server, alice, SPECTATOR);
    set_mode(&mut server, alice, 0);
    assert!(spawned(&mut server, bob, a), "alice is shown to bob again when she leaves the mode");
}

#[test]
fn a_player_who_joins_later_never_sees_a_spectator() {
    let (mut server, alice, _) = stage(true);
    let a = nid(&mut server, alice);
    set_mode(&mut server, alice, SPECTATOR);
    let carol = server.login("carol");
    for _ in 0..150 {
        server.tick();
    }
    assert!(!spawned(&mut server, carol, a), "carol was not sent alice");
}

#[test]
fn the_tab_list_is_told_who_the_spectators_are() {
    fn lists(server: &mut Server, idx: usize) -> Vec<Vec<String>> {
        sent(server, idx, 250)
            .iter()
            .filter_map(|b| {
                let mut p = CustomPayload::default();
                p.read(&mut In::new(b)).ok()?;
                (p.channel.to_string() == mc_net::spec_channel::CHANNEL).then(|| mc_net::spec_channel::decode(&p.data?)).flatten()
            })
            .collect()
    }
    let (mut server, alice, bob) = stage(true);
    assert!(lists(&mut server, bob).is_empty(), "nothing is sent while nobody is a spectator");
    // (alice does not list the channel: she is never sent it, bob does and is)
    set_mode(&mut server, alice, SPECTATOR);
    assert!(lists(&mut server, bob).is_empty(), "bob has not listed the channel");
    assert!(lists(&mut server, alice).is_empty(), "nor has alice");
    register(&mut server, bob, &[mc_net::spec_channel::CHANNEL]);
    assert_eq!(lists(&mut server, bob).last(), Some(&vec!["alice".to_string()]), "the REGISTER is answered with the list");
    set_mode(&mut server, alice, 0);
    set_mode(&mut server, alice, SPECTATOR);
    assert_eq!(lists(&mut server, bob).last(), Some(&vec!["alice".to_string()]));
    assert!(lists(&mut server, alice).is_empty(), "alice still gets nothing");
    set_mode(&mut server, alice, 0);
    assert_eq!(lists(&mut server, bob).last(), Some(&Vec::<String>::new()));
    // a spectator who leaves the game is no longer one
    set_mode(&mut server, alice, SPECTATOR);
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    assert!(server.net().spectators.is_empty());
    // the switch off: not one byte
    let (mut server, alice, bob) = stage(false);
    set_mode(&mut server, alice, SPECTATOR);
    assert!(lists(&mut server, bob).is_empty());
}

#[test]
fn a_spectator_breaks_places_and_picks_up_nothing() {
    for (mode, breaks) in [(0, true), (SPECTATOR, false)] {
        let (mut server, alice, _) = stage(true);
        set_mode(&mut server, alice, mode);
        // a torch breaks at once; a click with a stone in hand places a block
        let t = server.net().ticks + 1;
        server.world_edit_at(t, |w| {
            w.set_block_with_metadata(9, 70, 9, 50, 5, 3);
        });
        server.tick();
        send(&mut server, alice, hand_packet(0, 9, 70, 9, 1));
        send(&mut server, alice, hand_packet(2, 9, 70, 9, 1));
        assert_eq!(server.world.get_block(9, 70, 9) == 0, breaks, "mode {mode}: the torch");
        with_body(&mut server, alice, |p| p.inventory.items[0] = Some(ItemStack::new(1, 5, 0)));
        send(&mut server, alice, place_packet(12, 69, 12, 1));
        assert_eq!(server.world.get_block(12, 70, 12) == 1, breaks, "mode {mode}: the stone");
        assert_eq!(with_body(&mut server, alice, |p| p.inventory.items[0].as_ref().map(|s| s.size)), Some(if breaks { 4 } else { 5 }), "mode {mode}: the stack");
        // dropping what is held
        send(&mut server, alice, hand_packet(4, 0, 0, 0, 0));
        assert_eq!(with_body(&mut server, alice, |p| p.inventory.items[0].as_ref().map(|s| s.size)), Some(if breaks { 3 } else { 5 }), "mode {mode}: the drop");
        // an item at the feet
        let t = server.net().ticks + 1;
        server.world_edit_at(t, |w| {
            let mut it = ItemEntity::new(8.5, 70.0, 8.5, ItemStack::new(264, 3, 0));
            it.pickup_delay = 0;
            it.base.velocity_x = 0.0;
            it.base.velocity_y = 0.0;
            it.base.velocity_z = 0.0;
            it.velocity_set = true;
            w.add_entity(Entity::Item(it));
        });
        for _ in 0..3 {
            send(&mut server, alice, vec![10, 1]);
        }
        let has = with_body(&mut server, alice, |p| p.inventory.items.iter().flatten().any(|s| s.id == 264));
        assert_eq!(has, breaks, "mode {mode}: the diamonds");
    }
}

#[test]
fn a_spectator_goes_through_stone_and_is_not_set_back() {
    for (mode, through) in [(SPECTATOR, true), (0, false)] {
        let (mut server, alice, _) = stage(true);
        set_mode(&mut server, alice, mode);
        server.net().players[alice].sent.clear();
        // four blocks down into the floor
        send(&mut server, alice, move_packet(8.5, 66.0, 8.5));
        let y = with_body(&mut server, alice, |p| p.base.y);
        let set_back = !sent(&mut server, alice, 13).is_empty();
        assert_eq!(set_back, !through, "mode {mode}: the setback packet");
        assert_eq!(y < 67.0, through, "mode {mode}: the body is at y {y}");
    }
}

#[test]
fn a_spectator_triggers_no_pressure_plate() {
    for (mode, pressed) in [(0, true), (SPECTATOR, false)] {
        let (mut server, alice, _) = stage(true);
        let t = server.net().ticks + 1;
        server.world_edit_at(t, |w| {
            w.set_block_with_metadata(14, 70, 8, 70, 0, 3);
        });
        set_mode(&mut server, alice, mode);
        put(&mut server, alice, 12.5, 8.5);
        server.tick();
        send(&mut server, alice, move_packet(13.5, 70.0, 8.5));
        send(&mut server, alice, move_packet(14.5, 70.0, 8.5));
        for _ in 0..30 {
            server.tick();
        }
        assert_eq!(server.world.get_block_metadata(14, 70, 8) == 1, pressed, "mode {mode}");
    }
}

#[test]
fn a_spectator_is_hurt_by_the_void_only() {
    let (mut server, alice, _) = stage(true);
    set_mode(&mut server, alice, SPECTATOR);
    let t = server.net().ticks + 1;
    assert!(!server.damage_player_at(alice, t, PlayerDamage::Fall, 5.0), "a fall");
    let t = server.net().ticks + 1;
    assert!(!server.damage_player_at(alice, t, PlayerDamage::InWall, 1.0), "stone");
    assert_eq!(with_body(&mut server, alice, |p| p.living.health), 20.0);
    let t = server.net().ticks + 2;
    assert!(server.damage_player_at(alice, t, PlayerDamage::OutOfWorld, 4.0), "the void");
    assert_eq!(with_body(&mut server, alice, |p| p.living.health), 16.0);
    // /kill is the void's damage
    let t = server.net().ticks + 3;
    server.damage_player_at(alice, t, PlayerDamage::OutOfWorld, 1000.0);
    assert!(with_body(&mut server, alice, |p| p.living.health <= 0.0));
}

#[test]
fn the_mode_is_saved_and_a_world_without_the_switch_reads_it_as_survival() {
    let dir = std::env::temp_dir().join(format!("spectator-a1f3e8-{}", std::process::id()));
    let players = dir.join("players");
    std::fs::create_dir_all(&players).unwrap();
    let mut server = new_server(true);
    server.net().player_dir = Some(players.clone());
    let alice = server.login("alice");
    for _ in 0..3 {
        server.tick();
    }
    set_mode(&mut server, alice, SPECTATOR);
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    server.tick();
    assert!(players.join("alice.dat").exists(), "the player file was written");
    for (on, want) in [(true, SPECTATOR), (false, 0)] {
        let mut server = new_server(on);
        server.net().player_dir = Some(players.clone());
        let alice = server.login("alice");
        for _ in 0..3 {
            server.tick();
        }
        assert_eq!(mode_of(&mut server, alice), want, "switch {on}");
        let (no_clip, flying, invulnerable) = with_body(&mut server, alice, |p| (p.base.no_clip, p.abilities.flying, p.abilities.invulnerable));
        assert_eq!((no_clip, flying, invulnerable), (on, on, on), "switch {on}: the body follows the mode");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// SAVE-AUDIT 1115 (3): a spectator saved high over a column, loaded where the switch is off: it logs in on top of the column (not at
/// the height it was saved at), the file keeps mode 3 through the next save, and the switch on again gives the spectator back.
#[test]
fn a_spectator_saved_with_the_switch_off_keeps_mode_3_and_logs_in_on_top_of_its_column() {
    let dir = std::env::temp_dir().join(format!("spectator-audit1115-{}", std::process::id()));
    let players = dir.join("players");
    std::fs::create_dir_all(&players).unwrap();
    let mut server = new_server(true);
    server.net().player_dir = Some(players.clone());
    let alice = server.login("alice");
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.teleport_player_at(alice, t, 8.5, 200.0, 8.5, 0.0, 0.0);
    set_mode(&mut server, alice, SPECTATOR);
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    server.tick();
    // the switch is off: survival body, on the highest block of the column; the next save still says 3
    let mut server = new_server(false);
    server.net().player_dir = Some(players.clone());
    let alice = server.login("alice");
    for _ in 0..3 {
        server.tick();
    }
    assert_eq!(mode_of(&mut server, alice), 0);
    let y = with_body(&mut server, alice, |p| p.base.y);
    let t = server.net().ticks + 1;
    let (below, at) = {
        let mut r = (0, 0);
        server.world_edit_at(t, |w| r = (w.get_block(8, y.floor() as i32 - 1, 8), w.get_block(8, y.floor() as i32, 8)));
        r
    };
    assert!(y < 200.0 && below != 0 && at == 0, "feet at {y}: block below {below}, block at the feet {at}");
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    server.tick();
    let root = mc_core::nbt::read_compressed(&std::fs::read(players.join("alice.dat")).unwrap()).unwrap();
    assert!(matches!(root.compound.get("playerGameType"), Some(mc_core::nbt::Nbt::Int(3))), "the saved mode 3 is kept");
    let mut server = new_server(true);
    server.net().player_dir = Some(players.clone());
    let alice = server.login("alice");
    assert_eq!(mode_of(&mut server, alice), SPECTATOR, "switch back on: a spectator again");
    let _ = std::fs::remove_dir_all(&dir);
}
