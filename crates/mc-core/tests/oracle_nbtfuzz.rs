//! Differential save/load round trip (audit of CLAUDE.md hard rule 3): `ScenarioNbtfuzz` gives the original 18 variants of every
//! entity key, block entity id and 400 item stacks: the NBT a fresh object writes, plus the tags its reader reads that the default
//! write omits, perturbed (leaf values from a small pool, tags removed). The original reads each input (`Entities.create`,
//! `BlockEntity.fromNbt`, `ItemStack.fromNbt`) and writes it again (`rt <cat> <key> i:<variant> x:<input> ok|null|crash x:<output>`).
//! The port reads the same input and must write the same bytes. Inputs the original crashed on are not compared.

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use mc_core::chunk::{Chunk, StoredTick, TickEntry};
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::world::World;
use mc_golden::load;
use mc_jvm::JString;

thread_local! {
    /// Set while the port runs on an input: its panics are an answer ("not ported"), not noise.
    static EXPECTED_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f`, with a panic returned as its message (and not printed).
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    EXPECTED_PANIC.with(|c| c.set(true));
    let r = catch_unwind(AssertUnwindSafe(f));
    EXPECTED_PANIC.with(|c| c.set(false));
    r.map_err(|p| p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}

fn leaf(n: &Nbt) -> String {
    format!("{n:?}")
}

fn diff(path: &str, want: &Nbt, have: &Nbt, out: &mut Vec<(String, String)>) {
    match (want, have) {
        (Nbt::Compound(a), Nbt::Compound(b)) => diff_compound(path, a, b, out),
        (Nbt::List(a), Nbt::List(b)) => {
            if a.elements.len() != b.elements.len() {
                out.push((format!("{path}[]"), format!("list length want {} have {}", a.elements.len(), b.elements.len())));
            }
            if a.elem_type() != b.elem_type() && !a.elements.is_empty() {
                out.push((format!("{path}[]"), format!("list type want {} have {}", a.elem_type(), b.elem_type())));
            }
            for (x, y) in a.elements.iter().zip(b.elements.iter()) {
                // (an attribute is named by its Name, so a gap says which)
                let label = match x {
                    Nbt::Compound(c) => match c.get_string("Name") {
                        Some(n) if path.ends_with("Attributes") => format!("[{}]", n.to_string_lossy()),
                        _ => "[]".to_string(),
                    },
                    _ => "[]".to_string(),
                };
                diff(&format!("{path}{label}"), x, y, out);
            }
        }
        _ => {
            let (a, b) = (leaf(want), leaf(have));
            if a != b {
                out.push((path.to_string(), format!("want {} have {}", cut(&a), cut(&b))));
            }
        }
    }
}

fn cut(s: &str) -> String {
    if s.len() > 90 {
        let mut e = 90;
        while !s.is_char_boundary(e) {
            e -= 1;
        }
        format!("{}...", &s[..e])
    } else {
        s.to_string()
    }
}

fn diff_compound(path: &str, a: &NbtCompound, b: &NbtCompound, out: &mut Vec<(String, String)>) {
    let mut keys: Vec<String> = a.iter().map(|(k, _)| k.to_string()).collect();
    for (k, _) in b.iter() {
        let k = k.to_string();
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys.sort();
    for k in keys {
        let p = format!("{path}/{k}");
        match (a.get(&k), b.get(&k)) {
            (Some(x), Some(y)) => diff(&p, x, y, out),
            (Some(x), None) => out.push((p, format!("missing in port (want {})", cut(&leaf(x))))),
            (None, Some(y)) => out.push((p, format!("extra in port ({})", cut(&leaf(y))))),
            (None, None) => {}
        }
    }
}

#[derive(Default)]
struct Gap {
    count: usize,
    example: String,
}

/// What `ServerWorld.loadScheduledTick` leaves in the world for the stored ticks (as `oracle_chunk`): de-duplicated, ordered
/// by (time, priority, insertion).
fn world_ticks(stored: &[StoredTick], world_time: i64) -> Vec<TickEntry> {
    let mut set: Vec<(i64, i32, usize, TickEntry)> = Vec::new();
    for (id, t) in stored.iter().enumerate() {
        if set.iter().any(|e| (e.3.x, e.3.y, e.3.z, e.3.block) == (t.x, t.y, t.z, t.block)) {
            continue;
        }
        let time = t.world_time(world_time);
        set.push((time, t.priority, id, TickEntry { block: t.block, x: t.x, y: t.y, z: t.z, time, priority: t.priority }));
    }
    set.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    set.into_iter().map(|e| e.3).collect()
}

fn ours(cat: &str, world: &mut World, started: &mut Option<mc_core::server::StartedWorld>, input: &NbtCompound, time: i64) -> Result<Option<NbtCompound>, String> {
    // (`ServerProbe.resetEntityRandoms()`: the entity Randoms and Math.random() count from the same place for every input)
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(4242);
    if let Some(s) = started.as_mut() {
        s.world.entity_randoms = 0;
        s.world.math_random = mc_jvm::JavaRandom::new(4242);
    }
    guarded(|| match cat {
        "entity" => {
            let e = world.read_entity(input)?;
            mc_core::entity_nbt::write_entity(&e)
        }
        "tile" => {
            let (mut be, x, y, z) = mc_core::chunk::block_entity_from_nbt(input)?;
            Some(be.write_nbt(x, y, z))
        }
        "item" => {
            let s = mc_core::chunk::read_item_stack_pub(input).ok()??;
            let mut o = NbtCompound::new();
            s.write_nbt(&mut o);
            Some(o)
        }
        "player" => {
            // (a started world: the player is placed in the spawn area)
            let pw = &mut started.get_or_insert_with(|| mc_core::server::start_with(3, mc_core::biome_layer::WorldGeneratorType::Default, true)).world;
            let spawn = pw.spawn_point;
            // (a fresh `ServerPlayerInteractionManager` is in game mode NOT_SET, -1, until the file or the login says another)
            let mut p = pw.new_server_player("fz", spawn, 16, -1);
            mc_core::entity_nbt::read_player(&mut p, input)?;
            Some(mc_core::entity_nbt::write_player(&p))
        }
        "level" => {
            // the host's load (host.rs `open_impl`) and `level_dat_with_player`: the file's live fields go to the world, the
            // rest is `NewLevel`
            let data = mc_core::level::LevelData::from_nbt(input).ok()?;
            let level = mc_core::level::NewLevel::from_loaded(&data, "world", 0);
            let mut w = World::new(true);
            for (k, v) in &data.game_rules {
                w.game_rules.set(&k.to_string_lossy(), &v.to_string_lossy());
                w.apply_game_rule(&k.to_string_lossy());
            }
            w.spawn_point = data.spawn;
            w.time = data.time;
            w.day_time = data.day_time;
            w.weather.rain_time = data.rain_time;
            w.weather.raining = data.raining;
            w.weather.thunder_time = data.thunder_time;
            w.weather.thundering = data.thundering;
            let gz = w.level_dat_with_player(&level, None);
            let root = nbt::read_compressed(&gz).ok()?.compound;
            root.get_compound("Data").cloned()
        }
        "scoreboard" => {
            let mut sb = mc_core::scoreboard::Scoreboard::new();
            sb.read_nbt(input);
            Some(sb.to_nbt())
        }
        "map" => mc_core::world::MapData::from_nbt(input).map(|m| m.to_nbt()),
        "village" => Some(mc_core::village::VillageSet::from_nbt(input).to_nbt()),
        "chunk" => {
            let (cx, cz) = {
                let l = input.get_compound("Level")?;
                (l.get_int("xPos")?, l.get_int("zPos")?)
            };
            let mut ticks = Vec::new();
            let chunk = match Chunk::load_nbt(input, cx, cz, true, &mut ticks) {
                Ok(Some(c)) => c,
                Ok(None) => panic!("the chunk reads as none"),
                Err(e) => panic!("the chunk does not read: {e:?}"),
            };
            let all = world_ticks(&ticks, time);
            let level = chunk.write_nbt(time, true, &all);
            let mut root = NbtCompound::new();
            root.put("Level", Nbt::Compound(level));
            Some(root)
        }
        _ => panic!("category {cat}"),
    })
}

/// Every input of the categories `cats` of the golden: the original's answer against `ours_fn`'s (the input, the world time).
/// What the port answers for an input: the NBT it writes back, none when it reads no object, or its panic message.
type Answer = Result<Option<NbtCompound>, String>;

fn run(cats: &[&str], ours_fn: &mut dyn FnMut(&str, &NbtCompound, i64) -> Answer) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !EXPECTED_PANIC.with(|c| c.get()) {
            prev(info);
        }
    }));
    let records = load("worldnbtfuzz.golden");
    let time = records.iter().find(|r| r.op == "rtmeta").map(|r| r.v(0).l()).unwrap_or(0);
    // cases to print in full: `tests/nbtfuzz_show.txt`, lines `<cat> <key> <variant>` (a debugging aid, usually empty)
    let show: Vec<String> = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/nbtfuzz_show.txt")).unwrap_or_default().lines().map(String::from).collect();
    let mut gaps: BTreeMap<(String, String, String), Gap> = BTreeMap::new();
    let (mut checked, mut crashed, mut same) = (0usize, 0usize, 0usize);
    let mut per_kind: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    for r in records.iter().filter(|r| r.op == "rt") {
        let cat = word(r, 0);
        if !cats.contains(&cat.as_str()) {
            continue;
        }
        let key = word(r, 1);
        // Not ported, kept verbatim by the chunk storage (D144): a `Giant` (no way to get one in the game: a mod's or an editor's) is
        // not simulated; a `LeashKnot` is never written by the original (`writeNbtIfNotMount` is false: the mob that is leashed to it
        // makes it again), so no save holds one.
        if cat == "entity" && (key == "Giant" || key == "LeashKnot") {
            continue;
        }
        let variant = r.v(2).i();
        let input_bytes = r.bytes(3).to_vec();
        let status = word(r, 4);
        if status == "crash" {
            crashed += 1;
            continue;
        }
        if variant < 0 {
            continue;
        }
        let want_bytes = r.bytes(5);
        let input = nbt::read(&input_bytes).expect("input nbt").compound;
        let want = nbt::read(want_bytes).ok().map(|n| n.compound);
        checked += 1;
        let entry = per_kind.entry((cat.clone(), key.clone())).or_default();
        entry.0 += 1;
        let have = ours_fn(&cat, &input, time);
        // (an optional fourth word limits the print to that tag)
        let shown = show.iter().find(|l| l.trim().starts_with(&format!("{cat} {key} {variant}")));
        if let Some(line) = shown {
            let only = line.split_whitespace().nth(3).map(String::from);
            let b = |c: &NbtCompound| match &only {
                Some(t) => format!("{t}: {:?}", c.get(t)),
                None if cat == "chunk" => brief_chunk(c),
                None => format!("{c:?}"),
            };
            let have_text = match &have {
                Ok(Some(h)) => b(h),
                other => format!("{other:?}"),
            };
            eprintln!("INPUT {}\nWANT {}\nHAVE {}", b(&input), want.as_ref().map(b).unwrap_or_default(), have_text);
        }
        let mut found: Vec<(String, String)> = Vec::new();
        match (status.as_str(), have) {
            ("null", Ok(None)) => {}
            ("null", Ok(Some(_))) => found.push(("(whole)".into(), "the original read no object (null), the port wrote one".into())),
            ("null", Err(m)) => found.push(("(whole)".into(), format!("PANIC {}", cut(&m)))),
            ("ok", Ok(None)) => found.push(("(whole)".into(), "the port read no object".into())),
            ("ok", Err(m)) => found.push(("(whole)".into(), format!("PANIC {}", cut(&m)))),
            ("ok", Ok(Some(mut n))) => {
                mc_core::entity_nbt::zero_uuids(&mut n);
                let mut want = want;
                if cat == "scoreboard" {
                    // (`Scoreboard.getScores()` walks a HashMap of owners, each a HashMap keyed by the objective OBJECT: an owner's
                    // scores come in the order of the objectives' identity hashes, which the original itself changes from run to
                    // run. Compared sorted.)
                    sort_scores(&mut n);
                    if let Some(w) = want.as_mut() {
                        sort_scores(w);
                    }
                }
                let bytes = nbt::write_ref(&JString::from(""), &n).expect("encodes");
                let want_bytes: Vec<u8> = if cat == "scoreboard" { nbt::write_ref(&JString::from(""), want.as_ref().unwrap()).unwrap() } else { want_bytes.to_vec() };
                if bytes != want_bytes {
                    diff_compound("", &want.unwrap(), &n, &mut found);
                    if found.is_empty() {
                        found.push(("(order)".into(), "same tags and values, other bytes (tag order / list type)".into()));
                    }
                }
            }
            (s, _) => panic!("status {s}"),
        }
        if found.is_empty() {
            same += 1;
        } else {
            entry.1 += 1;
        }
        for (p, why) in found {
            let g = gaps.entry((cat.clone(), key.clone(), p)).or_default();
            g.count += 1;
            if g.example.is_empty() {
                g.example = format!("{why} [variant {variant}]");
            }
        }
    }
    let _ = std::panic::take_hook();
    eprintln!("nbtfuzz: {checked} inputs compared ({same} identical), {crashed} the original crashed on");
    let mut report = String::new();
    for ((cat, key, path), g) in &gaps {
        report.push_str(&format!("GAP {cat} {key} {path} x{}: {}\n", g.count, g.example));
    }
    for ((cat, key), (n, bad)) in &per_kind {
        if *bad > 0 {
            report.push_str(&format!("KIND {cat} {key}: {bad}/{n} inputs differ\n"));
        }
    }
    if let Ok(p) = std::env::var("NBTFUZZ_REPORT") {
        std::fs::write(p, &report).unwrap();
    }
    eprintln!("{report}");
    assert!(gaps.is_empty(), "{} distinct gaps", gaps.len());
}

fn word(r: &mc_golden::Record, n: usize) -> String {
    match &r.tokens[n] {
        mc_golden::Token::Word(w) => w.clone(),
        other => panic!("line {}: token {n} not a word: {other:?}", r.line),
    }
}

/// `PlayerScores` sorted by (Objective, Name, Score).
fn sort_scores(n: &mut NbtCompound) {
    if let Some(Nbt::List(l)) = n.get_mut("PlayerScores") {
        let key = |e: &Nbt| match e {
            Nbt::Compound(c) => format!("{:?}{:?}{:?}", c.get("Objective"), c.get("Name"), c.get("Score")),
            _ => String::new(),
        };
        l.elements.sort_by_key(key);
    }
}

#[test]
fn nbt_round_trips_like_the_original() {
    mc_core::fallback::set_oracle_vanilla(true); // the original erases / drops ids it lacks (F2 keeps them in play)
    let mut world = World::new(true);
    let mut started: Option<mc_core::server::StartedWorld> = None;
    run(&["entity", "tile", "item", "player", "level", "scoreboard", "map", "village"], &mut |cat, input, time| ours(cat, &mut world, &mut started, input, time));
}

/// The chunks of the golden through the world: written to a region file, loaded by `World::load_chunk` (its entities made, a riding
/// chain mounted again, its ticks scheduled) and saved as `saved_chunk_root` writes them.
#[test]
fn chunks_loaded_by_the_world_save_like_the_original() {
    mc_core::fallback::set_oracle_vanilla(true); // the original erases / drops ids it lacks (F2 keeps them in play)
    let dir = std::env::temp_dir().join(format!("mc-nbtfuzz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut w = World::new(true);
    w.storage = Some(mc_core::world::storage::RegionStorage::new(&dir));
    run(&["chunk"], &mut |_, input, time| {
        let (cx, cz) = {
            let l = input.get_compound("Level").ok_or("no Level")?;
            (l.get_int("xPos").ok_or("no xPos")?, l.get_int("zPos").ok_or("no zPos")?)
        };
        w.time = time;
        w.entity_randoms = 0;
        let st = w.storage.as_mut().expect("storage");
        st.write(cx, cz, input);
        guarded(|| {
            w.load_chunk(cx, cz);
            Some(w.saved_chunk_root(cx, cz))
        })
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// A chunk root without its (long) section arrays: the entities and the ticks.
fn brief_chunk(root: &NbtCompound) -> String {
    match root.get_compound("Level") {
        Some(l) => format!("Entities {:?} TileTicks {:?} TileEntities {:?}", l.get("Entities"), l.get("TileTicks"), l.get("TileEntities")),
        None => "no Level".into(),
    }
}
