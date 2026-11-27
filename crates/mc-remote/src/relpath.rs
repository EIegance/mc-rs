//! `RelPath`: the only path type that crosses the wire (plan section 2, "Path safety"). Shared by both sides so the Manager
//! never builds a request the agent would refuse and the agent never trusts the Manager's check.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const MAX_COMPONENTS: usize = 32;
pub const MAX_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelPathError {
    TooLong,
    TooDeep,
    Nul,
    Backslash,
    Absolute,
    EmptyComponent,
    DotComponent,
    DotDotComponent,
    /// A `:` (drive letter `C:x`, NTFS stream `a:b`).
    Colon,
    /// A character Windows refuses in a file name: control characters and `<>"|?*`.
    WindowsChar,
    /// A Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`, ...), with or without an extension.
    ReservedName,
    /// A component that ends in `.` or a space (Windows drops it: `.. ` becomes `..`).
    TrailingDotOrSpace,
}

impl fmt::Display for RelPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RelPathError::TooLong => "path longer than 1024 bytes",
            RelPathError::TooDeep => "path deeper than 32 components",
            RelPathError::Nul => "path contains NUL",
            RelPathError::Backslash => "path contains a backslash",
            RelPathError::Absolute => "path is absolute",
            RelPathError::EmptyComponent => "path has an empty component",
            RelPathError::DotComponent => "path has a . component",
            RelPathError::DotDotComponent => "path has a .. component",
            RelPathError::Colon => "path component contains a colon (drive letter or stream name on Windows)",
            RelPathError::WindowsChar => "path contains a character Windows does not allow in file names",
            RelPathError::ReservedName => "path component is a Windows device name",
            RelPathError::TrailingDotOrSpace => "path component ends in a dot or a space",
        })
    }
}

impl std::error::Error for RelPathError {}

/// A validated relative path: `/`-separated, no empty / `.` / `..` component, no NUL, no `\`, not absolute, at most 32
/// components and 1024 bytes. The empty string is the root. It is also safe to turn into a Windows path (the Manager does,
/// for downloads and backups): no `:` (drive-relative `C:x`, NTFS streams), no control character or `<>"|?*`, no device
/// name (`CON`, `NUL.txt`, `COM1`, ...), no component ending in `.` or a space.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RelPath(String);

/// The Windows rules of one component (it is not empty, `.` or `..` here).
fn check_windows_component(c: &str) -> Result<(), RelPathError> {
    if c.contains(':') {
        return Err(RelPathError::Colon);
    }
    if c.chars().any(|ch| ch.is_control() || matches!(ch, '<' | '>' | '"' | '|' | '?' | '*')) {
        return Err(RelPathError::WindowsChar);
    }
    if c.ends_with('.') || c.ends_with(' ') {
        return Err(RelPathError::TrailingDotOrSpace);
    }
    // The device name is what comes before the first dot, ignoring trailing spaces (`CON .txt` is CON).
    let stem = c.split('.').next().unwrap_or(c).trim_end_matches(' ').to_uppercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|n| matches!(n.chars().collect::<Vec<_>>().as_slice(), ['1'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}']));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT") {
        return Err(RelPathError::ReservedName);
    }
    Ok(())
}

impl RelPath {
    pub fn root() -> RelPath {
        RelPath(String::new())
    }

    pub fn parse(s: &str) -> Result<RelPath, RelPathError> {
        if s.len() > MAX_BYTES {
            return Err(RelPathError::TooLong);
        }
        if s.contains('\0') {
            return Err(RelPathError::Nul);
        }
        if s.contains('\\') {
            return Err(RelPathError::Backslash);
        }
        if s.is_empty() {
            return Ok(RelPath(String::new()));
        }
        if s.starts_with('/') {
            return Err(RelPathError::Absolute);
        }
        let mut n = 0;
        for c in s.split('/') {
            match c {
                "" => return Err(RelPathError::EmptyComponent),
                "." => return Err(RelPathError::DotComponent),
                ".." => return Err(RelPathError::DotDotComponent),
                _ => check_windows_component(c)?,
            }
            n += 1;
        }
        if n > MAX_COMPONENTS {
            return Err(RelPathError::TooDeep);
        }
        Ok(RelPath(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The components, in order (none for the root).
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|c| !c.is_empty())
    }

    /// `self/name`, validated as a whole (`name` may itself hold `/`).
    pub fn join(&self, name: &str) -> Result<RelPath, RelPathError> {
        let s = if self.0.is_empty() { name.to_owned() } else { format!("{}/{}", self.0, name) };
        RelPath::parse(&s)
    }

    pub fn parent(&self) -> Option<RelPath> {
        if self.0.is_empty() {
            return None;
        }
        Some(RelPath(match self.0.rfind('/') {
            Some(i) => self.0[..i].to_owned(),
            None => String::new(),
        }))
    }

    pub fn file_name(&self) -> Option<&str> {
        self.components().last()
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for RelPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RelPath {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<RelPath, D::Error> {
        let s = String::deserialize(d)?;
        RelPath::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_paths() {
        assert!(RelPath::parse("").unwrap().is_root());
        assert_eq!(RelPath::parse("world/region/r.0.0.mca").unwrap().components().count(), 3);
        assert_eq!(RelPath::parse("a b/c\u{e9}").unwrap().as_str(), "a b/c\u{e9}");
        assert_eq!(RelPath::parse("..a/b").unwrap().as_str(), "..a/b", "only a whole .. component is refused");
        assert!(RelPath::parse("comx/lpt10/console/nul_x/a.b.c/CON-1.txt/.hidden/COM0").is_ok(), "near misses are fine");
    }

    #[test]
    fn rejects_dotdot_absolute_backslash_nul() {
        assert_eq!(RelPath::parse(".."), Err(RelPathError::DotDotComponent));
        assert_eq!(RelPath::parse("a/../b"), Err(RelPathError::DotDotComponent));
        assert_eq!(RelPath::parse("a/.."), Err(RelPathError::DotDotComponent));
        assert_eq!(RelPath::parse("/etc/passwd"), Err(RelPathError::Absolute));
        assert_eq!(RelPath::parse("/"), Err(RelPathError::Absolute));
        assert_eq!(RelPath::parse("a\\b"), Err(RelPathError::Backslash));
        assert_eq!(RelPath::parse("..\\x"), Err(RelPathError::Backslash));
        assert_eq!(RelPath::parse("a\0b"), Err(RelPathError::Nul));
        assert_eq!(RelPath::parse("\0"), Err(RelPathError::Nul));
        assert_eq!(RelPath::parse("."), Err(RelPathError::DotComponent));
        assert_eq!(RelPath::parse("a/./b"), Err(RelPathError::DotComponent));
        assert_eq!(RelPath::parse("a//b"), Err(RelPathError::EmptyComponent));
        assert_eq!(RelPath::parse("a/"), Err(RelPathError::EmptyComponent));
    }

    #[test]
    fn rejects_what_a_windows_manager_cannot_map_safely() {
        for (p, want) in [
            ("C:x", RelPathError::Colon),
            ("a/C:/b", RelPathError::Colon),
            ("c:", RelPathError::Colon),
            ("file.txt:stream", RelPathError::Colon),
            ("a:b", RelPathError::Colon),
            ("CON", RelPathError::ReservedName),
            ("con", RelPathError::ReservedName),
            ("a/NUL.txt", RelPathError::ReservedName),
            ("PRN.tar.gz", RelPathError::ReservedName),
            ("AUX", RelPathError::ReservedName),
            ("COM1", RelPathError::ReservedName),
            ("x/com9.log", RelPathError::ReservedName),
            ("LPT1", RelPathError::ReservedName),
            ("lpt9.txt", RelPathError::ReservedName),
            ("CON .txt", RelPathError::ReservedName),
            ("COM\u{b9}", RelPathError::ReservedName),
            ("a.", RelPathError::TrailingDotOrSpace),
            ("a/b ", RelPathError::TrailingDotOrSpace),
            ("a/... ", RelPathError::TrailingDotOrSpace),
            ("a/b../c", RelPathError::TrailingDotOrSpace),
            ("a/b*", RelPathError::WindowsChar),
            ("a?b", RelPathError::WindowsChar),
            ("a|b", RelPathError::WindowsChar),
            ("a\"b", RelPathError::WindowsChar),
            ("a<b>", RelPathError::WindowsChar),
            ("a\nb", RelPathError::WindowsChar),
        ] {
            assert_eq!(RelPath::parse(p), Err(want), "{p:?}");
        }
        assert!(serde_json::from_str::<RelPath>("\"C:x\"").is_err(), "deserialising refuses them too");
        assert!(RelPath::root().join("NUL").is_err(), "join validates the whole path");
        for ok in ["world/region/r.0.0.mca", "server.properties", "logs/latest.log", "mods/a b.jar", "w/level (1).dat", "COM", "LPT", "a.b", "CONSOLE", "NULL", "AUXILIARY.txt"] {
            assert!(RelPath::parse(ok).is_ok(), "{ok:?}");
        }
    }

    #[test]
    fn rejects_too_long_and_too_deep() {
        let deep = vec!["a"; 32].join("/");
        assert!(RelPath::parse(&deep).is_ok());
        let deeper = vec!["a"; 33].join("/");
        assert_eq!(RelPath::parse(&deeper), Err(RelPathError::TooDeep));
        assert!(RelPath::parse(&"a".repeat(1024)).is_ok());
        assert_eq!(RelPath::parse(&"a".repeat(1025)), Err(RelPathError::TooLong));
    }

    #[test]
    fn join_parent_and_serde() {
        let p = RelPath::root().join("world").unwrap().join("level.dat").unwrap();
        assert_eq!(p.as_str(), "world/level.dat");
        assert_eq!(p.parent().unwrap().as_str(), "world");
        assert_eq!(p.parent().unwrap().parent().unwrap(), RelPath::root());
        assert_eq!(RelPath::root().parent(), None);
        assert_eq!(p.file_name(), Some("level.dat"));
        assert!(p.join("..").is_err());
        assert!(p.join("a\\b").is_err());
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(j, "\"world/level.dat\"");
        assert_eq!(serde_json::from_str::<RelPath>(&j).unwrap(), p);
        assert!(serde_json::from_str::<RelPath>("\"../x\"").is_err(), "deserialising validates");
    }
}
