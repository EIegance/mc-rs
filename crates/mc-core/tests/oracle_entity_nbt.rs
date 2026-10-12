//! Differential test: every saved entity of the original (oracle/golden/worldentitynbt.golden: ticked pigs, cows,
//! sheep, chickens, zombies, skeletons, creepers, spiders, bats, squids, items, TNT, arrows, snowballs) is read into the
//! port's entity and written back: the bytes are the original's.

use mc_core::nbt;
use mc_core::world::World;
use mc_golden::load;
use mc_jvm::JString;

#[test]
fn entity_nbt_round_trips_like_the_original() {
    let records = load("worldentitynbt.golden");
    let mut world = World::new(true);
    let (mut checked, mut kinds) = (0, std::collections::BTreeSet::new());
    let mut bad = Vec::new();
    for r in records.iter().filter(|r| r.op == "entnbt") {
        let bytes = r.bytes(3);
        let original = r.bytes(2);
        let root = nbt::read(original).expect("entity nbt");
        let id = root.compound.get_string("id").map(|s| s.to_string()).unwrap_or_default();
        kinds.insert(id.clone());
        let Some(e) = world.read_entity(&root.compound) else {
            bad.push(format!("phase {} #{}: {id}: not read", r.v(0).i(), r.v(1).i()));
            continue;
        };
        let out = mc_core::entity_nbt::write_entity(&e).expect("a written entity");
        let ours = nbt::write_ref(&JString::from(""), &out).expect("encodes");
        checked += 1;
        if ours != bytes {
            let want = nbt::read(bytes).unwrap().compound;
            let mut diff = Vec::new();
            for (k, v) in want.iter() {
                match out.get_j(k) {
                    None => diff.push(format!("missing {k}")),
                    Some(o) if format!("{o:?}") != format!("{v:?}") => diff.push(format!("{k}: want {v:?} have {o:?}")),
                    _ => {}
                }
            }
            for (k, _) in out.iter() {
                if want.get_j(k).is_none() {
                    diff.push(format!("extra {k}"));
                }
            }
            bad.push(format!("phase {} #{}: {id}: {}", r.v(0).i(), r.v(1).i(), diff.join("; ")));
        }
    }
    eprintln!("entity nbt: {checked} entities of {kinds:?} round-tripped");
    for b in bad.iter().take(12) {
        eprintln!("{b}");
    }
    assert!(bad.is_empty(), "{} entities differ", bad.len());
}
