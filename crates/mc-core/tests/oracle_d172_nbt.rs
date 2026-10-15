//! Differential test (D172): the leader zombies, spider jockeys, silverfish, cave spiders, witches and ocelots the D172 scenarios end
//! with, as the original saved them (the `entnbt` records, UUIDs zeroed), are read into the port's entities and written back: the
//! bytes are those the original wrote after reading them itself.

use mc_core::nbt::{self, Nbt};
use mc_core::world::World;
use mc_golden::load;
use mc_jvm::JString;

/// The order of an attribute's modifiers is a HashSet's in the original, with random UUIDs: the probe sorts them by name,
/// amount and operation and numbers their UUIDs (`D157.normalizeModifiers`); so does this.
fn normalize(c: &mut nbt::NbtCompound) {
    let Some(Nbt::List(attrs)) = c.get("Attributes").cloned() else { return };
    let mut new_attrs = nbt::NbtList::new();
    for a in attrs.elements {
        let Nbt::Compound(a) = a else { panic!("an attribute") };
        let Some(Nbt::List(mods)) = a.get("Modifiers").cloned() else {
            new_attrs.add(Nbt::Compound(a));
            continue;
        };
        let mut l: Vec<nbt::NbtCompound> = mods.elements.into_iter().map(|m| if let Nbt::Compound(c) = m { c } else { panic!("a modifier") }).collect();
        l.sort_by(|x, y| {
            let key = |c: &nbt::NbtCompound| (c.get_string("Name").map(|s| s.to_string()).unwrap_or_default(), match c.get("Amount") { Some(Nbt::Double(d)) => *d, _ => 0.0 }, c.get_int("Operation").unwrap_or(0));
            let (kx, ky) = (key(x), key(y));
            kx.0.cmp(&ky.0).then(kx.1.partial_cmp(&ky.1).unwrap()).then(kx.2.cmp(&ky.2))
        });
        let mut new_mods = nbt::NbtList::new();
        for (k, mut m) in l.into_iter().enumerate() {
            m.put("UUIDMost", Nbt::Long(0));
            m.put("UUIDLeast", Nbt::Long(k as i64));
            new_mods.add(Nbt::Compound(m));
        }
        let mut a2 = a.copy();
        a2.put("Modifiers", Nbt::List(new_mods));
        new_attrs.add(Nbt::Compound(a2));
    }
    c.put("Attributes", Nbt::List(new_attrs));
}

fn round_trip(file: &str) -> usize {
    let records = load(file);
    let mut world = World::new(true);
    let mut checked = 0;
    let mut bad = Vec::new();
    for r in records.iter().filter(|r| r.op == "entnbt") {
        let want = r.bytes(3);
        let original = r.bytes(2);
        let root = nbt::read(original).expect("entity nbt");
        let id = root.compound.get_string("id").map(|s| s.to_string()).unwrap_or_default();
        let Some(e) = world.read_entity(&root.compound) else {
            bad.push(format!("#{} ({id}): not read", r.v(1).i()));
            continue;
        };
        let mut out = mc_core::entity_nbt::write_entity(&e).expect("a written entity");
        normalize(&mut out);
        let ours = nbt::write_ref(&JString::from(""), &out).expect("encodes");
        checked += 1;
        if ours != want {
            let w = nbt::read(want).unwrap().compound;
            let mut diff = Vec::new();
            for (k, v) in w.iter() {
                match out.get_j(k) {
                    None => diff.push(format!("missing {k}")),
                    Some(o) if format!("{o:?}") != format!("{v:?}") => diff.push(format!("{k}: want {v:?} have {o:?}")),
                    _ => {}
                }
            }
            for (k, _) in out.iter() {
                if w.get_j(k).is_none() {
                    diff.push(format!("extra {k}"));
                }
            }
            bad.push(format!("#{} ({id}): {}", r.v(1).i(), diff.join("; ")));
        }
    }
    for b in bad.iter().take(12) {
        eprintln!("{file}: {b}");
    }
    assert!(bad.is_empty(), "{file}: {} entities differ", bad.len());
    checked
}

#[test]
fn d172_mobs_round_trip_like_the_original() {
    // (worldleader: the zombies alive at the end depend on the capture's course - the per-tick entity NBT hash re-rolled it - so one is enough)
    for (file, min) in [("worldleader.golden", 1), ("worldjockey.golden", 1), ("worldsilverfish.golden", 1), ("worldcavespider.golden", 1), ("worldwitch.golden", 1), ("worldocelot.golden", 3), ("worldspawnernbt.golden", 2)] {
        let n = round_trip(file);
        eprintln!("{file}: {n} entities round-tripped");
        assert!(n >= min, "{file}: the golden holds entities");
    }
}
