//! The update bundle (`.mcu`): a zip of `manifest.json` (format, version, commit, compat, the files with size and sha256), `manifest.sig` (the
//! 64-byte ed25519 signature over the exact bytes of `manifest.json`) and `files/<name>`. It holds only our own binaries and the VC runtime
//! DLLs they ship, never a Mojang file ([`valid_name`]).
//!
//! [`read_verified`] is the gate: nothing of a bundle is looked at before the signature over its manifest has been checked with the build's
//! public key. [`stage`] then extracts the files named by the manifest (and only those), each checked against its size and sha256, into
//! `<game dir>/update-staging/`; [`verify_staged`] repeats the check right before the swap.

use crate::ed25519;
use crate::sha::{hex, Sha256};
use crate::UpdateError;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub const MANIFEST: &str = "manifest.json";
pub const SIGNATURE: &str = "manifest.sig";
pub const FORMAT: u32 = 1;
pub const MAX_FILES: usize = 16;
/// The most bytes one file of a bundle may unpack to, and all of them together.
pub const MAX_FILE_BYTES: u64 = 300 << 20;
pub const MAX_UNPACKED: u64 = 400 << 20;
const MAX_MANIFEST: u64 = 1 << 20;
/// The folder inside the game folder a downloaded update waits in, and the marker that says it is complete.
pub const STAGING_DIR: &str = "update-staging";
pub const STAGED_MARK: &str = "STAGED";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    pub commit: String,
    pub compat: u32,
    pub files: Vec<FileEntry>,
}

/// A name a bundle may install: our executables and DLLs, one path component, no hidden or parent names.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        && !name.starts_with('.')
        && !name.contains("..")
        && (name.ends_with(".exe") || name.ends_with(".dll"))
}

fn check_manifest(m: &Manifest) -> Result<(), UpdateError> {
    let bad = |s: String| Err(UpdateError::BadManifest(s));
    if m.format != FORMAT {
        return bad(format!("format {} (this build reads {FORMAT})", m.format));
    }
    if m.files.is_empty() || m.files.len() > MAX_FILES {
        return bad(format!("{} files", m.files.len()));
    }
    let mut total = 0u64;
    for (i, f) in m.files.iter().enumerate() {
        if !valid_name(&f.name) {
            return Err(UpdateError::BadFile(format!("{:?} may not be installed", f.name)));
        }
        if m.files[..i].iter().any(|g| g.name.eq_ignore_ascii_case(&f.name)) {
            return bad(format!("{} twice", f.name));
        }
        if f.size > MAX_FILE_BYTES || crate::sha::unhex32(&f.sha256).is_none() {
            return bad(format!("{}: size or hash out of range", f.name));
        }
        total += f.size;
    }
    if total > MAX_UNPACKED {
        return bad(format!("{total} bytes unpacked"));
    }
    Ok(())
}

fn read_limited(mut r: impl Read, max: u64) -> Result<Vec<u8>, UpdateError> {
    let mut v = Vec::new();
    (&mut r).take(max + 1).read_to_end(&mut v)?;
    if v.len() as u64 > max {
        return Err(UpdateError::BadManifest("too large".into()));
    }
    Ok(v)
}

/// A bundle whose manifest has been verified.
pub struct Verified {
    pub manifest: Manifest,
    /// The exact signed bytes and the signature (written to the staging folder as they are).
    pub manifest_bytes: Vec<u8>,
    pub signature: [u8; 64],
}

/// Checks a manifest and its signature (the bytes as stored) against the key and parses it.
pub fn verify_manifest(manifest_bytes: &[u8], signature: &[u8], pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    let key = pubkey.ok_or(UpdateError::NoPublicKey)?;
    let sig: [u8; 64] = signature.try_into().map_err(|_| UpdateError::BadSignature)?;
    if !ed25519::verify(key, manifest_bytes, &sig) {
        return Err(UpdateError::BadSignature);
    }
    let manifest: Manifest = serde_json::from_slice(manifest_bytes).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    check_manifest(&manifest)?;
    Ok(Verified { manifest, manifest_bytes: manifest_bytes.to_vec(), signature: sig })
}

/// Reads `manifest.json` and `manifest.sig` of an open bundle and verifies them. Nothing else of the bundle is read.
pub fn read_verified<R: Read + Seek>(zip: &mut ZipArchive<R>, pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    // (checked first, so a build without a key never even parses what a server sent)
    if pubkey.is_none() {
        return Err(UpdateError::NoPublicKey);
    }
    let manifest = read_limited(zip.by_name(MANIFEST).map_err(|_| UpdateError::BadManifest("no manifest.json".into()))?, MAX_MANIFEST)?;
    let sig = read_limited(zip.by_name(SIGNATURE).map_err(|_| UpdateError::BadSignature)?, 64)?;
    verify_manifest(&manifest, &sig, pubkey)
}

/// [`read_verified`] on a file.
pub fn open_verified(path: &Path, pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    read_verified(&mut zip, pubkey)
}

/// The sha256 of a file, streamed.
pub fn file_sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut s = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(s.finish());
        }
        s.update(&buf[..n]);
    }
}

/// Whether a manifest is an update for a build with `own_compat` that wants at least `wanted_compat` (the server's announced one).
pub fn check_compat(m: &Manifest, own_compat: u32, wanted_compat: u32) -> Result<(), UpdateError> {
    if m.compat <= own_compat {
        return Err(UpdateError::Refused(format!("the update (compat {}) is not newer than this game (compat {own_compat})", m.compat)));
    }
    if m.compat < wanted_compat {
        return Err(UpdateError::Refused(format!("the server's update (compat {}) is older than the server needs ({wanted_compat})", m.compat)));
    }
    Ok(())
}

/// Verifies the bundle at `bundle` and extracts its files into `staging` (which must be named [`STAGING_DIR`]; an old one is removed first).
/// `progress(done, total)` counts unpacked bytes. The marker [`STAGED_MARK`] is written last: a staging folder without it is not complete.
pub fn stage(
    bundle: &Path,
    staging: &Path,
    pubkey: Option<&[u8; 32]>,
    own_compat: u32,
    wanted_compat: u32,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Manifest, UpdateError> {
    if staging.file_name().and_then(|n| n.to_str()) != Some(STAGING_DIR) {
        return Err(UpdateError::Io(format!("the staging folder must be called {STAGING_DIR}")));
    }
    let mut zip = ZipArchive::new(File::open(bundle)?)?;
    let v = read_verified(&mut zip, pubkey)?;
    check_compat(&v.manifest, own_compat, wanted_compat)?;
    if staging.exists() {
        std::fs::remove_dir_all(staging)?;
    }
    let files = staging.join("files");
    std::fs::create_dir_all(&files)?;
    let total: u64 = v.manifest.files.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    for e in &v.manifest.files {
        let entry = zip.by_name(&format!("files/{}", e.name)).map_err(|_| UpdateError::BadFile(format!("{} is missing", e.name)))?;
        if entry.size() != e.size {
            return Err(UpdateError::BadFile(format!("{} has the wrong size", e.name)));
        }
        let mut out = File::create(files.join(&e.name))?;
        let mut hash = Sha256::new();
        let mut got = 0u64;
        let mut r = entry.take(e.size + 1);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > e.size {
                return Err(UpdateError::BadFile(format!("{} is longer than its manifest says", e.name)));
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            done += n as u64;
            progress(done, total);
        }
        out.flush()?;
        if got != e.size || hex(&hash.finish()) != e.sha256 {
            return Err(UpdateError::BadFile(format!("{} does not match its hash", e.name)));
        }
    }
    std::fs::write(staging.join(MANIFEST), &v.manifest_bytes)?;
    std::fs::write(staging.join(SIGNATURE), v.signature)?;
    std::fs::write(staging.join(STAGED_MARK), b"staged\n")?;
    Ok(v.manifest)
}

/// Checks a staging folder again (marker, signature, every file's size and hash); the swap runs this right before it touches the install.
pub fn verify_staged(staging: &Path, pubkey: Option<&[u8; 32]>) -> Result<Manifest, UpdateError> {
    if !staging.join(STAGED_MARK).is_file() {
        return Err(UpdateError::Refused("the staged update is not complete".into()));
    }
    let manifest = std::fs::read(staging.join(MANIFEST))?;
    let sig = std::fs::read(staging.join(SIGNATURE))?;
    let v = verify_manifest(&manifest, &sig, pubkey)?;
    for e in &v.manifest.files {
        let path: PathBuf = staging.join("files").join(&e.name);
        let meta = std::fs::metadata(&path).map_err(|_| UpdateError::BadFile(format!("{} is missing", e.name)))?;
        if meta.len() != e.size || hex(&crate::bundle::file_sha256(&path)?) != e.sha256 {
            return Err(UpdateError::BadFile(format!("{} does not match its hash", e.name)));
        }
    }
    Ok(v.manifest)
}

/// Test helper: writes a signed bundle (`test-signing` feature or this crate's tests).
#[cfg(any(test, feature = "test-signing"))]
pub mod testing {
    use super::*;

    pub fn manifest_for(version: &str, compat: u32, files: &[(&str, &[u8])]) -> Manifest {
        Manifest {
            format: FORMAT,
            version: version.into(),
            commit: "abcd1234".into(),
            compat,
            files: files.iter().map(|(n, d)| FileEntry { name: (*n).into(), size: d.len() as u64, sha256: hex(&crate::sha::sha256(d)) }).collect(),
        }
    }

    /// Writes a bundle of `files` signed with `seed`; `manifest` may be altered by the caller first (to build a bad one).
    pub fn write_bundle(path: &Path, seed: &[u8; 32], manifest: &Manifest, files: &[(&str, &[u8])]) {
        let bytes = serde_json::to_vec_pretty(manifest).unwrap();
        let sig = ed25519::sign(seed, &bytes);
        write_bundle_raw(path, &bytes, &sig, files);
    }

    pub fn write_bundle_raw(path: &Path, manifest: &[u8], sig: &[u8], files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file(MANIFEST, opts).unwrap();
        z.write_all(manifest).unwrap();
        z.start_file(SIGNATURE, opts).unwrap();
        z.write_all(sig).unwrap();
        for (n, d) in files {
            z.start_file(format!("files/{n}"), opts).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
    }

    /// A good bundle of `version` / `compat` with two small "executables".
    pub fn good_bundle(path: &Path, seed: &[u8; 32], version: &str, compat: u32) -> Manifest {
        let files: [(&str, &[u8]); 2] = [("mc-client.exe", b"MZ new client binary"), ("mc-launcher.exe", b"MZ new launcher binary")];
        let m = manifest_for(version, compat, &files);
        write_bundle(path, seed, &m, &files);
        m
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    const SEED: [u8; 32] = [11; 32];
    const OTHER: [u8; 32] = [12; 32];

    fn key(seed: &[u8; 32]) -> [u8; 32] {
        ed25519::public_key(seed)
    }

    fn staging(dir: &Path) -> PathBuf {
        dir.join(STAGING_DIR)
    }

    #[test]
    fn a_good_bundle_verifies_and_stages_its_files() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("u.mcu");
        let m = good_bundle(&b, &SEED, "0.7.0", 2);
        assert_eq!(open_verified(&b, Some(&key(&SEED))).unwrap().manifest, m);
        let mut last = (0, 0);
        let got = stage(&b, &staging(d.path()), Some(&key(&SEED)), 1, 2, &mut |a, t| last = (a, t)).unwrap();
        assert_eq!(got, m);
        assert_eq!(last.0, last.1, "progress ends at the total");
        assert_eq!(std::fs::read(staging(d.path()).join("files/mc-client.exe")).unwrap(), b"MZ new client binary");
        assert_eq!(verify_staged(&staging(d.path()), Some(&key(&SEED))).unwrap(), m);
    }

    #[test]
    fn an_unsigned_a_wrong_key_and_a_dev_build_refuse() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("u.mcu");
        good_bundle(&b, &SEED, "0.7.0", 2);
        assert!(matches!(open_verified(&b, Some(&key(&OTHER))), Err(UpdateError::BadSignature)), "wrong key");
        assert!(matches!(open_verified(&b, None), Err(UpdateError::NoPublicKey)), "a build without a key");
        // unsigned: a manifest with no signature entry, and one with a zero signature
        let files: [(&str, &[u8]); 1] = [("mc-client.exe", b"MZ")];
        let m = manifest_for("0.7.0", 2, &files);
        let bytes = serde_json::to_vec(&m).unwrap();
        let unsigned = d.path().join("unsigned.mcu");
        {
            let mut z = zip::ZipWriter::new(File::create(&unsigned).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file(MANIFEST, o).unwrap();
            z.write_all(&bytes).unwrap();
            z.finish().unwrap();
        }
        assert!(matches!(open_verified(&unsigned, Some(&key(&SEED))), Err(UpdateError::BadSignature)));
        let zeroed = d.path().join("zero.mcu");
        write_bundle_raw(&zeroed, &bytes, &[0u8; 64], &files);
        assert!(matches!(open_verified(&zeroed, Some(&key(&SEED))), Err(UpdateError::BadSignature)));
        assert!(!staging(d.path()).exists(), "nothing was staged");
    }

    #[test]
    fn a_tampered_manifest_or_file_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 1] = [("mc-client.exe", b"MZ good")];
        let m = manifest_for("0.7.0", 2, &files);
        let bytes = serde_json::to_vec_pretty(&m).unwrap();
        let sig = ed25519::sign(&SEED, &bytes);
        // the manifest changed after signing (a bigger compat, or another hash)
        let mut forged = m.clone();
        forged.compat = 99;
        let b = d.path().join("m.mcu");
        write_bundle_raw(&b, &serde_json::to_vec_pretty(&forged).unwrap(), &sig, &files);
        assert!(matches!(open_verified(&b, Some(&key(&SEED))), Err(UpdateError::BadSignature)));
        // the signed manifest is right but a file was swapped
        let swapped: [(&str, &[u8]); 1] = [("mc-client.exe", b"MZ evil")];
        let b = d.path().join("f.mcu");
        write_bundle_raw(&b, &bytes, &sig, &swapped);
        assert!(open_verified(&b, Some(&key(&SEED))).is_ok(), "the manifest alone is fine");
        let err = stage(&b, &staging(d.path()), Some(&key(&SEED)), 1, 2, &mut |_, _| {}).unwrap_err();
        assert!(matches!(err, UpdateError::BadFile(_)), "{err}");
        // a file longer than its manifest says
        let long: [(&str, &[u8]); 1] = [("mc-client.exe", b"MZ good but longer")];
        let b = d.path().join("l.mcu");
        write_bundle_raw(&b, &bytes, &sig, &long);
        assert!(matches!(stage(&b, &staging(d.path()), Some(&key(&SEED)), 1, 2, &mut |_, _| {}), Err(UpdateError::BadFile(_))));
        // a file the manifest lists but the zip lacks
        let b = d.path().join("x.mcu");
        write_bundle_raw(&b, &bytes, &sig, &[]);
        assert!(matches!(stage(&b, &staging(d.path()), Some(&key(&SEED)), 1, 2, &mut |_, _| {}), Err(UpdateError::BadFile(_))));
    }

    #[test]
    fn a_signed_bundle_still_cannot_install_a_bad_name() {
        // even the owner's key does not make a path traversal or a Mojang file installable
        for name in ["../evil.exe", "a/b.exe", "client.jar", "sounds.ogg", ".hidden.exe", "x..exe", "C:evil.exe", ""] {
            assert!(!valid_name(name), "{name:?}");
        }
        for name in ["mc-client.exe", "mc-launcher.exe", "mc-world-studio.exe", "vcruntime140_1.dll", "msvcp140.dll"] {
            assert!(valid_name(name), "{name:?}");
        }
        let d = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 1] = [("../evil.exe", b"MZ")];
        let m = manifest_for("0.7.0", 2, &files);
        let b = d.path().join("n.mcu");
        write_bundle(&b, &SEED, &m, &files);
        assert!(matches!(open_verified(&b, Some(&key(&SEED))), Err(UpdateError::BadFile(_))));
    }

    /// `testdata/python-made.mcu` was written by `tools/scripts/update_sign.py` (seed = bytes 0..32): the signing script's output is what the game reads.
    #[test]
    fn a_bundle_made_by_update_sign_py_verifies_and_stages() {
        let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
        let pk = key(&seed);
        let b = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/python-made.mcu");
        let v = open_verified(&b, Some(&pk)).unwrap();
        assert_eq!((v.manifest.version.as_str(), v.manifest.compat, v.manifest.files.len()), ("0.7.0", 4, 2));
        assert!(matches!(open_verified(&b, Some(&key(&OTHER))), Err(UpdateError::BadSignature)));
        let d = tempfile::tempdir().unwrap();
        stage(&b, &staging(d.path()), Some(&pk), 1, 4, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(staging(d.path()).join("files/mc-launcher.exe")).unwrap(), b"MZ python-made launcher");
    }

    #[test]
    fn compat_is_checked_on_staging() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("u.mcu");
        good_bundle(&b, &SEED, "0.7.0", 2);
        let pk = key(&SEED);
        // not newer than the game (a replayed old bundle), or older than the server needs
        assert!(matches!(stage(&b, &staging(d.path()), Some(&pk), 2, 2, &mut |_, _| {}), Err(UpdateError::Refused(_))));
        assert!(matches!(stage(&b, &staging(d.path()), Some(&pk), 1, 3, &mut |_, _| {}), Err(UpdateError::Refused(_))));
        assert!(stage(&b, &staging(d.path()), Some(&pk), 1, 2, &mut |_, _| {}).is_ok());
    }

    #[test]
    fn a_staging_folder_is_only_complete_with_its_marker_and_hashes() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("u.mcu");
        good_bundle(&b, &SEED, "0.7.0", 2);
        let pk = key(&SEED);
        let st = staging(d.path());
        stage(&b, &st, Some(&pk), 1, 2, &mut |_, _| {}).unwrap();
        // a file changed in the staging folder after the check
        std::fs::write(st.join("files/mc-client.exe"), b"MZ tampered").unwrap();
        assert!(verify_staged(&st, Some(&pk)).is_err());
        std::fs::write(st.join("files/mc-client.exe"), b"MZ new client binary").unwrap();
        assert!(verify_staged(&st, Some(&pk)).is_ok());
        std::fs::remove_file(st.join(STAGED_MARK)).unwrap();
        assert!(matches!(verify_staged(&st, Some(&pk)), Err(UpdateError::Refused(_))));
        // staging only into a folder called update-staging
        assert!(stage(&b, &d.path().join("elsewhere"), Some(&pk), 1, 2, &mut |_, _| {}).is_err());
    }
}
