//! EXT-ACH (`announce-achievements`, not vanilla): a player's first earn of an achievement puts one chat line in every player's log; the
//! option off sends nothing extra (vanilla's `StatPacket` only); a repeat earn is never announced; the record survives a restart when the
//! players folder is given.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::stats::ACHIEVEMENT_BASE;
use mc_core::world::EntityEvent;
use mc_net::packets_gen::{ChatMessage, Stat};
use mc_net::{In, Packet};
use mc_server::achievement_ext::announcement_json;
use mc_server::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

/// The packets with `id` sent to a player, as bytes (the logs keep them: `keep_bytes_up_to`).
fn sent_bytes(server: &mut Server, player: usize, id: u8) -> Vec<Vec<u8>> {
    server.net().players[player].sent.iter().filter(|s| s.id == id).map(|s| s.bytes.clone().expect("kept")).collect()
}

/// The chat messages a player was sent, as the JSON the packet carries.
fn chats(server: &mut Server, player: usize) -> Vec<String> {
    sent_bytes(server, player, 3)
        .into_iter()
        .map(|bytes| {
            let mut m = ChatMessage::default();
            m.read(&mut In::new(&bytes)).unwrap();
            m.message.to_string_lossy()
        })
        .collect()
}

/// The `Stat` packets (200) a player was sent: their (statistic id, value).
fn stats(server: &mut Server, player: usize) -> Vec<(i32, i32)> {
    sent_bytes(server, player, 200)
        .into_iter()
        .map(|bytes| {
            let mut s = Stat::default();
            s.read(&mut In::new(&bytes)).unwrap();
            (s.statId, s.value)
        })
        .collect()
}

/// `incrementStat(stat, 1)` of the player at `player`, as the world reports it, then the server's tick sends it.
fn earn(server: &mut Server, player: usize, stat: i32) {
    server.with_net(|net, world| {
        let eid = net.players[player].eid;
        world.entity_notify(EntityEvent::Stat { player: eid, stat, amount: 1 });
    });
    server.tick();
}

fn logins(server: &mut Server) -> (usize, usize, usize) {
    (server.login("alice"), server.login("bob"), server.login("carol"))
}

#[test]
fn off_by_default_the_earn_is_only_the_stat_packet() {
    let mut server = server();
    let (alice, bob, carol) = logins(&mut server);
    for _ in 0..3 {
        server.tick();
    }
    let before = [chats(&mut server, alice).len(), chats(&mut server, bob).len(), chats(&mut server, carol).len()];
    earn(&mut server, alice, ACHIEVEMENT_BASE + 1);
    assert_eq!(stats(&mut server, alice), vec![(ACHIEVEMENT_BASE + 1, 1)], "vanilla's StatPacket");
    for (p, n) in [alice, bob, carol].into_iter().zip(before) {
        assert_eq!(chats(&mut server, p).len(), n, "no chat line with the option off");
    }
}

#[test]
fn on_every_player_gets_one_line_and_a_repeat_earn_gets_none() {
    let mut server = server();
    server.net().announce_achievements = true;
    let (alice, bob, carol) = logins(&mut server);
    for _ in 0..3 {
        server.tick();
    }
    let all = [alice, bob, carol];
    let before: Vec<usize> = all.iter().map(|&p| chats(&mut server, p).len()).collect();

    earn(&mut server, alice, ACHIEVEMENT_BASE + 1);
    let want = announcement_json("alice", "achievement.mineWood");
    for (&p, n) in all.iter().zip(&before) {
        let got = chats(&mut server, p);
        assert_eq!(got.len(), n + 1, "one line for player {p}");
        assert_eq!(got.last().unwrap(), &want);
    }
    assert_eq!(stats(&mut server, alice).last(), Some(&(ACHIEVEMENT_BASE + 1, 1)), "the StatPacket still goes out first");

    // the second earn of the same achievement: nothing
    let after: Vec<usize> = all.iter().map(|&p| chats(&mut server, p).len()).collect();
    earn(&mut server, alice, ACHIEVEMENT_BASE + 1);
    for (&p, n) in all.iter().zip(&after) {
        assert_eq!(chats(&mut server, p).len(), *n, "a repeat earn is not announced");
    }

    // another achievement, earned by bob: announced once more, with his name and the other key
    earn(&mut server, bob, ACHIEVEMENT_BASE + 2);
    for &p in &all {
        assert_eq!(chats(&mut server, p).last().unwrap(), &announcement_json("bob", "achievement.buildWorkBench"));
    }
    assert_eq!(chats(&mut server, carol).len(), after[2] + 1);
}

#[test]
fn a_non_achievement_statistic_is_never_announced() {
    let mut server = server();
    server.net().announce_achievements = true;
    let (alice, _bob, _carol) = logins(&mut server);
    for _ in 0..3 {
        server.tick();
    }
    let before = chats(&mut server, alice).len();
    earn(&mut server, alice, 2000);
    assert_eq!(chats(&mut server, alice).len(), before);
}

#[test]
fn the_record_survives_a_restart_when_the_players_folder_is_given() {
    let dir = std::env::temp_dir().join(format!("ach-announce-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut server = server();
        server.net().announce_achievements = true;
        server.net().player_dir = Some(dir.clone());
        let (alice, _bob, _carol) = logins(&mut server);
        for _ in 0..3 {
            server.tick();
        }
        earn(&mut server, alice, ACHIEVEMENT_BASE + 1);
        assert!(dir.join("alice.achievements").exists(), "the record is written");
    }
    let mut server = server();
    server.net().announce_achievements = true;
    server.net().player_dir = Some(dir.clone());
    let (alice, bob, _carol) = logins(&mut server);
    for _ in 0..3 {
        server.tick();
    }
    let before = chats(&mut server, bob).len();
    earn(&mut server, alice, ACHIEVEMENT_BASE + 1);
    assert_eq!(chats(&mut server, bob).len(), before, "earned before the restart: not announced again");
    earn(&mut server, alice, ACHIEVEMENT_BASE + 3);
    assert_eq!(chats(&mut server, bob).len(), before + 1);
    let _ = std::fs::remove_dir_all(&dir);
}
