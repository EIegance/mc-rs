//! INST-1: the manifest of the WHOLE installed suite (launcher, game, server, Server Manager, World Studio, DLLs, Minecraft assets, backport
//! assets, docs), signed with the same ed25519 key as the `.mcu` bundles. Design: `docs/extensions/installer/PLAN.md`.
//!
//! `manifest.json` is `{format, name, version, commit, compat, created, files: [{path, size, sha256}], notes}`; `manifest.sig` is the 64-byte
//! signature over the exact bytes of `manifest.json`. The files themselves are content-addressed on the host (`files/<sha256>`), so an unchanged
//! file is never sent twice. Nothing under `data/` (the user's worlds, options, screenshots) may be listed: [`valid_path`] refuses it, so a
//! manifest, even a signed one, can neither install over nor delete user data.

use crate::sha::unhex32;
use crate::{ed25519, UpdateError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The newest manifest layout this build reads. A layout change that only ADDS fields keeps `min_reader` at 1 (older readers ignore what they do not
/// know); only a change an older reader would misread raises `min_reader` above their [`FORMAT`] (installer audit 2026-11-22, finding 9).
pub const FORMAT: u32 = 1;
pub const NAME: &str = "Minecraft 1.6.4 RS";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const SIGNATURE_FILE: &str = "manifest.sig";
/// The folder of the install the user's data lives in: never part of a manifest, never touched by an update.
pub const DATA_DIR: &str = "data";
/// The folder downloads wait in until they are swapped in.
pub const STAGING_DIR: &str = ".staging";
/// In the install folder: the verified manifest (and its signature) of the suite as last installed; it tells the next update which files
/// were ours and may be deleted.
pub const INSTALLED_MANIFEST: &str = "suite-installed.json";
pub const INSTALLED_SIGNATURE: &str = "suite-installed.sig";
/// In the install folder: written by the setup (INST-4). It marks a folder made by the setup (the launcher and the Server Manager then keep their
/// user data in `data/`) and tells the uninstaller which shortcuts and registry entry to remove.
pub const INSTALL_INFO: &str = "install-info.json";
pub const MAX_FILES: usize = 100_000;
pub const MAX_FILE_BYTES: u64 = 2 << 30;
pub const MAX_TOTAL_BYTES: u64 = 8 << 30;
pub const MAX_MANIFEST_BYTES: u64 = 32 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SuiteFile {
    /// Relative to the install folder, `/` separators.
    pub path: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SuiteManifest {
    pub format: u32,
    pub name: String,
    pub version: String,
    pub commit: String,
    pub compat: u32,
    /// When the build was made (UTC, `YYYY-MM-DDTHH:MM:SSZ`; shown to the user; the tie-break of [`freshness`] for a manifest without a sequence).
    pub created: String,
    /// The build's place in the owner's line of builds: it only ever grows (`update_sign.py` writes `max(now, last + 1)`), is signed with the rest
    /// and is what [`freshness`] compares, so an old signed manifest replayed by a host or a network attacker is recognised as old (update audit
    /// 2026-11-11, finding 4). 0 = a manifest from before this field existed.
    #[serde(default)]
    pub sequence: u64,
    /// Lowercase hex sha256 of the web setup (`/setup.exe` of the build host), signed with the rest: the setup is the root of trust of a new
    /// install (it carries the public key), so the host only publishes and serves a `setup.exe` that matches this, and anyone holding the key can
    /// check a downloaded copy against the signed manifest (update audit 2026-11-11, finding 3). Empty = the build names no setup.
    #[serde(default)]
    pub setup_sha256: String,
    pub files: Vec<SuiteFile>,
    /// "What's new" (plain text).
    #[serde(default)]
    pub notes: String,
    /// The lowest reader ([`FORMAT`]) that may read this manifest; a build reading less refuses it. Absent = 1 (not written when 1).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub min_reader: u32,
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// How a manifest compares with the one installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Newer,
    /// The same build (also: same sequence). Files may still differ (a damaged install is repaired from it); it is not an update.
    Same,
    /// An older build than the installed one: installing it is a downgrade, never done unless the user asks for it.
    Older,
}

/// The numbers of a version name in order (`0.7.10` is `[0, 7, 10]`).
pub fn version_numbers(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse::<u64>().unwrap_or(u64::MAX)).collect()
}

/// Whether `candidate` is newer than, the same as or older than `installed`: by `sequence` (0 is the lowest, so every sequenced build beats a
/// legacy one), and for equal sequences (both legacy, or the same build) by `created` (UTC text, sorts as time), then by the version numbers.
/// The `compat` number is not compared: it is not a build order (it is only bumped when a change breaks the old client).
pub fn freshness(candidate: &SuiteManifest, installed: &SuiteManifest) -> Freshness {
    let key = |m: &SuiteManifest| (m.sequence, m.created.clone(), version_numbers(&m.version));
    match key(candidate).cmp(&key(installed)) {
        std::cmp::Ordering::Greater => Freshness::Newer,
        std::cmp::Ordering::Equal => Freshness::Same,
        std::cmp::Ordering::Less => Freshness::Older,
    }
}

/// A manifest whose signature has been checked.
#[derive(Clone, Debug)]
pub struct SuiteVerified {
    pub manifest: SuiteManifest,
    /// The exact signed bytes and the signature.
    pub manifest_bytes: Vec<u8>,
    pub signature: [u8; 64],
}

/// `<root>/data` when `root` is a folder the setup installed (it has [`INSTALL_INFO`]); None for a portable folder or a source checkout.
pub fn installed_data_dir(root: &Path) -> Option<std::path::PathBuf> {
    root.join(INSTALL_INFO).is_file().then(|| root.join(DATA_DIR))
}

/// A path a suite manifest may list: relative, `/`-separated, no empty / `.` / `..` component, no drive or stream (`:`), no trailing dot or space
/// (Windows), not under `data/`, not the staging folder or the install record.
pub fn valid_path(p: &str) -> bool {
    if p.is_empty() || p.len() > 260 || p.contains('\\') || p.contains(':') || p.starts_with('/') || p.bytes().any(|c| c < 0x20) {
        return false;
    }
    let mut first = true;
    for comp in p.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." || comp.ends_with('.') || comp.ends_with(' ') || comp.len() > 120 {
            return false;
        }
        if first {
            let lc = comp.to_ascii_lowercase();
            if lc == DATA_DIR || lc == STAGING_DIR || lc == INSTALLED_MANIFEST || lc == INSTALLED_SIGNATURE || lc == INSTALL_INFO || lc == "uninstall.exe" {
                return false;
            }
            first = false;
        }
    }
    true
}

fn check_manifest(m: &SuiteManifest) -> Result<(), UpdateError> {
    let bad = |s: String| Err(UpdateError::BadManifest(s));
    if m.format == 0 || m.min_reader > FORMAT {
        return bad(format!("format {} needs a reader of format {} (this build reads {FORMAT}): update with the setup", m.format, m.min_reader));
    }
    if m.files.is_empty() || m.files.len() > MAX_FILES {
        return bad(format!("{} files", m.files.len()));
    }
    if !m.setup_sha256.is_empty() && (unhex32(&m.setup_sha256).is_none() || m.setup_sha256 != m.setup_sha256.to_ascii_lowercase()) {
        return bad("the setup hash is not 64 lowercase hex digits".into());
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for f in &m.files {
        if !valid_path(&f.path) {
            return Err(UpdateError::BadFile(format!("{:?} may not be installed", f.path)));
        }
        if !seen.insert(f.path.to_ascii_lowercase()) {
            return bad(format!("{} twice", f.path));
        }
        if f.size > MAX_FILE_BYTES || unhex32(&f.sha256).is_none() || f.sha256 != f.sha256.to_ascii_lowercase() {
            return bad(format!("{}: size or hash out of range", f.path));
        }
        total += f.size;
    }
    if total > MAX_TOTAL_BYTES {
        return bad(format!("{total} bytes in all"));
    }
    Ok(())
}

/// Whether `bytes` is the web setup this (verified) manifest names: its `setup_sha256` is set and equals the hash of the bytes.
pub fn setup_matches(manifest: &SuiteManifest, bytes: &[u8]) -> bool {
    !manifest.setup_sha256.is_empty() && manifest.setup_sha256 == crate::sha::hex(&crate::sha::sha256(bytes))
}

/// [`setup_matches`] for a file (streamed; false when it cannot be read).
pub fn setup_file_matches(manifest: &SuiteManifest, path: &Path) -> bool {
    !manifest.setup_sha256.is_empty() && crate::bundle::file_sha256(path).is_ok_and(|h| manifest.setup_sha256 == crate::sha::hex(&h))
}

/// Checks a manifest and its signature (the bytes as stored) against the key, then parses and checks it.
pub fn verify(manifest_bytes: &[u8], signature: &[u8], pubkey: Option<&[u8; 32]>) -> Result<SuiteVerified, UpdateError> {
    let key = pubkey.ok_or(UpdateError::NoPublicKey)?;
    let sig: [u8; 64] = signature.try_into().map_err(|_| UpdateError::BadSignature)?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES || !ed25519::verify(key, manifest_bytes, &sig) {
        return Err(UpdateError::BadSignature);
    }
    let manifest: SuiteManifest = serde_json::from_slice(manifest_bytes).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    check_manifest(&manifest)?;
    Ok(SuiteVerified { manifest, manifest_bytes: manifest_bytes.to_vec(), signature: sig })
}

/// Reads and verifies `manifest.json` + `manifest.sig` of a folder (the layout a host serves).
pub fn read_dir_verified(dir: &Path, pubkey: Option<&[u8; 32]>) -> Result<SuiteVerified, UpdateError> {
    let m = std::fs::read(dir.join(MANIFEST_FILE))?;
    let s = std::fs::read(dir.join(SIGNATURE_FILE))?;
    verify(&m, &s, pubkey)
}

/// The record of the suite as installed (None when there is none, or it does not verify).
pub fn read_installed(install: &Path, pubkey: Option<&[u8; 32]>) -> Option<SuiteVerified> {
    let m = std::fs::read(install.join(INSTALLED_MANIFEST)).ok()?;
    let s = std::fs::read(install.join(INSTALLED_SIGNATURE)).ok()?;
    verify(&m, &s, pubkey).ok()
}

/// Writes the record (the first install, and every update, after the files are in place).
/// Both files are written aside first and then renamed over the old ones (update audit 2026-11-16, finding 10): a full disk or a crash while writing
/// leaves the previous record whole instead of a half-written one that fails verification.
pub fn write_installed(install: &Path, v: &SuiteVerified) -> Result<(), UpdateError> {
    let (m, s) = (install.join(INSTALLED_MANIFEST), install.join(INSTALLED_SIGNATURE));
    let tmp = |p: &Path| {
        let mut n = p.as_os_str().to_owned();
        n.push(".tmp");
        PathBuf::from(n)
    };
    let (mt, st) = (tmp(&m), tmp(&s));
    let written = std::fs::write(&mt, &v.manifest_bytes).and_then(|()| std::fs::write(&st, v.signature));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&mt);
        let _ = std::fs::remove_file(&st);
        return Err(e.into());
    }
    // (signature first: a crash between the two renames leaves a pair that does not verify, which reads as "no record" like before the first install)
    std::fs::rename(&st, &s)?;
    std::fs::rename(&mt, &m)?;
    Ok(())
}

/// Test helper: signs a manifest with `seed` (the `test-signing` feature or this crate's tests).
#[cfg(any(test, feature = "test-signing"))]
pub mod testing {
    use super::*;
    use crate::sha::{hex, sha256};

    pub fn manifest_for(version: &str, files: &[(&str, &[u8])]) -> SuiteManifest {
        SuiteManifest {
            format: FORMAT,
            name: NAME.into(),
            version: version.into(),
            commit: "abcd1234".into(),
            compat: crate::COMPAT,
            created: "2026-10-31T12:00:00Z".into(),
            sequence: 0,
            setup_sha256: String::new(),
            files: files.iter().map(|(p, d)| SuiteFile { path: (*p).into(), size: d.len() as u64, sha256: hex(&sha256(d)) }).collect(),
            notes: "test build".into(),
            min_reader: 1,
        }
    }

    /// The signed bytes of `m` and the signature.
    pub fn sign(seed: &[u8; 32], m: &SuiteManifest) -> (Vec<u8>, [u8; 64]) {
        let bytes = serde_json::to_vec_pretty(m).unwrap();
        let sig = ed25519::sign(seed, &bytes);
        (bytes, sig)
    }

    pub fn signed(seed: &[u8; 32], m: &SuiteManifest) -> SuiteVerified {
        let (b, s) = sign(seed, m);
        verify(&b, &s, Some(&ed25519::public_key(seed))).unwrap()
    }

    /// Writes `manifest.json`, `manifest.sig` and `files/<sha256>` for `files` into `dir` (what package_personal.py writes and the Server Manager serves).
    pub fn write_host_dir(dir: &Path, seed: &[u8; 32], m: &SuiteManifest, files: &[(&str, &[u8])]) {
        std::fs::create_dir_all(dir.join("files")).unwrap();
        let (b, s) = sign(seed, m);
        std::fs::write(dir.join(MANIFEST_FILE), b).unwrap();
        std::fs::write(dir.join(SIGNATURE_FILE), s).unwrap();
        for (_, d) in files {
            std::fs::write(dir.join("files").join(hex(&sha256(d))), d).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    const SEED: [u8; 32] = [21; 32];
    const OTHER: [u8; 32] = [22; 32];

    fn key(seed: &[u8; 32]) -> [u8; 32] {
        ed25519::public_key(seed)
    }

    fn sample() -> SuiteManifest {
        manifest_for("0.7.1", &[("mc-client.exe", b"client"), ("mc-launcher.exe", b"launcher"), ("vendor-private/1.6.4/client.jar", b"jar")])
    }

    #[test]
    fn a_folder_the_setup_made_keeps_user_data_in_data_and_a_portable_one_does_not() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(installed_data_dir(t.path()), None);
        std::fs::write(t.path().join(INSTALL_INFO), b"{}").unwrap();
        assert_eq!(installed_data_dir(t.path()), Some(t.path().join("data")));
        // the setup's own files can never be listed by a manifest, so an update cannot replace or delete them
        assert!(!valid_path("install-info.json") && !valid_path("uninstall.exe") && valid_path("sub/uninstall.exe"));
    }

    #[test]
    fn a_signed_manifest_round_trips_and_a_forged_one_is_refused() {
        let m = sample();
        let (bytes, sig) = sign(&SEED, &m);
        let v = verify(&bytes, &sig, Some(&key(&SEED))).unwrap();
        assert_eq!(v.manifest, m);
        assert_eq!(v.manifest_bytes, bytes);
        // the JSON carries the fields the plan names
        let j: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for k in ["format", "name", "version", "commit", "compat", "created", "files", "notes"] {
            assert!(j.get(k).is_some(), "{k}");
        }
        assert_eq!(j["name"], "Minecraft 1.6.4 RS");
        assert!(matches!(verify(&bytes, &sig, Some(&key(&OTHER))), Err(UpdateError::BadSignature)), "another key");
        assert!(matches!(verify(&bytes, &sign(&OTHER, &m).1, Some(&key(&SEED))), Err(UpdateError::BadSignature)), "signed by another key");
        let mut forged = bytes.clone();
        let at = forged.windows(6).position(|w| w == b"0.7.1\"").unwrap();
        forged[at + 2] = b'9';
        assert!(matches!(verify(&forged, &sig, Some(&key(&SEED))), Err(UpdateError::BadSignature)), "one byte changed");
        assert!(matches!(verify(&bytes, &sig[..63], Some(&key(&SEED))), Err(UpdateError::BadSignature)), "short signature");
        assert!(matches!(verify(&bytes, &sig, None), Err(UpdateError::NoPublicKey)), "a build without a key");
    }

    #[test]
    fn the_host_folder_reads_back_and_the_install_record_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 2] = [("a.exe", b"aaa"), ("b/c.txt", b"ccc")];
        let m = manifest_for("1", &files);
        write_host_dir(&d.path().join("suite"), &SEED, &m, &files);
        let v = read_dir_verified(&d.path().join("suite"), Some(&key(&SEED))).unwrap();
        assert_eq!(v.manifest, m);
        assert!(d.path().join("suite/files").join(&m.files[0].sha256).is_file());
        assert!(read_installed(d.path(), Some(&key(&SEED))).is_none());
        write_installed(d.path(), &v).unwrap();
        assert_eq!(read_installed(d.path(), Some(&key(&SEED))).unwrap().manifest, m);
        assert!(read_installed(d.path(), Some(&key(&OTHER))).is_none(), "a record of another key is not trusted");
    }

    #[test]
    fn a_signed_manifest_still_cannot_name_user_data_or_escape_the_install() {
        for bad in ["data/saves/x", "Data", "DATA/options.txt", "../x", "a/../x", "/abs", "C:/x", "a\\b", "", "a//b", "./a", ".staging/x", "x.", "a/ ", "suite-installed.json"] {
            assert!(!valid_path(bad), "{bad:?}");
            let mut m = sample();
            m.files[0].path = bad.into();
            let (b, s) = sign(&SEED, &m);
            assert!(verify(&b, &s, Some(&key(&SEED))).is_err(), "{bad:?}");
        }
        for ok in ["mc-client.exe", "vendor-private/1.6.4/client.jar", "database/x", "a.b/c"] {
            assert!(valid_path(ok), "{ok:?}");
        }
        let mut m = sample();
        m.files.push(SuiteFile { path: "MC-CLIENT.exe".into(), ..m.files[0].clone() });
        let (b, s) = sign(&SEED, &m);
        assert!(matches!(verify(&b, &s, Some(&key(&SEED))), Err(UpdateError::BadManifest(_))), "a name twice (case-insensitive)");
        let mut m = sample();
        m.files[1].sha256 = "xyz".into();
        let (b, s) = sign(&SEED, &m);
        assert!(verify(&b, &s, Some(&key(&SEED))).is_err(), "a bad hash");
        let mut m = sample();
        m.format = 2;
        let (b, s) = sign(&SEED, &m);
        assert!(verify(&b, &s, Some(&key(&SEED))).is_ok(), "a newer layout that only adds fields is read (installer audit 2026-11-22, finding 9)");
        m.min_reader = 2;
        let (b, s) = sign(&SEED, &m);
        assert!(verify(&b, &s, Some(&key(&SEED))).is_err(), "a layout this build cannot read");
        m.format = 0;
        m.min_reader = 1;
        let (b, s) = sign(&SEED, &m);
        assert!(verify(&b, &s, Some(&key(&SEED))).is_err(), "format 0");
        // unknown fields are ignored
        let mut j: serde_json::Value = serde_json::from_slice(&sign(&SEED, &sample()).0).unwrap();
        j["future_field"] = serde_json::json!({"x": 1});
        let bytes = serde_json::to_vec(&j).unwrap();
        let sig = ed25519::sign(&SEED, &bytes);
        assert!(verify(&bytes, &sig, Some(&key(&SEED))).is_ok(), "an unknown field");
    }

    fn at(version: &str, sequence: u64, created: &str) -> SuiteManifest {
        let mut m = manifest_for(version, &[("a.exe", b"a")]);
        m.sequence = sequence;
        m.created = created.into();
        m
    }

    #[test]
    fn the_sequence_orders_builds_and_an_old_signed_manifest_is_older() {
        let new = at("0.7.5", 200, "2026-11-10T10:00:00Z");
        let old = at("0.7.4", 100, "2026-11-09T10:00:00Z");
        assert_eq!(freshness(&new, &old), Freshness::Newer);
        assert_eq!(freshness(&old, &new), Freshness::Older);
        assert_eq!(freshness(&new, &new), Freshness::Same);
        // the sequence wins over a (replayed) later `created` or a bigger version text
        assert_eq!(freshness(&at("0.7.9", 100, "2026-12-01T00:00:00Z"), &new), Freshness::Older);
        // a sequenced build beats any legacy one; a legacy one never beats a sequenced one
        let legacy = at("0.7.5", 0, "2026-11-10T10:00:00Z");
        assert_eq!(freshness(&old, &legacy), Freshness::Newer);
        assert_eq!(freshness(&legacy, &old), Freshness::Older);
    }

    #[test]
    fn legacy_manifests_without_a_sequence_fall_back_to_created_then_version() {
        let a = at("0.7.9", 0, "2026-11-09T10:00:00Z");
        let b = at("0.7.10", 0, "2026-11-09T10:00:00Z");
        assert_eq!(freshness(&b, &a), Freshness::Newer, "0.7.10 is newer than 0.7.9 by number, not by text");
        assert_eq!(freshness(&a, &b), Freshness::Older);
        let c = at("0.7.1", 0, "2026-11-10T00:00:00Z");
        assert_eq!(freshness(&c, &b), Freshness::Newer, "created first");
        // a manifest signed before the field existed still parses (sequence 0)
        let mut j: serde_json::Value = serde_json::to_value(&a).unwrap();
        j.as_object_mut().unwrap().remove("sequence");
        let m: SuiteManifest = serde_json::from_value(j).unwrap();
        assert_eq!(m.sequence, 0);
    }

    #[test]
    fn the_signed_manifest_names_the_setup_and_only_that_file_matches() {
        let mut m = sample();
        assert!(!setup_matches(&m, b"MZ setup"), "a manifest that names no setup matches none");
        m.setup_sha256 = crate::sha::hex(&crate::sha::sha256(b"MZ setup"));
        let v = signed(&SEED, &m);
        assert!(setup_matches(&v.manifest, b"MZ setup"));
        assert!(!setup_matches(&v.manifest, b"MZ swapped setup"));
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.exe"), b"MZ setup").unwrap();
        std::fs::write(d.path().join("b.exe"), b"MZ evil").unwrap();
        assert!(setup_file_matches(&v.manifest, &d.path().join("a.exe")));
        assert!(!setup_file_matches(&v.manifest, &d.path().join("b.exe")));
        assert!(!setup_file_matches(&v.manifest, &d.path().join("missing.exe")));
        // a garbage hash in a (signed) manifest is a bad manifest, and an old manifest without the field still parses
        m.setup_sha256 = "XYZ".into();
        let (b, sg) = sign(&SEED, &m);
        assert!(matches!(verify(&b, &sg, Some(&key(&SEED))), Err(UpdateError::BadManifest(_))));
        let mut j = serde_json::to_value(sample()).unwrap();
        j.as_object_mut().unwrap().remove("setup_sha256");
        assert_eq!(serde_json::from_value::<SuiteManifest>(j).unwrap().setup_sha256, "");
    }

    #[test]
    fn the_record_is_replaced_whole_or_not_at_all() {
        let d = tempfile::tempdir().unwrap();
        let old = signed(&SEED, &manifest_for("0.7.0", &[("a", b"1")]));
        let new = signed(&SEED, &manifest_for("0.7.1", &[("a", b"2")]));
        let key = ed25519::public_key(&SEED);
        write_installed(d.path(), &old).unwrap();
        // (the second file cannot be written aside: a folder sits at its temp name)
        std::fs::create_dir(d.path().join(format!("{INSTALLED_SIGNATURE}.tmp"))).unwrap();
        assert!(write_installed(d.path(), &new).is_err());
        assert_eq!(read_installed(d.path(), Some(&key)).unwrap().manifest.version, "0.7.0", "the previous record is whole");
        assert!(!d.path().join(format!("{INSTALLED_MANIFEST}.tmp")).exists(), "no half-written file is left");
        std::fs::remove_dir(d.path().join(format!("{INSTALLED_SIGNATURE}.tmp"))).unwrap();
        write_installed(d.path(), &new).unwrap();
        assert_eq!(read_installed(d.path(), Some(&key)).unwrap().manifest.version, "0.7.1");
        assert!(!d.path().join(format!("{INSTALLED_SIGNATURE}.tmp")).exists());
    }
}
