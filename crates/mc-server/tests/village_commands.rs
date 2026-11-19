//! VOX debug commands (`/village`, playtest 0.7.17 item 24): operators only (level 2), unknown while the villager overhaul is off, each subcommand's effect on
//! a test village through the server's own command runner, and the tab completion of the command suggestion popup.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::vox_ext::threat::{Act, Kind};
use mc_core::vox_ext::types::tier;
use mc_core::vox_ext::{VoxConfig, VoxVillage};
use mc_net::suggest_channel::Answer;
use mc_server::commands::Source;
use mc_server::Server;
use std::sync::Arc;

/// A server with one logged-in player; with `on` the villager overhaul is on and a town named "Oakvale" (id 7) stands at the world spawn.
fn stage(on: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    if on {
        server.set_villager_overhaul(Some(Arc::new(VoxConfig::default())));
        let (sx, sy, sz) = server.world.spawn_point;
        let v = VoxVillage { id: 7, name: "Oakvale".to_string(), center: (sx, sy, sz), radius: 16, adults: 24, guards: 4, tier: tier::TOWN, ..Default::default() };
        server.world.vox.as_mut().expect("VOX is on").villages.push(v);
    }
    let idx = server.login("tester");
    for _ in 0..3 {
        server.tick();
    }
    (server, idx)
}

fn console(s: &mut Server, line: &str) -> Vec<String> {
    s.net().console_lines.clear();
    s.with_net(|net, w| net.run_command(w, &Source::Console, line));
    s.net().console_lines.clone()
}

fn threat_act(s: &Server) -> Act {
    s.world.vox.as_ref().unwrap().villages[0].threat.act
}

fn ask(s: &mut Server, src: &Source, line: &str) -> Answer {
    s.with_net(|net, w| net.suggest(w, src, line, None))
}

fn texts(a: &Answer) -> Vec<&str> {
    a.items.iter().map(|i| i.text.as_str()).collect()
}

#[test]
fn the_command_is_unknown_to_the_popup_and_answers_off_while_the_overhaul_is_off() {
    let (mut s, idx) = stage(false);
    let p = Source::Player(s.net().players[idx].conn);
    s.net().allow_commands = true;
    s.net().op_level = 4;
    assert!(!texts(&ask(&mut s, &p, "/vil")).contains(&"village"));
    let out = console(&mut s, "/village info");
    assert!(out.iter().any(|l| l.contains("not found") || l.contains("Unknown") || l.contains("unknown") || l.contains("off")), "{out:?}");
}

#[test]
fn only_an_operator_may_use_it() {
    let (mut s, idx) = stage(true);
    let p = Source::Player(s.net().players[idx].conn);
    s.net().allow_commands = false;
    assert!(!texts(&ask(&mut s, &p, "/vil")).contains(&"village"), "hidden from a player without rights");
    let ran = s.with_net(|net, w| net.run_command(w, &p, "/village siege start"));
    assert_eq!(ran, 0, "refused");
    assert_eq!(threat_act(&s), Act::Idle);
    s.net().allow_commands = true;
    s.net().op_level = 2;
    assert!(texts(&ask(&mut s, &p, "/vil")).contains(&"village"), "level 2 like /time");
}

#[test]
fn tab_completion_lists_the_subcommands_and_the_siege_kinds() {
    let (mut s, idx) = stage(true);
    let p = Source::Player(s.net().players[idx].conn);
    s.net().allow_commands = true;
    s.net().op_level = 2;
    let a = ask(&mut s, &p, "/village ");
    for w in ["list", "info", "siege", "threat", "alarm", "time", "rebuild", "reset-threats"] {
        assert!(texts(&a).contains(&w), "{w}: {:?}", texts(&a));
    }
    assert_eq!(texts(&ask(&mut s, &p, "/village si")), vec!["siege"]);
    let a = ask(&mut s, &p, "/village siege ");
    assert_eq!(texts(&a), vec!["start", "stop"], "{:?}", texts(&a));
    let a = ask(&mut s, &p, "/village siege start ");
    for k in ["auto", "zombies", "sapper", "witch"] {
        assert!(texts(&a).contains(&k), "{k}: {:?}", texts(&a));
    }
    let a = ask(&mut s, &p, "/village threat ");
    assert!(texts(&a).contains(&"wolves"), "{:?}", texts(&a));
    // a typed village name is not flagged
    let a = ask(&mut s, &p, "/village info Oak");
    assert!(a.marks.as_ref().is_none_or(|m| m.bad.is_none()), "{:?}", a.marks);
}

#[test]
fn info_list_and_the_usage() {
    let (mut s, _) = stage(true);
    let out = console(&mut s, "/village list");
    assert!(out.iter().any(|l| l.contains("#7 Oakvale (Town)")), "{out:?}");
    let out = console(&mut s, "/village info");
    let text = out.join("\n");
    assert!(text.contains("Oakvale (#7, Town)") && text.contains("Adults 24, guards 4") && text.contains("Threat: none"), "{text}");
    let out = console(&mut s, "/village info #7");
    assert!(out.join("\n").contains("Oakvale (#7"), "{out:?}");
    let out = console(&mut s, "/village info nowhere");
    assert!(out.join("\n").contains("No village 'nowhere'"), "{out:?}");
    let out = console(&mut s, "/village");
    assert!(out.join("\n").contains("Usage: /village"), "{out:?}");
    let out = console(&mut s, "/village siege");
    assert!(out.join("\n").contains("Usage: /village siege"), "{out:?}");
    let out = console(&mut s, "/village time x");
    assert!(out.join("\n").contains("Usage: /village time"), "{out:?}");
}

#[test]
fn a_siege_starts_shows_in_info_and_stops() {
    let (mut s, _) = stage(true);
    let out = console(&mut s, "/village siege start zombies");
    assert!(out.join("\n").contains("Siege started at village #7"), "{out:?}");
    assert_eq!(threat_act(&s), Act::Tell);
    assert_eq!(s.world.vox.as_ref().unwrap().villages[0].threat.kind, Kind::Siege);
    let info = console(&mut s, "/village info").join("\n");
    assert!(info.contains("Threat: Siege Tell"), "{info}");
    let again = console(&mut s, "/village siege start");
    assert!(again.join("\n").contains("already running"), "{again:?}");
    let out = console(&mut s, "/village siege stop");
    assert!(out.join("\n").contains("called off"), "{out:?}");
    assert_eq!(threat_act(&s), Act::Aftermath);
    let out = console(&mut s, "/village siege stop");
    assert!(out.join("\n").contains("No threat is running"), "{out:?}");
}

#[test]
fn wolves_alarm_time_rebuild_and_reset() {
    let (mut s, _) = stage(true);
    let out = console(&mut s, "/village threat wolves");
    assert!(out.join("\n").contains("Wolves started"), "{out:?}");
    assert_eq!(s.world.vox.as_ref().unwrap().villages[0].threat.kind, Kind::Wolves);
    let out = console(&mut s, "/village reset-threats");
    assert!(out.join("\n").contains("reset"), "{out:?}");
    assert_eq!(threat_act(&s), Act::Idle);
    let out = console(&mut s, "/village alarm");
    assert!(out.join("\n").contains("alarm rings"), "{out:?}");
    assert!(s.world.vox.as_ref().unwrap().rt.alarm.contains_key(&7));
    let out = console(&mut s, "/village alarm off");
    assert!(out.join("\n").contains("is off"), "{out:?}");
    assert!(s.world.vox.as_ref().unwrap().rt.alarm.is_empty());
    let out = console(&mut s, "/village time 3");
    assert!(out.join("\n").contains("aged by 3 days"), "{out:?}");
    let out = console(&mut s, "/village time 999");
    assert!(out.join("\n").contains("1 to 365"), "{out:?}");
    let out = console(&mut s, "/village rebuild");
    assert!(out.join("\n").contains("repaired 0 of 0"), "{out:?}");
}
