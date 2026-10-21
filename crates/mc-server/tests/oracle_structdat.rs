//! Differential test (STRUCTDAT; oracle/golden/worldstructdat.golden, ScenarioStructdat): the structure features' saved data.
//! A creative operator on seed 3 flies to a temple start and a stronghold start (made 8 chunks from the generated ring, not populated
//! yet); `SavedDataStorage.save()` at four moments writes `data/Mineshaft.dat`, `Village.dat`, `Stronghold.dat` and `Temple.dat`
//! (`StructureFeature.saveStructure` at a start's creation and after its population); at two of them the features forget their
//! starts and read the files back (`loadSavedData`: `StructureManager.getStartFromNbt` with every piece), then the operator flies
//! onto the starts, which are populated from the pieces read back. The dirty flags before each save, the files (gzip bytes) and the
//! starts of each feature in its map's order after a reload match the original's, and so do both connections and every entity.
//! `idcounts.dat` is there as soon as a map is made (`getNextCount`), long before a save.

mod common;
mod stage;

use common::Ticks;

use mc_core::nbt;
use mc_golden::Token;
use mc_jvm::JString;

const NAMES: [&str; 4] = ["Mineshaft", "Village", "Stronghold", "Temple"];

fn word(r: &mc_golden::Record, n: usize) -> String {
    let Token::Word(w) = &r.tokens[n] else { panic!("line {}: no word at {n}", r.line) };
    w.clone()
}

#[test]
fn structdat_matches_oracle() {
    let dir = std::env::temp_dir().join(format!("mc-structdat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary world folder");
    let (mut saves, mut reloads, mut files, mut idc) = (0, 0, 0, 0);
    let id_counts = dir.join("data").join("idcounts.dat");
    stage::run_stage_with("worldstructdat.golden", 380, "structdat", |run| run.server.world.id_counts_file = Some(id_counts.clone()), |run, t| {
        // (the probe records before its tick t + 1: the state after tick t)
        let tick = t + 1;
        // idcounts.dat when the maps were made, before any save
        if let Some(r) = run.records.at_tick(tick).find(|r| r.op == "idc") {
            let have = std::fs::read(&id_counts).unwrap_or_default();
            assert!(have == r.bytes(1), "tick {t}: idcounts.dat right after a map was made: have {have:?} want {:?}", r.bytes(1));
            idc += 1;
        }
        let Some(dirty) = run.records.at_tick(tick).find(|r| r.op == "sdirty").cloned() else { return };
        // the dirty flags before the save
        let want: Vec<(&str, bool)> = NAMES.iter().enumerate().map(|(k, n)| (*n, dirty.v(1 + k).z())).collect();
        let have = run.server.world.source.as_ref().expect("the chunk source").structure_dirty_flags();
        assert_eq!(have, want, "tick {t}: the features' dirty flags before the save");
        mc_server::host::save_structures(&mut run.server, &dir);
        let after = run.server.world.source.as_ref().expect("the chunk source").structure_dirty_flags();
        assert!(after.iter().all(|f| !f.1), "tick {t}: saved data is clean after the save: {after:?}");
        // the files written (the probe's world also holds villages.dat, written by the villages' storage)
        let names = run.records.at_tick(tick).find(|r| r.op == "snames").cloned().expect("snames");
        let original: Vec<String> = (1..names.tokens.len()).map(|k| word(&names, k)).filter(|n| NAMES.iter().any(|f| *n == format!("{f}.dat"))).collect();
        let mut written: Vec<String> = std::fs::read_dir(dir.join("data")).expect("the data folder").flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "idcounts.dat").collect();
        written.sort();
        assert_eq!(written, original, "tick {t}: the structure files in the data folder");
        for r in run.records.at_tick(tick).filter(|r| r.op == "sfile") {
            let name = word(r, 1);
            let raw = std::fs::read(dir.join("data").join(format!("{name}.dat"))).unwrap_or_else(|e| panic!("tick {t}: {name}.dat was not written: {e}"));
            let (have_nbt, want_nbt) = (nbt::read_compressed(&raw).expect("our file is gzip NBT"), nbt::read_compressed(r.bytes(2)).expect("the original's file is gzip NBT"));
            let (a, b) = (nbt::write_ref(&JString::from(""), &have_nbt.compound).expect("encodes"), nbt::write_ref(&JString::from(""), &want_nbt.compound).expect("encodes"));
            assert!(a == b, "tick {t}: {name}.dat differs:\n have {:?}\n want {:?}", have_nbt.compound, want_nbt.compound);
            assert!(raw == r.bytes(2), "tick {t}: {name}.dat holds the same NBT but its gzip bytes differ ({} / {} bytes)", raw.len(), r.bytes(2).len());
            files += 1;
        }
        saves += 1;
        // a reload: the features forget their starts and read the files
        if run.records.at_tick(tick).any(|r| r.op == "sstarts") {
            let source = run.server.world.source.as_mut().expect("the chunk source");
            source.unload_structure_data();
            mc_server::host::load_structures(&mut run.server, &dir);
            for r in run.records.at_tick(tick).filter(|r| r.op == "sstarts") {
                let name = word(r, 1);
                let want: Vec<(i32, i32)> = (0..(r.tokens.len() - 2) / 2).map(|k| (r.v(2 + 2 * k).i(), r.v(3 + 2 * k).i())).collect();
                let have = run.server.world.source.as_ref().expect("the chunk source").structure_start_order(&name);
                assert_eq!(have, want, "tick {t}: the {name} starts read back, in the map's order");
            }
            reloads += 1;
        }
    });
    eprintln!("structdat: {saves} saves, {files} files compared, {reloads} reloads, {idc} idcounts.dat reads");
    assert_eq!((saves, reloads, idc), (4, 2, 2));
    let _ = std::fs::remove_dir_all(&dir);
}
