//! Shared by the join / fly differential tests: the world set-up as PlayerProbe does it, and the packet comparison.

use mc_core::biome_layer::WorldGeneratorType;
use mc_golden::{load, Record, Token, Value};
use mc_server::Server;
use std::ops::Deref;

#[allow(dead_code)]
pub mod nether;
#[allow(dead_code)]
pub mod end;
#[allow(dead_code)]
pub mod dims;

pub const TICK_LCG: i32 = 0x5DEECE6;
pub const TICK_SOUND_COOLDOWN: i32 = 300;
pub const KEEPALIVE_SEED: i64 = 4711;

/// The records of a golden by tick. `at_tick(t)` is the records whose first value is `t`, in file order (the records
/// `iter().filter(|r| r.v(0).i() == t)` yields); `has_op(op)` is `iter().any(|r| r.op == op)`. A slice or a Vec scans;
/// [`Records`] answers from an index, which is most of the time of a 1900-tick run otherwise (a stage test asks per tick
/// for some dozens of ops, each a scan of the whole file).
pub trait Ticks {
    fn all(&self) -> &[Record];
    fn at_tick(&self, t: i32) -> Box<dyn Iterator<Item = &Record> + '_>;
    fn has_op(&self, op: &str) -> bool;
}

fn scan_at_tick(all: &[Record], t: i32) -> Box<dyn Iterator<Item = &Record> + '_> {
    Box::new(all.iter().filter(move |r| matches!(r.tokens.first(), Some(Token::Val(Value::I(v))) if *v == t)))
}

impl Ticks for [Record] {
    fn all(&self) -> &[Record] {
        self
    }
    fn at_tick(&self, t: i32) -> Box<dyn Iterator<Item = &Record> + '_> {
        scan_at_tick(self, t)
    }
    fn has_op(&self, op: &str) -> bool {
        self.iter().any(|r| r.op == op)
    }
}

impl Ticks for Vec<Record> {
    fn all(&self) -> &[Record] {
        self
    }
    fn at_tick(&self, t: i32) -> Box<dyn Iterator<Item = &Record> + '_> {
        scan_at_tick(self, t)
    }
    fn has_op(&self, op: &str) -> bool {
        self.iter().any(|r| r.op == op)
    }
}

/// A golden's records (`Run.records`) with the index of [`Ticks`]; derefs to the slice for everything else.
#[derive(Clone)]
pub struct Records {
    all: Vec<Record>,
    by_tick: std::collections::HashMap<i32, Vec<u32>>,
    ops: std::collections::HashSet<String>,
}

impl Records {
    pub fn new(all: Vec<Record>) -> Self {
        let mut by_tick: std::collections::HashMap<i32, Vec<u32>> = std::collections::HashMap::new();
        let mut ops = std::collections::HashSet::new();
        for (i, r) in all.iter().enumerate() {
            if let Some(Token::Val(Value::I(t))) = r.tokens.first() {
                by_tick.entry(*t).or_default().push(i as u32);
            }
            if !ops.contains(&r.op) {
                ops.insert(r.op.clone());
            }
        }
        Records { all, by_tick, ops }
    }

    /// Empties the golden (the soak tests drop the records they have compared).
    pub fn clear(&mut self) {
        self.all.clear();
        self.by_tick.clear();
        self.ops.clear();
    }
}

impl Ticks for Records {
    fn all(&self) -> &[Record] {
        &self.all
    }
    fn at_tick(&self, t: i32) -> Box<dyn Iterator<Item = &Record> + '_> {
        Box::new(self.by_tick.get(&t).into_iter().flatten().map(move |&i| &self.all[i as usize]))
    }
    fn has_op(&self, op: &str) -> bool {
        self.ops.contains(op)
    }
}

impl Deref for Records {
    type Target = [Record];
    fn deref(&self) -> &[Record] {
        &self.all
    }
}

impl<'a> IntoIterator for &'a Records {
    type Item = &'a Record;
    type IntoIter = std::slice::Iter<'a, Record>;
    fn into_iter(self) -> Self::IntoIter {
        self.all.iter()
    }
}

#[allow(dead_code)]
pub struct Run {
    pub records: Records,
    pub server: Server,
    pub idx: usize,
    pub eid: u64,
    pub conn: u32,
}

/// Starts seed 3's world, warms it up, drops its entities, and logs "probe" in.
#[allow(dead_code)]
pub fn start(file: &str) -> Run {
    start_seeded(file, 3)
}

/// [`start`] for a world of another seed.
#[allow(dead_code)]
pub fn start_seeded(file: &str, seed: i64) -> Run {
    start_records(load(file), seed)
}

/// [`start_seeded`] from records already read (a streamed golden's header, `mc_golden::TickStream::header`).
#[allow(dead_code)]
pub fn start_records(records: Vec<Record>, seed: i64) -> Run {
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    start_records_in(records, seed, started, "default")
}

/// [`start_records`] for a world that is already started (a superflat one: `mc_core::server::start_flat`).
#[allow(dead_code)]
pub fn start_records_in(records: Vec<Record>, _seed: i64, started: mc_core::server::StartedWorld, generator_key: &str) -> Run {
    let mut world = started.world;
    let generated = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom").v(0).l();
    assert_eq!(world.random.internal_seed(), generated, "World.random after generation");
    world.random_tick_lcg = TICK_LCG;
    world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
    // (a server started while it rains, `wboot i:raining ..`: WeatherBoot's level.dat - raining, rain time and thunder time 100000, no thunder)
    if records.iter().any(|r| r.op == "wboot" && r.v(0).i() != 0) {
        world.weather.raining = true;
        world.weather.rain_time = 100000;
        world.weather.thunder_time = 100000;
    }
    world.init_weather_and_darkness();
    let warm = records.iter().find(|r| r.op == "circwarm").expect("circwarm").v(0).i();
    for _ in 0..warm {
        world.tick_server();
    }
    assert_eq!(world.random.internal_seed(), records.iter().find(|r| r.op == "seedwarm").unwrap().v(0).l(), "World.random after the warm-up");
    // (the original's warm-up ticks the world by hand, not through `MinecraftServer`: its vector pool starts with the first tick)
    world.vec3_pool = Default::default();
    // as the probe: every entity from generation (the warm-up's drops) is gone; the entity counter and Math.random()
    // are reset before the player is made
    world.entity_order.clear();
    world.entity_map.clear();
    world.entity_sections.clear();
    world.item_spawns.clear();
    world.item_serial = 0;
    world.tnt_serial = 0;
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(4242);
    let info = records.iter().find(|r| r.op == "playerinfo").expect("playerinfo");
    world.next_network_id = info.v(0).i();
    // the probe's server.properties: spawn-animals and spawn-monsters are false
    world.spawn_animals = false;
    // (the golden's server has no gamerule announceSleep, ours: it is off, so a sleep sends the vanilla packets only)
    world.game_rules.set("announceSleep", "false");
    world.game_rules.hide("announceSleep");
    // (the server.properties' view-distance: 10, or what the probe recorded as `viewdist i:N`)
    let view = records.iter().find(|r| r.op == "viewdist").map_or(10, |r| r.v(0).i());
    // (`spawn-protection`: 16 unless the probe recorded another as `sprot i:radius ..`; the second player's spawn spread depends on it)
    let spawn_protection = records.iter().find(|r| r.op == "sprot").map_or(16, |r| r.v(0).i());
    // (a hardcore world, `hardcore i:1` anywhere in the golden: difficulty 3 and the flag, before the login)
    let hardcore = records.iter().any(|r| r.op == "hardcore");
    if hardcore {
        world.difficulty = 3;
    }
    let mut server = Server::new(world, view, 20, spawn_protection);
    server.net().hardcore = hardcore;
    server.net().keepalive_random = mc_jvm::JavaRandom::new(KEEPALIVE_SEED);
    // S4: the settings the probe's server.properties gave that the first login already shows (the scenario recorded them): the
    // resource pack offered at login (`tpack u:url`), the game mode of a new world (`gmprop i:id`), a hardcore world (`hcprop`)
    if let Some(r) = records.iter().find(|r| r.op == "tpack") {
        server.net().texture_pack = String::from_utf16(r.units(0)).expect("a url");
    }
    if let Some(r) = records.iter().find(|r| r.op == "gmprop") {
        server.net().default_game_mode = r.v(0).i();
    }
    if records.iter().any(|r| r.op == "hcprop") {
        server.net().hardcore = true;
        server.world.difficulty = 3;
        server.world.set_allowed_mob_spawns(true, true);
    }
    // the identity hashes of the living entities' attribute instances, as the original run had them
    for r in records.iter().filter(|r| r.op == "attrhash") {
        server.net().attr_hashes.insert(r.v(0).i(), (r.v(1).i(), r.v(2).i()));
    }
    // the tracker's HashSet table is as large as the entities of generation made it
    let cap = records.iter().find(|r| r.op == "trackcap").expect("trackcap").v(0).i();
    // (0: the HashSet's table was never allocated - no entity was tracked in generation, as in a world with no structures or animals)
    if cap > 0 {
        server.net().entity_map.set_table_size(cap as usize);
    }
    server.net().generator_key = generator_key.to_string();
    let idx = server.login("probe");
    assert_eq!(server.world.random.internal_seed(), records.iter().find(|r| r.op == "seedlogin").unwrap().v(0).l(), "World.random after the login");
    let eid = server.net().players[idx].eid;
    match &server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => {
            assert_eq!(p.base.network_id, info.v(0).i(), "network id");
            assert_eq!(p.base.x.to_bits(), info.v(1).d_bits(), "x");
            assert_eq!(p.base.y.to_bits(), info.v(2).d_bits(), "y");
            assert_eq!(p.base.z.to_bits(), info.v(3).d_bits(), "z");
        }
        _ => unreachable!(),
    }
    assert_eq!(server.world.entity_randoms, info.v(4).i() as i64, "entity Randoms made");
    let conn = server.net().players[idx].conn;
    Run { records: Records::new(records), server, idx, eid, conn }
}

/// A block set of the probe between ticks (`World.setBlockWithMetadata`, the probe's flags), through `world_edit_at`: the
/// packets it causes (an item the removal drops: SpawnObject, metadata, the velocity; a neighbour's update) are logged at
/// tick `t`, the tick the original sends them in (D151: a direct set loses them).
#[allow(clippy::too_many_arguments, dead_code)]
pub fn set_block_at(run: &mut Run, t: i32, x: i32, y: i32, z: i32, id: i32, meta: i32, flags: i32) {
    run.server.world_edit_at(t, |w| {
        w.set_block_with_metadata(x, y, z, id, meta, flags);
    });
}

type Want = (u8, usize, i64, Option<Vec<u8>>);

/// The packets the original sent at a tick, in order.
pub fn want_for(records: &(impl Ticks + ?Sized), t: i32) -> Vec<Want> {
    want_for_tag(records, t, "sent")
}

/// The packets the original sent at a tick on the connection whose records are tagged `tag` ("sent", "sent2" ...).
pub fn want_for_tag(records: &(impl Ticks + ?Sized), t: i32, tag: &str) -> Vec<Want> {
    let tagx = format!("{tag}x");
    let mut out = Vec::new();
    let mut it = records.at_tick(t).filter(|r| (r.op == tag || r.op == tagx) && r.v(0).i() == t).peekable();
    // `sent` lines come with a `sentx` line (the bytes) when short, right after
    while let Some(r) = it.next() {
        if r.op == tag {
            let id = r.v(1).i() as u8;
            let bytes = it.peek().filter(|n| n.op == tagx && n.v(1).i() == id as i32).map(|n| n.bytes(2).to_vec());
            if bytes.is_some() {
                it.next();
            }
            out.push((id, r.v(2).i() as usize, r.v(3).l(), bytes));
        }
    }
    out
}

/// Compares the packets sent to the player at tick `t` with the original's.
pub fn compare(run: &mut Run, t: i32, ignore: &[u8]) {
    // the first player's connection (a respawn moves it to the end of the list)
    let conn = run.conn;
    let net = run.server.net();
    let sent = net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the first player").sent.clone();
    compare_sent(&run.records, &sent, t, "sent", ignore);
}

/// Compares a connection's packets at tick `t` with the original's records tagged `tag`.
pub fn compare_sent(records: &(impl Ticks + ?Sized), sent: &[mc_server::Sent], t: i32, tag: &str, ignore: &[u8]) {
    let mine: Vec<Want> = sent.iter().filter(|s| s.tick == t && !ignore.contains(&s.id)).map(|s| (s.id, s.len, s.hash, s.bytes.clone())).collect();
    let want: Vec<Want> = want_for_tag(records, t, tag).into_iter().filter(|w| !ignore.contains(&w.0)).collect();
    let first = (0..mine.len().max(want.len())).find(|&i| match (mine.get(i), want.get(i)) {
        (Some(a), Some(b)) => (a.0, a.1, a.2) != (b.0, b.1, b.2),
        _ => true,
    });
    if let Some(first) = first {
        let show = |v: &[Want]| {
            // (MC_SHOW_ALL=1: the whole tick, not 12 packets from the first difference)
            let all = std::env::var("MC_SHOW_ALL").is_ok();
            v.iter()
                .skip(if all { 0 } else { first.saturating_sub(2) })
                .take(if all { 400 } else { 12 })
                .map(|(id, len, h, b)| format!("{id}/{len}/{h}{}", b.as_ref().map(|b| format!(" {}", mc_net::hex(b))).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join("
  ")
        };
        panic!("{tag} tick {t}: packets differ from #{first}
 want ({}):
  {}
 have ({}):
  {}", want.len(), show(&want), mine.len(), show(&mine));
    }
}

/// Sets the ticking-chunk identity hashes the original had for the tick about to run.
pub fn set_identities(run: &mut Run, k: usize) {
    // (the k-th tickorder is the one of tick k + 1: one per tick, checked by the probe's order of the records)
    let o = run.records.at_tick(k as i32 + 1).find(|r| r.op == "tickorder").expect("the tickorder of this tick");
    run.server.world.identity_override =
        Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
}

/// The world's state after a tick, from the `tickstate` record.
pub fn check_world(run: &mut Run, k: usize) {
    let t = k + 1;
    let s = run.records.at_tick(t as i32).find(|r| r.op == "tickstate").expect("the tickstate of this tick");
    assert_eq!(run.server.world.random.internal_seed(), s.v(2).l(), "tick {t}: World.random");
    assert_eq!(run.server.world.scheduled_ticks().count() as i32, s.v(3).i(), "tick {t}: pending scheduled ticks");
    assert_eq!(run.server.world.random_tick_lcg, s.v(4).i(), "tick {t}: randomTickLCG");
}

/// The `estate` records of tick `t` (PlayerProbe: every non-player entity after the tick, in the world's list order):
/// network id, position, velocity, yaw, pitch and, for living entities, the head yaw; all bit-identical.
#[allow(dead_code)]
pub fn compare_estates(records: &(impl Ticks + ?Sized), world: &mut mc_core::world::World, t: i32) -> usize {
    compare_estates_op(records, world, t, "estate")
}

/// [`compare_estates`] for the records named `op` (`nestate`: the Nether's entities).
#[allow(dead_code)]
pub fn compare_estates_op(records: &(impl Ticks + ?Sized), world: &mut mc_core::world::World, t: i32, op: &str) -> usize {
    use mc_core::entity::Entity;
    let want: Vec<&Record> = records.at_tick(t).filter(|r| r.op == op && r.v(0).i() == t).collect();
    let have: Vec<&Entity> = world.entity_order.iter().map(|id| &world.entity_map[id]).filter(|e| !matches!(e, Entity::Player(_))).collect();
    let ids = |v: &[&Entity]| v.iter().map(|e| e.base().network_id).collect::<Vec<_>>();
    {
        let (h, w) = (ids(&have), want.iter().map(|r| r.v(1).i()).collect::<Vec<_>>());
        if h != w {
            // (a long list in full is unreadable: the ids on one side only, and whether the common ones are in the same order)
            let only_h: Vec<_> = h.iter().filter(|i| !w.contains(i)).collect();
            let only_w: Vec<_> = w.iter().filter(|i| !h.contains(i)).collect();
            if only_h.is_empty() && only_w.is_empty() {
                // (the same entities in another order: the first position that differs, with its neighbourhood)
                let k = h.iter().zip(&w).position(|(a, b)| a != b).unwrap_or(0);
                let (lo, hi) = (k.saturating_sub(3), (k + 6).min(h.len()));
                panic!("tick {t}: the entities are in another order: from #{lo} here {:?} there {:?}", &h[lo..hi], &w[lo..hi]);
            }
            panic!("tick {t}: the entities ({} here, {} there): only here {only_h:?}, only there {only_w:?}", h.len(), w.len());
        }
    }
    if std::env::var("ESTATE_DEBUG").is_ok() {
        for e in &have {
            let b = e.base();
            eprintln!("have {t} {} {:?} {:?} {:?} {:?} {:?} {:?} yaw {} {}", b.network_id, b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z, b.yaw, if let Entity::PathMob(m) = e { format!("{:?}", m.kind) } else { String::new() });
        }
    }
    { // a diagnostic for a failing run: every entity that differs this tick (the assertions below name only the first)
        let mut bad = Vec::new();
        for (r, e) in want.iter().zip(&have) {
            let b = e.base();
            let got = [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z];
            let mut d: Vec<usize> = (0..6).filter(|&k| got[k].to_bits() != r.v(2 + k).d_bits()).collect();
            if b.yaw.to_bits() != r.v(8).f_bits() {
                d.push(8);
            }
            if !d.is_empty() {
                bad.push(format!("{}:{:?}", b.network_id, d));
            }
        }
        if !bad.is_empty() {
            eprintln!("DIFFERING tick {t} ({}): {}", bad.len(), bad.join(" "));
        }
    }
    for (r, e) in want.iter().zip(&have) {
        let b = e.base();
        let (pitch, head) = match e {
            Entity::PathMob(m) => (m.living.pitch, Some(m.living.head_yaw)),
            Entity::Bat(m) => (m.living.pitch, Some(m.living.head_yaw)),
            Entity::Arrow(a) => (a.pitch, None),
            Entity::Thrown(a) => (a.pitch, None),
            Entity::Bobber(a) => (a.pitch, None),
            Entity::Fireball(a) => (a.pitch, None),
            Entity::EnderEye(a) => (a.pitch, None),
            Entity::Minecart(a) => (a.pitch, None),
            Entity::Boat(a) => (a.pitch, None),
            Entity::Firework(a) => (a.pitch, None),
            _ => (0.0, None),
        };
        let got = [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z];
        for (k, v) in got.iter().enumerate() {
            assert_eq!(v.to_bits(), r.v(2 + k).d_bits(), "tick {t}: entity {} field {k} ({v} vs {})", b.network_id, r.v(2 + k).d());
        }
        assert_eq!(b.yaw.to_bits(), r.v(8).f_bits(), "tick {t}: entity {} yaw ({} vs {})", b.network_id, b.yaw, r.v(8).f());
        // the entity's own (checked first: a diverging Random explains a diverging head) Random, where the record has it (living entities)
        let seed = match e {
            Entity::PathMob(m) => Some(m.living.random.internal_seed()),
            Entity::Bat(m) => Some(m.living.random.internal_seed()),
            _ => None,
        };
        if let (Some(s), true) = (seed, r.tokens.len() > 11) {
            assert_eq!(s, r.v(11).l(), "tick {t}: entity {} Random", b.network_id);
        }
        assert_eq!(pitch.to_bits(), r.v(9).f_bits(), "tick {t}: entity {} pitch", b.network_id);
        if let Some(h) = head {
            assert_eq!(h.to_bits(), r.v(10).f_bits(), "tick {t}: entity {} head yaw ({h} vs {})", b.network_id, r.v(10).f());
        }
    }
    compare_enbt(records, world, t, &op.replace("estate", "enbt"));
    compare_pnbt(records, world, t, &op.replace("estate", "pnbt"));
    want.len()
}

/// FNV-1a 64 as `EnbtProbe` hashes an entity's NBT bytes.
fn fnv64(bytes: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// The entity's `Entity.writeNbt` compound (UUIDs zeroed, the Riding chain) as bytes: what `EnbtProbe` hashes.
pub fn enbt_compound(world: &mc_core::world::World, e: &mc_core::entity::Entity) -> Option<mc_core::nbt::NbtCompound> {
    let mut n = mc_core::entity_nbt::write_entity_riding(world, e)?;
    mc_core::entity_nbt::zero_uuids(&mut n);
    mc_core::entity_nbt::canonical_modifiers(&mut n);
    Some(n)
}

/// The key-by-key difference of the original's NBT `w` (from an `enbtfull` / `pnbtfull` record) and the port's `n`.
pub fn nbt_key_diff(w: &mc_core::nbt::NbtCompound, n: &mc_core::nbt::NbtCompound) -> String {
    let mut msg = String::new();
    for (key, v) in w.iter() {
        match n.get_j(key) {
            None => msg += &format!(" missing {key}\n"),
            Some(o) if format!("{o:?}") != format!("{v:?}") => {
                // (the first difference of the two renderings, with its surroundings)
                let (a, b) = (format!("{v:?}"), format!("{o:?}"));
                let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                let from = at.saturating_sub(120);
                let cut = |s: &str| s.get(from..(at + 120).min(s.len())).unwrap_or("").to_string();
                msg += &format!(" {key}: differs at char {at}\n   want ...{}\n   have ...{}\n", cut(&a), cut(&b));
                if a.len() < 4000 {
                    let lines = |s: &str| s.replace("Compound({", "\n     Compound({");
                    msg += &format!("   whole want {}\n   whole have {}\n", lines(&a), lines(&b));
                }
            }
            _ => {}
        }
    }
    for (key, _) in n.iter() {
        if w.get_j(key).is_none() {
            msg += &format!(" extra {key}\n");
        }
    }
    msg
}

/// The `enbt` records of tick `t` (`EnbtProbe`: the hash of every non-player entity's saved NBT after the tick, in the
/// world's list order): the same entities, the same hashes. Active only when the golden has `enbt` records (older
/// captures do not). On a difference the port's whole NBT is printed and, when the golden has the `enbtfull` bytes of
/// that tick (recapture with `ORACLE_ENBTFULL=<t>-<t>`), the key-by-key difference.
pub fn compare_enbt(records: &(impl Ticks + ?Sized), world: &mut mc_core::world::World, t: i32, op: &str) {
    use mc_core::entity::Entity;
    if !records.has_op(op) {
        return;
    }
    // (a scenario that switches the hash on and off marks the ticks without it: `enbtoff i:tick`, T10d)
    if records.at_tick(t).any(|r| r.op == "enbtoff" && r.v(0).i() == t) {
        return;
    }
    let want: Vec<&Record> = records.at_tick(t).filter(|r| r.op == op && r.v(0).i() == t).collect();
    let mut have: Vec<(i32, mc_core::nbt::NbtCompound)> = Vec::new();
    for id in &world.entity_order {
        let e = &world.entity_map[id];
        if matches!(e, Entity::Player(_)) || matches!(e, Entity::Hanging(h) if matches!(h.kind, mc_core::entity::HangingKind::LeashKnot)) {
            continue;
        }
        if let Some(n) = enbt_compound(world, e) {
            have.push((e.base().network_id, n));
        }
    }
    let full = format!("{op}full");
    for k in 0..have.len().max(want.len()) {
        let (Some((nid, n)), Some(r)) = (have.get(k), want.get(k)) else {
            let list = |v: Vec<i32>| format!("{v:?}");
            panic!("{op} tick {t}: the saved entities differ: want {} have {}", list(want.iter().map(|r| r.v(1).i()).collect()), list(have.iter().map(|h| h.0).collect()));
        };
        let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), n).expect("entity NBT encodes");
        if *nid == r.v(1).i() && fnv64(&bytes) == r.v(2).l() {
            continue;
        }
        let mut msg = format!("{op} tick {t}: entity {nid} (record #{k}, want nid {}): saved NBT differs\n", r.v(1).i());
        if let Some(f) = records.all().iter().find(|f| f.op == full && f.v(0).i() == t && f.v(1).i() == r.v(1).i()) {
            msg += &nbt_key_diff(&mc_core::nbt::read(f.bytes(2)).unwrap().compound, n);
        } else {
            msg += &format!(" have {n:?}\n (recapture with ORACLE_ENBTFULL={t}-{t} for the original's NBT)\n");
        }
        panic!("{msg}");
    }
    // the probe's writeNbt renamed the stacks' tags ("tag") in the live entities: the next tick's equipment sync sees it
    world.touch_listed_tags();
}

/// A player's save data as the probe's `EnbtProbe.recordPlayer` writes it (`writeNbtWithoutId`: the port's save writer,
/// then the `Riding` chain of its vehicle), UUIDs zeroed, Modifiers sorted.
pub fn pnbt_compound(world: &mc_core::world::World, p: &mc_core::entity::PlayerEntity) -> mc_core::nbt::NbtCompound {
    let mut n = mc_core::entity_nbt::write_player(p);
    if let Some(v) = p.base.vehicle {
        if let Some(r) = world.entity_map.get(&v).and_then(|ve| mc_core::entity_nbt::write_entity_riding(world, ve)) {
            n.put("Riding", mc_core::nbt::Nbt::Compound(r));
        }
    }
    mc_core::entity_nbt::zero_uuids(&mut n);
    mc_core::entity_nbt::canonical_modifiers(&mut n);
    n
}

/// The `pnbt` records of tick `t` (`EnbtProbe.recordPlayer`: the hash of every player's save data after the tick, in the
/// world's list order; `npnbt` / `xpnbt` for the Nether / the End): the same players, the same hashes. Active only when the
/// golden has such records (a scenario opts in with `pnbt()`, or ORACLE_PNBT). On a difference the key-by-key difference
/// (with `pnbtfull`: recapture with `ORACLE_ENBTFULL=<t>-<t>`) and the port's NBT are printed. Writing the data renames the
/// inventory's stack tags in the original: the port replays it.
pub fn compare_pnbt(records: &(impl Ticks + ?Sized), world: &mut mc_core::world::World, t: i32, op: &str) {
    use mc_core::entity::Entity;
    if !records.has_op(op) {
        return;
    }
    // (a scenario that switches the hash on and off marks the ticks without it: `enbtoff i:tick`, T10d)
    if records.at_tick(t).any(|r| r.op == "enbtoff" && r.v(0).i() == t) {
        return;
    }
    let want: Vec<&Record> = records.at_tick(t).filter(|r| r.op == op && r.v(0).i() == t).collect();
    let mut have: Vec<(i32, mc_core::nbt::NbtCompound)> = Vec::new();
    for id in &world.entity_order {
        if let Entity::Player(p) = &world.entity_map[id] {
            have.push((p.base.network_id, pnbt_compound(world, p)));
        }
    }
    let full = format!("{op}full");
    for k in 0..have.len().max(want.len()) {
        let (Some((nid, n)), Some(r)) = (have.get(k), want.get(k)) else {
            let list = |v: Vec<i32>| format!("{v:?}");
            panic!("{op} tick {t}: the players differ: want {} have {}", list(want.iter().map(|r| r.v(1).i()).collect()), list(have.iter().map(|h| h.0).collect()));
        };
        let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), n).expect("player NBT encodes");
        if *nid == r.v(1).i() && fnv64(&bytes) == r.v(2).l() {
            continue;
        }
        let mut msg = format!("{op} tick {t}: player {nid} (record #{k}, want nid {}): saved NBT differs\n", r.v(1).i());
        if let Some(f) = records.all().iter().find(|f| f.op == full && f.v(0).i() == t && f.v(1).i() == r.v(1).i()) {
            msg += &nbt_key_diff(&mc_core::nbt::read(f.bytes(2)).unwrap().compound, n);
        } else {
            msg += &format!(" have {n:?}\n (recapture with ORACLE_ENBTFULL={t}-{t} ORACLE_PNBT=1 for the original's NBT)\n");
        }
        panic!("{msg}");
    }
    // the probe's writeNbtWithoutId renamed the stacks' tags ("tag") in every player's inventory and ender chest
    world.touch_player_tags();
}

/// The mob `Entities.create(kind, world)` makes for an entity id the probes place (not initialized), at a position.
pub fn make_mob(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> mc_core::entity::Entity {
    use mc_core::entity::{Entity, MobKind};
    let mk = match kind {
        50 => MobKind::Creeper,
        51 => MobKind::Skeleton,
        52 => MobKind::Spider,
        54 => MobKind::Zombie,
        55 => MobKind::Slime,
        56 => MobKind::Ghast,
        57 => MobKind::ZombiePigman,
        58 => MobKind::Enderman,
        59 => MobKind::CaveSpider,
        60 => MobKind::Silverfish,
        61 => MobKind::Blaze,
        62 => MobKind::MagmaCube,
        63 => MobKind::EnderDragon,
        66 => MobKind::Witch,
        90 => MobKind::Pig,
        91 => MobKind::Sheep,
        92 => MobKind::Cow,
        93 => MobKind::Chicken,
        94 => MobKind::Squid,
        95 => MobKind::Wolf,
        96 => MobKind::MushroomCow,
        97 => MobKind::SnowGolem,
        98 => MobKind::Ocelot,
        99 => MobKind::IronGolem,
        100 => MobKind::Horse,
        120 => MobKind::Villager,
        65 => {
            let mut b = w.new_bat(x, y, z);
            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
            return Entity::Bat(b);
        }
        other => panic!("placed entity {other} is not known"),
    };
    let mut m = w.new_animal(mk, x, y, z);
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    Entity::PathMob(Box::new(m))
}

/// The `pse` records of this tick (the piston scenarios of the moved entities' `Entity.move` tail, `ScenarioPistfire` / `ScenarioPistportal`):
/// `pse i:tick i:kind d:x d:y d:z i:extra i:fire i:rest i:fallingTicks` - an entity of a kind [`add_probe_entity`] knows, made before the tick;
/// `fire`: seconds it burns (`setOnFireFor`), `rest` 1: velocity zeroed after the constructor, `fallingTicks`: a falling block's counter.
#[allow(dead_code)]
pub fn apply_pse(run: &mut Run, t: i32) {
    use mc_core::entity::Entity;
    let recs: Vec<_> = run.records.iter().filter(|r| r.op == "pse" && r.v(0).i() == t).cloned().collect();
    for r in recs {
        let (kind, x, y, z, extra) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).i());
        let (fire, rest, falling) = (r.v(6).i(), r.v(7).i() != 0, r.v(8).i());
        run.server.world_edit_at(t, |w| {
            if kind == 1 && rest {
                // (the probe zeroes an item's velocity before `addEntity`: the probe's item pinner then leaves it alone, as it does a stack
                // `velocity_set` says was given one; the constructor's random direction is drawn all the same)
                let mut i = mc_core::entity::ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(4, 3, 0));
                i.velocity_set = true;
                (i.base.velocity_x, i.base.velocity_y, i.base.velocity_z) = (0.0, 0.0, 0.0);
                assert!(w.add_entity(Entity::Item(i)));
            } else {
                add_probe_entity(w, kind, x, y, z, (0.0, 0.0, 0.0), extra);
            }
            let id = *w.entity_order.last().expect("the entity just added");
            let e = w.entity_map.get_mut(&id).expect("the entity");
            if rest {
                let b = e.base_mut();
                (b.velocity_x, b.velocity_y, b.velocity_z) = (0.0, 0.0, 0.0);
            }
            if falling > 0 {
                match e {
                    Entity::FallingBlock(f) => f.falling_ticks = falling,
                    _ => panic!("fallingTicks of an entity that is no falling block"),
                }
            }
            if fire > 0 {
                e.base_mut().on_fire_timer = fire * 20;
            }
        });
    }
}

/// An entity of a kind the probes make in a world (`oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra`): `Entities.create` /
/// the constructor with the position, the velocity set (except for the kinds whose constructor throws them in a random direction:
/// items, orbs and primed TNT), `addEntity`. Kinds: 1 item (3 cobblestone), 2 orb (value `extra`), 7 egg, 10 arrow, 11 snowball,
/// 14 ender pearl, 16 splash potion (damage `extra`), 17 experience bottle, 20 primed TNT, 21 falling block (`extra`), 22 firework
/// rocket, 41 boat, 42 minecart, 43 - 46 chest / furnace / TNT / hopper minecart, any mob kind `make_mob` knows (not initialized,
/// facing 90; no velocity set; `extra` 1: `setHealth(0)`, a mob in its death throes).
pub fn add_probe_entity(w: &mut mc_core::world::World, kind: i32, x: f64, y: f64, z: f64, v: (f64, f64, f64), extra: i32) {
    use mc_core::entity::{ArrowEntity, Entity, FallingBlockEntity, FireworkEntity, ItemEntity, PrimedTntEntity, ThrownEntity, ThrownKind, XpOrbEntity};
    let seed = w.entity_randoms;
    // B4c's kinds (ScenarioB4tail): 401 an item that is `extra` ticks old, 402 a primed TNT with a fuse of `extra`, 403 falling sand that has fallen for
    // `extra` ticks
    if (401..=403).contains(&kind) {
        let mut e = match kind {
            401 => {
                let mut i = ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(4, 3, 0));
                i.base.ticks = extra;
                // (the probe set it at rest; the constructor's random direction is drawn all the same)
                i.velocity_set = true;
                (i.base.velocity_x, i.base.velocity_y, i.base.velocity_z) = (0.0, 0.0, 0.0);
                Entity::Item(i)
            }
            402 => {
                let mut t = PrimedTntEntity::new(x, y, z);
                t.fuse = extra;
                Entity::PrimedTnt(t)
            }
            _ => {
                let mut f = FallingBlockEntity::new(x, y, z, 12, 0);
                f.falling_ticks = extra;
                Entity::FallingBlock(f)
            }
        };
        if kind == 403 {
            let b = e.base_mut();
            (b.velocity_x, b.velocity_y, b.velocity_z) = v;
        }
        assert!(w.add_entity(e));
        return;
    }
    let mut e = match kind {
        1 => Entity::Item(ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(4, 3, 0))),
        2 => Entity::XpOrb(XpOrbEntity::new(x, y, z, extra, seed)),
        7 | 11 | 14 | 16 | 17 => {
            let k = match kind {
                7 => ThrownKind::Egg,
                11 => ThrownKind::Snowball,
                14 => ThrownKind::EnderPearl,
                16 => ThrownKind::Potion,
                _ => ThrownKind::XpBottle,
            };
            let mut t = ThrownEntity::new(k, x, y, z, seed);
            if kind == 16 {
                t.potion = extra;
            }
            Entity::Thrown(t)
        }
        10 => Entity::Arrow(ArrowEntity::new(x, y, z, seed)),
        20 => Entity::PrimedTnt(PrimedTntEntity::new(x, y, z)),
        21 => Entity::FallingBlock(FallingBlockEntity::new(x, y, z, extra, 0)),
        22 => Entity::Firework(FireworkEntity::new(x, y, z, Some(&mc_core::item::ItemStack::new(401, 1, 0)), seed)),
        41 => w.new_boat(x, y, z),
        42 => w.new_minecart(0, x, y, z),
        // 43 chest cart (`extra` 1: stacks of 5 cobblestone in slot 0 and 2 diamonds in slot 13), 44 furnace, 45 TNT, 46 hopper
        43..=46 => {
            let mut c = w.new_minecart(match kind { 43 => 1, 44 => 2, 45 => 3, _ => 5 }, x, y, z);
            if let (43, 1, Entity::Minecart(m)) = (kind, extra, &mut c) {
                m.items[0] = Some(mc_core::item::ItemStack::new(4, 5, 0));
                m.items[13] = Some(mc_core::item::ItemStack::new(264, 2, 0));
            }
            c
        }
        // 320: a saddled pig
        320 => {
            let mut m = make_mob(w, 90, x, y, z, 90.0);
            match &mut m {
                Entity::PathMob(p) => p.living.loot = mc_core::entity::Loot::Pig { saddled: true },
                _ => unreachable!(),
            }
            m
        }
        // the mobs `Entities.create(kind, world)` makes (not initialized, facing 90), a bat included
        50..=52 | 54..=62 | 65 | 66 | 90..=100 | 120 => {
            let mut m = make_mob(w, kind, x, y, z, 90.0);
            if extra == 1 {
                match &mut m {
                    Entity::PathMob(m) => m.living.health = 0.0,
                    Entity::Bat(b) => b.living.health = 0.0,
                    _ => unreachable!("a mob"),
                }
            }
            // T10b (ScenarioNp7endtail2): `extra` 2: `setHealth(1.0F)` and a full diamond armour (`setEquipment(1..4)`: boots, leggings, chestplate, helmet)
            if extra == 2 {
                match &mut m {
                    Entity::PathMob(m) => {
                        m.living.health = 1.0;
                        for (slot, id) in [(1, 313), (2, 312), (3, 311), (4, 310)] {
                            m.living.equipment[slot] = Some(mc_core::item::ItemStack::new(id, 1, 0));
                        }
                    }
                    _ => unreachable!("a mob"),
                }
            }
            m
        }
        other => panic!("the probe made an entity of kind {other}"),
    };
    if !matches!(kind, 1 | 2 | 20 | 43..=46 | 50..=66 | 90..=100 | 120 | 320) {
        let b = e.base_mut();
        (b.velocity_x, b.velocity_y, b.velocity_z) = v;
    }
    assert!(w.add_entity(e));
}

/// A fishing bobber of `p` (kind 190 of `oent`, `ScenarioPortalents2`): `new FishingBobberEntity(world, thrower)` (the thrower's
/// position, `thrown(.., 1.5F, 1.0F)` from the bobber's own Random), then `setPosition(x, y, z)`, at rest, with `inPortal` set when
/// `extra` is 1, `addEntity`.
pub fn add_player_bobber(w: &mut mc_core::world::World, p: &mc_core::entity::PlayerEntity, x: f64, y: f64, z: f64, extra: i32) {
    let mut b = w.new_bobber_by(p);
    b.base.set_position(x, y, z);
    (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = (0.0, 0.0, 0.0);
    b.base.in_portal = extra == 1;
    assert!(w.add_entity(mc_core::entity::Entity::Bobber(b)));
}

/// The text of a server file with the wall-clock dates masked as the probe's `SProbe.fileRecord` does: every `yyyy-MM-dd HH:mm:ss +ZZZZ`
/// becomes `DATE`, and a ban list header's `# Updated ... by Minecraft` date too. Line ends are `\n`.
#[allow(dead_code)]
pub fn mask_dates(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let b = text.as_bytes();
    let pat = b"dddd-dd-dd dd:dd:dd Sdddd";
    let matches_at = |i: usize| -> bool {
        i + pat.len() <= b.len()
            && pat.iter().enumerate().all(|(k, &p)| match p {
                b'd' => b[i + k].is_ascii_digit(),
                b'S' => b[i + k] == b'+' || b[i + k] == b'-',
                c => b[i + k] == c,
            })
    };
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if matches_at(i) {
            out.push_str("DATE");
            i += pat.len();
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    // the header: `# Updated <date> by Minecraft 1.6.4`
    out.split('\n')
        .map(|l| match (l.starts_with("# Updated "), l.find(" by Minecraft")) {
            (true, Some(k)) => format!("# Updated DATE{}", &l[k..]),
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}
