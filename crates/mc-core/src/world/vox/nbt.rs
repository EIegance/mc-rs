//! VOX save format (plan 2.2): the `Vox` compound of a villager (and of a zombie villager) and `mcrs_villages.dat`. Versioned: an unknown higher
//! version loads as nothing (the villager is seen as new, the villages file is ignored and not overwritten by the host).

use crate::chunk::BlockPos;
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::vox_ext::types::{Mourning, VoxGuardState};
use crate::vox_ext::{Kingdom, Prof, VoxOffer, VoxVillage, VoxVillager};
use mc_jvm::JString;

/// The version of both formats.
pub const VERSION: i32 = 1;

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

pub fn stack_from_nbt(c: &NbtCompound) -> Option<ItemStack> {
    let id = gi(c, "id")?;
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
    n.put("V", Nbt::Byte(v.version as i8));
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
        n.put("Guard", Nbt::Compound(c));
    }
    n
}

/// Reads a `Vox` compound; None for an unknown version or a broken one (the villager is then seen as new).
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
    v.flags = gi(n, "Flags").unwrap_or(0);
    v.flags_prev = gi(n, "Prev").unwrap_or(0);
    v.cycle = gi(n, "Cycle").unwrap_or(-1);
    v.need_bits = gi(n, "Need").unwrap_or(0);
    v.eval_day = gl(n, "Eval").unwrap_or(-1);
    v.claim_time = gl(n, "Claim").unwrap_or(0);
    v.meal_day = gl(n, "MealDay").unwrap_or(-1);
    v.meal_points = gi(n, "MealPts").unwrap_or(0);
    v.bred_day = gl(n, "Bred").unwrap_or(-1);
    v.work_day = gl(n, "Work").unwrap_or(-1);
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
        });
    }
    Some(v)
}

fn pos_arr(p: &BlockPos) -> Nbt {
    Nbt::IntArray(vec![p.x, p.y, p.z])
}

/// `mcrs_villages.dat`.
pub fn villages_to_nbt(villages: &[VoxVillage], kingdoms: &[Kingdom]) -> NbtCompound {
    let mut root = NbtCompound::new();
    root.put("V", Nbt::Int(VERSION));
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
        if let Some(l) = &v.ledger {
            c.put("Ledger", pos_arr(l));
        }
        c.put("Center", Nbt::IntArray(vec![v.center.0, v.center.1, v.center.2]));
        c.put("Radius", Nbt::Int(v.radius));
        c.put("Adults", Nbt::Int(v.adults));
        c.put("Guards", Nbt::Int(v.guards));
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
    root
}

/// None for an unknown higher version (VOX acts as off for that world's records; the host does not overwrite the file).
pub fn villages_from_nbt(root: &NbtCompound) -> Option<(Vec<VoxVillage>, Vec<Kingdom>)> {
    if gi(root, "V")? > VERSION {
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
            v.ledger = ga(c, "Ledger").map(|a| BlockPos { x: a[0], y: a[1], z: a[2] });
            if let Some(a) = ga(c, "Center") {
                v.center = (a[0], a[1], a[2]);
            }
            v.radius = gi(c, "Radius").unwrap_or(0);
            v.adults = gi(c, "Adults").unwrap_or(0);
            v.guards = gi(c, "Guards").unwrap_or(0);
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
        v.guard = Some(VoxGuardState { morale: 50, armour_tier: 1, weapon_tier: 2, loot: vec!["bone".into()] });
        let back = vox_from_nbt(&vox_to_nbt(&v)).expect("reads");
        assert_eq!((back.prof, back.level, back.family, back.locked), (Prof::Armorer, 3, 3, true));
        assert_eq!((back.job, back.bed, back.bell), (v.job, v.bed, v.bell));
        assert_eq!(back.inventory.len(), 2);
        assert_eq!((back.flags, back.cycle, back.eval_day, back.origin_uuid), (5, 7, 12, (-5, 9)));
        assert_eq!(back.offers.len(), 1);
        assert_eq!(back.offers[0].r.id, 265);
        assert_eq!(back.guard.as_ref().map(|g| g.loot.len()), Some(1));
        assert!((back.progress - 1.5).abs() < 1e-6);
    }

    #[test]
    fn a_newer_version_is_not_read() {
        let mut n = vox_to_nbt(&VoxVillager::fresh(1));
        n.put("V", Nbt::Byte(99));
        assert!(vox_from_nbt(&n).is_none());
        let mut root = villages_to_nbt(&[], &[]);
        root.put("V", Nbt::Int(2));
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
            ledger: Some(BlockPos { x: 3, y: 70, z: 5 }),
            center: (10, 64, 10),
            radius: 20,
            ..Default::default()
        };
        let k = Kingdom { id: 2, name: "Realm".into(), kings: vec!["Ann".into()] };
        let (vs, ks) = villages_from_nbt(&villages_to_nbt(std::slice::from_ref(&v), std::slice::from_ref(&k))).expect("reads");
        assert_eq!(vs, vec![v]);
        assert_eq!(ks, vec![k]);
    }
}
