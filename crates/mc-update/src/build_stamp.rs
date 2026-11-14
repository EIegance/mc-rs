//! WORLD-STAMP: the build that saved a world, and the warning when a world comes from a NEWER build (user 2026-11-13: "warn only", no
//! automatic backup). `level.dat` carries the version and commit of the build that saved it (`mcrsBuild`, `mcrsBuildCommit`; builds
//! without the tags, and vanilla, ignore them). The pure parts live here: the compare and the decision; reading and writing the tags is
//! `mc_core::level`, the prompt is the client's, the log line the server's.

/// The version of this build (`VERSION` at the repo root, e.g. `0.7.11`).
pub const VERSION: &str = env!("MC_STAMP_VERSION");
/// The commit this build was made from (informational; `unknown` without git).
pub const COMMIT: &str = env!("MC_STAMP_COMMIT");

/// The `level.dat` `Data` tag that holds the version of the build that saved the world.
pub const TAG_VERSION: &str = "mcrsBuild";
/// The `level.dat` `Data` tag that holds the commit of the build that saved the world.
pub const TAG_COMMIT: &str = "mcrsBuildCommit";

/// `MAJOR.MINOR.PATCH` as numbers; a missing minor or patch is 0, a pre-release suffix after the digits of a part is ignored. None when
/// the major part is not a number.
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    fn number(part: &str) -> Option<u32> {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let major = number(parts.next()?)?;
    let minor = parts.next().map_or(Some(0), number)?;
    let patch = parts.next().map_or(Some(0), number)?;
    Some((major, minor, patch))
}

/// What opening a world should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldCheck {
    /// No stamp, an unreadable one, the same or an older build, or the setting off: open without a word.
    Fine,
    /// The world was last saved by a newer build: warn. `version` is that build's, `commit` its commit (may be empty).
    Newer { version: String, commit: String },
}

/// The decision for a world stamped `stamp_version` (None: no tag) when `current` is the running build. `enabled` is the setting: off
/// never warns.
pub fn check(stamp_version: Option<&str>, stamp_commit: &str, current: &str, enabled: bool) -> WorldCheck {
    if !enabled {
        return WorldCheck::Fine;
    }
    let Some(v) = stamp_version else { return WorldCheck::Fine };
    match (parse_version(v), parse_version(current)) {
        (Some(world), Some(me)) if world > me => WorldCheck::Newer { version: v.trim().to_string(), commit: stamp_commit.trim().to_string() },
        _ => WorldCheck::Fine,
    }
}

/// [`check`] against this build.
pub fn check_this_build(stamp_version: Option<&str>, stamp_commit: &str, enabled: bool) -> WorldCheck {
    check(stamp_version, stamp_commit, VERSION, enabled)
}

/// The one-line text of the warning (the server's log line; the client's screen splits it in two).
pub fn warning_text(version: &str) -> String {
    format!("This world was last played in a newer version ({version}). Opening it in this version may damage it.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_compare_as_numbers() {
        assert_eq!(parse_version("0.7.11"), Some((0, 7, 11)));
        assert_eq!(parse_version(" v1.2\n"), Some((1, 2, 0)));
        assert_eq!(parse_version("3"), Some((3, 0, 0)));
        assert_eq!(parse_version("0.7.11-alpha"), Some((0, 7, 11)));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("abc"), None);
        assert!(parse_version("0.7.10") < parse_version("0.7.11"));
        assert!(parse_version("0.7.9") < parse_version("0.7.10"), "numbers, not text");
        assert!(parse_version("0.10.0") > parse_version("0.9.99"));
    }

    #[test]
    fn only_a_newer_stamp_warns() {
        let newer = WorldCheck::Newer { version: "0.7.12".into(), commit: "abcd1234".into() };
        assert_eq!(check(Some("0.7.12"), "abcd1234", "0.7.11", true), newer);
        assert_eq!(check(Some("0.8.0"), "", "0.7.11", true), WorldCheck::Newer { version: "0.8.0".into(), commit: String::new() });
        for same_or_older in ["0.7.11", "0.7.10", "0.6.99"] {
            assert_eq!(check(Some(same_or_older), "x", "0.7.11", true), WorldCheck::Fine, "{same_or_older}");
        }
    }

    #[test]
    fn a_missing_garbled_or_disabled_stamp_never_warns() {
        assert_eq!(check(None, "", "0.7.11", true), WorldCheck::Fine);
        assert_eq!(check(Some("garbage"), "", "0.7.11", true), WorldCheck::Fine);
        assert_eq!(check(Some("99.0.0"), "", "garbage", true), WorldCheck::Fine);
        assert_eq!(check(Some("99.0.0"), "", "0.7.11", false), WorldCheck::Fine, "the setting off");
    }

    #[test]
    fn this_build_has_a_version() {
        assert!(parse_version(VERSION).is_some(), "{VERSION}");
        assert_eq!(check_this_build(Some(VERSION), COMMIT, true), WorldCheck::Fine);
        assert!(warning_text("0.9.0").contains("newer version (0.9.0)"));
    }
}
