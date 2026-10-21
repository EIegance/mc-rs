//! STRUCTDAT: the structure starts the original wrote (`StructureStart.toNbt`, struct*.golden and worldnether.golden, every start
//! of the 81 x 81 chunk grids: all five kinds, every piece class that grid makes) are read back by the port
//! (`StructureManager.getStartFromNbt`: `StructureStart::from_nbt`) and written again to the same bytes, and loaded through
//! `StructureFeature::load_saved_data` (`SavedFeatureData.readNbt` + `loadSavedData`) as the starts of the feature.

use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::structure::{StartKind, StructureFeature, StructureStart};
use mc_golden::{load, Token};
use mc_jvm::JString;

fn bytes_of(c: &NbtCompound) -> Vec<u8> {
    nbt::write_ref(&JString::from(""), c).expect("encodes")
}

/// Every `structstart` of the golden (of `name`, or any when None): read back, written again, loaded into a feature.
fn round_trip(file: &str, name: Option<&str>, kind: StartKind) -> usize {
    let records = load(file);
    let mut features = NbtCompound::new();
    let mut n = 0;
    let mut piece_ids = std::collections::BTreeSet::new();
    for r in records.iter().filter(|r| r.op == "structstart") {
        if let Some(name) = name {
            if !matches!(&r.tokens[0], Token::Word(w) if w == name) {
                continue;
            }
        }
        let (cx, cz) = (r.v(1).i(), r.v(2).i());
        let golden = nbt::read(r.bytes(3)).expect("start nbt").compound;
        if let Some(Nbt::List(l)) = golden.get("Children") {
            for e in &l.elements {
                if let Nbt::Compound(c) = e {
                    piece_ids.insert(c.get_string("id").map(|s| s.to_string_lossy()).unwrap_or_default());
                }
            }
        }
        let start = StructureStart::from_nbt(&golden);
        assert_eq!((start.chunk_x, start.chunk_z, start.kind), (cx, cz, kind), "{file}: the start read back");
        let again = start.to_nbt(cx, cz);
        assert!(bytes_of(&again) == r.bytes(3), "{file}: the start at {cx},{cz} written again differs:\n  have {again:?}\n  want {golden:?}");
        features.put(format!("[{cx},{cz}]").as_str(), Nbt::Compound(golden));
        n += 1;
    }
    if n == 0 {
        eprintln!("{file}: no {kind:?} starts");
        return 0;
    }
    // SavedFeatureData.readNbt / loadSavedData: all of them are the feature's starts
    let mut data = NbtCompound::new();
    data.put("Features", Nbt::Compound(features));
    let mut feature = StructureFeature::new(kind);
    feature.load_saved_data(&data);
    assert_eq!(feature.in_map_order().len(), n, "{file}: loaded starts");
    assert!(!feature.is_dirty(), "loading does not make the data dirty");
    // saving it back: the same Features compound
    assert!(bytes_of(&feature.saved_data_nbt()) == bytes_of(&data), "{file}: the saved data of a loaded feature");
    eprintln!("{file} {kind:?}: {n} starts read back and written again identically; piece ids {piece_ids:?}");
    n
}

#[test]
fn mineshaft_starts_round_trip() {
    let n = round_trip("structdefault.golden", Some("Mineshaft"), StartKind::Mineshaft) + round_trip("structlarge.golden", Some("Mineshaft"), StartKind::Mineshaft);
    assert!(n > 0, "no Mineshaft starts in either golden");
}

#[test]
fn stronghold_starts_round_trip() {
    let n = round_trip("structdefault.golden", Some("Stronghold"), StartKind::Stronghold) + round_trip("structlarge.golden", Some("Stronghold"), StartKind::Stronghold);
    assert!(n > 0, "no Stronghold starts in either golden");
}

#[test]
fn temple_starts_round_trip() {
    let n = round_trip("structdefault.golden", Some("Temple"), StartKind::Temple) + round_trip("structlarge.golden", Some("Temple"), StartKind::Temple);
    assert!(n > 0, "no Temple starts in either golden");
}

#[test]
fn village_starts_round_trip() {
    let n = round_trip("structdefault.golden", Some("Village"), StartKind::Village) + round_trip("structlarge.golden", Some("Village"), StartKind::Village);
    assert!(n > 0, "no Village starts in either golden");
}

#[test]
fn fortress_starts_round_trip() {
    assert!(round_trip("worldnether.golden", None, StartKind::Fortress) > 0);
}
