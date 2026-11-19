//! Packet / command fuzz of the server (crash hunt): a few in-process players send random and mutated packets of every client -> server id
//! the server accepts (`HANDLED_IDS`: slots, window ids, entity ids, coordinates incl. NaN / inf / huge, item stacks with random NBT, custom
//! payloads of every extension channel, chat commands from a grammar of the vanilla + extension commands), and between the packets the
//! world around them changes (blocks of every kind, mobs of every kind, items in hands, dimension changes, deaths and respawns, quits).
//! Any panic - of a packet handler or of the tick - is a finding: it is printed as a `FUZZ PANIC` line with its seed, tick, location and the
//! last operations (the reproducer: `FUZZ_SEED0=<seed> FUZZ_RUNS=1 FUZZ_TICKS=<tick>` replays it exactly).
//!
//! Normal runs are short (a few seconds). Long mode:
//! FUZZ_SEED0=1 FUZZ_RUNS=200 FUZZ_TICKS=1500 FUZZ_THREADS=8 cargo test --release -p mc-server --test packet_fuzz -- --nocapture
//! `FUZZ_KNOWN` (a `;` list of `file.rs:line` substrings) adds panics to the known list, whose findings do not fail the test.

use mc_core::entity::Entity;
use mc_core::nbt::{NamedCompound, Nbt, NbtCompound, NbtList};
use mc_net::packets::{ClientSettings, CommandSuggestions, CustomPayload, PlayerAbilities, PlayerUse, SignUpdate};
use mc_net::packets_gen::{
    ChatMessage, ClientStatus, CreativeMenuSlot, EntityAnimation, InventoryMenuClickSlot, InventoryMenuConfirm, KeepAlive, MenuClickButton, PlayerHandAction,
    PlayerInput, PlayerInteractEntity, PlayerMove, PlayerMoveAngles, PlayerMovePosition, PlayerMovePositionAndAngles, PlayerMovementAction, SelectSlot,
};
use mc_net::{JString, NetItem, Out, Packet};
use mc_server::host::{Host, HostConfig};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Panics already reported by the audits and fixed on other branches; a run that hits one ends and counts it as known, not as a failure.
/// (Remove an entry when its fix has landed: the fuzz should find it again if it comes back.)
const KNOWN: &[&str] = &[
    // a click on a slot past the window's last one: `Container.slotClick` throws IndexOutOfBounds in vanilla, `ConnectionListener` kicks the player
    // with "Internal server error"; the port does the same (a contained panic)
    "menu.rs:1609",
    "targets.rs:132",   // wolf / last-attacked non-living target
    "entities.rs:1158", // FallingSand of any id
    "liquid.rs:385",    // locked chest (95) random tick
    "menu.rs:1449",     // window click of a departed horse / villager
    "horse_inv.rs:117",
    "trade.rs:303",
];

thread_local! {
    static PANICS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn install_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let frames: Vec<String> = bt
            .lines()
            .filter(|l| {
                l.trim_start().starts_with(|c: char| c.is_ascii_digit())
                    && (l.contains("mc_core::") || l.contains("mc_server::"))
                    && !l.contains("packet_fuzz")
                    && !l.contains("AssertUnwind")
                    && !l.contains("core::ops")
                    && !l.contains("panicking")
            })
            .map(|l| l.split("::").skip(1).collect::<Vec<_>>().join("::").trim_end_matches(|c: char| c == ':' || c.is_ascii_hexdigit() || c == 'h').to_string())
            .take(10)
            .collect();
        PANICS.with(|p| p.borrow_mut().push(format!("{msg} @ {loc} [{}]", frames.join(" < "))));
    }));
}

fn take_panics() -> Vec<String> {
    PANICS.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

fn is_known(p: &str) -> bool {
    let extra = std::env::var("FUZZ_KNOWN").unwrap_or_default();
    KNOWN.iter().any(|k| p.contains(k)) || extra.split(';').filter(|s| !s.is_empty()).any(|k| p.contains(k))
}

// ---- value generators: boundary values first

fn pick<T: Copy>(rng: &mut StdRng, v: &[T]) -> T {
    v[rng.gen_range(0..v.len())]
}

fn ipick(rng: &mut StdRng, near: i32) -> i32 {
    match rng.gen_range(0..20) {
        0..=6 => near.wrapping_add(rng.gen_range(-4..=4)),
        7 => near.wrapping_add(rng.gen_range(-64..=64)),
        8 => 0,
        9 => 1,
        10 => -1,
        11 => pick(rng, &[i32::MIN, i32::MAX, i32::MIN + 1, i32::MAX - 1]),
        12 => pick(rng, &[30_000_000, -30_000_000, 29_999_999, 33_554_432, -33_554_432, 1 << 24, 65536, -65536, 255, 256, 257, -256]),
        13 => rng.gen_range(-70000..70000),
        14 => rng.gen_range(-300..300),
        15 => rng.gen_range(0..64),
        _ => rng.gen(),
    }
}

fn fpick(rng: &mut StdRng, near: f64) -> f64 {
    match rng.gen_range(0..22) {
        0..=7 => near + rng.gen_range(-3.0..3.0),
        8 => f64::NAN,
        9 => f64::INFINITY,
        10 => f64::NEG_INFINITY,
        11 => 1e300,
        12 => -1e300,
        13 => pick(rng, &[3.0e7, -3.0e7, 29_999_999.5, 3.2e7, -3.2e7, 1.0e10, -1.0e10, 2147483648.0, -2147483649.0]),
        14 => 0.0,
        15 => -0.0,
        16 => f64::MAX,
        17 => f64::MIN_POSITIVE,
        18 => near + rng.gen_range(-100.0..100.0),
        19 => rng.gen_range(-70000.0..70000.0),
        20 => 256.0,
        _ => -1.0,
    }
}

fn fpick32(rng: &mut StdRng, near: f32) -> f32 {
    match rng.gen_range(0..14) {
        0..=3 => near + rng.gen_range(-2.0..2.0),
        4 => f32::NAN,
        5 => f32::INFINITY,
        6 => f32::NEG_INFINITY,
        7 => 1e30,
        8 => -1e30,
        9 => 0.0,
        10 => pick(rng, &[1.0, -1.0, 0.5, 90.0, -90.0, 180.0, 360.0, 720.0]),
        11 => f32::MAX,
        12 => rng.gen_range(-1000.0..1000.0),
        _ => rng.gen_range(0.0..1.0),
    }
}

fn rand_units(rng: &mut StdRng, len: usize) -> JString {
    let mut u = Vec::with_capacity(len);
    for _ in 0..len {
        u.push(match rng.gen_range(0..10) {
            0 => rng.gen::<u16>(),
            1 => pick(rng, &[0xD800u16, 0xDC00, 0xFFFF, 0, 0xA7, 0x1F, 0x7F, 0xFFFE]),
            _ => rng.gen_range(0x20u16..0x7F),
        });
    }
    JString(u)
}

fn rand_string(rng: &mut StdRng, max: usize) -> JString {
    let len = match rng.gen_range(0..8) {
        0 => 0,
        1 => max,
        2 => max.saturating_sub(1),
        _ => rng.gen_range(0..=max.min(20)),
    };
    rand_units(rng, len)
}

const NBT_KEYS: &[&str] = &[
    "ench", "display", "Name", "Lore", "color", "BlockEntityTag", "SkullOwner", "Fireworks", "Explosion", "Explosions", "Flight", "pages", "title", "author",
    "resolved", "StoredEnchantments", "RepairCost", "AttributeModifiers", "CustomPotionEffects", "id", "Id", "Count", "Damage", "lvl", "x", "y", "z", "Items",
    "Slot", "EntityTag", "SpawnData", "Command", "CustomName", "Colors", "Type", "Trail", "Flicker", "FadeColors", "Amplifier", "Duration", "Operation", "Amount",
    "AttributeName", "UUIDMost", "UUIDLeast", "generation", "tag",
];

fn rand_nbt(rng: &mut StdRng, depth: u32) -> Nbt {
    match rng.gen_range(0..if depth >= 4 { 9 } else { 12 }) {
        0 => Nbt::Byte(rng.gen()),
        1 => Nbt::Short(rng.gen()),
        2 => Nbt::Int(ipick(rng, 0)),
        3 => Nbt::Long(rng.gen()),
        4 => Nbt::Float(fpick32(rng, 0.0)),
        5 => Nbt::Double(fpick(rng, 0.0)),
        6 => Nbt::ByteArray((0..rng.gen_range(0..40)).map(|_| rng.gen()).collect()),
        7 => {
            let max = if rng.gen_bool(0.1) { 3000 } else { 40 };
            Nbt::String(rand_string(rng, max))
        }
        8 => Nbt::IntArray((0..rng.gen_range(0..40)).map(|_| ipick(rng, 0)).collect()),
        9 => {
            let mut l = NbtList::new();
            let kind = rng.gen_range(0..4);
            let count = if rng.gen_bool(0.1) { 600 } else { 5 };
            for _ in 0..rng.gen_range(0..count) {
                l.add(match kind {
                    0 => Nbt::Int(ipick(rng, 0)),
                    1 => Nbt::String(rand_string(rng, 30)),
                    2 => Nbt::Short(rng.gen()),
                    _ => rand_nbt_compound(rng, depth + 1),
                });
            }
            Nbt::List(l)
        }
        _ => rand_nbt_compound(rng, depth + 1),
    }
}

fn rand_nbt_compound(rng: &mut StdRng, depth: u32) -> Nbt {
    let mut c = NbtCompound::new();
    for _ in 0..rng.gen_range(0..7) {
        c.put(NBT_KEYS[rng.gen_range(0..NBT_KEYS.len())], rand_nbt(rng, depth));
    }
    Nbt::Compound(c)
}

/// An item tag shaped like the ones the server code looks into (enchantments, books, fireworks, skulls, attribute modifiers), values random.
fn shaped_tag(rng: &mut StdRng) -> NbtCompound {
    let mut tag = NbtCompound::new();
    let ench = |rng: &mut StdRng| {
        let mut l = NbtList::new();
        for _ in 0..rng.gen_range(0..4) {
            let mut e = NbtCompound::new();
            e.put("id", Nbt::Short(rng.gen_range(-3..80)));
            e.put("lvl", Nbt::Short(pick(rng, &[0, 1, 5, -1, 255, 32767, -32768])));
            l.add(Nbt::Compound(e));
        }
        Nbt::List(l)
    };
    for _ in 0..rng.gen_range(1..4) {
        match rng.gen_range(0..9) {
            0 => tag.put("ench", ench(rng)),
            1 => tag.put("StoredEnchantments", ench(rng)),
            2 => {
                let mut l = NbtList::new();
                for _ in 0..rng.gen_range(0..4) {
                    l.add(Nbt::String(rand_string(rng, 300)));
                }
                tag.put("pages", Nbt::List(l));
                tag.put("title", Nbt::String(rand_string(rng, 20)));
                tag.put("author", Nbt::String(rand_string(rng, 20)));
            }
            3 => tag.put("display", {
                let mut d = NbtCompound::new();
                d.put("Name", Nbt::String(rand_string(rng, 40)));
                d.put("color", Nbt::Int(ipick(rng, 0)));
                let mut l = NbtList::new();
                for _ in 0..rng.gen_range(0..3) {
                    l.add(Nbt::String(rand_string(rng, 40)));
                }
                d.put("Lore", Nbt::List(l));
                Nbt::Compound(d)
            }),
            4 => tag.put("SkullOwner", Nbt::String(rand_string(rng, 20))),
            5 => tag.put("Fireworks", rand_nbt_compound(rng, 2)),
            6 => tag.put("RepairCost", Nbt::Int(ipick(rng, 0))),
            7 => tag.put("BlockEntityTag", rand_nbt_compound(rng, 2)),
            _ => tag.put(NBT_KEYS[rng.gen_range(0..NBT_KEYS.len())], rand_nbt(rng, 0)),
        }
    }
    tag
}

fn rand_item(rng: &mut StdRng) -> Option<NetItem> {
    if rng.gen_bool(0.2) {
        return None;
    }
    let table = &mc_core::item_table::ITEMS;
    let id = match rng.gen_range(0..12) {
        0 => rng.gen(),
        1 => rng.gen_range(-5..5),
        2 => pick(rng, &[255, 256, 4095, 4096, 32767, -1, 2256, 2267, 2268, 95, 7, 36, 34, 26, 64, 71, 55, 132]),
        _ => table[rng.gen_range(0..table.len())].id,
    };
    let nbt = match rng.gen_range(0..10) {
        0..=2 => Some(NamedCompound { name: JString::from(""), compound: shaped_tag(rng) }),
        3 => match rand_nbt_compound(rng, 0) {
            Nbt::Compound(c) => Some(NamedCompound { name: rand_string(rng, 8), compound: c }),
            _ => None,
        },
        _ => None,
    };
    Some(NetItem { id, size: ipick(rng, 1), metadata: ipick(rng, 0), nbt })
}

fn bytes_of(p: &dyn Packet) -> Option<Vec<u8>> {
    let mut o = Out::new();
    p.write(&mut o).ok()?;
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    Some(v)
}

fn hex(b: &[u8]) -> String {
    let n = b.len().min(48);
    let mut s: String = b[..n].iter().map(|x| format!("{x:02x}")).collect();
    if b.len() > n {
        s.push_str(&format!("..({} bytes)", b.len()));
    }
    s
}

// ---- commands

fn snbt(rng: &mut StdRng, depth: u32) -> String {
    let keys = ["id", "Count", "Damage", "Health", "Fuse", "Tile", "Data", "Age", "Item", "Motion", "Pos", "Riding", "ench", "lvl", "Passengers", "Name", "Slot", "tag", "Rotation", "Invulnerable", "CustomName"];
    match rng.gen_range(0..if depth > 2 { 6 } else { 9 }) {
        0 => format!("{}", ipick(rng, 0)),
        1 => format!("{}b", rng.gen_range(-200..200)),
        2 => format!("{}s", ipick(rng, 0)),
        3 => pick(rng, &["NaN", "1e300", "-1e999", "0.5f", "1.0d", "\"zombie\"", "\"\"", "true", "-0"]).to_string(),
        4 => format!("\"{}\"", pick(rng, &["Zombie", "Pig", "stone", "x", "\\\"", "\\\\", "§a"])),
        5 => format!("[{}]", (0..rng.gen_range(0..4)).map(|_| format!("{}", ipick(rng, 0))).collect::<Vec<_>>().join(",")),
        6 | 7 => {
            let n = rng.gen_range(0..4);
            format!("{{{}}}", (0..n).map(|_| format!("{}:{}", pick(rng, &keys), snbt(rng, depth + 1))).collect::<Vec<_>>().join(","))
        }
        _ => format!("[{}]", (0..rng.gen_range(0..3)).map(|_| snbt(rng, depth + 1)).collect::<Vec<_>>().join(",")),
    }
}

#[derive(Clone, Copy)]
enum K {
    Player,
    Int,
    Pos,
    Item,
    Data,
    Json,
    Word(&'static [&'static str]),
    Any,
}

use K::*;

const COMMANDS: &[(&str, &[K])] = &[
    ("time", &[Word(&["set", "add", "query"]), Word(&["day", "night", "0", "12000", "-1", "2147483647"])]),
    ("gamemode", &[Word(&["0", "1", "2", "3", "s", "c", "a", "survival", "spectator", "-1", "99"]), Player]),
    ("difficulty", &[Word(&["0", "1", "2", "3", "peaceful", "hard", "-1", "4"])]),
    ("defaultgamemode", &[Word(&["0", "1", "2", "3", "creative"])]),
    ("kill", &[Player]),
    ("toggledownfall", &[]),
    ("weather", &[Word(&["clear", "rain", "thunder", "x"]), Int]),
    ("xp", &[Word(&["5", "-5", "10L", "-1L", "2147483647", "0L", "999999L"]), Player]),
    ("tp", &[Player, Pos, Pos, Pos, Any, Any]),
    ("tp", &[Player, Player]),
    ("give", &[Player, Item, Int, Data, Json]),
    ("effect", &[Player, Int, Int, Int]),
    ("effect", &[Player, Word(&["clear", "speed", "1", "regeneration"]), Int, Int]),
    ("enchant", &[Player, Int, Int]),
    ("me", &[Any, Any]),
    ("say", &[Any, Player]),
    ("tell", &[Player, Any]),
    ("spawnpoint", &[Player, Pos, Pos, Pos]),
    ("setworldspawn", &[Pos, Pos, Pos]),
    ("gamerule", &[Word(&["doFireTick", "mobGriefing", "keepInventory", "doMobSpawning", "commandBlockOutput", "doTileDrops", "doDaylightCycle", "x"]), Word(&["true", "false", "0", "x"])]),
    ("clear", &[Player, Item, Data]),
    ("testfor", &[Player, Json]),
    ("playsound", &[Any, Player, Pos, Pos, Pos, Any, Any, Any]),
    ("scoreboard", &[Word(&["objectives", "players", "teams"]), Word(&["add", "remove", "list", "setdisplay", "set", "reset", "join", "leave", "option", "empty"]), Any, Any, Any, Any]),
    ("spreadplayers", &[Int, Int, Int, Int, Word(&["true", "false"]), Player]),
    ("mobdifficulty", &[Word(&["status", "reload", "reset", "on", "off", "get", "set"]), Player, Any]),
    ("art", &[Word(&["list", "status", "remove", "scan", "reload", "prune", "forget"]), Any, Any]),
    ("summon", &[Word(&["Zombie", "Pig", "Horse", "Villager", "Item", "FallingSand", "PrimedTnt", "Arrow", "SmallFireball", "XPOrb", "Boat", "MinecartRideable", "MinecartChest", "EnderCrystal", "LightningBolt", "ThrownPotion", "Creeper", "WitherBoss", "EnderDragon", "Giant", "Painting", "ItemFrame", "Bat", "Wolf", "Slime", "Skeleton", "Enderman", "Ghast", "Blaze", "VillagerGolem", "Sheep", "x", "Thrown", "EyeOfEnderSignal", "FireworksRocketEntity"]), Pos, Pos, Pos, Json]),
    ("locate", &[Word(&["Stronghold", "Village", "Mineshaft", "Temple", "Fortress", "x"])]),
    ("setblock", &[Pos, Pos, Pos, Item, Data, Word(&["replace", "destroy", "keep", "x"]), Json]),
    ("fill", &[Pos, Pos, Pos, Pos, Pos, Pos, Item, Data, Word(&["replace", "destroy", "keep", "hollow", "outline"]), Item, Data]),
    ("clone", &[Pos, Pos, Pos, Pos, Pos, Pos, Pos, Pos, Pos, Word(&["replace", "masked", "filtered", "force", "move", "normal"]), Any]),
    ("debug", &[Word(&["start", "stop"])]),
    ("list", &[]),
    ("help", &[Int]),
    ("op", &[Player]),
    ("deop", &[Player]),
    ("ban", &[Player, Any]),
    ("pardon", &[Player]),
    ("banlist", &[Word(&["ips", "players"])]),
    ("whitelist", &[Word(&["on", "off", "list", "add", "remove", "reload"]), Player]),
    ("setidletimeout", &[Int]),
    ("save-off", &[]),
    ("save-on", &[]),
    ("kick", &[Player, Any]),
];

fn cmd_arg(rng: &mut StdRng, k: K) -> String {
    match k {
        Player => pick(rng, &["p0", "p1", "p2", "@a", "@p", "@r", "@e", "@a[r=5]", "@e[type=Zombie]", "@e[c=-1]", "@p[m=1]", "@e[r=3,rm=1,x=1,y=64,z=1]", "@a[score_x=1]", "@e[name=p1]", "@a[l=5,lm=1]", "@e[type=!Pig,c=2]", "@a[team=!red]", "*", "", "nobody", "@x", "@a[", "@e[type=Item]", "@e[dx=5]"]).to_string(),
        Int => format!("{}", ipick(rng, 0)),
        Pos => match rng.gen_range(0..8) {
            0 => "~".to_string(),
            1 => format!("~{}", ipick(rng, 0)),
            2 => format!("{}", fpick(rng, 0.0)),
            3 => format!("{}", ipick(rng, 0)),
            4 => pick(rng, &["~NaN", "~1e308", "1e999", "-0", "1.5", "~-0.5", "~.", "0x10", "3.0E7", "~3.2E7", "30000001", "-30000000"]).to_string(),
            _ => format!("{}", rng.gen_range(-70..70)),
        },
        Item => match rng.gen_range(0..6) {
            0 => format!("{}", ipick(rng, 0)),
            1 => pick(rng, &["stone", "minecraft:chest", "chest", "air", "bedrock", "lava", "water", "piston_head", "locked_chest", "mob_spawner", "command_block", "enchanted_book", "written_book", "spawn_egg", "potion", "x", "monster_egg", "flowing_water"]).to_string(),
            _ => format!("{}", mc_core::item_table::ITEMS[rng.gen_range(0..mc_core::item_table::ITEMS.len())].id),
        },
        Data => match rng.gen_range(0..5) {
            0 => "-1".to_string(),
            1 => "32767".to_string(),
            2 => format!("{}", ipick(rng, 0)),
            _ => format!("{}", rng.gen_range(0..16)),
        },
        Json => snbt(rng, 0),
        Word(w) => pick(rng, w).to_string(),
        Any => match rng.gen_range(0..5) {
            0 => format!("{}", ipick(rng, 0)),
            1 => pick(rng, &["x", "true", "§c", "@a", "%", "\\", "\"", "{}", "[]", "1e5", "NaN"]).to_string(),
            _ => pick(rng, &["a", "b", "obj", "team", "red", "dummy", "deaths", "health", "kills", "foo"]).to_string(),
        },
    }
}

/// One chat message: a command (usually well-formed, sometimes with arguments dropped, doubled or garbled) or plain text.
fn chat_text(rng: &mut StdRng) -> String {
    let mut s = if rng.gen_bool(0.85) {
        let (name, args) = COMMANDS[rng.gen_range(0..COMMANDS.len())];
        let mut line = format!("/{name}");
        let mut parts: Vec<String> = args.iter().map(|k| cmd_arg(rng, *k)).collect();
        match rng.gen_range(0..8) {
            0 => {
                parts.truncate(rng.gen_range(0..=parts.len()));
            }
            1 => {
                let a = cmd_arg(rng, Any);
                parts.push(a);
            }
            2 if !parts.is_empty() => {
                let i = rng.gen_range(0..parts.len());
                let k = pick(rng, &[Int, Pos, Item, Json, Any, Player]);
                parts[i] = cmd_arg(rng, k);
            }
            3 if !parts.is_empty() => {
                let i = rng.gen_range(0..parts.len());
                parts.remove(i);
            }
            _ => {}
        }
        for p in parts {
            line.push(' ');
            line.push_str(&p);
        }
        line
    } else {
        match rng.gen_range(0..4) {
            0 => "hello".to_string(),
            1 => format!("/{}", rand_string(rng, 30).to_string_lossy()),
            2 => "/".to_string(),
            _ => rand_string(rng, 120).to_string_lossy(),
        }
    };
    if s.chars().count() > 100 && rng.gen_bool(0.9) {
        s = s.chars().take(100).collect();
    }
    s
}

// ---- the run

#[derive(Clone, Copy)]
struct Info {
    dim: i32,
    eid: u64,
    nid: i32,
    x: f64,
    y: f64,
    z: f64,
    dead: bool,
}

const MOB_KINDS: [i32; 33] = [50, 51, 52, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 120, 20, 41, 42, 43, 44, 45, 46];

const CHANNELS: &[&str] = &[
    "MC|TrSel", "MC|ItemName", "MC|Beacon", "MC|BEdit", "MC|BSign", "MC|AdvCdm", "REGISTER", "MCRS|Ench", "MCRS|Content", "MCRS|Proto2", "MCRS|Skin",
    "MCRS|Chunks", "MCRS|Far", "MCRS|Lod", "MCRS|Voice", "MCRS|Art", "MCRS|Sugg", "MCRS|Pick", "MCRS|Vehicle", "MCRS|Ext", "MCRS|Biomes", "MCRS|Hook",
    "MCRS|Spec", "MCRS|Dust", "bogus", "",
];

struct Run {
    host: Host,
    dir: std::path::PathBuf,
    cfg: HostConfig,
    seed: i64,
    rng: StdRng,
    log: VecDeque<String>,
}

static OPEN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Run {
    fn new(seed: i64) -> Run {
        let dir = std::env::temp_dir().join(format!("mc-pfuzz-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = HostConfig::integrated(dir.join("world"), "world", 0, 1 + seed.rem_euclid(3) as i32, dir.clone());
        cfg.seed = seed;
        cfg.view_distance = 4;
        cfg.max_players = 20;
        cfg.allow_nether = true;
        // odd seeds: every extension on (the shipped defaults), even seeds: vanilla
        if seed % 2 != 0 {
            cfg.backports = mc_backports::Backports::all();
            cfg.modern_trapdoors = true;
            cfg.modern_commands = true;
            cfg.spectator_mode = true;
            cfg.announce_achievements = true;
            cfg.deep_rules = mc_core::world::DeepRules::ON;
            cfg.enchanting_rework = Some(std::sync::Arc::new(mc_core::ench_ext::EnchConfig::default()));
            cfg.mob_difficulty = Some(std::sync::Arc::new(mc_core::dmd_ext::DmdConfig::default()));
            cfg.breakable_bedrock = Some(std::sync::Arc::new(mc_core::bedrock_ext::BedrockConfig::default()));
        }
        let host = Self::open(&cfg, seed);
        let rng = StdRng::seed_from_u64(seed as u64 ^ 0x9E37_79B9_7F4A_7C15);
        let mut r = Run { host, dir, cfg, seed, rng, log: VecDeque::new() };
        r.login_all();
        r
    }

    fn open(cfg: &HostConfig, seed: i64) -> Host {
        let _g = OPEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("MC_HOST_CLOCK_SEED", (seed * 7919 + 13).to_string());
        let mut host = Host::open(cfg.clone(), |_net, _level| {}).expect("the host opens");
        host.server.net().arbitrary_attr_hashes = true;
        host.server.net().allow_commands = true;
        host
    }

    fn login_all(&mut self) {
        for i in 0..3 {
            self.host.server.login(&format!("p{i}"));
        }
        // p1 and p2 are creative (the creative slot packet), p0 survival
        let t = self.t();
        for i in 1..3 {
            if i < self.host.server.net().players.len() {
                self.host.server.set_game_mode_at(i, t, 1);
            }
        }
    }

    fn note(&mut self, s: String) {
        let tk = self.host.server.net().ticks;
        self.log.push_back(format!("t{tk} {s}"));
        if self.log.len() > 40 {
            self.log.pop_front();
        }
    }

    fn tick(&mut self) {
        self.host.tick(|_| {});
        for p in self.host.server.net().players.iter_mut() {
            p.outbox.clear();
        }
    }

    fn t(&mut self) -> i32 {
        self.host.server.net().ticks + 1
    }

    fn info(&mut self, idx: usize) -> Option<Info> {
        if idx >= self.host.server.net().players.len() {
            return None;
        }
        let (dim, eid) = {
            let p = &self.host.server.net().players[idx];
            (p.dim, p.eid)
        };
        self.host.server.with_net_in(dim, |_n, w| match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => Some(Info { dim, eid, nid: p.base.network_id, x: p.base.x, y: p.base.y, z: p.base.z, dead: p.living.health <= 0.0 || p.base.removed }),
            _ => None,
        })
    }

    fn entity_ids(&mut self, dim: i32) -> Vec<i32> {
        self.host.server.with_net_in(dim, |_n, w| {
            let mut v: Vec<i32> = w.entity_map.values().map(|e| e.base().network_id).collect();
            v.sort_unstable();
            v
        })
    }

    fn send_raw(&mut self, idx: usize, desc: &str, bytes: Vec<u8>) {
        if idx >= self.host.server.net().players.len() {
            return;
        }
        // (a packet the reader cannot parse never reaches the tick: the socket layer closes that connection)
        let parses = match mc_net::create(bytes[0]) {
            Some(mut p) => p.read(&mut mc_net::In::new(&bytes[1..])).is_ok(),
            None => true,
        };
        if !parses {
            return;
        }
        self.note(format!("p{idx} {desc}: {}", hex(&bytes)));
        let t = self.t();
        self.host.server.queue_incoming(idx, t, bytes);
    }

    fn send(&mut self, idx: usize, desc: &str, p: &dyn Packet) {
        if let Some(b) = bytes_of(p) {
            self.send_raw(idx, desc, b);
        }
    }

    fn rand_target(&mut self, me: &Info) -> i32 {
        match self.rng.gen_range(0..10) {
            0..=3 => {
                let dim = pick(&mut self.rng, &[0, -1, 1, me.dim, me.dim]);
                let ids = self.entity_ids(dim);
                if ids.is_empty() {
                    me.nid
                } else {
                    ids[self.rng.gen_range(0..ids.len())]
                }
            }
            4 => me.nid,
            5 => me.nid + self.rng.gen_range(-3..4),
            _ => ipick(&mut self.rng, me.nid),
        }
    }

    fn rand_window(&mut self, idx: usize) -> i32 {
        let (counter, open) = {
            let p = &self.host.server.net().players[idx];
            (p.menu_counter, p.open_id)
        };
        match self.rng.gen_range(0..8) {
            0 => 0,
            1..=3 => open,
            4 => counter,
            5 => counter + 1,
            6 => counter % 100 + 1,
            _ => ipick(&mut self.rng, counter),
        }
    }

    fn rand_slot(&mut self) -> i32 {
        // (a slot past the window's last one makes `Container.slotClick` throw in vanilla too, and the player is kicked: rare, or the crowd is
        // kicked all the time)
        match self.rng.gen_range(0..40) {
            0..=33 => self.rng.gen_range(-1..45),
            34 => pick(&mut self.rng, &[-999, 999, 45, 44, 36, 5, 8, 9, 35, -2]),
            35 => self.rng.gen_range(45..130),
            36 => pick(&mut self.rng, &[100, 127, 128, 255, 256, 32767, -32768]),
            _ => self.rng.gen_range(-1..45),
        }
    }

    fn payload(&mut self, idx: usize) {
        let rng = &mut self.rng;
        let ch = pick(rng, CHANNELS);
        let mut d = Out::new();
        match ch {
            "MC|TrSel" => d.int(ipick(rng, 0)),
            "MC|Beacon" => {
                d.int(ipick(rng, 1));
                d.int(ipick(rng, 5));
            }
            "MC|BEdit" | "MC|BSign" => {
                let item = Some(NetItem {
                    id: pick(rng, &[386, 387, 386, 387, 340, 0, 1]),
                    size: 1,
                    metadata: 0,
                    nbt: Some(NamedCompound { name: JString::from(""), compound: shaped_tag(rng) }),
                });
                let _ = d.item(&item);
            }
            "MC|AdvCdm" => {
                d.int(ipick(rng, 0));
                d.int(ipick(rng, 64));
                d.int(ipick(rng, 0));
                let _ = d.string(&JString::from(chat_text(rng).as_str()));
            }
            "MC|ItemName" => {
                if rng.gen_bool(0.5) {
                    d.bytes(rand_string(rng, 40).to_string_lossy().as_bytes());
                } else {
                    let _ = d.string(&rand_string(rng, 40));
                }
            }
            "REGISTER" => {
                let names: Vec<&str> = (0..rng.gen_range(1..8)).map(|_| pick(rng, CHANNELS)).collect();
                d.bytes(names.join("\0").as_bytes());
            }
            _ => {
                // tokens: small opcodes, boundary ints, strings, runs, raw bytes
                for _ in 0..rng.gen_range(0..10) {
                    match rng.gen_range(0..9) {
                        0 => d.byte(rng.gen_range(0..14)),
                        1 => d.int(ipick(rng, 0)),
                        2 => d.float(fpick32(rng, 0.0)),
                        3 => {
                            let s = rand_string(rng, 30);
                            d.short(s.0.len() as i16);
                            for u in &s.0 {
                                d.short(*u as i16);
                            }
                        }
                        4 => {
                            let n = rng.gen_range(0..16);
                            for _ in 0..n {
                                d.byte(rng.gen());
                            }
                        }
                        5 => d.long(rng.gen()),
                        6 => d.short(pick(rng, &[0, 1, -1, 255, 256, 32767, -32768, 4096])),
                        7 => {
                            let b: i8 = pick(rng, &[0, -1, 1]);
                            for _ in 0..rng.gen_range(1..40) {
                                d.byte(b);
                            }
                        }
                        _ => d.double(fpick(rng, 0.0)),
                    }
                }
            }
        }
        let mut data = d.buf;
        if data.len() > 32000 {
            data.truncate(32000);
        }
        // a mutation: flip, cut or extend what was built
        if rng.gen_bool(0.3) && !data.is_empty() {
            for _ in 0..rng.gen_range(1..4) {
                let i = rng.gen_range(0..data.len());
                data[i] ^= 1 << rng.gen_range(0..8);
            }
            if rng.gen_bool(0.3) {
                data.truncate(rng.gen_range(0..=data.len()));
            }
        }
        let p = CustomPayload { channel: JString::from(ch), size: data.len() as i32, data: if data.is_empty() { None } else { Some(data) } };
        self.send(idx, &format!("250 {ch}"), &p);
    }

    /// One random packet of a random accepted id, for player `idx`.
    fn random_packet(&mut self, idx: usize, me: &Info) {
        let ids = mc_server::handler::HANDLED_IDS;
        let id = ids[self.rng.gen_range(0..ids.len())];
        let (bx, by, bz) = (me.x.floor() as i32, me.y.floor() as i32, me.z.floor() as i32);
        match id {
            0 => {
                let v = ipick(&mut self.rng, 0);
                self.send(idx, "0 keepalive", &KeepAlive { timeMillis: v });
            }
            3 => {
                let m = chat_text(&mut self.rng);
                self.send(idx, "3 chat", &ChatMessage { message: JString::from(m.as_str()), system: false });
            }
            7 => {
                let target = self.rand_target(me);
                let action = pick(&mut self.rng, &[0, 1, 0, 1, 2, -1, 7]);
                let pid = if self.rng.gen_bool(0.8) { me.nid } else { target };
                self.send(idx, "7 use entity", &PlayerInteractEntity { playerId: pid, targetId: target, action });
            }
            10..=13 => {
                let r = &mut self.rng;
                let (x, y, z) = (fpick(r, me.x), fpick(r, me.y), fpick(r, me.z));
                let (min_y, yaw, pitch) = (if r.gen_bool(0.7) { y - 1.62 } else { fpick(r, me.y) }, fpick32(r, 0.0), fpick32(r, 0.0));
                let og = r.gen_bool(0.5);
                match id {
                    10 => self.send(idx, "10 move", &PlayerMove { onGround: og, ..Default::default() }),
                    11 => self.send(idx, "11 move pos", &PlayerMovePosition { x, minY: min_y, z, y, onGround: og, hasPos: true, ..Default::default() }),
                    12 => self.send(idx, "12 move look", &PlayerMoveAngles { yaw, pitch, onGround: og, hasAngles: true, ..Default::default() }),
                    _ => self.send(idx, "13 move both", &PlayerMovePositionAndAngles { x, minY: min_y, z, y, yaw, pitch, onGround: og, hasPos: true, hasAngles: true }),
                }
            }
            14 | 244 => {
                let r = &mut self.rng;
                let (x, y, z) = (ipick(r, bx), ipick(r, by), ipick(r, bz));
                let action = if r.gen_bool(0.8) { r.gen_range(0..7) } else { ipick(r, 0) };
                let face = if r.gen_bool(0.7) { r.gen_range(0..6) } else { pick(r, &[255, -1, 6, 7, i32::MAX, i32::MIN]) };
                if id == 14 {
                    self.send(idx, "14 dig", &PlayerHandAction { x, y, z, face, action });
                } else {
                    self.send(idx, "244 dig v2", &mc_net::proto2::DigV2 { action, x, y, z, face });
                }
            }
            15 | 245 => {
                let r = &mut self.rng;
                let near = r.gen_bool(0.7);
                let (x, y, z) = if near { (bx + r.gen_range(-3..=3), by + r.gen_range(-2..=1), bz + r.gen_range(-3..=3)) } else { (ipick(r, bx), ipick(r, by), ipick(r, bz)) };
                let face = if r.gen_bool(0.7) { r.gen_range(0..6) } else { pick(r, &[255, -1, 6, i32::MAX, i32::MIN]) };
                let (fx, fy, fz) = (fpick32(r, 0.5), fpick32(r, 0.5), fpick32(r, 0.5));
                let held = if r.gen_bool(0.5) { self.held(me) } else { rand_item(&mut self.rng) };
                let p = PlayerUse { x, y, z, face, itemInHand: held, faceX: fx, faceY: fy, faceZ: fz };
                if id == 15 {
                    self.send(idx, "15 use", &p);
                } else {
                    self.send(idx, "245 use v2", &mc_net::proto2::PlaceV2(p));
                }
            }
            16 => {
                let v = ipick(&mut self.rng, 4);
                self.send(idx, "16 select slot", &SelectSlot { slot: v });
            }
            18 => {
                let t = self.rand_target(me);
                let a = pick(&mut self.rng, &[1, 2, 3, 5, 6, 0, 104, -1, 100]);
                self.send(idx, "18 animation", &EntityAnimation { id: t, action: a });
            }
            19 => {
                let t = if self.rng.gen_bool(0.8) { me.nid } else { self.rand_target(me) };
                let a = pick(&mut self.rng, &[1, 2, 3, 4, 5, 6, 7, 8, 0, -1]);
                let data = if a == 6 && self.rng.gen_bool(0.6) { self.rng.gen_range(0..110) } else { ipick(&mut self.rng, 0) };
                self.send(idx, "19 movement action", &PlayerMovementAction { id: t, action: a, data });
            }
            27 => {
                let r = &mut self.rng;
                let (a, b) = (fpick32(r, 0.0), fpick32(r, 0.0));
                let (j, s) = (r.gen_bool(0.5), r.gen_bool(0.5));
                self.send(idx, "27 input", &PlayerInput { sidewaysSpeed: a, forwardSpeed: b, jumping: j, sneaking: s });
            }
            101 => {
                let w = self.rand_window(idx);
                self.send_raw(idx, "101 close", vec![101, w as u8]);
            }
            102 => {
                let menu_id = self.rand_window(idx);
                let slot = self.rand_slot();
                let r = &mut self.rng;
                let action = if r.gen_bool(0.85) { r.gen_range(0..7) } else { ipick(r, 0) };
                let click_data = if action == 2 && r.gen_bool(0.8) { r.gen_range(0..9) } else if r.gen_bool(0.8) { r.gen_range(0..2) } else { ipick(r, 0) };
                let item = if r.gen_bool(0.6) { None } else { rand_item(r) };
                let inter = r.gen_range(0..4i16);
                self.send(idx, "102 click", &InventoryMenuClickSlot { menuId: menu_id, slot, clickData: click_data, interactionId: inter, item, action });
            }
            106 => {
                let menu_id = self.rand_window(idx);
                let (i, a) = (self.rng.gen_range(0..4i16), self.rng.gen_bool(0.7));
                self.send(idx, "106 confirm", &InventoryMenuConfirm { menuId: menu_id, interactionId: i, accepted: a });
            }
            107 => {
                let slot = self.rand_slot();
                let item = rand_item(&mut self.rng);
                self.send(idx, "107 creative slot", &CreativeMenuSlot { slot, item });
            }
            108 => {
                let menu_id = self.rand_window(idx);
                let b = if self.rng.gen_bool(0.7) { self.rng.gen_range(-1..12) } else { ipick(&mut self.rng, 0) };
                self.send(idx, "108 button", &MenuClickButton { menuId: menu_id, buttonId: b });
            }
            130 => {
                let r = &mut self.rng;
                let near = r.gen_bool(0.7);
                let (x, y, z) = if near { (bx + r.gen_range(-3..=3), by + r.gen_range(-2..=1), bz + r.gen_range(-3..=3)) } else { (ipick(r, bx), ipick(r, by), ipick(r, bz)) };
                let lines: Vec<JString> = (0..4).map(|_| rand_string(r, 15)).collect();
                self.send(idx, "130 sign", &SignUpdate { x, y: y.clamp(-32768, 32767), z, lines: Some(lines) });
            }
            202 => {
                let r = &mut self.rng;
                let p = PlayerAbilities { invulnerable: r.gen(), flying: r.gen(), allowFlying: r.gen(), creativeMode: r.gen(), flySpeed: fpick32(r, 0.05), walkSpeed: fpick32(r, 0.1) };
                self.send(idx, "202 abilities", &p);
            }
            203 => {
                let m = chat_text(&mut self.rng);
                self.send(idx, "203 suggest", &CommandSuggestions { command: JString::from(m.as_str()) });
            }
            204 => {
                let r = &mut self.rng;
                let p = ClientSettings { language: rand_string(r, 7), viewDistance: ipick(r, 4), chatVisibility: pick(r, &[0, 1, 2, 3, -1, 99]), chatColors: r.gen(), difficulty: ipick(r, 1), showCape: r.gen() };
                self.send(idx, "204 settings", &p);
            }
            205 => {
                let s = pick(&mut self.rng, &[0, 0, 1, 2, 3, -1, 99, i32::MAX]);
                self.send(idx, "205 client status", &ClientStatus { status: s });
            }
            250 => self.payload(idx),
            _ => {}
        }
    }

    fn held(&mut self, me: &Info) -> Option<NetItem> {
        let (dim, eid) = (me.dim, me.eid);
        self.host.server.with_net_in(dim, |_n, w| match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => p.inventory.items.get(p.selected_slot as usize).and_then(|s| s.as_ref()).map(|s| NetItem { id: s.id, size: s.size, metadata: s.metadata, nbt: None }),
            _ => None,
        })
    }

    /// One thing that changes the world or the player around the packets.
    fn setup(&mut self, idx: usize, me: &Info) {
        let roll = self.rng.gen_range(0..100);
        let t = self.t();
        let (bx, by, bz) = (me.x.floor() as i32, me.y.floor() as i32, me.z.floor() as i32);
        match roll {
            // an item in the hands and the pockets
            0..=17 => {
                let table = &mc_core::item_table::ITEMS;
                let p = &table[self.rng.gen_range(0..table.len())];
                let size = self.rng.gen_range(1..=p.max_stack_size.clamp(1, 64));
                let meta = if p.max_damage > 0 { self.rng.gen_range(0..p.max_damage) } else if p.has_custom_data { self.rng.gen_range(0..16) } else { 0 };
                let mut s = mc_core::item::ItemStack::new(p.id, size, meta);
                if p.max_damage > 0 && self.rng.gen_bool(0.3) {
                    mc_core::enchant::add_enchantment(&mut s, self.rng.gen_range(0..35), self.rng.gen_range(1..4));
                }
                let slot = if self.rng.gen_bool(0.6) { self.rng.gen_range(0..9usize) } else { self.rng.gen_range(0..36usize) };
                let eid = me.eid;
                self.note(format!("p{idx} setup: item {} x{size} meta {meta} in slot {slot}", p.id));
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    if let Some(Entity::Player(pl)) = w.entity_map.get_mut(&eid) {
                        pl.inventory.items[slot] = Some(s);
                    }
                });
                if slot < 9 {
                    self.send(idx, "16 select", &SelectSlot { slot: slot as i32 });
                }
            }
            // blocks around, a workstation or a container, then used
            18..=33 => {
                const BLOCKS: &[i32] = &[116, 145, 117, 61, 62, 54, 146, 154, 23, 158, 130, 138, 84, 25, 58, 47, 63, 68, 144, 137, 52, 26, 92, 122, 127, 140, 120, 119, 90, 96, 107, 69, 77, 143, 33, 29, 118, 1, 2, 12, 13, 8, 9, 10, 11, 51, 46, 81, 83, 59, 60, 64, 71, 55, 93, 94, 27, 28, 66, 157, 131, 132, 135, 136, 156, 128, 164, 165];
                let ids: Vec<i32> = mc_core::block::all().iter().map(|b| b.id).filter(|&i| i != 0 && i != 7 && i != 36 && i != 34 && i != 95).collect();
                let id = if self.rng.gen_bool(0.7) { pick(&mut self.rng, BLOCKS) } else { ids[self.rng.gen_range(0..ids.len())] };
                let id = if ids.contains(&id) { id } else { 1 };
                let meta = self.rng.gen_range(0..16);
                let (dx, dz) = (self.rng.gen_range(-2..=2), self.rng.gen_range(-2..=2));
                let (x, y, z) = (bx + dx, by, bz + dz);
                self.note(format!("p{idx} setup: block {id}:{meta} at {x},{y},{z}"));
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    w.set_block_with_metadata(x, y, z, id, meta, 3);
                    w.set_block_with_metadata(x, y + 1, z, 0, 0, 3);
                });
                if self.rng.gen_bool(0.7) {
                    let held = self.held(me);
                    let face = self.rng.gen_range(0..6);
                    self.send(idx, "15 use placed block", &PlayerUse { x, y, z, face, itemInHand: held, faceX: 0.5, faceY: 0.5, faceZ: 0.5 });
                    for _ in 0..self.rng.gen_range(0..6) {
                        let w = self.rand_window(idx);
                        let slot = self.rand_slot();
                        let action = pick(&mut self.rng, &[0, 0, 1, 1, 2, 3, 4, 5, 6]);
                        let cd = if action == 2 { self.rng.gen_range(0..9) } else { self.rng.gen_range(0..2) };
                        self.send(idx, "102 click (workstation)", &InventoryMenuClickSlot { menuId: w, slot, clickData: cd, interactionId: 1, item: None, action });
                    }
                    if self.rng.gen_bool(0.5) {
                        let w = self.rand_window(idx);
                        self.send_raw(idx, "101 close", vec![101, w as u8]);
                    }
                }
            }
            // a mob (or several) of every kind next to the player
            34..=44 => {
                let kind = MOB_KINDS[self.rng.gen_range(0..MOB_KINDS.len())];
                let n = if self.rng.gen_bool(0.2) { 5 } else { 1 };
                let (dx, dz) = (self.rng.gen_range(-3.0..3.0), self.rng.gen_range(-3.0..3.0));
                self.note(format!("p{idx} setup: {n} x entity kind {kind}"));
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    for _ in 0..n {
                        common_add(w, kind, me.x + dx, me.y + 0.5, me.z + dz);
                    }
                });
            }
            // a journey, near or far, into any of the three worlds
            45..=52 => {
                let r = &mut self.rng;
                let d = pick(r, &[5.0, 50.0, 300.0, 3000.0]);
                let (nx, nz) = (me.x + r.gen_range(-d..d), me.z + r.gen_range(-d..d));
                let y = pick(r, &[64.0, 90.0, 5.0, 200.0, 255.0, 300.0, -10.0, 1.0]);
                self.note(format!("p{idx} setup: teleport to {nx:.0},{y},{nz:.0}"));
                if !me.dead {
                    self.host.server.teleport_player_at(idx, t, nx, y, nz, 0.0, 0.0);
                }
            }
            // a change of dimension
            53..=58 => {
                let to = pick(&mut self.rng, &[0, -1, 1]);
                if !me.dead && me.dim != to {
                    self.note(format!("p{idx} setup: change dimension {} -> {to}", me.dim));
                    self.host.server.change_dimension_at(idx, t, to);
                }
            }
            // hurt, kill, heal
            59..=66 => {
                let eid = me.eid;
                let low = self.rng.gen_range(1..8) as f32;
                if self.rng.gen_bool(0.7) {
                    self.note(format!("p{idx} setup: health {low}"));
                    self.host.server.world_edit_in_at(me.dim, t, |w| {
                        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                            p.living.health = low;
                        }
                    });
                } else if !me.dead {
                    self.note(format!("p{idx} setup: void damage"));
                    self.host.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
                }
            }
            67..=70 => {
                let m = pick(&mut self.rng, &[0, 1, 2, 3]);
                self.note(format!("p{idx} setup: game mode {m}"));
                self.host.server.set_game_mode_at(idx, t, m);
            }
            71..=73 => {
                let (night, rain, thunder) = (self.rng.gen_bool(0.5), self.rng.gen_bool(0.4), self.rng.gen_bool(0.3));
                self.note(format!("setup: time night={night} rain={rain} thunder={thunder}"));
                self.host.server.world_edit_at(t, |w| {
                    w.day_time = if night { 14000 + (w.day_time / 24000) * 24000 } else { 1000 + (w.day_time / 24000) * 24000 };
                    w.weather.raining = rain;
                    w.weather.thundering = thunder;
                });
            }
            // leave and come back
            74..=76 => {
                if self.host.server.net().players.len() > 1 {
                    let name = self.host.server.net().players[idx].name.clone();
                    self.note(format!("p{idx} setup: quit {name} and rejoin"));
                    self.host.server.lost_connection(idx, t);
                    for _ in 0..self.rng.gen_range(0..4) {
                        self.tick();
                    }
                    self.host.server.login(&name);
                }
            }
            // a nether portal frame around the player / an end portal under the feet
            77..=79 => {
                self.note(format!("p{idx} setup: portal at {bx},{by},{bz}"));
                let end = self.rng.gen_bool(0.4);
                self.host.server.world_edit_in_at(me.dim, t, |w| {
                    if end {
                        for dx in -1..=1 {
                            for dz in -1..=1 {
                                w.set_block_with_metadata(bx + dx, by - 1, bz + dz, 119, 0, 3);
                            }
                        }
                    } else {
                        for dy in -1..=3 {
                            for dx in -1..=2 {
                                let edge = dy == -1 || dy == 3 || dx == -1 || dx == 2;
                                w.set_block_with_metadata(bx + dx, by + dy, bz, if edge { 49 } else { 90 }, 0, 2);
                            }
                        }
                    }
                });
            }
            // a lot of packets in a row in the same tick (rapid place / break / open / close)
            _ => {
                for _ in 0..self.rng.gen_range(5..40) {
                    self.random_packet(idx, me);
                }
            }
        }
    }
}

fn common_add(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64) {
    use mc_core::entity::PrimedTntEntity;
    let e = match kind {
        20 => Entity::PrimedTnt(PrimedTntEntity::new(x, y, z)),
        41 => w.new_boat(x, y, z),
        42 => w.new_minecart(0, x, y, z),
        43..=46 => w.new_minecart(
            match kind {
                43 => 1,
                44 => 2,
                45 => 3,
                _ => 5,
            },
            x,
            y,
            z,
        ),
        65 => {
            let mut b = w.new_bat(x, y, z);
            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, 0.0, 0.0);
            Entity::Bat(b)
        }
        _ => {
            use mc_core::entity::MobKind as M;
            let mk = match kind {
                50 => M::Creeper,
                51 => M::Skeleton,
                52 => M::Spider,
                54 => M::Zombie,
                55 => M::Slime,
                56 => M::Ghast,
                57 => M::ZombiePigman,
                58 => M::Enderman,
                59 => M::CaveSpider,
                60 => M::Silverfish,
                61 => M::Blaze,
                62 => M::MagmaCube,
                66 => M::Witch,
                90 => M::Pig,
                91 => M::Sheep,
                92 => M::Cow,
                93 => M::Chicken,
                94 => M::Squid,
                95 => M::Wolf,
                96 => M::MushroomCow,
                97 => M::SnowGolem,
                98 => M::Ocelot,
                99 => M::IronGolem,
                100 => M::Horse,
                _ => M::Villager,
            };
            let mut m = if mk == M::Slime {
                w.new_slime(x, y, z)
            } else if mk == M::Enderman {
                w.new_enderman(x, y, z)
            } else {
                w.new_animal(mk, x, y, z)
            };
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
            Entity::PathMob(Box::new(m))
        }
    };
    let _ = w.add_entity(e);
}

/// A panic the run met: where it was (`file:line`), when, what the run did just before.
#[derive(Clone)]
struct Finding {
    key: String,
    seed: i64,
    tick: i32,
    /// true: it unwound out of the tick (a crash of the server); false: a packet handler's panic the server contained (the player is kicked
    /// with "Internal server error", as `ConnectionListener.tick` does)
    crash: bool,
    detail: String,
}

/// `message @ file:line [frames]` -> `file:line`.
fn panic_key(p: &str) -> String {
    let after = p.rsplit(" @ ").next().unwrap_or(p);
    after.split(" [").next().unwrap_or(after).to_string()
}

fn drain(r: &Run, seed: i64, tick: i32, crash: bool, out: &mut Vec<Finding>) {
    for p in take_panics() {
        let key = panic_key(&p);
        if out.iter().any(|f| f.key == key) {
            continue;
        }
        let trace = r.log.iter().rev().take(14).rev().cloned().collect::<Vec<_>>().join("\n    ");
        out.push(Finding { key, seed, tick, crash, detail: format!("{p}\n  trace:\n    {trace}") });
    }
}

/// One run: the distinct panics it met (the run goes on after a contained one, and ends at a crash).
fn one_run(seed: i64, ticks: i32) -> Vec<Finding> {
    take_panics();
    let mut out: Vec<Finding> = Vec::new();
    let mut r = match catch_unwind(AssertUnwindSafe(|| Run::new(seed))) {
        Ok(r) => r,
        Err(_) => {
            let p = take_panics().join(" | ");
            return vec![Finding { key: format!("setup of seed {seed}"), seed, tick: 0, crash: true, detail: p }];
        }
    };
    let dir = r.dir.clone();
    let mut tick = 0;
    let res = catch_unwind(AssertUnwindSafe(|| {
        while tick < ticks {
            tick += 1;
            for _ in 0..r.rng.gen_range(1..5) {
                let n = r.host.server.net().players.len();
                if n == 0 {
                    r.host.server.login("p0");
                    continue;
                }
                let idx = r.rng.gen_range(0..n);
                let Some(me) = r.info(idx) else { continue };
                if me.dead && r.rng.gen_bool(0.6) {
                    let s = if r.rng.gen_bool(0.9) { 0 } else { 1 };
                    r.send_raw(idx, "205 respawn", vec![205, s]);
                    continue;
                }
                match r.rng.gen_range(0..10) {
                    0..=2 => r.setup(idx, &me),
                    _ => {
                        for _ in 0..r.rng.gen_range(1..4) {
                            r.random_packet(idx, &me);
                        }
                    }
                }
            }
            r.tick();
            // (a kicked player - a contained panic, spam, a long chat line - comes back, so the crowd stays at three)
            let names: Vec<String> = r.host.server.net().players.iter().map(|p| p.name.clone()).collect();
            for i in 0..3 {
                let n = format!("p{i}");
                if !names.contains(&n) {
                    r.note(format!("{n} rejoins"));
                    r.host.server.login(&n);
                }
            }
            drain(&r, seed, tick, false, &mut out);
            // a world restart now and then: everything the run wrote is read back
            if tick % 400 == 399 && tick + 1 < ticks {
                r.host.shutdown();
                r.host = Run::open(&r.cfg, r.seed);
                r.login_all();
            }
        }
    }));
    if res.is_err() {
        // (an unwinding panic: the first record is where it started)
        let before = out.len();
        drain(&r, seed, tick, true, &mut out);
        if out.len() == before {
            out.push(Finding { key: format!("crash without a record at tick {tick}"), seed, tick, crash: true, detail: String::new() });
        }
        for f in out.iter_mut().skip(before) {
            f.crash = true;
        }
    }
    drop(r.host);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn packet_fuzz() {
    let seed0: i64 = std::env::var("FUZZ_SEED0").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let runs: i64 = std::env::var("FUZZ_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    let ticks: i32 = std::env::var("FUZZ_TICKS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    let threads: i64 = std::env::var("FUZZ_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    install_hook();
    let handles: Vec<_> = (0..threads)
        .map(|th| {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || {
                    let mut all: Vec<Finding> = Vec::new();
                    let mut clean = 0;
                    for seed in (seed0..seed0 + runs).filter(|s| (s - seed0) % threads == th) {
                        let f = one_run(seed, ticks);
                        if f.is_empty() {
                            clean += 1;
                        }
                        all.extend(f);
                    }
                    (all, clean)
                })
                .unwrap()
        })
        .collect();
    let mut by_key: std::collections::BTreeMap<String, (Finding, usize)> = Default::default();
    let mut clean = 0;
    for h in handles {
        let (f, c) = h.join().unwrap();
        clean += c;
        for x in f {
            by_key.entry(x.key.clone()).and_modify(|e| e.1 += 1).or_insert((x, 1));
        }
    }
    let mut new = 0;
    for (key, (f, n)) in &by_key {
        let known = is_known(key);
        if !known {
            new += 1;
        }
        println!("FUZZ {} {} {key} (seed {}, tick {}, {n} runs)\n  {}", if known { "KNOWN" } else { "NEW" }, if f.crash { "CRASH" } else { "contained" }, f.seed, f.tick, f.detail);
    }
    println!("FUZZ summary: seeds {seed0}..{} x {ticks} ticks: {clean} clean runs, {} distinct panic places, {new} not known", seed0 + runs, by_key.len());
    assert_eq!(new, 0, "{new} panic places are not known (see the FUZZ NEW lines)");
}
