//! Playtest 1115: the `/locate` Teleport button (a green `clickEvent` in the chat JSON for a player who may `/tp`, plain text for anyone else) and the
//! `doWeatherCycle` game rule (the `modern-commands` extension: listed by `/gamerule`, false halts the weather, `/weather` still works; extension off:
//! no such rule and vanilla weather).

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets_gen::ChatMessage;
use mc_net::{In, Packet};
use mc_server::commands::Source;
use mc_server::Server;

fn stage(modern: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().modern_commands = modern;
    // (the hosts do this from the setting)
    server.set_weather_rule(modern);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().ops.insert(mc_net::JString::from("tester"), ());
    let idx = server.login("tester");
    for _ in 0..3 {
        server.tick();
    }
    (server, idx)
}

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

fn as_player(s: &mut Server, idx: usize, line: &str) {
    let conn = s.net().players[idx].conn;
    s.with_net(|net, w| {
        net.run_command(w, &Source::Player(conn), line);
    });
}

fn as_console(s: &mut Server, line: &str) -> String {
    s.net().console_lines.clear();
    s.with_net(|net, w| {
        net.run_command(w, &Source::Console, line);
    });
    s.net().console_lines.join(" | ")
}

#[test]
fn locate_offers_a_teleport_button_to_a_player_who_may_tp() {
    let (mut s, idx) = stage(true);
    let before = chats(&mut s, idx).len();
    as_player(&mut s, idx, "locate stronghold");
    let got = chats(&mut s, idx);
    assert_eq!(got.len(), before + 1, "one line: {got:?}");
    let line = &got[before];
    assert!(line.contains("\"clickEvent\":{\"action\":\"run_command\",\"value\":\"/tp @s "), "{line}");
    assert!(line.contains("\"color\":\"green\",\"text\":\"[Teleport]\""), "{line}");
    assert!(line.contains("The nearest stronghold is at ["), "{line}");
    // the value is the command to the spot the line names
    let value = line.split("\"value\":\"").nth(1).unwrap().split('"').next().unwrap();
    let coords: Vec<&str> = value.trim_start_matches("/tp @s ").split(' ').collect();
    assert_eq!(coords.len(), 3, "{value}");
    assert!(line.contains(&format!("[{}, {}, {}]", coords[0], coords[1], coords[2])), "{line} vs {value}");
}

#[test]
fn locate_has_no_button_for_the_console_and_for_a_player_without_the_right() {
    let (mut s, idx) = stage(true);
    let out = as_console(&mut s, "locate stronghold");
    assert!(out.contains("The nearest stronghold is at [") && out.contains("Teleport: /tp @s "), "{out}");
    // a player who is not an operator cannot /locate at all: no line, no button
    s.net().ops.clear();
    s.net().allow_commands = false;
    let before = chats(&mut s, idx).len();
    as_player(&mut s, idx, "locate stronghold");
    let got = chats(&mut s, idx);
    assert!(got[before..].iter().all(|l| !l.contains("clickEvent")), "{got:?}");
}

#[test]
fn the_weather_cycle_rule_halts_the_weather_but_the_command_still_works() {
    let (mut s, _idx) = stage(true);
    assert!(as_console(&mut s, "gamerule").contains("doWeatherCycle"));
    assert_eq!(as_console(&mut s, "gamerule doWeatherCycle"), "doWeatherCycle = true");
    s.world.weather.raining = false;
    s.world.weather.rain_time = 5;
    s.world.weather.thunder_time = 7;
    as_console(&mut s, "gamerule doWeatherCycle false");
    for _ in 0..30 {
        s.tick();
    }
    assert!(!s.world.weather.raining && !s.world.weather.thundering, "nothing flipped by itself");
    assert_eq!((s.world.weather.rain_time, s.world.weather.thunder_time), (5, 7), "the timers stand still");
    // /weather still works, and the rain stays
    as_console(&mut s, "weather rain");
    for _ in 0..30 {
        s.tick();
    }
    assert!(s.world.weather.raining);
    assert!(s.world.weather.rain > 0.2, "the strength still eases in: {}", s.world.weather.rain);
    as_console(&mut s, "weather clear");
    for _ in 0..150 {
        s.tick();
    }
    assert!(!s.world.weather.raining && s.world.weather.rain == 0.0);
    // true again: the timers run
    as_console(&mut s, "gamerule doWeatherCycle true");
    s.world.weather.rain_time = 2;
    for _ in 0..5 {
        s.tick();
    }
    assert!(s.world.weather.raining, "the cycle flipped it again");
}

#[test]
fn with_the_extension_off_there_is_no_such_rule_and_the_weather_cycles() {
    let (mut s, _idx) = stage(false);
    assert!(!as_console(&mut s, "gamerule").contains("doWeatherCycle"));
    as_console(&mut s, "gamerule doWeatherCycle false");
    assert!(!s.world.game_rules.contains("doWeatherCycle"), "not added");
    s.world.weather.raining = false;
    s.world.weather.rain_time = 3;
    for _ in 0..6 {
        s.tick();
    }
    assert!(s.world.weather.raining, "vanilla weather flips when its timer runs out");
}

#[test]
fn a_rule_left_false_in_the_level_data_does_not_freeze_a_world_with_the_extension_off() {
    let (mut s, _idx) = stage(false);
    s.world.game_rules.set("doWeatherCycle", "false");
    assert!(!s.world.weather_frozen());
    s.world.weather.raining = false;
    s.world.weather.rain_time = 2;
    for _ in 0..4 {
        s.tick();
    }
    assert!(s.world.weather.raining);
}
