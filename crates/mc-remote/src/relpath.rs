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
        })
    }
}

impl std::error::Error for RelPathError {}

/// A validated relative path: `/`-separated, no empty / `.` / `..` component, no NUL, no `\`, not absolute, at most 32
/// components and 1024 bytes. The empty string is the root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RelPath(String);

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
                _ => {}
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
        assert_eq!(RelPath::parse("..a/b..").unwrap().as_str(), "..a/b..", "only a whole .. component is refused");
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
