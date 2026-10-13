//! Differential test (D150): the villagers of the trade suite (oracle/golden/worldtrade.golden, ScenarioTrade: a farmer
//! and a blacksmith after many trades, with offers, riches and levelled-up offers) as the original saved them are read
//! into the port's entity and written back: the bytes are those the original wrote after reading them itself.

use mc_core::nbt;
use mc_core::world::World;
use mc_golden::load;
use mc_jvm::JString;

#[test]
fn villager_nbt_round_trips_like_the_original() {
    let records = load("worldtrade.golden");
    let mut world = World::new(true);
    let mut checked = 0;
    let mut bad = Vec::new();
    for r in records.iter().filter(|r| r.op == "entnbt") {
        let want = r.bytes(3);
        let original = r.bytes(2);
        let root = nbt::read(original).expect("entity nbt");
        let id = root.compound.get_string("id").map(|s| s.to_string()).unwrap_or_default();
        assert_eq!(id, "Villager");
        let Some(e) = world.read_entity(&root.compound) else {
            bad.push(format!("#{}: not read", r.v(1).i()));
            continue;
        };
        let out = mc_core::entity_nbt::write_entity(&e).expect("a written entity");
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
            bad.push(format!("#{}: {}", r.v(1).i(), diff.join("; ")));
        }
    }
    eprintln!("villager nbt: {checked} villagers round-tripped");
    assert!(checked >= 2, "the golden holds villagers");
    for b in bad.iter().take(12) {
        eprintln!("{b}");
    }
    assert!(bad.is_empty(), "{} villagers differ", bad.len());
}
