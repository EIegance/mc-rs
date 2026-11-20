//! CMD-SUGGEST: the structured command suggestions of the `MCRS|Sugg` channel (`mc_net::suggest_channel`; the client's `command_suggestions`
//! option). Not vanilla: packet 203's plain Tab list (`Net::command_suggestions`) is untouched.
//!
//! Every command has its argument *forms* (alternatives, as `/tp`'s usage lists them): a typed line is matched against them, the forms
//! the words before the cursor fit give the candidates of the word being typed (by the kind of argument there) and the usage of the rest.
//! Only commands the player may run are offered: the same check as `/help` and the vanilla Tab completion (`command_can_use`), and the
//! extension commands appear only while their extension is on. A command without a form table (`/scoreboard`) falls back to the vanilla
//! suggestions.

use super::{jv, names, CmdDef, Net, Source, EXTENSION_COMMANDS};
use mc_core::world::World;
use mc_net::suggest_channel::{Answer, Item, Kind, Marks, MAX_ITEMS, MAX_WORDS, WORD_ARGUMENT, WORD_LITERAL};

/// Which names an argument takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Set {
    Item,
    Entity,
    Effect,
    /// The effects and `clear` (1.6.4's `/effect <player> clear`).
    EffectOrClear,
    Ench,
    Biome,
    Structure,
    Rule,
    Command,
    NonOp,
    Op,
    Banned,
    BannedIp,
    Saved,
    Whitelisted,
}

#[derive(Clone, Copy)]
enum Arg {
    /// A keyword.
    Lit(&'static str),
    /// One of these (and nothing else).
    Opts(&'static str, &'static [&'static str]),
    /// These, or any other word.
    Or(&'static str, &'static [&'static str]),
    Player(&'static str),
    /// A player, or a selector that picks entities (`/kill`).
    Target(&'static str),
    /// One coordinate: its name and the axis (0 x, 1 y, 2 z).
    Pos(&'static str, usize),
    Num(&'static str),
    Text(&'static str),
    Name(&'static str, Set),
}

struct Form {
    args: Vec<Arg>,
    /// How many arguments are required (the others are shown in brackets).
    req: usize,
    /// The last argument takes every word after it (a message).
    rep: bool,
    /// A variant that only adds candidates (the optional argument left out): its usage is not listed again.
    alias: bool,
}

fn f(args: &[Arg], req: usize) -> Form {
    Form { args: args.to_vec(), req, rep: false, alias: false }
}

fn fa(args: &[Arg], req: usize) -> Form {
    Form { alias: true, ..f(args, req) }
}

fn fr(args: &[Arg], req: usize) -> Form {
    Form { args: args.to_vec(), req, rep: true, alias: false }
}

/// `x y z` (a block position, the three coordinates).
fn xyz(sfx: &str) -> [Arg; 3] {
    match sfx {
        "1" => [Arg::Pos("x1", 0), Arg::Pos("y1", 1), Arg::Pos("z1", 2)],
        "2" => [Arg::Pos("x2", 0), Arg::Pos("y2", 1), Arg::Pos("z2", 2)],
        _ => [Arg::Pos("x", 0), Arg::Pos("y", 1), Arg::Pos("z", 2)],
    }
}

fn cat(parts: &[&[Arg]]) -> Vec<Arg> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

const GAMEMODES: &[&str] = &["survival", "creative", "adventure"];
const GAMEMODES_SPECTATOR: &[&str] = &["survival", "creative", "adventure", "spectator"];
const TRUE_FALSE: &[&str] = &["true", "false"];
const SET_MODES: &[&str] = &["replace", "destroy", "keep"];
/// `/village siege start <kind>` (`mc_core::world::vox::threat::debug::Variant::NAMES`).
const VILLAGE_KINDS: [&str; 4] = mc_core::world::vox::threat::debug::Variant::NAMES;

/// `looks_like_coordinate`: `~`, `~3`, `12`, `-4.5`.
fn is_coord(w: &str) -> bool {
    w.starts_with('~') || w.parse::<f64>().is_ok()
}

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether the typed word `w` can be this argument (so that the forms the earlier words rule out are dropped).
fn fits(a: &Arg, w: &str) -> bool {
    match a {
        Arg::Lit(s) => eq(s, w),
        Arg::Opts(_, list) => list.iter().any(|o| eq(o, w)),
        Arg::Pos(..) | Arg::Num(_) => is_coord(w),
        Arg::Player(_) | Arg::Target(_) => !is_coord(w),
        Arg::Or(..) | Arg::Text(_) | Arg::Name(..) => true,
    }
}

fn piece(a: &Arg, optional: bool, rep: bool) -> String {
    let dots = if rep { "..." } else { "" };
    let name = match a {
        Arg::Lit(s) => return if optional { format!("[{s}]") } else { (*s).to_string() },
        Arg::Opts(n, _) | Arg::Or(n, _) | Arg::Player(n) | Arg::Target(n) | Arg::Pos(n, _) | Arg::Num(n) | Arg::Text(n) | Arg::Name(n, _) => *n,
    };
    if optional {
        format!("[{name}{dots}]")
    } else {
        format!("<{name}{dots}>")
    }
}

impl Form {
    fn arg_at(&self, i: usize) -> Option<&Arg> {
        self.args.get(i).or_else(|| if self.rep { self.args.last() } else { None })
    }

    /// The usage of the arguments from `from` on: `<item> [amount]`.
    fn usage_from(&self, from: usize) -> String {
        let mut out: Vec<String> = Vec::new();
        if self.rep && from >= self.args.len() {
            return piece(&self.args[self.args.len() - 1], false, true);
        }
        for i in from..self.args.len() {
            let rep = self.rep && i + 1 == self.args.len();
            out.push(piece(&self.args[i], i >= self.req, rep));
        }
        out.join(" ")
    }

    /// Whether the words before position `n` fit this form.
    fn consistent(&self, prev: &[&str]) -> bool {
        prev.iter().enumerate().all(|(i, w)| self.arg_at(i).is_some_and(|a| fits(a, w)))
    }
}

/// The distinct strings of `v`, in order.
fn dedup(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn clip(s: String) -> String {
    if s.chars().count() > 110 {
        let t: String = s.chars().take(107).collect();
        format!("{t}...")
    } else {
        s
    }
}

/// The matches of `typed` among `all` (`minecraft:` is kept as typed): the ones that start with it, then the ones with a `_` word that does.
fn pick_names(all: Vec<String>, typed: &str) -> Vec<String> {
    let (prefix, rest) = match typed.get(..10) {
        Some(p) if p.eq_ignore_ascii_case("minecraft:") => (&typed[..10], &typed[10..]),
        _ => ("", typed),
    };
    let t = names::norm(rest);
    let mut first = Vec::new();
    let mut second = Vec::new();
    for c in all {
        if c.to_ascii_lowercase().starts_with(&t) {
            first.push(format!("{prefix}{c}"));
        } else if !t.is_empty() && c.to_ascii_lowercase().contains(&format!("_{t}")) {
            second.push(format!("{prefix}{c}"));
        }
    }
    first.extend(second);
    first
}

fn pick_prefix(all: Vec<String>, typed: &str) -> Vec<String> {
    all.into_iter().filter(|c| jv::starts_with_ignore_case(typed, c)).collect()
}

impl Net {
    /// The forms of a command (`None`: the vanilla suggestions answer for it).
    fn forms(&self, name: &str) -> Option<Vec<Form>> {
        use Arg::*;
        let modern = self.modern_commands;
        let modes = if self.spectator_mode { GAMEMODES_SPECTATOR } else { GAMEMODES };
        let none = || Some(vec![f(&[], 0)]);
        Some(match name {
            "time" => {
                let values: &'static [&'static str] = if modern { &["day", "night", "noon", "midnight"] } else { &["day", "night"] };
                let mut v = vec![f(&[Lit("set"), Or("value", values)], 2), f(&[Lit("add"), Num("ticks")], 2)];
                if modern {
                    v.push(f(&[Lit("query"), Opts("what", &["daytime", "gametime", "day"])], 2));
                }
                v
            }
            "gamemode" => vec![f(&[Opts("mode", modes), Player("player")], 1)],
            "defaultgamemode" => vec![f(&[Opts("mode", modes)], 1)],
            "difficulty" => vec![f(&[Opts("difficulty", &["peaceful", "easy", "normal", "hard"])], 1)],
            "kill" if modern => vec![f(&[Target("target")], 0)],
            "kill" | "toggledownfall" | "seed" | "list" | "stop" | "save-all" | "save-off" | "save-on" | "publish" => return none(),
            "weather" => vec![f(&[Opts("weather", &["clear", "rain", "thunder"]), Num("seconds")], 1)],
            "xp" => vec![f(&[Text("amount"), Player("player")], 1)],
            "tp" => {
                let ang: &[Arg] = if modern { &[Num("yaw"), Num("pitch")] } else { &[] };
                vec![
                    f(&[Player("destination")], 1),
                    f(&[Player("target"), Player("destination")], 2),
                    f(&cat(&[&xyz(""), ang]), 3),
                    f(&cat(&[&[Player("target")], &xyz(""), ang]), 4),
                ]
            }
            "give" => vec![f(&[Player("player"), Name("item", Set::Item), Num("amount"), Num("data"), Text("dataTag")], 2)],
            "effect" => {
                let mut v = vec![f(&[Player("player"), Name("effect", Set::EffectOrClear), Num("seconds"), Num("amplifier")], 2)];
                if modern {
                    v.push(f(&[Lit("give"), Player("player"), Name("effect", Set::Effect), Num("seconds"), Num("amplifier")], 3));
                    v.push(f(&[Lit("clear"), Player("player"), Name("effect", Set::Effect)], 2));
                }
                v
            }
            "enchant" => vec![f(&[Player("player"), Name("enchantment", Set::Ench), Num("level")], 2)],
            "me" => vec![fr(&[Text("action")], 1)],
            "say" => vec![fr(&[Text("message")], 1)],
            "tell" => vec![fr(&[Player("player"), Text("message")], 2)],
            "help" => vec![f(&[Name("command", Set::Command)], 0)],
            "debug" => vec![f(&[Opts("mode", &["start", "stop"])], 1)],
            "spawnpoint" => vec![f(&cat(&[&[Player("player")], &xyz("")]), 0)],
            "gamerule" => {
                let mut v = vec![f(&[Name("rule", Set::Rule), Opts("value", TRUE_FALSE)], 1)];
                if modern {
                    v.push(f(&[Lit("list")], 1));
                }
                v
            }
            "clear" => vec![f(&[Player("player"), Name("item", Set::Item), Num("data")], 1)],
            "testfor" => vec![f(&[Player("player")], 1)],
            "spreadplayers" => vec![fr(&[Text("x"), Text("z"), Num("spreadDistance"), Num("maxRange"), Opts("respectTeams", TRUE_FALSE), Player("player")], 6)],
            "playsound" => vec![f(&cat(&[&[Text("sound"), Player("player")], &xyz(""), &[Num("volume"), Num("pitch"), Num("minimumVolume")]]), 2)],
            "op" => vec![f(&[Name("player", Set::NonOp)], 1)],
            "deop" => vec![f(&[Name("player", Set::Op)], 1)],
            "ban-ip" => vec![fr(&[Player("address|name"), Text("reason")], 1)],
            "pardon-ip" => vec![f(&[Name("address", Set::BannedIp)], 1)],
            "ban" => vec![fr(&[Player("name"), Text("reason")], 1)],
            "banlist" => vec![f(&[Opts("list", &["players", "ips"])], 0)],
            "pardon" => vec![f(&[Name("name", Set::Banned)], 1)],
            "kick" => vec![fr(&[Player("player"), Text("reason")], 1)],
            "setidletimeout" => vec![f(&[Num("minutes")], 1)],
            "whitelist" => vec![
                f(&[Lit("on")], 1),
                f(&[Lit("off")], 1),
                f(&[Lit("list")], 1),
                f(&[Lit("reload")], 1),
                f(&[Lit("add"), Name("player", Set::Saved)], 2),
                f(&[Lit("remove"), Name("player", Set::Whitelisted)], 2),
            ],
            "setworldspawn" => vec![f(&xyz(""), 0)],
            "mobdifficulty" => vec![
                f(&[Lit("exempt"), Lit("list")], 2),
                f(&[Lit("exempt"), Lit("add"), Player("player")], 3),
                f(&[Lit("exempt"), Lit("remove"), Name("player", Set::Saved)], 3),
                f(&[Lit("info"), Player("player")], 1),
                f(&[Lit("reload")], 1),
            ],
            "art" => vec![
                f(&[Lit("list"), Name("player", Set::Saved)], 1),
                f(&[Lit("info"), Text("hash")], 2),
                f(&[Lit("delete"), Text("hash"), Name("player", Set::Saved)], 2),
                f(&[Lit("restore"), Text("hash")], 2),
                f(&[Lit("purge"), Or("target", &["all"])], 1),
                f(&[Lit("instead"), Text("hash"), Or("other", &["none"])], 3),
                f(&[Lit("limit"), Name("player", Set::Saved), Opts("kind", &["paintings", "discs"]), Or("count", &["default", "unlimited"]), Or("mb", &["unlimited"])], 4),
                f(&[Lit("ban"), Name("player", Set::Saved)], 2),
                f(&[Lit("unban"), Name("player", Set::Saved)], 2),
                f(&[Lit("fallback")], 1),
                f(&[Lit("fallback"), Lit("painting"), Opts("mode", &["canvas", "placeholder", "vanilla", "default"])], 3),
                f(&[Lit("fallback"), Lit("painting"), Lit("image"), Text("hash")], 4),
                f(&[Lit("fallback"), Lit("disc"), Opts("mode", &["silent", "default"])], 3),
                f(&[Lit("fallback"), Lit("disc"), Lit("record"), Text("name")], 4),
                f(&[Lit("reload")], 1),
                f(&[Lit("mine")], 1),
            ],
            "village" => vec![
                f(&[Lit("list")], 1),
                fr(&[Lit("info"), Text("village")], 1),
                fr(&[Lit("siege"), Lit("start"), Opts("kind", &VILLAGE_KINDS), Text("village")], 2),
                fa(&[Lit("siege"), Lit("start"), Text("village")], 2),
                fr(&[Lit("siege"), Lit("stop"), Text("village")], 2),
                fr(&[Lit("threat"), Opts("kind", &["wolves", "siege"]), Text("village")], 2),
                fr(&[Lit("alarm"), Opts("mode", &["off"]), Text("village")], 1),
                fa(&[Lit("alarm"), Text("village")], 1),
                fr(&[Lit("time"), Num("days"), Text("village")], 2),
                fr(&[Lit("rebuild"), Text("village")], 1),
                fr(&[Lit("reset-threats"), Text("village")], 1),
            ],
            "worldgen" => vec![f(&[Lit("status")], 1), f(&[Lit("upgrade"), Lit("confirm"), Text("preset")], 2), f(&[Lit("upgrade"), Text("preset")], 1)],
            "summon" => vec![f(&cat(&[&[Name("entity", Set::Entity)], &xyz(""), &[Text("nbt")]]), 1)],
            "locate" => vec![f(&[Name("structure", Set::Structure)], 1), f(&[Lit("structure"), Name("structure", Set::Structure)], 2), f(&[Lit("biome"), Name("biome", Set::Biome)], 2)],
            "setblock" => {
                let pos = xyz("");
                vec![
                    f(&cat(&[&pos, &[Name("block", Set::Item), Num("data"), Opts("mode", SET_MODES)]]), 4),
                    fa(&cat(&[&pos, &[Name("block", Set::Item), Opts("mode", SET_MODES)]]), 4),
                ]
            }
            "fill" => {
                let (a, b) = (xyz("1"), xyz("2"));
                vec![
                    f(&cat(&[&a, &b, &[Name("block", Set::Item), Num("data"), Opts("mode", &["replace", "destroy", "keep", "hollow", "outline"])]]), 7),
                    fa(&cat(&[&a, &b, &[Name("block", Set::Item), Opts("mode", &["replace", "destroy", "keep", "hollow", "outline"])]]), 7),
                    fa(&cat(&[&a, &b, &[Name("block", Set::Item), Lit("replace"), Name("filter", Set::Item), Num("data")]]), 8),
                    fa(&cat(&[&a, &b, &[Name("block", Set::Item), Num("data"), Lit("replace"), Name("filter", Set::Item), Num("data")]]), 9),
                ]
            }
            "clone" => vec![f(&cat(&[&xyz("1"), &xyz("2"), &xyz(""), &[Opts("mask", &["replace", "masked"]), Opts("mode", &["normal", "force", "move"])]]), 9)],
            _ => return None,
        })
    }

    /// Whether the player may use the command and its extension is on.
    fn suggest_available(&mut self, src: &Source, name: &str) -> Option<&'static CmdDef> {
        let def = self.find_command(name)?;
        self.command_can_use(src, def).then_some(def)
    }

    /// The suggestions for the chat line `line` (up to the cursor; it starts with `/`) of `src`; `target` is the block the player looks at.
    /// The answer also carries how the line reads (`marks`: the colour class of each word, the first invalid word and what is wrong).
    pub fn suggest(&mut self, world: &World, src: &Source, line: &str, target: Option<(i32, i32, i32)>) -> Answer {
        let mut ans = self.suggest_items(world, src, line, target);
        if let Some(rest) = line.strip_prefix('/') {
            let words: Vec<&str> = rest.split(' ').collect();
            ans.marks = Some(self.line_marks(src, &words, !ans.items.is_empty()));
        }
        ans
    }

    /// Whether the word `w` can be the argument `a`: `Err` is what modern Minecraft would complain about. The names are checked only
    /// with `modern_commands` (without it the commands take ids).
    fn check_word(&self, a: &Arg, w: &str) -> Result<(), &'static str> {
        const INCORRECT: &str = "Incorrect argument for command";
        if !fits(a, w) {
            return Err(match a {
                Arg::Num(_) => "Expected integer",
                Arg::Pos(..) => "Expected a coordinate",
                _ => INCORRECT,
            });
        }
        let modern = self.modern_commands;
        match a {
            Arg::Player(_) | Arg::Target(_) if w.starts_with('@') && !super::selector::is_valid(w) => Err("Unknown selector type"),
            Arg::Name(_, set) if modern => {
                let num = w.parse::<i32>().is_ok();
                let (known, msg) = match set {
                    Set::Item => (num || names::item(w).is_some(), "Unknown item"),
                    Set::Entity => (num || mc_core::world::summon::entity_save_id(w).is_some(), "Unknown entity"),
                    Set::Effect => (num || names::effect(w).is_some(), "Unknown effect"),
                    Set::EffectOrClear => (num || w.eq_ignore_ascii_case("clear") || names::effect(w).is_some(), "Unknown effect"),
                    Set::Ench => (num || names::enchantment(w).is_some(), "Unknown enchantment"),
                    Set::Biome => (num || names::biome(w).is_some(), "Unknown biome"),
                    Set::Structure => (names::structure(w).is_some(), "Unknown structure"),
                    _ => (true, ""),
                };
                if known {
                    Ok(())
                } else {
                    Err(msg)
                }
            }
            _ => Ok(()),
        }
    }

    /// How the line (its words, the first is the command name) reads: the class of each argument word, and the first word no form of the
    /// command accepts. The word being typed (the last) counts as valid while it still has candidates or may become a number.
    fn line_marks(&mut self, src: &Source, words: &[&str], has_items: bool) -> Marks {
        let mut m = Marks::default();
        let unknown = |m: &mut Marks| {
            m.bad = Some(0);
            m.error = "Unknown command".to_string();
        };
        if words.len() == 1 {
            if !words[0].is_empty() && !has_items {
                unknown(&mut m);
            }
            return m;
        }
        let Some(def) = self.suggest_available(src, &words[0].to_lowercase()) else {
            unknown(&mut m);
            return m;
        };
        // (a command without a form table, `/scoreboard`, is not coloured)
        let Some(forms) = self.forms(def.name) else { return m };
        let args = &words[1..];
        let mut cur: Vec<&Form> = forms.iter().collect();
        for (i, w) in args.iter().enumerate() {
            let last = i + 1 == args.len();
            if last && w.is_empty() {
                break;
            }
            let partial = last && (has_items || matches!(*w, "-" | "." | "-."));
            let mut next: Vec<&Form> = Vec::new();
            let mut err: Option<&'static str> = None;
            for fm in &cur {
                match fm.arg_at(i) {
                    None => {}
                    Some(a) => match self.check_word(a, w) {
                        Ok(()) => next.push(*fm),
                        Err(e) => {
                            err.get_or_insert(e);
                        }
                    },
                }
            }
            if next.is_empty() && partial {
                // still being typed: keep the forms that took the words before
                next = cur.iter().filter(|fm| fm.arg_at(i).is_some()).copied().collect();
            }
            if next.is_empty() {
                m.bad = Some(i + 1);
                m.error = err.unwrap_or("Incorrect argument for command").to_string();
                break;
            }
            if m.words.len() < MAX_WORDS {
                m.words.push(if next.iter().all(|fm| matches!(fm.arg_at(i), Some(Arg::Lit(_)))) { WORD_LITERAL } else { WORD_ARGUMENT });
            }
            cur = next;
        }
        m
    }

    fn suggest_items(&mut self, world: &World, src: &Source, line: &str, target: Option<(i32, i32, i32)>) -> Answer {
        let mut ans = Answer::default();
        let Some(rest) = line.strip_prefix('/') else { return ans };
        let words: Vec<&str> = rest.split(' ').collect();
        let typed = words[words.len() - 1];
        ans.start = line.chars().count() - typed.chars().count();
        if words.len() == 1 {
            self.suggest_command_names(src, typed, &mut ans);
            return ans;
        }
        let Some(def) = self.suggest_available(src, &words[0].to_lowercase()) else { return ans };
        let args = &words[1..];
        let n = args.len() - 1;
        let Some(forms) = self.forms(def.name) else {
            // the vanilla suggestions (`/scoreboard`)
            let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            if let Some(list) = self.command_args_suggestions(world, src, def.name, &owned) {
                ans.items = list.into_iter().take(MAX_ITEMS).map(|t| Item::new(Kind::Other, &t)).collect();
            }
            return ans;
        };
        let consistent: Vec<&Form> = forms.iter().filter(|fm| fm.consistent(&args[..n]) && fm.arg_at(n).is_some()).collect();
        let mut seen: Vec<String> = Vec::new();
        let mut items: Vec<Item> = Vec::new();
        for fm in &consistent {
            let a = fm.arg_at(n).expect("filtered");
            for mut it in self.arg_candidates(world, src, a, typed, target) {
                if let Arg::Lit(_) = a {
                    it.detail = clip(dedup(consistent.iter().filter(|g| matches!(g.arg_at(n), Some(Arg::Lit(l)) if eq(l, &it.text))).map(|g| g.usage_from(n + 1)).filter(|u| !u.is_empty()).collect()).join(" | "));
                }
                if !seen.contains(&it.text) {
                    seen.push(it.text.clone());
                    items.push(it);
                }
            }
        }
        items.truncate(MAX_ITEMS);
        ans.items = items;
        // (a keyword position tells its usage in the candidates' details)
        if !consistent.iter().all(|g| matches!(g.arg_at(n), Some(Arg::Lit(_)))) {
            ans.usage = clip(dedup(consistent.iter().filter(|g| !g.alias).map(|g| g.usage_from(n)).filter(|u| !u.is_empty()).collect()).join(" | "));
        }
        ans
    }

    /// The command names the player may use that start with `typed` (aliases too, but not `?`), each with its usage.
    fn suggest_command_names(&mut self, src: &Source, typed: &str, ans: &mut Answer) {
        let mut all: Vec<String> = self.registry().names().into_iter().filter(|n| n != "?").collect();
        for c in EXTENSION_COMMANDS {
            if !all.iter().any(|n| n == c.name) {
                all.push(c.name.to_string());
            }
        }
        all.sort();
        all.dedup();
        for n in all {
            if !jv::starts_with_ignore_case(typed, &n) {
                continue;
            }
            let Some(def) = self.suggest_available(src, &n) else { continue };
            let detail = self.forms(def.name).map(|fs| clip(dedup(fs.iter().filter(|g| !g.alias).map(|g| g.usage_from(0)).filter(|u| !u.is_empty()).collect()).join(" | "))).unwrap_or_default();
            ans.items.push(Item { kind: Kind::Command, text: n, detail });
            if ans.items.len() >= MAX_ITEMS {
                break;
            }
        }
    }

    /// The candidates of one argument for the word `typed`.
    fn arg_candidates(&mut self, world: &World, src: &Source, a: &Arg, typed: &str, target: Option<(i32, i32, i32)>) -> Vec<Item> {
        let mk = |kind: Kind, v: Vec<String>| -> Vec<Item> { v.into_iter().map(|t| Item::new(kind, &t)).collect() };
        let online = |net: &Net| -> Vec<String> { net.players.iter().map(|p| p.name.clone()).collect() };
        let strs = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
        match a {
            Arg::Lit(s) => pick_prefix(vec![s.to_string()], typed).into_iter().map(|t| Item::new(Kind::Option, &t)).collect(),
            Arg::Opts(_, l) | Arg::Or(_, l) => mk(Kind::Option, pick_prefix(strs(l), typed)),
            Arg::Player(_) | Arg::Target(_) => {
                if typed.starts_with('@') {
                    let mut sel = strs(&["@p", "@a", "@r"]);
                    if matches!(a, Arg::Target(_)) {
                        sel = strs(&["@e", "@s", "@a", "@p", "@r"]);
                    }
                    mk(Kind::Player, pick_prefix(sel, typed))
                } else {
                    mk(Kind::Player, pick_prefix(online(self), typed))
                }
            }
            Arg::Pos(_, axis) => {
                let mut v: Vec<String> = Vec::new();
                if *axis == 0 {
                    // the first coordinate: all three at once
                    v.push("~ ~ ~".to_string());
                    if let Some((x, y, z)) = target {
                        v.push(format!("{x} {y} {z}"));
                    }
                } else {
                    v.push("~".to_string());
                    if let Some((x, y, z)) = target {
                        v.push([x, y, z][(*axis).min(2)].to_string());
                    }
                }
                mk(Kind::Position, pick_prefix(v, typed))
            }
            Arg::Num(_) | Arg::Text(_) => Vec::new(),
            Arg::Name(_, set) => self.set_candidates(world, src, *set, typed),
        }
    }

    fn set_candidates(&mut self, world: &World, src: &Source, set: Set, typed: &str) -> Vec<Item> {
        let modern = self.modern_commands;
        let mk = |kind: Kind, v: Vec<String>| -> Vec<Item> { v.into_iter().map(|t| Item::new(kind, &t)).collect() };
        match set {
            // (the names work with the extension only: the vanilla commands take numbers)
            Set::Item if modern => mk(Kind::Name, pick_names(names::item_names(), typed)),
            Set::Entity if modern => mk(Kind::Name, pick_names(mc_core::world::summon::ENTITY_NAMES.iter().map(|e| e.to_string()).collect(), typed)),
            Set::Effect if modern => mk(Kind::Name, pick_names(names::effect_names(), typed)),
            Set::EffectOrClear => {
                let mut v = if modern { names::effect_names() } else { Vec::new() };
                v.push("clear".to_string());
                mk(Kind::Name, pick_names(v, typed))
            }
            Set::Ench if modern => mk(Kind::Name, pick_names(names::enchantment_names(), typed)),
            Set::Biome if modern => mk(Kind::Name, pick_names(names::biome_names(), typed)),
            Set::Structure if modern => mk(Kind::Name, pick_names(names::structure_names().iter().map(|s| s.to_string()).collect(), typed)),
            Set::Item | Set::Entity | Set::Effect | Set::Ench | Set::Biome | Set::Structure => Vec::new(),
            Set::Rule => mk(Kind::Other, pick_prefix(self.game_rule_names(world), typed)),
            Set::Command => {
                let mut a = Answer::default();
                self.suggest_command_names(src, typed, &mut a);
                a.items.into_iter().map(|i| Item::new(Kind::Command, &i.text)).collect()
            }
            Set::NonOp => {
                let v: Vec<String> = self.players.iter().map(|p| p.name.clone()).filter(|n| !self.is_op(n)).collect();
                mk(Kind::Player, pick_prefix(v, typed))
            }
            Set::Op => mk(Kind::Player, pick_prefix(self.ops.keys().map(|k| k.to_string_lossy()).collect(), typed)),
            Set::Banned => mk(Kind::Player, pick_prefix(self.bans.names(), typed)),
            Set::BannedIp => mk(Kind::Other, pick_prefix(self.ip_bans.names(), typed)),
            Set::Saved => {
                let mut v: Vec<String> = self.saved_player_names();
                for p in &self.players {
                    if !v.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
                        v.push(p.name.clone());
                    }
                }
                v.sort_by_key(|n| n.to_lowercase());
                mk(Kind::Player, pick_prefix(v, typed))
            }
            Set::Whitelisted => mk(Kind::Player, pick_prefix(self.whitelist_names(), typed)),
        }
    }
}

// ---- the channel

use mc_net::packets::CustomPayload;
use mc_net::suggest_channel as ch;

/// The most requests a player may make in one tick (the client debounces to far fewer).
const MAX_PER_TICK: u8 = 4;

impl Net {
    /// `REGISTER` from player `idx`: when it lists `MCRS|Sugg` it gets the Hello (once per connection).
    pub(crate) fn sugg_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !data.is_some_and(ch::registers) || self.players[idx].sugg_registered {
            return;
        }
        self.players[idx].sugg_registered = true;
        self.sugg_send(idx, &ch::ToClient::Hello);
    }

    fn sugg_send(&mut self, idx: usize, m: &ch::ToClient) {
        let data = ch::encode(m);
        let tick = self.ticks;
        self.send(idx, tick, &CustomPayload { channel: mc_net::JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) });
    }

    /// `MCRS|Sugg` from player `idx`: a request, answered for the player's own command rights. Ignored when the player did not register the
    /// channel, over the rate or malformed.
    pub(crate) fn sugg_message(&mut self, world: &World, idx: usize, data: Option<&[u8]>) {
        if !self.players[idx].sugg_registered {
            return;
        }
        let Some(req) = data.and_then(ch::decode_request) else { return };
        let tick = self.ticks;
        let b = &mut self.players[idx].sugg_budget;
        if b.0 != tick {
            *b = (tick, 0);
        }
        if b.1 >= MAX_PER_TICK {
            return;
        }
        b.1 += 1;
        let src = Source::Player(self.players[idx].conn);
        let mut ans = if req.line.starts_with('/') { self.suggest(world, &src, &req.line, req.target) } else { Answer::default() };
        ans.seq = req.seq;
        self.sugg_send(idx, &ch::ToClient::Answer(ans));
    }
}
