//! VOX save format (plan 2.2): the `Vox` compound of a villager (and of a zombie villager) and `mcrs_villages.dat`. Versioned: an unknown higher
//! version loads as nothing (the villager is seen as new, the villages file is ignored and not overwritten by the host).

use crate::chunk::BlockPos;
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::vox_ext::types::{Mourning, Patrol, VoxGuardState};
use crate::vox_ext::{Kingdom, Prof, VoxOffer, VoxVillage, VoxVillager};
use mc_jvm::JString;

/// The version of both formats (2: alpha 2 added the guard ranks, the patrols, the tiers and the hostile-village fields; a V1 file loads with defaults).
/// 3: the guard's `Dry` and `Killed` keys (SAVE-AUDIT 1115: a build that does not know a key reads a record of a higher version raw and writes it back
/// untouched, where a key added without a bump was dropped on a rollback). Bump this with every key added to a known record.
/// 4: alpha 5 (A5-0) added `Xp`, `Duty`, `Carry` and `To` to the villager; a V3 record loads with `Xp` converted from its `Prog` (1.7), no duty, nothing carried.
/// 5: H2 added `Walks` (the delivery walks started today); a V4 record loads with 0.
/// 6: the fisher added `Fish` and `FishDay` (the fish caught with the rod that day); a V5 record loads with none.
/// 7: the master cleric's `Summon` (the world time it may conjure minions again); a V6 record loads with none (ready).
pub const VERSION: i32 = 7;

/// The version of `mcrs_villages.dat` alone (3: alpha 4 added the chronicle and the wedding flag; a V2 file loads with them empty). The villagers' `Vox` stays at [`VERSION`].
/// 4: alpha 5 (A5-0) added the top-level `Stores` (the workstations' villager-only stores); a V3 file loads with none.
/// 5: threats' village key `Threat`, the moments' `Life` and `Defend`; a V4 file loads with none.
pub const VILLAGES_VERSION: i32 = 5;

fn gi(n: &NbtCompound, k: &str) -> Option<i32> {
    match n.get(k)? {
        Nbt::Int(v) => Some(*v),
        Nbt::Byte(v) => Some(*v as i32),
        Nbt::Short(v) => Some(*v as i32),
        _ => None,
    }
}

fn gl(n: &NbtCompound, k: &str) -> Option<i64> {
    match n.get(k)? {
        Nbt::Long(v) => Some(*v),
        Nbt::Int(v) => Some(*v as i64),
        _ => None,
    }
}

fn gf(n: &NbtCompound, k: &str) -> Option<f32> {
    match n.get(k)? {
        Nbt::Float(v) => Some(*v),
        _ => None,
    }
}

fn gs(n: &NbtCompound, k: &str) -> Option<String> {
    n.get_string(k).map(|s| s.to_string_lossy())
}

fn ga(n: &NbtCompound, k: &str) -> Option<[i32; 3]> {
    match n.get(k)? {
        Nbt::IntArray(a) if a.len() == 3 => Some([a[0], a[1], a[2]]),
        _ => None,
    }
}

fn put_str(n: &mut NbtCompound, k: &str, s: &str) {
    n.put(k, Nbt::String(JString::from(s)));
}

fn str_list(v: &[String]) -> Nbt {
    let mut l = NbtList::new();
    for s in v {
        l.add(Nbt::String(JString::from(s.as_str())));
    }
    Nbt::List(l)
}

fn read_strs(n: &NbtCompound, k: &str) -> Vec<String> {
    n.get_list(k)
        .map(|l| {
            l.elements
                .iter()
                .filter_map(|e| match e {
                    Nbt::String(s) => Some(s.to_string_lossy()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn stack_to_nbt(s: &ItemStack) -> NbtCompound {
    let mut c = NbtCompound::new();
    s.write_nbt(&mut c);
    c
}

/// The placeholder id of an item this build lacks outside the placeholder ranges (the first id of 2300..=32000, `fallback::unknown_item_ref`):
/// the stack then has a registered item (`max_size()` works) with its count and damage kept, as the network path gives an unknown id.
const UNKNOWN_ITEM_PLACEHOLDER: i32 = 2300;

pub fn stack_from_nbt(c: &NbtCompound) -> Option<ItemStack> {
    let mut id = gi(c, "id")?;
    if crate::item::by_id(id).is_none() {
        id = UNKNOWN_ITEM_PLACEHOLDER;
    }
    let mut s = ItemStack::new(id, gi(c, "Count")?, gi(c, "Damage").unwrap_or(0));
    if let Some(t) = c.get_compound("tag") {
        s.nbt = Some(t.clone());
    }
    Some(s)
}

fn stacks_to_list(v: &[ItemStack]) -> Nbt {
    let mut l = NbtList::new();
    for s in v {
        l.add(Nbt::Compound(stack_to_nbt(s)));
    }
    Nbt::List(l)
}

fn stacks_from_list(n: &NbtCompound, k: &str) -> Vec<ItemStack> {
    n.get_list(k)
        .map(|l| {
            l.elements
                .iter()
                .filter_map(|e| match e {
                    Nbt::Compound(c) => stack_from_nbt(c),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The `Vox` compound of a villager.
pub fn vox_to_nbt(v: &VoxVillager) -> NbtCompound {
    let mut n = NbtCompound::new();
    n.put("V", Nbt::Byte(VERSION as i8));
    n.put("Prof", Nbt::Byte(v.prof.id() as i8));
    n.put("Fam", Nbt::Byte(v.family as i8));
    n.put("Lvl", Nbt::Byte(v.level as i8));
    n.put("Prog", Nbt::Float(v.progress));
    n.put("Bad", Nbt::Byte(v.bad_days as i8));
    n.put("Lock", Nbt::Byte(v.locked as i8));
    if let Some(j) = v.job {
        n.put("Job", Nbt::IntArray(j.to_vec()));
    }
    if let Some(b) = v.bed {
        n.put("Bed", Nbt::IntArray(b.to_vec()));
    }
    if let Some(b) = v.bell {
        n.put("Bell", Nbt::IntArray(b.to_vec()));
    }
    n.put("Inv", stacks_to_list(&v.inventory));
    n.put("Flags", Nbt::Int(v.flags));
    n.put("Prev", Nbt::Int(v.flags_prev));
    n.put("Cycle", Nbt::Int(v.cycle));
    n.put("Need", Nbt::Int(v.need_bits));
    n.put("Eval", Nbt::Long(v.eval_day));
    n.put("Claim", Nbt::Long(v.claim_time));
    n.put("MealDay", Nbt::Long(v.meal_day));
    n.put("MealPts", Nbt::Int(v.meal_points));
    n.put("Bred", Nbt::Long(v.bred_day));
    n.put("Work", Nbt::Long(v.work_day));
    n.put("Moved", Nbt::Long(v.moved_day));
    if v.bandit {
        n.put("Bandit", Nbt::Byte(1));
    }
    n.put("Xp", Nbt::Int(v.xp));
    if v.duty != crate::vox_ext::types::duty::OFF {
        n.put("Duty", Nbt::Byte(v.duty as i8));
    }
    if let Some(c) = &v.carry {
        n.put("Carry", Nbt::Compound(stack_to_nbt(c)));
    }
    if let Some(t) = v.to {
        n.put("To", Nbt::IntArray(t.to_vec()));
    }
    if v.walks != 0 {
        n.put("Walks", Nbt::Byte(v.walks as i8));
    }
    if v.fish != 0 {
        n.put("Fish", Nbt::Byte(v.fish as i8));
        n.put("FishDay", Nbt::Long(v.fish_day));
    }
    if v.summon_cd != 0 {
        n.put("Summon", Nbt::Long(v.summon_cd));
    }
    if v.origin_uuid != (0, 0) {
        n.put("OriginMost", Nbt::Long(v.origin_uuid.0));
        n.put("OriginLeast", Nbt::Long(v.origin_uuid.1));
    }
    let mut offers = NbtList::new();
    for o in &v.offers {
        let mut c = NbtCompound::new();
        c.put("A", Nbt::Compound(stack_to_nbt(&o.a)));
        if let Some(b) = &o.b {
            c.put("B", Nbt::Compound(stack_to_nbt(b)));
        }
        c.put("R", Nbt::Compound(stack_to_nbt(&o.r)));
        c.put("Uses", Nbt::Int(o.uses));
        c.put("Max", Nbt::Int(o.max));
        c.put("Tier", Nbt::Byte(o.tier as i8));
        offers.add(Nbt::Compound(c));
    }
    n.put("Offers", Nbt::List(offers));
    if let Some(g) = &v.guard {
        let mut c = NbtCompound::new();
        c.put("Mor", Nbt::Byte(g.morale as i8));
        c.put("Tier", Nbt::Byte(g.armour_tier as i8));
        c.put("Wpn", Nbt::Byte(g.weapon_tier as i8));
        c.put("Loot", str_list(&g.loot));
        c.put("Rank", Nbt::Byte(g.rank as i8));
        c.put("Merit", Nbt::Int(g.merit as i32));
        c.put("Form", Nbt::ByteArray(g.form.to_vec()));
        c.put("Patrol", Nbt::Byte(g.patrol as i8));
        c.put("Garrison", Nbt::Byte(g.garrison as i8));
        c.put("Hired", Nbt::Long(g.hired));
        c.put("Dry", Nbt::Byte(g.dry as i8));
        c.put("Killed", Nbt::Byte(g.killed as i8));
        if let Some(b) = g.billet {
            c.put("Billet", Nbt::IntArray(b.to_vec()));
        }
        n.put("Guard", Nbt::Compound(c));
    }
    n
}

/// Whether a `Vox` compound was written by a newer build (`V` above [`VERSION`]): kept raw on the villager and written back as it was, never read or rewritten.
pub fn is_newer_version(n: &NbtCompound) -> bool {
    gi(n, "V").is_some_and(|v| v > VERSION)
}

/// A record a newer build wrote that this one cannot read although its `V` is not newer: a profession this build lacks (SPEC 5: kept verbatim, like a newer `V`).
pub fn has_unknown_profession(n: &NbtCompound) -> bool {
    gi(n, "Prof").is_some_and(|p| Prof::from_id(p as u8).is_none())
}

/// Reads a `Vox` compound; None for an unknown version or a broken one (the villager is then seen as new, unless the version is newer: see [`is_newer_version`]).
pub fn vox_from_nbt(n: &NbtCompound) -> Option<VoxVillager> {
    let version = gi(n, "V")?;
    if version > VERSION {
        return None;
    }
    let mut v = VoxVillager::fresh(gi(n, "Fam")?);
    v.version = version as u8;
    v.prof = Prof::from_id(gi(n, "Prof")? as u8)?;
    v.level = gi(n, "Lvl")?.clamp(1, 5);
    v.progress = gf(n, "Prog").unwrap_or(0.0);
    v.bad_days = gi(n, "Bad").unwrap_or(0);
    v.locked = gi(n, "Lock").unwrap_or(0) != 0;
    v.job = ga(n, "Job");
    v.bed = ga(n, "Bed");
    v.bell = ga(n, "Bell");
    v.inventory = stacks_from_list(n, "Inv");
    v.flags = gi(n, "Flags").unwrap_or(0) & !(crate::vox_ext::types::flag::SLEEPING_NOW | crate::vox_ext::types::flag::CARRY | crate::vox_ext::types::flag::ARCHER | crate::vox_ext::types::flag::FIGHTING_NOW | crate::vox_ext::types::flag::CASTING_NOW | crate::vox_ext::types::flag::HURT_NOW);
    v.flags_prev = gi(n, "Prev").unwrap_or(0);
    v.cycle = gi(n, "Cycle").unwrap_or(-1);
    v.need_bits = gi(n, "Need").unwrap_or(0);
    v.eval_day = gl(n, "Eval").unwrap_or(-1);
    v.claim_time = gl(n, "Claim").unwrap_or(0);
    v.meal_day = gl(n, "MealDay").unwrap_or(-1);
    v.meal_points = gi(n, "MealPts").unwrap_or(0);
    v.bred_day = gl(n, "Bred").unwrap_or(-1);
    v.work_day = gl(n, "Work").unwrap_or(-1);
    v.moved_day = gl(n, "Moved").unwrap_or(-1);
    v.bandit = gi(n, "Bandit").unwrap_or(0) != 0;
    // (alpha 5: a V3 record has no `Xp`; its progress towards the next level converts once, ALPHA5 1.7)
    v.xp = match gi(n, "Xp") {
        Some(x) if version >= 4 => x.max(0),
        _ => crate::vox_ext::work::xp_from_progress(v.level, v.progress),
    };
    v.duty = gi(n, "Duty").map_or(0, |d| d.clamp(0, crate::vox_ext::types::duty::MAX as i32) as u8);
    v.carry = n.get_compound("Carry").and_then(stack_from_nbt);
    v.to = ga(n, "To");
    v.walks = gi(n, "Walks").map_or(0, |d| (d & 0xFF) as u8);
    v.fish = gi(n, "Fish").map_or(0, |d| (d & 0xFF) as u8);
    v.fish_day = gl(n, "FishDay").unwrap_or(-1);
    v.summon_cd = gl(n, "Summon").unwrap_or(0).max(0);
    v.origin_uuid = (gl(n, "OriginMost").unwrap_or(0), gl(n, "OriginLeast").unwrap_or(0));
    if let Some(l) = n.get_list("Offers") {
        for e in &l.elements {
            let Nbt::Compound(c) = e else { continue };
            let (Some(a), Some(r)) = (c.get_compound("A").and_then(stack_from_nbt), c.get_compound("R").and_then(stack_from_nbt)) else { continue };
            v.offers.push(VoxOffer {
                a,
                b: c.get_compound("B").and_then(stack_from_nbt),
                r,
                uses: gi(c, "Uses").unwrap_or(0),
                max: gi(c, "Max").unwrap_or(1),
                tier: gi(c, "Tier").unwrap_or(1) as u8,
            });
        }
    }
    if let Some(c) = n.get_compound("Guard") {
        v.guard = Some(VoxGuardState {
            morale: gi(c, "Mor").unwrap_or(50),
            armour_tier: gi(c, "Tier").unwrap_or(0),
            weapon_tier: gi(c, "Wpn").unwrap_or(0),
            loot: read_strs(c, "Loot"),
            rank: gi(c, "Rank").unwrap_or(0).clamp(0, 3) as u8,
            merit: gi(c, "Merit").unwrap_or(0).clamp(0, u16::MAX as i32) as u16,
            form: match c.get("Form") {
                Some(Nbt::ByteArray(a)) if a.len() == 3 => [a[0], a[1], a[2]],
                _ => [0; 3],
            },
            patrol: gi(c, "Patrol").unwrap_or(0).clamp(0, 255) as u8,
            garrison: gi(c, "Garrison").unwrap_or(0) != 0,
            hired: gl(c, "Hired").unwrap_or(0),
            billet: ga(c, "Billet"),
            dry: gi(c, "Dry").unwrap_or(0).clamp(0, 255) as u8,
            killed: gi(c, "Killed").unwrap_or(0) != 0,
        });
    }
    Some(v)
}

fn pos_arr(p: &BlockPos) -> Nbt {
    Nbt::IntArray(vec![p.x, p.y, p.z])
}

/// `mcrs_villages.dat`.
pub fn villages_to_nbt(villages: &[VoxVillage], kingdoms: &[Kingdom], stores: &crate::pos_hash::PosMap<[i32; 3], crate::vox_ext::work::Store>) -> NbtCompound {
    let mut root = NbtCompound::new();
    root.put("V", Nbt::Int(VILLAGES_VERSION));
    let mut list = NbtList::new();
    for v in villages {
        let mut c = NbtCompound::new();
        c.put("Id", Nbt::Int(v.id));
        let mut supply = NbtCompound::new();
        supply.put("Iron", Nbt::Int(v.supply_iron));
        supply.put("Diamond", Nbt::Int(v.supply_diamond));
        c.put("Supply", Nbt::Compound(supply));
        c.put("H", Nbt::Byte(v.happiness as i8));
        let mut m = NbtList::new();
        for e in &v.mourning {
            let mut mc = NbtCompound::new();
            mc.put("Until", Nbt::Long(e.until));
            mc.put("UUIDMost", Nbt::Long(e.uuid_most));
            mc.put("UUIDLeast", Nbt::Long(e.uuid_least));
            mc.put("Guard", Nbt::Byte(e.guard as i8));
            m.add(Nbt::Compound(mc));
        }
        c.put("Mourn", Nbt::List(m));
        c.put("LastDay", Nbt::Long(v.last_day));
        c.put("LastCycle", Nbt::Int(v.last_cycle));
        put_str(&mut c, "Name", &v.name);
        if let Some(k) = v.kingdom {
            c.put("Kingdom", Nbt::Int(k));
        }
        c.put("Kings", str_list(&v.kings));
        c.put("Members", str_list(&v.members));
        if v.invite_only {
            c.put("Invite", Nbt::Byte(1));
        }
        if let Some(l) = &v.ledger {
            c.put("Ledger", pos_arr(l));
        }
        c.put("Center", Nbt::IntArray(vec![v.center.0, v.center.1, v.center.2]));
        c.put("Radius", Nbt::Int(v.radius));
        c.put("Adults", Nbt::Int(v.adults));
        c.put("Guards", Nbt::Int(v.guards));
        let mut pl = NbtList::new();
        for p in &v.patrols {
            let mut pc = NbtCompound::new();
            pc.put("Id", Nbt::Byte(p.id as i8));
            put_str(&mut pc, "Name", &p.name);
            pc.put("Pin", Nbt::Byte(p.pin));
            pc.put("Sector", Nbt::Byte(p.sector));
            if let Some((m, l)) = p.cleric {
                pc.put("ClericMost", Nbt::Long(m));
                pc.put("ClericLeast", Nbt::Long(l));
            }
            pl.add(Nbt::Compound(pc));
        }
        c.put("Patrols", Nbt::List(pl));
        c.put("Coverage", Nbt::Byte(v.coverage as i8));
        c.put("Tier", Nbt::Byte(v.tier as i8));
        c.put("TierLow", Nbt::Byte(v.tier_low as i8));
        c.put("HStreak", Nbt::Byte(v.h_streak as i8));
        c.put("LastFeast", Nbt::Long(v.last_feast));
        c.put("LastFestival", Nbt::Long(v.last_festival));
        c.put("FeastUntil", Nbt::Long(v.feast_until));
        c.put("ExtraRare", Nbt::Byte(v.extra_rare as i8));
        c.put("RankChanged", Nbt::Byte(v.rank_changed as i8));
        c.put("FuneralDue", Nbt::Byte(v.funeral_due as i8));
        c.put("WeddingDue", Nbt::Byte(v.wedding_due as i8));
        if !v.chronicle.is_empty() {
            c.put("Chron", Nbt::IntArray(crate::vox_ext::chronicle::pack(&v.chronicle)));
        }
        if v.threat != crate::vox_ext::threat::ThreatState::default() {
            c.put("Threat", Nbt::IntArray(v.threat.encode()));
        }
        if let Some(a) = v.life.encode() {
            c.put("Life", Nbt::IntArray(a));
        }
        if !v.defenders.is_empty() {
            let mut dl = NbtList::new();
            for d in &v.defenders {
                let mut dc = NbtCompound::new();
                put_str(&mut dc, "Name", &d.name);
                dc.put("Until", Nbt::Long(d.until_day));
                dc.put("Pct", Nbt::Byte(d.pct.clamp(0, 100) as i8));
                dl.add(Nbt::Compound(dc));
            }
            c.put("Defend", Nbt::List(dl));
        }
        c.put("Hostile", Nbt::Byte(v.hostile as i8));
        c.put("BanditGuards", Nbt::Int(v.bandit_guards));
        if let Some(l) = &v.vault {
            c.put("Vault", pos_arr(l));
        }
        let mut bl = NbtList::new();
        for b in &v.bell_chests {
            bl.add(pos_arr(b));
        }
        c.put("BellChests", Nbt::List(bl));
        list.add(Nbt::Compound(c));
    }
    root.put("Villages", Nbt::List(list));
    let mut kl = NbtList::new();
    for k in kingdoms {
        let mut c = NbtCompound::new();
        c.put("Id", Nbt::Int(k.id));
        put_str(&mut c, "Name", &k.name);
        c.put("Kings", str_list(&k.kings));
        kl.add(Nbt::Compound(c));
    }
    root.put("Kingdoms", Nbt::List(kl));
    root.put("Stores", stores_to_nbt(stores));
    root
}

/// The stores as `Stores:[{P:[I;x,y,z], Prof:b, Items:[stacks], Fill:b}]`, sorted by position (the file is the same whatever the map's order).
fn stores_to_nbt(stores: &crate::pos_hash::PosMap<[i32; 3], crate::vox_ext::work::Store>) -> Nbt {
    let mut keys: Vec<&[i32; 3]> = stores.keys().collect();
    keys.sort();
    let mut l = NbtList::new();
    for k in keys {
        let s = &stores[k];
        let mut c = NbtCompound::new();
        c.put("P", Nbt::IntArray(k.to_vec()));
        c.put("Prof", Nbt::Byte(s.prof as i8));
        c.put("Items", stacks_to_list(&s.items));
        c.put("Fill", Nbt::Byte(s.fill as i8));
        l.add(Nbt::Compound(c));
    }
    Nbt::List(l)
}

/// The stores of a `mcrs_villages.dat` (none in a V3 file or older); a broken entry is skipped.
pub fn stores_from_nbt(root: &NbtCompound) -> crate::pos_hash::PosMap<[i32; 3], crate::vox_ext::work::Store> {
    let mut out = crate::pos_hash::PosMap::default();
    if let Some(l) = root.get_list("Stores") {
        for e in &l.elements {
            let Nbt::Compound(c) = e else { continue };
            let Some(p) = ga(c, "P") else { continue };
            let store = crate::vox_ext::work::Store { prof: gi(c, "Prof").unwrap_or(0).clamp(0, 255) as u8, items: stacks_from_list(c, "Items"), fill: gi(c, "Fill").unwrap_or(0).clamp(0, 255) as u8 };
            out.insert(p, store);
        }
    }
    out
}

/// None for an unknown higher version (VOX acts as off for that world's records; the host does not overwrite the file).
pub fn villages_from_nbt(root: &NbtCompound) -> Option<(Vec<VoxVillage>, Vec<Kingdom>)> {
    if gi(root, "V")? > VILLAGES_VERSION {
        return None;
    }
    let mut villages = Vec::new();
    if let Some(l) = root.get_list("Villages") {
        for e in &l.elements {
            let Nbt::Compound(c) = e else { continue };
            let mut v = VoxVillage { id: gi(c, "Id").unwrap_or(0), ..Default::default() };
            if let Some(s) = c.get_compound("Supply") {
                v.supply_iron = gi(s, "Iron").unwrap_or(0);
                v.supply_diamond = gi(s, "Diamond").unwrap_or(0);
            }
            v.happiness = gi(c, "H").unwrap_or(50);
            if let Some(m) = c.get_list("Mourn") {
                for e in &m.elements {
                    if let Nbt::Compound(mc) = e {
                        v.mourning.push(Mourning { until: gl(mc, "Until").unwrap_or(0), uuid_most: gl(mc, "UUIDMost").unwrap_or(0), uuid_least: gl(mc, "UUIDLeast").unwrap_or(0), guard: gi(mc, "Guard").unwrap_or(0) != 0 });
                    }
                }
            }
            v.last_day = gl(c, "LastDay").unwrap_or(-1);
            v.last_cycle = gi(c, "LastCycle").unwrap_or(-1);
            v.name = gs(c, "Name").unwrap_or_default();
            v.kingdom = gi(c, "Kingdom");
            v.kings = read_strs(c, "Kings");
            v.members = read_strs(c, "Members");
            v.invite_only = gi(c, "Invite").unwrap_or(0) != 0;
            v.ledger = ga(c, "Ledger").map(|a| BlockPos { x: a[0], y: a[1], z: a[2] });
            if let Some(a) = ga(c, "Center") {
                v.center = (a[0], a[1], a[2]);
            }
            v.radius = gi(c, "Radius").unwrap_or(0);
            v.adults = gi(c, "Adults").unwrap_or(0);
            v.guards = gi(c, "Guards").unwrap_or(0);
            if let Some(pl) = c.get_list("Patrols") {
                for e in &pl.elements {
                    let Nbt::Compound(pc) = e else { continue };
                    let cleric = match (gl(pc, "ClericMost"), gl(pc, "ClericLeast")) {
                        (Some(m), Some(l)) => Some((m, l)),
                        _ => None,
                    };
                    v.patrols.push(Patrol {
                        id: gi(pc, "Id").unwrap_or(0).clamp(0, 255) as u8,
                        name: gs(pc, "Name").unwrap_or_default(),
                        pin: gi(pc, "Pin").unwrap_or(-1).clamp(-1, 127) as i8,
                        sector: gi(pc, "Sector").unwrap_or(-1).clamp(-1, 127) as i8,
                        cleric,
                    });
                }
            }
            v.coverage = gi(c, "Coverage").unwrap_or(0).clamp(0, 100) as u8;
            v.tier = gi(c, "Tier").unwrap_or(0).clamp(0, 3) as u8;
            v.tier_low = gi(c, "TierLow").unwrap_or(0).clamp(0, 255) as u8;
            v.h_streak = gi(c, "HStreak").unwrap_or(0).clamp(0, 255) as u8;
            v.last_feast = gl(c, "LastFeast").unwrap_or(0);
            v.last_festival = gl(c, "LastFestival").unwrap_or(0);
            v.feast_until = gl(c, "FeastUntil").unwrap_or(0);
            v.extra_rare = gi(c, "ExtraRare").unwrap_or(0) != 0;
            v.rank_changed = gi(c, "RankChanged").unwrap_or(0) != 0;
            v.funeral_due = gi(c, "FuneralDue").unwrap_or(0) != 0;
            v.wedding_due = gi(c, "WeddingDue").unwrap_or(0) != 0;
            if let Some(Nbt::IntArray(a)) = c.get("Chron") {
                v.chronicle = crate::vox_ext::chronicle::unpack(a);
            }
            if let Some(Nbt::IntArray(a)) = c.get("Threat") {
                v.threat = crate::vox_ext::threat::ThreatState::decode(a);
            }
            if let Some(Nbt::IntArray(a)) = c.get("Life") {
                v.life = crate::vox_ext::moments::VillageLife::decode(a);
            }
            if let Some(dl) = c.get_list("Defend") {
                for e in dl.elements.iter().take(16) {
                    let Nbt::Compound(dc) = e else { continue };
                    let name = gs(dc, "Name").unwrap_or_default();
                    let pct = gi(dc, "Pct").unwrap_or(0).clamp(0, crate::vox_ext::moments::DEFENDER_MAX_PCT);
                    if !name.is_empty() && pct > 0 {
                        v.defenders.push(crate::vox_ext::moments::Defender { name, until_day: gl(dc, "Until").unwrap_or(0), pct });
                    }
                }
            }
            v.hostile = gi(c, "Hostile").unwrap_or(0) != 0;
            v.bandit_guards = gi(c, "BanditGuards").unwrap_or(0);
            v.vault = ga(c, "Vault").map(|a| BlockPos { x: a[0], y: a[1], z: a[2] });
            if let Some(bl) = c.get_list("BellChests") {
                for e in &bl.elements {
                    if let Nbt::IntArray(a) = e {
                        if a.len() == 3 {
                            v.bell_chests.push(BlockPos { x: a[0], y: a[1], z: a[2] });
                        }
                    }
                }
            }
            villages.push(v);
        }
    }
    let mut kingdoms = Vec::new();
    if let Some(l) = root.get_list("Kingdoms") {
        for e in &l.elements {
            if let Nbt::Compound(c) = e {
                kingdoms.push(Kingdom { id: gi(c, "Id").unwrap_or(0), name: gs(c, "Name").unwrap_or_default(), kings: read_strs(c, "Kings") });
            }
        }
    }
    Some((villages, kingdoms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_villager_record_round_trips() {
        let mut v = VoxVillager::fresh(3);
        v.prof = Prof::Armorer;
        v.level = 3;
        v.progress = 1.5;
        v.bad_days = 1;
        v.locked = true;
        v.job = Some([1, 64, -3]);
        v.bed = Some([4, 65, 9]);
        v.bell = Some([0, 63, 0]);
        v.inventory = vec![ItemStack::new(297, 5, 0), ItemStack::new(391, 2, 0)];
        v.flags = 5;
        v.cycle = 7;
        v.eval_day = 12;
        v.origin_uuid = (-5, 9);
        v.offers.push(VoxOffer { a: ItemStack::new(388, 3, 0), b: None, r: ItemStack::new(265, 2, 0), uses: 1, max: 4, tier: 2 });
        v.guard = Some(VoxGuardState { morale: 50, armour_tier: 1, weapon_tier: 2, loot: vec!["bone".into()], rank: 2, merit: 300, form: [1, 0, 4], patrol: 2, garrison: true, hired: 9, billet: Some([5, 64, 6]), dry: 1, killed: true });
        v.bandit = true;
        v.moved_day = 11;
        let back = vox_from_nbt(&vox_to_nbt(&v)).expect("reads");
        assert_eq!((back.prof, back.level, back.family, back.locked), (Prof::Armorer, 3, 3, true));
        assert_eq!((back.job, back.bed, back.bell), (v.job, v.bed, v.bell));
        assert_eq!(back.inventory.len(), 2);
        assert_eq!((back.flags, back.cycle, back.eval_day, back.origin_uuid), (5, 7, 12, (-5, 9)));
        assert_eq!(back.offers.len(), 1);
        assert_eq!(back.offers[0].r.id, 265);
        assert_eq!(back.guard.as_ref().map(|g| g.loot.len()), Some(1));
        assert_eq!(back.guard, v.guard);
        assert_eq!((back.bandit, back.moved_day, back.version), (true, 11, VERSION as u8));
        assert!((back.progress - 1.5).abs() < 1e-6);
    }

    #[test]
    fn a_newer_version_is_not_read() {
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        n.put("V", Nbt::Byte(99));
        assert!(vox_from_nbt(&n).is_none());
        let mut root = villages_to_nbt(&[], &[], &Default::default());
        root.put("V", Nbt::Int(VILLAGES_VERSION + 1));
        assert!(villages_from_nbt(&root).is_none());
    }

    #[test]
    fn the_villages_file_round_trips_with_kings_members_and_kingdoms() {
        let v = VoxVillage {
            id: 4,
            supply_iron: 7,
            happiness: 61,
            mourning: vec![Mourning { until: 99, uuid_most: 1, uuid_least: 2, guard: true }],
            name: "Oakfield".into(),
            kingdom: Some(2),
            kings: vec!["Ann".into()],
            members: vec!["Bob".into(), "Cy".into()],
            invite_only: true,
            ledger: Some(BlockPos { x: 3, y: 70, z: 5 }),
            center: (10, 64, 10),
            radius: 20,
            patrols: vec![Patrol { id: 1, name: "I Century".into(), pin: 2, sector: -1, cleric: Some((7, 8)) }, Patrol { id: 2, name: "II Century".into(), pin: -1, sector: 3, cleric: None }],
            coverage: 75,
            tier: 2,
            tier_low: 1,
            h_streak: 2,
            last_feast: 40,
            last_festival: 33,
            feast_until: 99_000,
            extra_rare: true,
            rank_changed: true,
            funeral_due: true,
            wedding_due: true,
            chronicle: vec![crate::vox_ext::chronicle::death_row(41, 1, 3, 1), crate::vox_ext::chronicle::plain_row(44, crate::vox_ext::chronicle::kind::WEDDING)],
            hostile: true,
            bandit_guards: 4,
            vault: Some(BlockPos { x: 1, y: 64, z: 2 }),
            bell_chests: vec![BlockPos { x: 3, y: 64, z: 3 }, BlockPos { x: 4, y: 64, z: 4 }],
            ..Default::default()
        };
        let k = Kingdom { id: 2, name: "Realm".into(), kings: vec!["Ann".into()] };
        let (vs, ks) = villages_from_nbt(&villages_to_nbt(std::slice::from_ref(&v), std::slice::from_ref(&k), &Default::default())).expect("reads");
        assert_eq!(vs, vec![v]);
        assert_eq!(ks, vec![k]);
    }

    #[test]
    fn compat_a_invite_only_survives_a_save_and_a_file_without_the_key_is_off() {
        let on = VoxVillage { id: 1, invite_only: true, ..Default::default() };
        let off = VoxVillage { id: 2, ..Default::default() };
        let root = villages_to_nbt(&[on, off], &[], &Default::default());
        let (vs, _) = villages_from_nbt(&root).expect("reads");
        assert!(vs[0].invite_only && !vs[1].invite_only);
        // An older V4 file never wrote the key: off.
        let mut older = root.clone();
        if let Some(Nbt::List(l)) = older.get_mut("Villages") {
            for e in &mut l.elements {
                if let Nbt::Compound(c) = e {
                    c.remove("Invite");
                }
            }
        }
        let (vs, _) = villages_from_nbt(&older).expect("reads");
        assert!(vs.iter().all(|v| !v.invite_only));
    }

    #[test]
    fn a_v2_file_has_no_chronicle_and_no_wedding() {
        let mut root = villages_to_nbt(&[VoxVillage { id: 2, ..Default::default() }], &[], &Default::default());
        root.put("V", Nbt::Int(2));
        let (vs, _) = villages_from_nbt(&root).expect("a V2 file loads");
        assert!(vs[0].chronicle.is_empty() && !vs[0].wedding_due);
    }

    #[test]
    fn a_v1_file_loads_with_the_alpha_2_defaults() {
        // a V1 villager (no rank, no activity fields) and a V1 villages file: every new field reads its default
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        n.put("V", Nbt::Byte(1));
        let mut g = NbtCompound::new();
        g.put("Mor", Nbt::Byte(40));
        n.put("Guard", Nbt::Compound(g));
        let v = vox_from_nbt(&n).expect("a V1 villager loads");
        let g = v.guard.expect("guard");
        assert_eq!((g.morale, g.rank, g.merit, g.form, g.patrol, g.garrison, g.billet), (40, 0, 0, [0; 3], 0, false, None));
        assert_eq!((v.moved_day, v.bandit, v.activity), (-1, false, 0));
        let mut root = NbtCompound::new();
        root.put("V", Nbt::Int(1));
        let mut l = NbtList::new();
        let mut c = NbtCompound::new();
        c.put("Id", Nbt::Int(3));
        c.put("H", Nbt::Byte(61));
        l.add(Nbt::Compound(c));
        root.put("Villages", Nbt::List(l));
        let (vs, _) = villages_from_nbt(&root).expect("a V1 file loads");
        assert_eq!(vs.len(), 1);
        let v = &vs[0];
        assert_eq!((v.id, v.happiness, v.tier, v.coverage, v.hostile, v.vault, v.patrols.len(), v.bell_chests.len()), (3, 61, 0, 0, false, None, 0, 0));
    }

    #[test]
    fn every_older_format_still_loads() {
        // a V2 villager (before the guard's Dry/Killed keys) loads with their defaults and is rewritten at the current version
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        let mut g = NbtCompound::new();
        g.put("Mor", Nbt::Byte(55));
        n.put("Guard", Nbt::Compound(g));
        n.put("V", Nbt::Byte(2));
        let v = vox_from_nbt(&n).expect("a V2 villager loads");
        let g = v.guard.expect("guard");
        assert_eq!((g.morale, g.dry, g.killed), (55, 0, false));
        // every villages-file version from 1 up to the current one loads (the villages file has one version number, VILLAGES_VERSION)
        for ver in 1..=VILLAGES_VERSION {
            let mut root = villages_to_nbt(&[VoxVillage { id: 9, happiness: 40, ..Default::default() }], &[], &Default::default());
            root.put("V", Nbt::Int(ver));
            let (vs, _) = villages_from_nbt(&root).unwrap_or_else(|| panic!("a V{ver} file loads"));
            assert_eq!((vs[0].id, vs[0].happiness), (9, 40));
        }
    }
    // ---- alpha 5 (A5-0): `Vox` V4 and `mcrs_villages.dat` V4

    #[test]
    fn vox_h2_the_walks_of_the_day_round_trip_and_a_record_without_them_reads_none() {
        let mut v = VoxVillager::fresh(1);
        assert!(vox_to_nbt(&v).get("Walks").is_none(), "none today writes no key");
        for walks in [0u8, 2, u8::MAX] {
            v.walks = walks;
            assert_eq!(vox_from_nbt(&vox_to_nbt(&v)).expect("reads").walks, walks, "{walks}");
        }
        // a V4 record (no `Walks`) loads with none
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        n.put("V", Nbt::Byte(4));
        assert_eq!(vox_from_nbt(&n).expect("reads").walks, 0);
    }

    #[test]
    fn vox_a5_a_v4_villager_round_trips_xp_duty_carry_and_destination() {
        use crate::vox_ext::types::duty;
        let mut v = VoxVillager::fresh(1);
        v.prof = Prof::Armorer;
        v.xp = 83;
        v.duty = duty::GEARING;
        v.carry = Some(ItemStack::new(306, 1, 17));
        v.to = Some([-4, 65, 12]);
        let n = vox_to_nbt(&v);
        assert_eq!(gi(&n, "V"), Some(VERSION));
        let back = vox_from_nbt(&n).expect("reads");
        assert_eq!((back.xp, back.duty, back.to, back.version), (83, duty::GEARING, Some([-4, 65, 12]), VERSION as u8));
        let c = back.carry.expect("the carried stack");
        assert_eq!((c.id, c.size, c.metadata), (306, 1, 17));
        // nothing carried / no duty writes no keys, and an out of range duty reads as the highest valid one
        let plain = vox_to_nbt(&VoxVillager::fresh(1));
        assert!(plain.get("Carry").is_none() && plain.get("To").is_none() && plain.get("Duty").is_none());
        let mut odd = vox_to_nbt(&v);
        odd.put("Duty", Nbt::Byte(99));
        assert_eq!(vox_from_nbt(&odd).unwrap().duty, duty::MAX);
        odd.put("Xp", Nbt::Int(-5));
        assert_eq!(vox_from_nbt(&odd).unwrap().xp, 0);
    }

    #[test]
    fn vox_a5_every_older_villager_format_loads_a_v3_converts_its_progress_to_xp() {
        // V3 (alpha 4): Prog 1.0 of 2 days at level 2 -> halfway between 10 and 70 XP; no duty, nothing carried
        let mut v = VoxVillager::fresh(1);
        v.level = 2;
        v.progress = 1.0;
        for ver in 1..=3i8 {
            let mut n = vox_to_nbt(&v);
            for k in ["Xp", "Duty", "Carry", "To"] {
                n.remove(k);
            }
            n.put("V", Nbt::Byte(ver));
            let back = vox_from_nbt(&n).unwrap_or_else(|| panic!("a V{ver} villager loads"));
            assert_eq!((back.xp, back.duty, back.carry.is_none(), back.to, back.version), (40, 0, true, None, ver as u8), "V{ver}");
        }
        // a V3 Master sits at the level-5 threshold; a V3 novice with no progress at 0
        let mut m = VoxVillager::fresh(1);
        m.level = 5;
        let mut n = vox_to_nbt(&m);
        n.remove("Xp");
        n.put("V", Nbt::Byte(3));
        assert_eq!(vox_from_nbt(&n).unwrap().xp, 250);
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        n.remove("Xp");
        n.put("V", Nbt::Byte(3));
        assert_eq!(vox_from_nbt(&n).unwrap().xp, 0);
        // a V4 (or later) record's own Xp wins over its Prog
        let mut w = v.clone();
        w.xp = 7;
        assert_eq!(vox_from_nbt(&vox_to_nbt(&w)).unwrap().xp, 7);
        // a record one version above ours is a newer build's: kept raw, not read
        let mut newer = vox_to_nbt(&v);
        newer.put("V", Nbt::Byte(VERSION as i8 + 1));
        assert!(is_newer_version(&newer) && vox_from_nbt(&newer).is_none());
        assert!(!is_newer_version(&vox_to_nbt(&v)));
    }

    #[test]
    fn the_moments_life_and_the_defenders_round_trip_and_a_v4_file_has_none() {
        use crate::vox_ext::moments::{kind, Defender, Due, VillageLife};
        let none = crate::pos_hash::PosMap::default();
        let mut v = VoxVillage { id: 3, ..Default::default() };
        v.life = VillageLife { due: Some(Due { kind: kind::MASTER, until_day: 12, star: (-7, 99) }), seen_threat: Some(10), harvest: Some(40) };
        v.defenders = vec![Defender { name: "Alex".into(), until_day: 11, pct: 8 }];
        let root = villages_to_nbt(std::slice::from_ref(&v), &[], &none);
        let (back, _) = villages_from_nbt(&root).expect("loads");
        assert_eq!((back[0].life, back[0].defenders.clone()), (v.life, v.defenders.clone()));
        // a village with nothing waiting writes no key, and a V4 file (no key) loads with none
        let plain = villages_to_nbt(&[VoxVillage { id: 4, ..Default::default() }], &[], &none);
        let list = plain.get_list("Villages").expect("villages");
        let Nbt::Compound(c) = &list.elements[0] else { panic!() };
        assert!(c.get("Life").is_none() && c.get("Defend").is_none());
        let (old, _) = villages_from_nbt(&plain).expect("loads");
        assert_eq!((old[0].life, old[0].defenders.len()), (VillageLife::default(), 0));
    }

    #[test]
    fn vox_a5_the_stores_round_trip_sorted_and_a_v3_file_has_none() {
        use crate::vox_ext::work::Store;
        let mut stores: crate::pos_hash::PosMap<[i32; 3], Store> = Default::default();
        let mut a = Store::new(8);
        a.put(9, &ItemStack::new(306, 1, 9));
        a.put(9, &ItemStack::new(265, 12, 0));
        let mut b = Store::new(1);
        b.fill = 5;
        stores.insert([30, 64, -2], a);
        stores.insert([-7, 70, 4], b);
        stores.insert([30, 63, -2], Store::new(209));
        let root = villages_to_nbt(&[], &[], &stores);
        assert_eq!(gi(&root, "V"), Some(VILLAGES_VERSION));
        // sorted by position, whatever the map's order
        let order: Vec<[i32; 3]> = root.get_list("Stores").unwrap().elements.iter().map(|e| match e { Nbt::Compound(c) => ga(c, "P").unwrap(), _ => panic!() }).collect();
        assert_eq!(order, vec![[-7, 70, 4], [30, 63, -2], [30, 64, -2]]);
        assert_eq!(root.get_list("Stores").unwrap().elements.len(), 3);
        let back = stores_from_nbt(&root);
        assert_eq!(back.len(), 3);
        let a2 = &back[&[30, 64, -2]];
        assert_eq!((a2.prof, a2.items.len(), a2.count(265, 0), a2.count(306, 9), a2.fill), (8, 2, 12, 1, 0));
        assert_eq!((back[&[-7, 70, 4]].prof, back[&[-7, 70, 4]].fill), (1, 5));
        // saved again from the loaded map the order is the same
        let again = villages_to_nbt(&[], &[], &back);
        let order2: Vec<[i32; 3]> = again.get_list("Stores").unwrap().elements.iter().map(|e| match e { Nbt::Compound(c) => ga(c, "P").unwrap(), _ => panic!() }).collect();
        assert_eq!(order2, order);
        // a V3 file has no `Stores`: none load, and the villages still do
        let mut v3 = villages_to_nbt(&[VoxVillage { id: 4, happiness: 55, ..Default::default() }], &[], &Default::default());
        v3.remove("Stores");
        v3.put("V", Nbt::Int(3));
        assert!(stores_from_nbt(&v3).is_empty());
        assert_eq!(villages_from_nbt(&v3).unwrap().0[0].happiness, 55);
        // a broken entry is skipped, a newer file is not read
        let mut broken = villages_to_nbt(&[], &[], &Default::default());
        let mut l = NbtList::new();
        l.add(Nbt::Compound(NbtCompound::new()));
        let mut short = NbtCompound::new();
        short.put("P", Nbt::IntArray(vec![1, 2]));
        l.add(Nbt::Compound(short));
        broken.put("Stores", Nbt::List(l));
        assert!(stores_from_nbt(&broken).is_empty());
        let mut newer = villages_to_nbt(&[], &[], &Default::default());
        newer.put("V", Nbt::Int(VILLAGES_VERSION + 1));
        assert!(villages_from_nbt(&newer).is_none());
    }

    #[test]
    fn vox_a5_a_world_saves_and_loads_its_stores_with_the_villages_file() {
        use super::super::walk_tests::flat;
        let mut w = flat(crate::vox_ext::VoxConfig::default());
        w.vox.as_mut().unwrap().store_put([3, 61, 3], 8, &ItemStack::new(265, 5, 0));
        let n = w.vox_villages_nbt().expect("saved");
        let mut w2 = flat(crate::vox_ext::VoxConfig::default());
        assert!(w2.vox_villages_load(&n));
        assert_eq!(w2.vox.as_ref().unwrap().store_count([3, 61, 3], 265, 0), 5);
        // a world loaded from a V3 file keeps no stores of an earlier load
        let mut v3 = n.clone();
        v3.remove("Stores");
        v3.put("V", Nbt::Int(3));
        assert!(w2.vox_villages_load(&v3));
        assert!(w2.vox.as_ref().unwrap().stores.is_empty());
    }
}

#[cfg(test)]
mod unknown_item_tests {
    use super::*;

    /// A saved record of an item id this build lacks (1000 is in the vanilla gap, 30000 in the placeholder range) loads as a registered
    /// placeholder stack: no panic, `max_size()` and `max_damage()` work, the count is kept.
    #[test]
    fn an_unknown_item_id_in_a_vox_record_loads_as_the_placeholder() {
        for id in [1000, 30000, -7] {
            let mut c = NbtCompound::new();
            c.put("id", Nbt::Int(id));
            c.put("Count", Nbt::Byte(3));
            c.put("Damage", Nbt::Short(5));
            let s = stack_from_nbt(&c).expect("the record loads");
            assert_eq!(s.size, 3, "id {id}: the count is kept");
            assert!(s.max_size() > 0 && s.max_damage() >= 0, "id {id}: the stack operations work");
        }
    }
}
