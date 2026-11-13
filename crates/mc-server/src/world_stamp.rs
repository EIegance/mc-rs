//! WORLD-STAMP (user 2026-11-13, "warn only"): the world folder's level.dat names the build that saved it; opening a world saved by a NEWER build
//! warns (the dedicated server's log, the single-player screen) and never backs anything up. The stamp is written by `host::write_world`.
//! The compare is `mc_update::build_stamp`; this is the file side shared by the server start and the client's world list.

use mc_update::build_stamp::{self, WorldCheck};
use std::path::Path;

/// The decision for the world folder `dir` (`level.dat`, else `level.dat_old`) against this build; `Fine` when the setting is off, the files are
/// missing or unreadable, or the world has no stamp.
pub fn newer_world_check(dir: &Path, enabled: bool) -> WorldCheck {
    newer_world_check_for(dir, build_stamp::VERSION, enabled)
}

/// [`newer_world_check`] for another running version (the tests').
pub fn newer_world_check_for(dir: &Path, current: &str, enabled: bool) -> WorldCheck {
    if !enabled {
        return WorldCheck::Fine;
    }
    for name in ["level.dat", "level.dat_old"] {
        let Ok(bytes) = std::fs::read(dir.join(name)) else { continue };
        if let Some((version, commit)) = mc_core::level::read_build_stamp(&bytes) {
            return build_stamp::check(Some(&version), &commit, current, true);
        }
    }
    WorldCheck::Fine
}

/// What the dedicated server does at the start: `Ok(Some(line))` logs the warning and goes on, `Ok(None)` is silent, `Err(line)` refuses
/// (`refuse-newer-world` is on and the world is from a newer build). `warn` is `world-newer-warning`.
pub fn server_start_gate(dir: &Path, warn: bool, refuse: bool) -> Result<Option<String>, String> {
    server_start_gate_for(dir, build_stamp::VERSION, warn, refuse)
}

/// [`server_start_gate`] for another running version (the tests').
pub fn server_start_gate_for(dir: &Path, current: &str, warn: bool, refuse: bool) -> Result<Option<String>, String> {
    match newer_world_check_for(dir, current, warn) {
        WorldCheck::Fine => Ok(None),
        WorldCheck::Newer { version, commit } => {
            let at = if commit.is_empty() { String::new() } else { format!(" (commit {commit})") };
            let line = format!("{} The world was saved by build {version}{at}; this server is {current}. Back the world up first.", build_stamp::warning_text(&version));
            if refuse {
                Err(format!("{line} Refusing to start: refuse-newer-world=true."))
            } else {
                Ok(Some(line))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::nbt::{self, Nbt, NamedCompound, NbtCompound};

    fn world(name: &str, stamp: Option<(&str, &str)>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-world-stamp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut data = NbtCompound::new();
        data.put("RandomSeed", Nbt::Long(1));
        if let Some((v, c)) = stamp {
            mc_core::level::put_build_stamp(&mut data, v, c);
        }
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(data));
        let raw = nbt::write(&NamedCompound { name: mc_jvm::JString::new(), compound: root }).unwrap();
        std::fs::write(dir.join("level.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
        dir
    }

    #[test]
    fn a_newer_world_warns_an_older_equal_or_unstamped_one_does_not() {
        let newer = world("newer", Some(("0.7.12", "abcd1234")));
        assert_eq!(newer_world_check_for(&newer, "0.7.11", true), WorldCheck::Newer { version: "0.7.12".into(), commit: "abcd1234".into() });
        assert_eq!(newer_world_check_for(&newer, "0.7.12", true), WorldCheck::Fine);
        assert_eq!(newer_world_check_for(&newer, "0.7.11", false), WorldCheck::Fine, "the setting off");
        let old = world("old", Some(("0.7.3", "x")));
        assert_eq!(newer_world_check_for(&old, "0.7.11", true), WorldCheck::Fine);
        let none = world("none", None);
        assert_eq!(newer_world_check_for(&none, "0.7.11", true), WorldCheck::Fine);
        for d in [newer, old, none] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_missing_world_folder_or_file_is_fine() {
        let nothing = std::env::temp_dir().join(format!("mc-world-stamp-missing-{}", std::process::id()));
        assert_eq!(newer_world_check_for(&nothing, "0.7.11", true), WorldCheck::Fine);
        assert_eq!(server_start_gate_for(&nothing, "0.7.11", true, true), Ok(None));
    }

    #[test]
    fn level_dat_old_is_read_when_level_dat_has_no_stamp() {
        let dir = world("old-file", None);
        std::fs::rename(dir.join("level.dat"), dir.join("level.dat_old")).unwrap();
        // the stamped file moved to _old; a plain level.dat without a stamp beside it
        let stamped = world("old-file-src", Some(("0.8.0", "")));
        std::fs::copy(stamped.join("level.dat"), dir.join("level.dat_old")).unwrap();
        assert_eq!(newer_world_check_for(&dir, "0.7.11", true), WorldCheck::Newer { version: "0.8.0".into(), commit: String::new() });
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(stamped);
    }

    #[test]
    fn the_server_logs_by_default_and_refuses_only_when_told() {
        let dir = world("gate", Some(("0.9.0", "cafe0000")));
        let logged = server_start_gate_for(&dir, "0.7.11", true, false).unwrap().expect("a warning line");
        assert!(logged.contains("newer version (0.9.0)") && logged.contains("cafe0000") && logged.contains("0.7.11"), "{logged}");
        let refused = server_start_gate_for(&dir, "0.7.11", true, true).unwrap_err();
        assert!(refused.contains("refuse-newer-world"), "{refused}");
        // the warning off: silent, and refusing needs the warning (a world nobody checks is never refused)
        assert_eq!(server_start_gate_for(&dir, "0.7.11", false, true), Ok(None));
        assert_eq!(server_start_gate_for(&dir, "0.9.0", true, true), Ok(None), "the same build");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_save_with_the_stamp_on_writes_it_and_off_writes_the_vanilla_file() {
        // the file a save writes: `World::level_dat_stamped`
        let w = mc_core::world::World::new(true);
        let level = mc_core::level::NewLevel {
            seed: 1,
            generator_name: "default".into(),
            generator_options: String::new(),
            game_type: 0,
            map_features: true,
            spawn: (0, 64, 0),
            level_name: "w".into(),
            hardcore: false,
            allow_commands: false,
            last_played: 0,
            size_on_disk: 0,
        };
        let on = w.level_dat_stamped(&level, None, Some((build_stamp::VERSION, build_stamp::COMMIT)));
        assert_eq!(mc_core::level::read_build_stamp(&on), Some((build_stamp::VERSION.to_string(), build_stamp::COMMIT.to_string())));
        let off = w.level_dat_stamped(&level, None, None);
        assert_eq!(mc_core::level::read_build_stamp(&off), None);
        assert_eq!(off, w.level_dat_with_player(&level, None), "off is the vanilla bytes");
    }
}
