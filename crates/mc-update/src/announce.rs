//! The server's announcement, carried by the server-list answer (the `0xFF` kick of the `0xFE` ping): after the six fields of the 1.6 answer
//! (`§1`, protocol, game version, motd, online, max) the server appends, each after a NUL, `MCRSU1`, its compat, the bundle's version, the
//! bundle's size in bytes and its sha256 (hex). A vanilla client reads the first six fields and ignores the rest, so the ping stays valid for
//! every client. The announcement is **not trusted**: it only tells the multiplayer screen what to show and the downloader what to ask for;
//! the bundle itself is checked against the owner's signature.

use crate::sha::{hex, unhex32};
use crate::MAX_BUNDLE_BYTES;

/// The marker field (the format's version is in it).
pub const MARK: &str = "MCRSU1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announce {
    /// The server's compat: a client below it is offered the update.
    pub compat: u32,
    /// The bundle's version string (display only).
    pub version: String,
    /// The bundle file's size in bytes.
    pub size: u64,
    /// The sha256 of the bundle file.
    pub sha256: [u8; 32],
}

/// A version string made safe to show and to put in the answer: letters, digits and `. _ + -`, at most 20.
pub fn clean_version(v: &str) -> String {
    v.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-')).take(20).collect()
}

impl Announce {
    /// What the server appends to the answer's text (starts with a NUL).
    pub fn ping_suffix(&self) -> String {
        format!("\0{MARK}\0{}\0{}\0{}\0{}", self.compat, clean_version(&self.version), self.size, hex(&self.sha256))
    }

    /// The fields after the sixth of an answer split at NUL (`parts[6..]`); None when there is no announcement or it is malformed.
    pub fn from_parts(parts: &[String]) -> Option<Announce> {
        if parts.len() < 5 || parts[0] != MARK {
            return None;
        }
        let compat: u32 = parts[1].parse().ok()?;
        let size: u64 = parts[3].parse().ok()?;
        if size == 0 || size > MAX_BUNDLE_BYTES {
            return None;
        }
        let version = clean_version(&parts[2]);
        if version.is_empty() || version != parts[2] {
            return None;
        }
        Some(Announce { compat, version, size, sha256: unhex32(&parts[4])? })
    }

    /// Whether a build with `own_compat` should be offered this update.
    pub fn needed_by(&self, own_compat: u32) -> bool {
        self.compat > own_compat
    }

    /// "v0.7.0, 80 MB" (the size rounded up to whole megabytes).
    pub fn describe(&self) -> String {
        format!("v{}, {} MB", self.version, self.size.div_ceil(1 << 20).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Announce {
        Announce { compat: 3, version: "0.7.1".into(), size: 80 * (1 << 20) + 5, sha256: [7; 32] }
    }

    fn parts(s: &str) -> Vec<String> {
        s.split('\0').skip(1).map(String::from).collect()
    }

    #[test]
    fn the_suffix_round_trips() {
        let a = sample();
        assert_eq!(Announce::from_parts(&parts(&a.ping_suffix())), Some(a.clone()));
        assert_eq!(a.describe(), "v0.7.1, 81 MB");
        assert!(a.ping_suffix().chars().count() < 120, "it must fit the 256 characters of a kick with a long motd");
    }

    #[test]
    fn compat_decides_who_is_offered() {
        let a = sample();
        assert!(a.needed_by(2));
        assert!(!a.needed_by(3), "the same compat connects normally");
        assert!(!a.needed_by(9), "a newer client connects normally");
    }

    #[test]
    fn a_malformed_announcement_is_ignored() {
        let good = sample().ping_suffix();
        assert!(Announce::from_parts(&[]).is_none());
        assert!(Announce::from_parts(&parts(&good.replace(MARK, "MCRSU2"))).is_none(), "another format");
        assert!(Announce::from_parts(&parts(&good.replace("\u{0}3\u{0}", "\u{0}x\u{0}"))).is_none(), "compat not a number");
        assert!(Announce::from_parts(&parts(&format!("\u{0}{MARK}\u{0}3\u{0}0.7.1\u{0}{}\0{}", MAX_BUNDLE_BYTES + 1, hex(&[1; 32])))).is_none(), "too big");
        assert!(Announce::from_parts(&parts(&format!("\u{0}{MARK}\u{0}3\u{0}0.7.1\u{0}0\0{}", hex(&[1; 32])))).is_none(), "empty");
        assert!(Announce::from_parts(&parts(&format!("\u{0}{MARK}\u{0}3\u{0}0.7.1\u{0}5\0abc"))).is_none(), "short hash");
        assert!(Announce::from_parts(&parts(&format!("\u{0}{MARK}\u{0}3\u{0}\u{a7}4evil\u{0}5\u{0}{}", hex(&[1; 32])))).is_none(), "a version with a colour code");
    }
}
