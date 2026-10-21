//! Differential test (COV3e; oracle/golden/worldcov3e.golden, ScenarioCov3e): a map's holder far from the map and the data files of
//! maps. An operator in creative flight holds a scale 0 map (made at the spawn) while he teleports 100 to 300 blocks off its centre on
//! one axis and on both (the far marker, type 6, clamped to the border in every corner), 400 blocks east (beyond 320 pixels: the marker
//! is removed) and back; `SavedDataStorage.save()` at four moments (what `save-all` does for the data files): the dirty maps go to
//! `data/map_N.dat` (the file's NBT after gunzip) and the id counter to `idcounts.dat`, compared with the files the port's `save_maps`
//! writes; then an eye of ender thrown in the chunk that holds the start of the nearest stronghold
//! (`StructureFeature.findNearestPosition` takes the first piece's `getCenterPos()`: the portal room's), and once more after the features reread their files (a loaded start has no portal room: its own box). Both connections and every entity's state match the
//! original's.

mod common;
mod stage;

use mc_core::nbt;
use mc_jvm::JString;

#[test]
fn cov3e_matches_oracle() {
    let dir = std::env::temp_dir().join(format!("mc-cov3e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary world folder");
    let mut saves = 0;
    let id_counts = dir.join("data").join("idcounts.dat");
    stage::run_stage_with("worldcov3e.golden", 440, "cov3e", |run| run.server.world.id_counts_file = Some(id_counts.clone()), |run, t| {
        // (the probe records before its tick t + 1: the state after tick t)
        let tick = t + 1;
        // the nearest stronghold, asked where the operator stands (`strong`, `strong2`: ScenarioCov3e at 292 and 331)
        if tick == 401 {
            // the features forget their starts and read the files: a reloaded stronghold start has no portal room
            run.server.world.source.as_mut().expect("the chunk source").unload_structure_data();
            mc_server::host::load_structures(&mut run.server, &dir);
        }
        if tick == 205 || tick == 292 || tick == 402 {
            // every start of the stronghold feature, in the map's order (`sstart`)
            type Start = (i32, i32, bool, (i32, i32, i32));
            let want: Vec<Start> =
                run.records.iter().filter(|r| r.op == "sstart" && r.v(0).i() == tick).map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).z(), (r.v(4).i(), r.v(5).i(), r.v(6).i()))).collect();
            let have = run.server.world.stronghold_start_pieces();
            for (cx, cz, _, _, pieces) in &have {
                let want_pieces: Vec<(String, [i32; 6])> = run
                    .records
                    .iter()
                    .filter(|r| r.op == "spiece" && r.v(0).i() == tick && r.v(1).i() == *cx && r.v(2).i() == *cz)
                    .map(|r| {
                        let mc_golden::Token::Word(id) = &r.tokens[4] else { panic!("line {}: no piece id", r.line) };
                        (id.clone(), [r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i(), r.v(10).i()])
                    })
                    .collect();
                if *pieces != want_pieces {
                    let k = pieces.iter().zip(&want_pieces).position(|(a, b)| a != b).unwrap_or(pieces.len().min(want_pieces.len()));
                    eprintln!("start {cx},{cz}: {} pieces here, {} there; first difference at {k}: {:?} / {:?}", pieces.len(), want_pieces.len(), pieces.get(k), want_pieces.get(k));
                }
            }
            assert_eq!(have.iter().map(|h| (h.0, h.1, h.2, h.3)).collect::<Vec<_>>(), want, "tick {t}: the starts of the stronghold feature");
        }
        for (op, at) in [("strong", 292), ("strong2", 331), ("strong3", 404)] {
            if tick == at {
                let r = run.records.iter().find(|r| r.op == op).cloned().expect("a stronghold record");
                let p = stage::player_mut(run);
                let (x, y, z) = (p.base.x as i32, p.base.y as i32, p.base.z as i32);
                let have = run.server.world.find_nearest_stronghold(x, y, z);
                assert_eq!(have, Some((r.v(0).i(), r.v(1).i(), r.v(2).i())), "tick {t}: the nearest stronghold from {x},{y},{z} ({op})");
            }
        }
        let Some(dirty) = run.records.iter().find(|r| r.op == "mapdirty" && r.v(0).i() == tick).cloned() else { return };
        let dirty2 = run.records.iter().find(|r| r.op == "mapdirty2" && r.v(0).i() == tick).cloned().expect("mapdirty2");
        let flags = |r: &mc_golden::Record| -> Vec<(i32, bool)> { (0..(r.tokens.len() - 1) / 2).map(|k| (r.v(1 + 2 * k).i(), r.v(2 + 2 * k).z())).collect() };
        let have: Vec<(i32, bool)> = run.server.world.maps.iter().map(|(id, m)| (*id, m.dirty)).collect();
        assert_eq!(have, flags(&dirty), "tick {t}: the maps and their dirty flags before the save");
        mc_server::host::save_structures(&mut run.server, &dir);
        mc_server::host::save_maps(&mut run.server, &dir);
        let have: Vec<(i32, bool)> = run.server.world.maps.iter().map(|(id, m)| (*id, m.dirty)).collect();
        assert_eq!(have, flags(&dirty2), "tick {t}: the maps' dirty flags after the save");
        let data = dir.join("data");
        let mut files = 0;
        for r in run.records.iter().filter(|r| r.op == "dfile" && r.v(1).i() == tick) {
            let mc_golden::Token::Word(name) = &r.tokens[0] else { panic!("line {}: no file name", r.line) };
            let raw = std::fs::read(data.join(name)).unwrap_or_else(|e| panic!("tick {t}: {name} was not written: {e}"));
            let have = if name == "idcounts.dat" {
                raw
            } else {
                let root = nbt::read_compressed(&raw).unwrap_or_else(|e| panic!("tick {t}: {name} is not gzip NBT: {e:?}"));
                nbt::write_ref(&JString::from(""), &root.compound).expect("encodes")
            };
            assert!(have == r.bytes(2), "tick {t}: {name} differs: want {:?} have {:?}", nbt::read(r.bytes(2)).map(|n| n.compound), nbt::read(&have).map(|n| n.compound));
            files += 1;
        }
        let names = run.records.iter().find(|r| r.op == "dnames" && r.v(0).i() == tick).expect("dnames");
        let mut written: Vec<String> = std::fs::read_dir(&data).expect("the data folder").flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        written.sort();
        let original: Vec<String> = names.tokens[1..].iter().map(|k| if let mc_golden::Token::Word(w) = k { w.clone() } else { String::new() }).collect();
        eprintln!("cov3e tick {t}: {files} data files compared; the data folder holds {written:?}, the original's {original:?}");
        assert!(files >= 2, "tick {t}: map files and idcounts");
        saves += 1;
    });
    assert_eq!(saves, 4, "the four saves");
    let _ = std::fs::remove_dir_all(&dir);
}
