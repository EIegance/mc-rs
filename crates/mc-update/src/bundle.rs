//! The update bundle (`.mcu`): a zip of `manifest.json` (format, version, commit, compat, the files with size and sha256), `manifest.sig` (the
//! 64-byte ed25519 signature over the exact bytes of `manifest.json`) and `files/<name>`. It holds only our own binaries and the VC runtime
//! DLLs they ship, never a Mojang file ([`valid_name`]).
//!
//! [`read_verified`] is the gate: nothing of a bundle is looked at before the signature over its manifest has been checked with the build's
//! public key. [`stage`] then extracts the files named by the manifest (and only those), each checked against its size and sha256, into
//! `<game dir>/update-staging/`; [`verify_staged`] repeats the check right before the swap.
//!
//! A bundle has a `platform` (RM-4): the player's `.mcu` is `windows` (the field is absent), the server build of the remote Linux agent is a
//! `.mcl` of platform `linux-x86_64` holding `mc_serve` and `mc-agent` ([`valid_linux_name`]). The plain readers ([`open_verified`],
//! [`read_verified`], [`stage`]) take Windows bundles only, so a game or an `mc_serve` never installs a Linux bundle; the `_for` readers name
//! the platform they want. The agent's one-file installer is its ELF with a `.mcl` appended and a 16-byte trailer ([`appended_bundle`]).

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
/// The platform of a player bundle (`.mcu`); a manifest without a `platform` field is this one.
pub const PLATFORM_WINDOWS: &str = "windows";
/// The platform of the server build of the Linux agent (`.mcl`).
pub const PLATFORM_LINUX: &str = "linux-x86_64";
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
    /// [`PLATFORM_WINDOWS`] (absent from the file) or [`PLATFORM_LINUX`].
    #[serde(default = "windows", skip_serializing_if = "is_windows")]
    pub platform: String,
    pub files: Vec<FileEntry>,
}

fn windows() -> String {
    PLATFORM_WINDOWS.into()
}

#[allow(clippy::ptr_arg)] // (serde's skip_serializing_if hands over a `&String`)
fn is_windows(p: &String) -> bool {
    p == PLATFORM_WINDOWS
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

/// A name a Linux server bundle may install: the server and the agent, nothing else.
pub fn valid_linux_name(name: &str) -> bool {
    matches!(name, "mc_serve" | "mc-agent")
}

fn check_manifest(m: &Manifest, platform: &str) -> Result<(), UpdateError> {
    let bad = |s: String| Err(UpdateError::BadManifest(s));
    if m.format != FORMAT {
        return bad(format!("format {} (this build reads {FORMAT})", m.format));
    }
    if m.platform != platform {
        return bad(format!("a {} bundle (this build takes {platform} bundles)", m.platform));
    }
    let name_ok: fn(&str) -> bool = if platform == PLATFORM_LINUX { valid_linux_name } else { valid_name };
    if m.files.is_empty() || m.files.len() > MAX_FILES {
        return bad(format!("{} files", m.files.len()));
    }
    let mut total = 0u64;
    for (i, f) in m.files.iter().enumerate() {
        if !name_ok(&f.name) {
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

/// Checks a manifest and its signature (the bytes as stored) against the key and parses it; a Windows bundle only ([`verify_manifest_for`]).
pub fn verify_manifest(manifest_bytes: &[u8], signature: &[u8], pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    verify_manifest_for(manifest_bytes, signature, pubkey, PLATFORM_WINDOWS)
}

/// [`verify_manifest`] for a bundle of `platform`: a manifest of another platform is refused (after its signature was checked).
pub fn verify_manifest_for(manifest_bytes: &[u8], signature: &[u8], pubkey: Option<&[u8; 32]>, platform: &str) -> Result<Verified, UpdateError> {
    let key = pubkey.ok_or(UpdateError::NoPublicKey)?;
    let sig: [u8; 64] = signature.try_into().map_err(|_| UpdateError::BadSignature)?;
    if !ed25519::verify(key, manifest_bytes, &sig) {
        return Err(UpdateError::BadSignature);
    }
    let manifest: Manifest = serde_json::from_slice(manifest_bytes).map_err(|e| UpdateError::BadManifest(e.to_string()))?;
    check_manifest(&manifest, platform)?;
    Ok(Verified { manifest, manifest_bytes: manifest_bytes.to_vec(), signature: sig })
}

/// Reads `manifest.json` and `manifest.sig` of an open bundle and verifies them (a Windows bundle only). Nothing else of the bundle is read.
pub fn read_verified<R: Read + Seek>(zip: &mut ZipArchive<R>, pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    read_verified_for(zip, pubkey, PLATFORM_WINDOWS)
}

/// [`read_verified`] for a bundle of `platform`.
pub fn read_verified_for<R: Read + Seek>(zip: &mut ZipArchive<R>, pubkey: Option<&[u8; 32]>, platform: &str) -> Result<Verified, UpdateError> {
    // (checked first, so a build without a key never even parses what a server sent)
    if pubkey.is_none() {
        return Err(UpdateError::NoPublicKey);
    }
    let manifest = read_limited(zip.by_name(MANIFEST).map_err(|_| UpdateError::BadManifest("no manifest.json".into()))?, MAX_MANIFEST)?;
    let sig = read_limited(zip.by_name(SIGNATURE).map_err(|_| UpdateError::BadSignature)?, 64)?;
    verify_manifest_for(&manifest, &sig, pubkey, platform)
}

/// [`read_verified`] on a file.
pub fn open_verified(path: &Path, pubkey: Option<&[u8; 32]>) -> Result<Verified, UpdateError> {
    open_verified_for(path, pubkey, PLATFORM_WINDOWS)
}

/// [`open_verified`] for a bundle of `platform`.
pub fn open_verified_for(path: &Path, pubkey: Option<&[u8; 32]>, platform: &str) -> Result<Verified, UpdateError> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    read_verified_for(&mut zip, pubkey, platform)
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

/// fsyncs a directory so a rename / new file inside it survives a power cut (best effort: not every platform can open a directory).
pub fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// fsyncs a file (RM-FIX-B, M6).
pub fn sync_file(path: &Path) -> std::io::Result<()> {
    File::open(path)?.sync_all()
}

/// Extracts the files a verified manifest names into `dir` (created), each checked against its size and sha256; `progress(done, total)` counts
/// unpacked bytes. Nothing the manifest does not name is read. (No permission bits are set: the Linux agent makes `mc_serve` executable itself.)
pub fn extract_files<R: Read + Seek>(zip: &mut ZipArchive<R>, manifest: &Manifest, dir: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), UpdateError> {
    std::fs::create_dir_all(dir)?;
    let total: u64 = manifest.files.iter().map(|f| f.size).sum();
    let mut done = 0u64;
    for e in &manifest.files {
        let entry = zip.by_name(&format!("files/{}", e.name)).map_err(|_| UpdateError::BadFile(format!("{} is missing", e.name)))?;
        if entry.size() != e.size {
            return Err(UpdateError::BadFile(format!("{} has the wrong size", e.name)));
        }
        let mut out = File::create(dir.join(&e.name))?;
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
        out.sync_all()?;
    }
    sync_dir(dir);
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
    extract_files(&mut zip, &v.manifest, &files, progress)?;
    std::fs::write(staging.join(MANIFEST), &v.manifest_bytes)?;
    std::fs::write(staging.join(SIGNATURE), v.signature)?;
    std::fs::write(staging.join(STAGED_MARK), b"staged\n")?;
    Ok(v.manifest)
}

/// The last 8 bytes of the agent's one-file installer: the ELF, then the `.mcl`, then `u64 LE offset of the .mcl` and this.
pub const AGENT_MAGIC: &[u8; 8] = b"MCRSAGT1";
/// Length of the trailer (`u64` offset + [`AGENT_MAGIC`]).
pub const AGENT_TRAILER: u64 = 16;

/// Where the bundle sits in a one-file installer of `len` bytes whose last [`AGENT_TRAILER`] bytes are `trailer`: `(offset, length)`, or `None`
/// when there is no trailer or it points outside the file (a plain agent binary has none).
pub fn appended_range(len: u64, trailer: &[u8; 16]) -> Option<(u64, u64)> {
    if &trailer[8..] != AGENT_MAGIC || len < AGENT_TRAILER {
        return None;
    }
    let offset = u64::from_le_bytes(trailer[..8].try_into().unwrap());
    let end = len - AGENT_TRAILER;
    (offset > 0 && offset < end).then_some((offset, end - offset))
}

/// A read-only window over `len` bytes of `inner` starting at `start` (the bundle inside the one-file installer, readable as a zip).
pub struct Window<R> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R: Read + Seek> Read for Window<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        let want = (buf.len() as u64).min(left) as usize;
        if want == 0 {
            return Ok(0);
        }
        self.inner.seek(std::io::SeekFrom::Start(self.start + self.pos))?;
        let n = self.inner.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for Window<R> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let target = match to {
            std::io::SeekFrom::Start(n) => Some(n),
            std::io::SeekFrom::End(d) => self.len.checked_add_signed(d),
            std::io::SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        match target {
            Some(t) => {
                self.pos = t;
                Ok(t)
            }
            None => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before the start")),
        }
    }
}

/// Opens the `.mcl` appended to the file at `path` (the agent's one-file installer, or the running agent binary) as a zip; `Ok(None)` when the
/// file carries none. Nothing is trusted yet: pass the zip to [`read_verified_for`] with [`PLATFORM_LINUX`].
pub fn appended_bundle(path: &Path) -> Result<Option<ZipArchive<Window<File>>>, UpdateError> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if len < AGENT_TRAILER {
        return Ok(None);
    }
    let mut trailer = [0u8; 16];
    f.seek(std::io::SeekFrom::Start(len - AGENT_TRAILER))?;
    f.read_exact(&mut trailer)?;
    let Some((start, n)) = appended_range(len, &trailer) else { return Ok(None) };
    Ok(Some(ZipArchive::new(Window { inner: f, start, len: n, pos: 0 })?))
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
            platform: PLATFORM_WINDOWS.into(),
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

    /// A good Linux server bundle (`.mcl`, platform linux-x86_64) of `mc_serve` and `mc-agent` stand-ins.
    pub fn good_linux_bundle(path: &Path, seed: &[u8; 32], version: &str, compat: u32) -> Manifest {
        let files: [(&str, &[u8]); 2] = [("mc_serve", b"\x7fELF serve"), ("mc-agent", b"\x7fELF agent")];
        let mut m = manifest_for(version, compat, &files);
        m.platform = PLATFORM_LINUX.into();
        write_bundle(path, seed, &m, &files);
        m
    }

    /// Writes the one-file installer the way `update_sign.write_agent_file` does: `agent`, the bundle bytes, `u64 LE offset`, the magic.
    pub fn write_agent_file(path: &Path, agent: &[u8], bundle: &Path) {
        let mut v = agent.to_vec();
        v.extend(std::fs::read(bundle).unwrap());
        v.extend((agent.len() as u64).to_le_bytes());
        v.extend(AGENT_MAGIC);
        std::fs::write(path, v).unwrap();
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
    fn a_windows_reader_refuses_a_linux_bundle_and_the_other_way_round() {
        let d = tempfile::tempdir().unwrap();
        let (mcu, mcl) = (d.path().join("u.mcu"), d.path().join("s.mcl"));
        good_bundle(&mcu, &SEED, "0.7.0", 2);
        let m = good_linux_bundle(&mcl, &SEED, "0.7.0", 2);
        let pk = key(&SEED);
        // the signed linux bundle is genuine, but the player's readers (client, mc_serve, the manager's client-update page) take Windows bundles only
        assert!(matches!(open_verified(&mcl, Some(&pk)), Err(UpdateError::BadManifest(_))), "a Windows reader refuses a linux manifest");
        assert!(matches!(stage(&mcl, &staging(d.path()), Some(&pk), 1, 2, &mut |_, _| {}), Err(UpdateError::BadManifest(_))));
        assert!(!staging(d.path()).exists(), "nothing was staged");
        assert!(matches!(open_verified_for(&mcu, Some(&pk), PLATFORM_LINUX), Err(UpdateError::BadManifest(_))), "and a Windows bundle is no agent build");
        let v = open_verified_for(&mcl, Some(&pk), PLATFORM_LINUX).unwrap();
        assert_eq!(v.manifest, m);
        // the manifest bytes name the platform; a Windows manifest does not (its signed bytes stay what they were)
        assert!(String::from_utf8_lossy(&v.manifest_bytes).contains("linux-x86_64"));
        assert!(!String::from_utf8_lossy(&open_verified(&mcu, Some(&pk)).unwrap().manifest_bytes).contains("platform"));
        // a wrong key and a missing key still refuse a linux bundle
        assert!(matches!(open_verified_for(&mcl, Some(&key(&OTHER)), PLATFORM_LINUX), Err(UpdateError::BadSignature)));
        assert!(matches!(open_verified_for(&mcl, None, PLATFORM_LINUX), Err(UpdateError::NoPublicKey)));
        // extracting checks every hash
        let out = d.path().join("build");
        let mut zip = ZipArchive::new(File::open(&mcl).unwrap()).unwrap();
        extract_files(&mut zip, &v.manifest, &out, &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(out.join("mc_serve")).unwrap(), b"\x7fELF serve");
        assert_eq!(std::fs::read(out.join("mc-agent")).unwrap(), b"\x7fELF agent");
    }

    #[test]
    fn a_linux_bundle_installs_only_the_server_and_the_agent() {
        for name in ["mc_serve", "mc-agent"] {
            assert!(valid_linux_name(name), "{name}");
        }
        for name in ["mc_serve.exe", "mc-client.exe", "../mc_serve", "mc_serve ", "sh", "mc-agent2", "", "client.jar"] {
            assert!(!valid_linux_name(name), "{name:?}");
        }
        let d = tempfile::tempdir().unwrap();
        let pk = key(&SEED);
        // even the owner's key does not put a Windows exe in a linux bundle, or a Linux file in a Windows one
        let files: [(&str, &[u8]); 1] = [("mc-client.exe", b"MZ")];
        let mut m = manifest_for("0.7.0", 2, &files);
        m.platform = PLATFORM_LINUX.into();
        let b = d.path().join("a.mcl");
        write_bundle(&b, &SEED, &m, &files);
        assert!(matches!(open_verified_for(&b, Some(&pk), PLATFORM_LINUX), Err(UpdateError::BadFile(_))));
        let files: [(&str, &[u8]); 1] = [("mc_serve", b"\x7fELF")];
        let m = manifest_for("0.7.0", 2, &files);
        let b = d.path().join("b.mcu");
        write_bundle(&b, &SEED, &m, &files);
        assert!(matches!(open_verified(&b, Some(&pk)), Err(UpdateError::BadFile(_))));
    }

    /// `testdata/python-made.mcl` and `python-made-agent` (a stand-in one-file installer) were written by `tools/scripts/update_sign.py` (seed = bytes 0..32).
    #[test]
    fn the_signing_scripts_linux_bundle_and_one_file_installer_verify_and_extract() {
        let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
        let pk = key(&seed);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata");
        let v = open_verified_for(&dir.join("python-made.mcl"), Some(&pk), PLATFORM_LINUX).unwrap();
        assert_eq!((v.manifest.version.as_str(), v.manifest.compat, v.manifest.platform.as_str()), ("0.7.0", 4, PLATFORM_LINUX));
        assert!(matches!(open_verified(&dir.join("python-made.mcl"), Some(&pk)), Err(UpdateError::BadManifest(_))));
        // the one file: the agent's own bytes first, the bundle behind them
        let one = dir.join("python-made-agent");
        let mut zip = appended_bundle(&one).unwrap().expect("the installer carries a bundle");
        let v = read_verified_for(&mut zip, Some(&pk), PLATFORM_LINUX).unwrap();
        assert_eq!(v.manifest.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["mc-agent", "mc_serve"]);
        let d = tempfile::tempdir().unwrap();
        extract_files(&mut zip, &v.manifest, d.path(), &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(d.path().join("mc_serve")).unwrap(), b"\x7fELF python-made mc_serve");
        let agent = std::fs::read(d.path().join("mc-agent")).unwrap();
        assert!(std::fs::read(&one).unwrap().starts_with(&agent), "the installer starts with the agent binary");
        assert!(matches!(read_verified_for(&mut appended_bundle(&one).unwrap().unwrap(), Some(&key(&OTHER)), PLATFORM_LINUX), Err(UpdateError::BadSignature)));
    }

    #[test]
    fn the_one_file_trailer_is_found_and_garbage_is_not_a_bundle() {
        let d = tempfile::tempdir().unwrap();
        let mcl = d.path().join("s.mcl");
        let m = good_linux_bundle(&mcl, &SEED, "0.7.0", 2);
        let one = d.path().join("one");
        write_agent_file(&one, b"\x7fELF the agent", &mcl);
        let mut zip = appended_bundle(&one).unwrap().unwrap();
        assert_eq!(read_verified_for(&mut zip, Some(&key(&SEED)), PLATFORM_LINUX).unwrap().manifest, m);
        // a plain binary, an empty file and a short one carry no bundle
        for (name, bytes) in [("plain", &b"\x7fELF no trailer at all, just a program"[..]), ("empty", b""), ("short", b"MCRSAGT1")] {
            let p = d.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            assert!(appended_bundle(&p).unwrap().is_none(), "{name}");
        }
        // the trailer's range rules: offset inside the file, past the start, not into the trailer itself
        let t = |off: u64| {
            let mut t = [0u8; 16];
            t[..8].copy_from_slice(&off.to_le_bytes());
            t[8..].copy_from_slice(AGENT_MAGIC);
            t
        };
        assert_eq!(appended_range(100, &t(10)), Some((10, 74)));
        for off in [0, 84, 85, 1 << 40, u64::MAX] {
            assert_eq!(appended_range(100, &t(off)), None, "offset {off}");
        }
        assert_eq!(appended_range(100, &[0u8; 16]), None);
        // a trailer in front of nothing that is a zip: an error, not a panic
        let bad = d.path().join("bad");
        let mut v = vec![7u8; 50];
        v.extend(10u64.to_le_bytes());
        v.extend(AGENT_MAGIC);
        std::fs::write(&bad, v).unwrap();
        assert!(appended_bundle(&bad).is_err());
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

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[test]
    fn syncing_files_and_folders_works_and_a_missing_folder_is_harmless() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.bin");
        std::fs::write(&f, b"x").unwrap();
        sync_file(&f).unwrap();
        sync_dir(d.path());
        sync_dir(&d.path().join("missing"));
        assert!(sync_file(&d.path().join("missing")).is_err());
    }
}
