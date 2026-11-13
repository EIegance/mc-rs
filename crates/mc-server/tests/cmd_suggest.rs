//! CMD-SUGGEST: the structured command suggestions of `MCRS|Sugg`: candidates per argument kind, the usage of the rest, the player's command
//! rights, the extension switches, and the channel itself (Hello after REGISTER, an answer per request, the rate limit, nothing without REGISTER).

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::CustomPayload;
use mc_net::suggest_channel as sc;
use mc_net::suggest_channel::{Answer, Kind};
use mc_net::{In, JString, Out, Packet};
use mc_server::commands::Source;
use mc_server::Server;

fn stage(modern: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().modern_commands = modern;
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("tester");
    for _ in 0..3 {
        server.tick();
    }
    (server, idx)
}

fn ask(s: &mut Server, src: &Source, line: &str) -> Answer {
    s.with_net(|net, w| net.suggest(w, src, line, None))
}

fn ask_at(s: &mut Server, src: &Source, line: &str, target: (i32, i32, i32)) -> Answer {
    s.with_net(|net, w| net.suggest(w, src, line, Some(target)))
}

fn texts(a: &Answer) -> Vec<&str> {
    a.items.iter().map(|i| i.text.as_str()).collect()
}

fn has(a: &Answer, t: &str) -> bool {
    a.items.iter().any(|i| i.text == t)
}

fn player(s: &mut Server, idx: usize) -> Source {
    Source::Player(s.net().players[idx].conn)
}

// ---------------------------------------------------------------------------------------------------------------- command names

#[test]
fn command_names_follow_the_players_command_rights() {
    let (mut s, idx) = stage(true);
    let p = player(&mut s, idx);
    // not an operator: the commands of level 0 only
    s.net().allow_commands = false;
    let a = ask(&mut s, &p, "/");
    for c in ["help", "me", "tell"] {
        assert!(has(&a, c), "{c}: {:?}", texts(&a));
    }
    for c in ["give", "gamemode", "op", "stop", "locate", "setblock", "art", "summon"] {
        assert!(!has(&a, c), "{c} must be hidden: {:?}", texts(&a));
    }
    assert!(!has(&a, "?"), "the alias ? is no suggestion");
    // an operator of level 2: the commands of level 2, not the ones of level 3 and 4
    s.net().allow_commands = true;
    s.net().op_level = 2;
    let a = ask(&mut s, &p, "/");
    for c in ["give", "gamemode", "locate", "setblock", "fill", "clone", "summon", "setworldspawn"] {
        assert!(has(&a, c), "{c}: {:?}", texts(&a));
    }
    for c in ["op", "stop", "ban", "kick", "worldgen"] {
        assert!(!has(&a, c), "{c} needs a higher level: {:?}", texts(&a));
    }
    // the console may run everything that is on
    let a = ask(&mut s, &Source::Console, "/");
    for c in ["op", "stop", "ban", "give"] {
        assert!(has(&a, c), "{c}: {:?}", texts(&a));
    }
    // a name list is sorted and every entry is a command
    let names = texts(&a);
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert!(a.items.iter().all(|i| i.kind == Kind::Command));
}

#[test]
fn the_extension_commands_appear_with_their_switch_only() {
    let (mut s, _) = stage(false);
    let a = ask(&mut s, &Source::Console, "/");
    for c in ["locate", "setblock", "fill", "clone", "summon", "setworldspawn", "art", "mobdifficulty", "worldgen"] {
        assert!(!has(&a, c), "{c} is off: {:?}", texts(&a));
    }
    assert!(has(&a, "give"));
    assert!(ask(&mut s, &Source::Console, "/locate ").items.is_empty(), "an unknown command has no arguments");
    let (mut s, _) = stage(true);
    let a = ask(&mut s, &Source::Console, "/lo");
    assert_eq!(texts(&a), vec!["locate"]);
    assert_eq!(a.start, 1, "a command name replaces what follows the slash");
}

#[test]
fn a_command_name_carries_its_usage() {
    let (mut s, _) = stage(true);
    let a = ask(&mut s, &Source::Console, "/giv");
    assert_eq!(texts(&a), vec!["give"]);
    assert_eq!(a.items[0].detail, "<player> <item> [amount] [data] [dataTag]");
    let a = ask(&mut s, &Source::Console, "/time");
    let d = &a.items[0].detail;
    assert!(d.contains("set <value>") && d.contains("add <ticks>") && d.contains("query <what>"), "{d}");
    // aliases are listed too
    let a = ask(&mut s, &Source::Console, "/ms");
    assert_eq!(texts(&a), vec!["msg"]);
}

// ---------------------------------------------------------------------------------------------------------------- argument kinds

#[test]
fn options_players_and_the_usage_of_the_rest() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    let a = ask(&mut s, &c, "/gamemode ");
    assert_eq!(texts(&a), vec!["survival", "creative", "adventure"]);
    assert!(a.items.iter().all(|i| i.kind == Kind::Option));
    assert_eq!(a.usage, "<mode> [player]");
    assert_eq!(a.start, "/gamemode ".len());
    assert_eq!(texts(&ask(&mut s, &c, "/gamemode CR")), vec!["creative"]);
    // the second argument: the online players, and the usage of what is left
    let a = ask(&mut s, &c, "/gamemode creative te");
    assert_eq!(texts(&a), vec!["tester"]);
    assert_eq!(a.items[0].kind, Kind::Player);
    assert_eq!(a.start, "/gamemode creative ".len());
    assert_eq!(ask(&mut s, &c, "/gamemode creative ").usage, "[player]");
    // selectors only once an @ is typed
    assert!(!has(&ask(&mut s, &c, "/give "), "@p"));
    assert_eq!(texts(&ask(&mut s, &c, "/give @")), vec!["@p", "@a", "@r"]);
    // true / false and the rule names
    assert!(has(&ask(&mut s, &c, "/gamerule doDay"), "doDaylightCycle"));
    assert_eq!(texts(&ask(&mut s, &c, "/gamerule doDaylightCycle t")), vec!["true"]);
    assert_eq!(texts(&ask(&mut s, &c, "/difficulty h")), vec!["hard"]);
    assert_eq!(texts(&ask(&mut s, &c, "/weather ")), vec!["clear", "rain", "thunder"]);
}

#[test]
fn spectator_joins_the_game_modes_when_it_is_on() {
    let (mut s, _) = stage(true);
    s.net().spectator_mode = true;
    assert!(has(&ask(&mut s, &Source::Console, "/gamemode sp"), "spectator"));
    s.net().spectator_mode = false;
    assert!(ask(&mut s, &Source::Console, "/gamemode sp").items.is_empty());
}

#[test]
fn sub_commands_tell_their_arguments() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    let a = ask(&mut s, &c, "/time ");
    assert_eq!(texts(&a), vec!["set", "add", "query"]);
    assert_eq!(a.items[0].detail, "<value>");
    assert_eq!(a.usage, "", "the details say it");
    let a = ask(&mut s, &c, "/time set ");
    assert_eq!(texts(&a), vec!["day", "night", "noon", "midnight"]);
    assert_eq!(a.usage, "<value>");
    assert_eq!(texts(&ask(&mut s, &c, "/time query ")), vec!["daytime", "gametime", "day"]);
    // the vanilla set has no query and no noon
    let (mut s, _) = stage(false);
    assert_eq!(texts(&ask(&mut s, &Source::Console, "/time ")), vec!["set", "add"]);
    assert_eq!(texts(&ask(&mut s, &Source::Console, "/time set ")), vec!["day", "night"]);
    // whitelist: the keywords, then what each takes
    let a = ask(&mut s, &Source::Console, "/whitelist a");
    assert_eq!(texts(&a), vec!["add"]);
    assert_eq!(a.items[0].detail, "<player>");
}

#[test]
fn positions_offer_tilde_and_the_block_looked_at() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    let a = ask(&mut s, &c, "/setblock ");
    assert_eq!(texts(&a), vec!["~ ~ ~"]);
    assert_eq!(a.items[0].kind, Kind::Position);
    assert_eq!(a.usage, "<x> <y> <z> <block> [data] [mode]");
    let a = ask_at(&mut s, &c, "/setblock ", (12, 64, -3));
    assert_eq!(texts(&a), vec!["~ ~ ~", "12 64 -3"]);
    // one coordinate at a time after that
    assert_eq!(texts(&ask_at(&mut s, &c, "/setblock 12 ", (12, 64, -3))), vec!["~", "64"]);
    assert_eq!(texts(&ask_at(&mut s, &c, "/setblock 12 64 ", (12, 64, -3))), vec!["~", "-3"]);
    // typed digits narrow the block's numbers
    assert_eq!(texts(&ask_at(&mut s, &c, "/setblock 1", (12, 64, -3))), vec!["12 64 -3"]);
    assert_eq!(texts(&ask_at(&mut s, &c, "/setblock ~", (12, 64, -3))), vec!["~ ~ ~"]);
    // without a block in view only the tildes
    assert_eq!(texts(&ask(&mut s, &c, "/setblock 12 ")), vec!["~"]);
    // the second corner of /fill is a triple again, and the block after six numbers is a name
    assert_eq!(texts(&ask_at(&mut s, &c, "/fill 1 2 3 ", (5, 6, 7))), vec!["~ ~ ~", "5 6 7"]);
    assert!(has(&ask(&mut s, &c, "/fill 1 2 3 4 5 6 cobblest"), "cobblestone"));
    // /tp: a player or a position at the first word, decided by what was typed
    let a = ask(&mut s, &c, "/tp ");
    assert!(has(&a, "tester") && has(&a, "~ ~ ~"), "{:?}", texts(&a));
    let a = ask(&mut s, &c, "/tp tester ");
    assert!(has(&a, "tester") && has(&a, "~ ~ ~"), "{:?}", texts(&a));
    let a = ask(&mut s, &c, "/tp ~ ");
    assert_eq!(texts(&a), vec!["~"], "a coordinate is not followed by a player");
    assert_eq!(a.usage, "<y> <z> [yaw] [pitch]");
}

#[test]
fn names_need_the_modern_commands_switch() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    let a = ask(&mut s, &c, "/give tester diamond_sw");
    assert_eq!(texts(&a), vec!["diamond_sword"]);
    assert_eq!(a.items[0].kind, Kind::Name);
    assert_eq!(a.usage, "<item> [amount] [data] [dataTag]");
    // the typed prefix is kept, a word inside a name matches after the names that start with it
    assert_eq!(texts(&ask(&mut s, &c, "/give tester minecraft:diamond_sw")), vec!["minecraft:diamond_sword"]);
    let a = ask(&mut s, &c, "/give tester sword");
    assert!(has(&a, "diamond_sword"), "{:?}", texts(&a));
    let a = ask(&mut s, &c, "/give tester stone");
    let first_other = a.items.iter().position(|i| !i.text.starts_with("stone")).expect("a name with _stone in it");
    assert!(first_other > 0 && a.items[first_other..].iter().all(|i| !i.text.starts_with("stone")), "{:?}", texts(&a));
    assert!(has(&ask(&mut s, &c, "/effect tester sp"), "speed"));
    assert!(has(&ask(&mut s, &c, "/effect tester c"), "clear"));
    assert!(has(&ask(&mut s, &c, "/enchant tester sharp"), "sharpness"));
    assert!(has(&ask(&mut s, &c, "/summon zomb"), "Zombie"));
    // the names are the 1.6.4 EntityList names, never a modern one
    assert!(has(&ask(&mut s, &c, "/summon pigz"), "PigZombie"));
    assert!(has(&ask(&mut s, &c, "/summon lava"), "LavaSlime"));
    assert!(!has(&ask(&mut s, &c, "/summon pigl"), "zombified_piglin"));
    for typed in ["/summon ", "/summon z", "/summon m", "/summon i", "/summon s", "/summon e"] {
        for t in texts(&ask(&mut s, &c, typed)) {
            assert!(mc_core::world::summon::ENTITY_NAMES.contains(&t), "{typed}: {t}");
        }
    }
    assert!(has(&ask(&mut s, &c, "/locate vill"), "village"));
    assert!(has(&ask(&mut s, &c, "/locate bio"), "biome"));
    assert!(has(&ask(&mut s, &c, "/locate biome des"), "desert"));
    assert_eq!(texts(&ask(&mut s, &c, "/kill @")), vec!["@e", "@s", "@a", "@p", "@r"]);
    // an empty word lists no more than the cap
    assert!(ask(&mut s, &c, "/give tester ").items.len() <= sc::MAX_ITEMS);
    // off: ids, no names (the usage is still told); `clear` stays for /effect
    let (mut s, _) = stage(false);
    let a = ask(&mut s, &Source::Console, "/give tester diamond_sw");
    assert!(a.items.is_empty());
    assert_eq!(a.usage, "<item> [amount] [data] [dataTag]");
    assert_eq!(texts(&ask(&mut s, &Source::Console, "/effect tester c")), vec!["clear"]);
}

#[test]
fn operator_commands_offer_the_right_names() {
    let (mut s, _) = stage(true);
    s.net().allow_commands = false;
    let c = Source::Console;
    // /op: players that are no operators; /deop: the operators
    assert_eq!(texts(&ask(&mut s, &c, "/op te")), vec!["tester"]);
    s.net().ops.insert(JString::from("tester"), ());
    assert!(ask(&mut s, &c, "/op te").items.is_empty());
    assert_eq!(texts(&ask(&mut s, &c, "/deop t")), vec!["tester"]);
    // /help takes the commands the player may run
    let (mut s, idx) = stage(true);
    s.net().allow_commands = false;
    let p = player(&mut s, idx);
    let a = ask(&mut s, &p, "/help ");
    assert!(has(&a, "me") && !has(&a, "give"), "{:?}", texts(&a));
    // a message takes any number of words and then shows nothing
    let a = ask(&mut s, &c, "/say hello there everyone");
    assert!(a.items.is_empty());
    assert_eq!(a.usage, "<message...>");
}

#[test]
fn the_scoreboard_keeps_the_vanilla_suggestions() {
    let (mut s, _) = stage(true);
    let a = ask(&mut s, &Source::Console, "/scoreboard ");
    assert_eq!(texts(&a), vec!["objectives", "players", "teams"]);
}

// ---------------------------------------------------------------------------------------------------------------- edge cases

#[test]
fn odd_lines_give_nothing_and_do_not_panic() {
    let (mut s, idx) = stage(true);
    let p = player(&mut s, idx);
    for line in ["", "hello", "/nonexistent ", "/give a b 1 2 3 4 5 6 7", "/ ", "//", "/gamemode  ", "/\u{e4}\u{20ac}x ", "/give tester \u{1f600}"] {
        let a = ask(&mut s, &p, line);
        let _ = a;
    }
    assert!(ask(&mut s, &p, "hello").items.is_empty());
    assert!(ask(&mut s, &Source::Console, "/nonexistent ").items.is_empty());
    assert!(ask(&mut s, &Source::Console, "/give a b 1 2 3 4 5 6 7").items.is_empty());
    // a source that is gone has no rights
    assert!(ask(&mut s, &Source::Player(9999), "/").items.iter().all(|i| ["help", "me", "tell"].contains(&i.text.as_str())));
    // a console has no block in view and the start index counts characters
    assert_eq!(ask(&mut s, &Source::Console, "/gamemode \u{e4} ").start, "/gamemode \u{e4} ".chars().count());
}

// ---------------------------------------------------------------------------------------------------------------- the channel

fn payload(channel: &str, data: Vec<u8>) -> Vec<u8> {
    let p = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn register(s: &mut Server, idx: usize) {
    let t = s.net().ticks + 1;
    let list = mc_net::ench_channel::register_list(&[mc_net::skin_channel::CHANNEL, sc::CHANNEL]);
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, list));
    s.tick();
}

fn request(s: &mut Server, idx: usize, seq: u32, line: &str) {
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(sc::CHANNEL, sc::encode_request(&sc::Request { seq, target: None, line: line.to_string() })));
}

fn messages(s: &mut Server, idx: usize) -> Vec<sc::ToClient> {
    s.net().players[idx]
        .sent
        .iter()
        .filter(|p| p.id == 250)
        .filter_map(|p| {
            let mut r = In::new(p.bytes.as_deref()?);
            let mut c = CustomPayload::default();
            c.read(&mut r).ok()?;
            (c.channel.to_string() == sc::CHANNEL).then(|| sc::decode(c.data.as_deref()?)).flatten()
        })
        .collect()
}

#[test]
fn a_registered_client_gets_the_hello_and_an_answer_per_request() {
    let (mut s, idx) = stage(true);
    assert!(messages(&mut s, idx).is_empty(), "nothing before REGISTER");
    register(&mut s, idx);
    assert_eq!(messages(&mut s, idx), vec![sc::ToClient::Hello]);
    // (a second REGISTER does not say Hello again)
    register(&mut s, idx);
    assert_eq!(messages(&mut s, idx).len(), 1);
    s.net().allow_commands = false;
    request(&mut s, idx, 41, "/he");
    s.tick();
    let m = messages(&mut s, idx);
    let Some(sc::ToClient::Answer(a)) = m.last() else { panic!("{m:?}") };
    assert_eq!(a.seq, 41);
    assert_eq!(texts(a), vec!["help"]);
    // the answer is for the rights of the asking player: a command of level 2 is not suggested to a player who may not run it
    request(&mut s, idx, 42, "/gamemode ");
    s.tick();
    let Some(sc::ToClient::Answer(a)) = messages(&mut s, idx).pop() else { panic!() };
    assert_eq!((a.seq, a.items.len()), (42, 0));
}

#[test]
fn without_register_a_malformed_or_a_plain_request_there_is_no_answer() {
    let (mut s, idx) = stage(true);
    request(&mut s, idx, 1, "/he");
    s.tick();
    assert!(messages(&mut s, idx).is_empty(), "an unregistered client is not answered");
    register(&mut s, idx);
    let n = messages(&mut s, idx).len();
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(sc::CHANNEL, vec![9, 9, 9]));
    s.queue_incoming(idx, t, payload(sc::CHANNEL, Vec::new()));
    s.tick();
    assert_eq!(messages(&mut s, idx).len(), n, "a payload that does not decode is ignored");
    // a line that is no command is answered with nothing
    request(&mut s, idx, 5, "hello");
    s.tick();
    let Some(sc::ToClient::Answer(a)) = messages(&mut s, idx).pop() else { panic!() };
    assert!(a.items.is_empty() && a.usage.is_empty());
}

#[test]
fn a_flood_of_requests_is_cut_to_a_few_a_tick() {
    let (mut s, idx) = stage(true);
    register(&mut s, idx);
    let before = messages(&mut s, idx).len();
    for seq in 0..50 {
        request(&mut s, idx, seq, "/g");
    }
    s.tick();
    let got = messages(&mut s, idx).len() - before;
    assert!((1..=8).contains(&got), "{got}");
}

// ---------------------------------------------------------------------------------------------------------------- the marks of the line

fn marks(a: &Answer) -> &sc::Marks {
    a.marks.as_ref().expect("a slash line carries marks")
}

#[test]
fn an_unknown_command_is_invalid_from_its_name() {
    let (mut s, idx) = stage(true);
    let p = player(&mut s, idx);
    for line in ["/nonexistent", "/nonexistent 1 2"] {
        let m = ask(&mut s, &Source::Console, line);
        assert_eq!(marks(&m).bad, Some(0), "{line}");
        assert_eq!(marks(&m).error, "Unknown command");
    }
    // a name still being typed is fine, so is the empty one; a command the player may not use is unknown to them
    assert_eq!(marks(&ask(&mut s, &Source::Console, "/gam")).bad, None);
    assert_eq!(marks(&ask(&mut s, &Source::Console, "/")).bad, None);
    s.net().allow_commands = false;
    assert_eq!(marks(&ask(&mut s, &p, "/give tester stone")).bad, Some(0));
    // plain chat has no marks
    assert!(ask(&mut s, &Source::Console, "hello").marks.is_none());
}

#[test]
fn arguments_are_classed_and_the_first_wrong_word_is_named() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    // keywords and values
    let a = ask(&mut s, &c, "/time set day");
    assert_eq!((marks(&a).bad, &marks(&a).words[..]), (None, &[sc::WORD_LITERAL, sc::WORD_ARGUMENT][..]));
    let a = ask(&mut s, &c, "/give tester stone 5 ");
    assert_eq!((marks(&a).bad, &marks(&a).words[..]), (None, &[sc::WORD_ARGUMENT; 3][..]));
    // a number that is none: the word is named, from there on everything is invalid
    let a = ask(&mut s, &c, "/give tester stone abc ");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(3), "Expected integer"));
    let a = ask(&mut s, &c, "/tp 1 2 x");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(3), "Expected a coordinate"));
    // a value that is not in the list, too many arguments
    let a = ask(&mut s, &c, "/gamemode lava ");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(1), "Incorrect argument for command"));
    let a = ask(&mut s, &c, "/seed 5");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(1), "Incorrect argument for command"));
    // names are checked with the modern commands only
    let a = ask(&mut s, &c, "/give tester nonsense ");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(2), "Unknown item"));
    assert_eq!(marks(&ask(&mut s, &c, "/give tester minecraft:Diamond_Sword 1 0 ")).bad, None);
    assert_eq!(marks(&ask(&mut s, &c, "/give tester 276 1 ")).bad, None);
    let (mut s2, _) = stage(false);
    assert_eq!(marks(&ask(&mut s2, &c, "/give tester nonsense ")).bad, None);
}

#[test]
fn a_word_being_typed_is_not_red_while_it_can_still_be_valid() {
    let (mut s, _) = stage(true);
    let c = Source::Console;
    // a prefix of an option, of a name, a minus sign on the way to a number
    for line in ["/gamemode cr", "/give tester sto", "/give tester stone -", "/tp ~ ~ ", "/gamemode creative te"] {
        assert_eq!(marks(&ask(&mut s, &c, line)).bad, None, "{line}");
    }
    // typed to the end and wrong
    assert_eq!(marks(&ask(&mut s, &c, "/gamemode xyz")).bad, Some(1));
    assert_eq!(marks(&ask(&mut s, &c, "/give tester stone q")).bad, Some(3));
    // an empty last word is the next one to type
    assert_eq!(marks(&ask(&mut s, &c, "/give tester ")).words, vec![sc::WORD_ARGUMENT]);
}

#[test]
fn extension_commands_are_unknown_while_their_switch_is_off() {
    let (mut s, _) = stage(false);
    let a = ask(&mut s, &Source::Console, "/locate village");
    assert_eq!((marks(&a).bad, marks(&a).error.as_str()), (Some(0), "Unknown command"));
    let (mut s, _) = stage(true);
    assert_eq!(marks(&ask(&mut s, &Source::Console, "/locate village")).bad, None);
    assert_eq!(marks(&ask(&mut s, &Source::Console, "/locate nothing_here")).bad, Some(1));
    // a command without a form table is left uncoloured, never red
    let a = ask(&mut s, &Source::Console, "/scoreboard objectives add x dummy");
    assert_eq!((marks(&a).bad, marks(&a).words.len()), (None, 0));
}
