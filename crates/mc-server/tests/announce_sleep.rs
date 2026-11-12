//! EXT-SLEEP (the extension `announce-sleep`: the `announceSleep` gamerule, ours, default on): when a player gets into a bed, the chat of every player gets the sleeper's
//! name and the count of the overworld's players asleep, out of all of them; with the rule off a sleep sends nothing extra.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_net::packets_gen::ChatMessage;
use mc_net::{In, Packet};
use mc_server::commands::Tx;
use mc_server::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    // (the extension is off in the core: the servers switch it on from the setting)
    world.set_announce_sleep(true);
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

/// The chat messages a player was sent, as the JSON the packet carries (chat is packet 3).
fn chats(server: &mut Server, player: usize) -> Vec<String> {
    server.net().players[player]
        .sent
        .iter()
        .filter(|s| s.id == 3)
        .map(|s| {
            let mut m = ChatMessage::default();
            m.read(&mut In::new(s.bytes.as_ref().expect("kept"))).unwrap();
            m.message.to_string_lossy()
        })
        .collect()
}

/// The player at `player` gets into a bed at its own feet (the night: the ambient darkness is at its maximum), then the server ticks.
fn sleep(server: &mut Server, player: usize) {
    server.with_net(|net, world| {
        let eid = net.players[player].eid;
        world.ambient_darkness = 4;
        let mut p = match world.entity_map.remove(&eid) {
            Some(Entity::Player(p)) => p,
            _ => panic!("the player is in the world"),
        };
        let (x, y, z) = (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32);
        world.player_try_sleep(&mut p, x, y, z);
        assert!(p.living.sleeping, "the player is asleep");
        world.entity_map.insert(eid, Entity::Player(p));
    });
    server.tick();
}

fn sleep_lines(sleeper: &str, sleeping: usize, total: usize) -> [String; 2] {
    [
        Tx::lit(format!("{sleeper} is sleeping in a bed.")).to_json(),
        Tx::lit(format!("{sleeping}/{total} players are sleeping. To skip to dawn, all players need to sleep in beds at the same time."))
            .to_json(),
    ]
}

#[test]
fn one_of_two_asleep_announces_the_count_to_both() {
    let mut server = server();
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    let before = [chats(&mut server, alice).len(), chats(&mut server, bob).len()];
    sleep(&mut server, alice);
    let want = sleep_lines("alice", 1, 2);
    for (p, n) in [alice, bob].into_iter().zip(before) {
        let got = chats(&mut server, p);
        assert_eq!(got.len(), n + 2, "two lines for player {p}");
        assert_eq!(&got[n..], &want[..], "the sleep lines for player {p}");
    }
    assert!(want[1].contains("1/2"));
}

#[test]
fn the_count_follows_the_sleepers() {
    let mut server = server();
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    sleep(&mut server, alice);
    let before = chats(&mut server, bob).len();
    sleep(&mut server, bob);
    let got = chats(&mut server, alice);
    assert_eq!(&got[got.len() - 2..], &sleep_lines("bob", 2, 2)[..]);
    assert_eq!(chats(&mut server, bob).len(), before + 2);
}

#[test]
fn with_the_gamerule_off_a_sleep_sends_nothing_extra() {
    let mut server = server();
    server.with_net(|_, world| world.game_rules.set("announceSleep", "false"));
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    let before = [chats(&mut server, alice).len(), chats(&mut server, bob).len()];
    sleep(&mut server, alice);
    assert_eq!([chats(&mut server, alice).len(), chats(&mut server, bob).len()], before);
}

#[test]
fn with_the_extension_off_there_is_no_rule_and_no_line() {
    let mut server = server();
    server.set_announce_sleep(false);
    let (listed, found) = server.with_net(|_, world| (world.game_rules.all(), world.game_rules.contains("announceSleep")));
    assert!(!found && listed.iter().all(|k| k != "announceSleep"), "vanilla's rules only: {listed:?}");
    assert_eq!(listed.len(), 9, "{listed:?}");
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    let before = [chats(&mut server, alice).len(), chats(&mut server, bob).len()];
    sleep(&mut server, alice);
    assert_eq!([chats(&mut server, alice).len(), chats(&mut server, bob).len()], before);
}

#[test]
fn with_the_extension_on_the_rule_is_listed() {
    let mut server = server();
    let listed = server.with_net(|_, world| world.game_rules.all());
    assert!(listed.iter().any(|k| k == "announceSleep"), "{listed:?}");
}
