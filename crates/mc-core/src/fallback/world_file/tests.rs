use super::*;
use crate::fallback::{self, block_for, item_for, ItemFor, FLOOR_LEVEL, LEGACY_LEVEL, VANILLA_LEVEL};

fn lock() -> std::sync::MutexGuard<'static, ()> {
    fallback::ROWS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A file as a NEWER build would have written it: its whole table (so ids this build lacks, 3981 and item 2999, among them).
const FUTURE: &str = r#"{
  "format": 1, "compat": 40, "build": "9.9.9",
  "blocks": [
    {"id": 3981, "key": "future_pane", "since": 40, "to": 102, "meta": "zero"},
    {"id": 3982, "key": "future_log", "since": 41, "to": 17, "meta": [0,1,2,3,0,1,2,3,0,1,2,3,0,1,2,3]},
    {"id": 207, "key": "barrel", "since": 99, "to": 1, "meta": "zero"},
    {"id": 3983, "key": "bad_stand_in", "since": 40, "to": 500, "meta": "zero"},
    {"id": 7, "key": "vanilla_id", "since": 40, "to": 1, "meta": "zero"},
    {"id": "x", "key": "garbage_row"}
  ],
  "items": [
    {"id": 2999, "key": "future_ingot", "since": 40, "to": 265, "damage": "zero"},
    {"id": 2998, "key": "future_dust", "since": 40, "to": -1, "damage": "keep"}
  ]
}"#;

fn world_with(text: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("mcrs")).unwrap();
    std::fs::write(path(d.path()), text).unwrap();
    d
}

#[test]
fn the_current_table_round_trips_through_the_file() {
    let text = render(32, "1.2.3", &fallback::BLOCKS, &fallback::ITEMS);
    let f = parse(text.as_bytes()).unwrap();
    assert_eq!((f.compat, f.build.as_str()), (32, "1.2.3"));
    assert_eq!(f.blocks.len(), fallback::BLOCKS.len());
    assert_eq!(f.items.len(), fallback::ITEMS.len());
    for (a, b) in fallback::BLOCKS.iter().zip(&f.blocks) {
        assert_eq!((a.id, a.key, a.since, a.to), (b.id, b.key, b.since, b.to));
        for m in 0..16 {
            assert_eq!(a.meta.apply(m), b.meta.apply(m), "block {} meta {m}", a.id);
        }
    }
    for (a, b) in fallback::ITEMS.iter().zip(&f.items) {
        assert_eq!((a.id, a.key, a.since, a.to), (b.id, b.key, b.since, b.to));
        for m in 0..16 {
            assert_eq!(a.damage.apply(m), b.damage.apply(m), "item {} damage {m}", a.id);
        }
    }
    // writing is deterministic: the same rows give the same text
    assert_eq!(text, render(32, "1.2.3", &f.blocks, &f.items));
}

#[test]
fn write_then_read_and_a_second_write_changes_nothing() {
    let _g = lock();
    fallback::set_world_rows(Vec::new());
    fallback::set_world_item_rows(Vec::new());
    let d = tempfile::tempdir().unwrap();
    assert!(write(d.path(), 32, "t").unwrap());
    assert!(!write(d.path(), 32, "t").unwrap(), "an identical file is not rewritten");
    assert!(!path(d.path()).with_extension("json.tmp").exists());
    let f = read(d.path()).unwrap();
    assert_eq!((f.compat, f.blocks.len(), f.items.len()), (32, fallback::BLOCKS.len(), fallback::ITEMS.len()));
}

#[test]
fn an_older_build_uses_the_file_for_ids_it_lacks_and_its_own_table_for_the_rest() {
    let _g = lock();
    let d = world_with(FUTURE);
    install(d.path());
    // 3981: no row here, none registered: the file's stand-in (a pane), not bedrock; a client that knows it (level 40) gets the raw id
    assert_eq!(block_for(3981, 5, FLOOR_LEVEL), (102, 0));
    assert_eq!(block_for(3981, 5, 40), (3981, 5));
    assert_eq!(block_for(3982, 6, 40), (17, 2), "a stored meta table maps the damage");
    assert_eq!(block_for(3982, 6, 41), (3982, 6));
    // a bad stand-in (not a vanilla block) and a vanilla id are not taken; the placeholder stays bedrock
    assert_eq!(block_for(3983, 0, VANILLA_LEVEL), (fallback::PLACEHOLDER_STAND_IN, 0));
    assert_eq!(block_for(7, 0, VANILLA_LEVEL), (7, 0));
    // built-in wins: the file's "barrel -> stone since 99" is ignored
    assert!(fallback::world_row(207).is_none());
    assert_eq!(block_for(207, 4, VANILLA_LEVEL), (54, 4));
    // items: the same
    assert_eq!(item_for(2999, 7, FLOOR_LEVEL), ItemFor::As { id: 265, damage: 0, keep_tag: false });
    assert_eq!(item_for(2999, 7, 40), ItemFor::Same);
    assert_eq!(item_for(2998, 0, FLOOR_LEVEL), ItemFor::Hidden);
    assert_eq!(item_for(2997, 0, LEGACY_LEVEL), ItemFor::As { id: fallback::PLACEHOLDER_STAND_IN, damage: 0, keep_tag: false });
    // the server substitutes for clients up to the highest level the file declares
    assert!(fallback::sub_ceiling() >= 41);
    // opening a world without a file clears them
    let empty = tempfile::tempdir().unwrap();
    install(empty.path());
    assert_eq!(block_for(3981, 5, FLOOR_LEVEL), (3981, 5));
    assert_eq!(item_for(2999, 7, FLOOR_LEVEL), ItemFor::Same);
}

#[test]
fn a_save_by_an_older_build_keeps_the_declarations_it_does_not_know() {
    let _g = lock();
    let d = world_with(FUTURE);
    install(d.path());
    assert!(write(d.path(), 32, "old").unwrap());
    let f = read(d.path()).unwrap();
    assert_eq!((f.compat, f.build.as_str()), (32, "old"), "the writer's own version");
    let ids: Vec<i32> = f.blocks.iter().map(|r| r.id).collect();
    for id in [3981, 3982] {
        assert!(ids.contains(&id), "block {id} kept");
    }
    for r in fallback::BLOCKS.iter() {
        assert!(ids.contains(&r.id), "own block {} written", r.id);
    }
    assert_eq!(f.blocks.iter().filter(|r| r.id == 207).count(), 1);
    assert_eq!(f.blocks.iter().find(|r| r.id == 207).unwrap().to, 54, "own row, not the file's");
    assert!(f.items.iter().any(|r| r.id == 2999 && r.to == 265));
    // a newer build reading it again still sees the original declaration of 3981
    install(d.path());
    assert_eq!(block_for(3981, 0, FLOOR_LEVEL), (102, 0));
    fallback::set_world_rows(Vec::new());
    fallback::set_world_item_rows(Vec::new());
}

#[test]
fn a_missing_corrupt_or_newer_file_means_the_built_in_table_only() {
    let _g = lock();
    let bad: [&[u8]; 8] = [
        b"",
        b"not json at all",
        b"{\"format\": 1, \"blocks\": [",
        b"[1, 2, 3]",
        b"{\"blocks\": []}",
        b"{\"format\": \"one\"}",
        b"{\"format\": 2, \"blocks\": [{\"id\": 3981, \"key\": \"k\", \"since\": 40, \"to\": 102, \"meta\": \"zero\"}]}",
        &[0xFF, 0xFE, 0x00, 0x80],
    ];
    for b in bad {
        let d = world_with("");
        std::fs::write(path(d.path()), b).unwrap();
        assert!(read(d.path()).is_none(), "{:?}", String::from_utf8_lossy(b));
        install(d.path());
        assert_eq!(block_for(3981, 0, FLOOR_LEVEL), (3981, 0), "no row from a bad file");
        assert_eq!(block_for(200, 0, VANILLA_LEVEL), (98, 0), "the built-in table is intact");
        // and a save over it writes a good file, after keeping the bad bytes (SAVE-LOAD-FIX S9); a newer file is not replaced at all
        let newer = b.starts_with(b"{\"format\": 2");
        if newer {
            assert!(write(d.path(), 32, "t").is_err(), "a newer file is left as it is");
            assert_eq!(std::fs::read(path(d.path())).unwrap(), b);
            continue;
        }
        assert!(write(d.path(), 32, "t").unwrap());
        assert!(read(d.path()).is_some());
        if !b.is_empty() {
            assert_eq!(std::fs::read(path(d.path()).with_extension("json.corrupt")).unwrap(), b, "{:?}", String::from_utf8_lossy(b));
        }
    }
    // no file at all, and a directory where the file should be
    let d = tempfile::tempdir().unwrap();
    assert!(read(d.path()).is_none());
    std::fs::create_dir_all(path(d.path())).unwrap();
    assert!(read(d.path()).is_none());
    install(d.path());
    assert!(write(d.path(), 32, "t").is_err(), "an error is returned, not a panic");
    assert!(path(d.path()).is_dir(), "a file that cannot be read is not replaced");
}
