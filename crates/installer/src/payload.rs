//! The offline installer: the signed suite appended to the setup exe. Layout of the exe:
//!
//! `[the setup program][a zip: manifest.json, manifest.sig, files/<sha256>...][trailer]` where the 32-byte trailer is
//! `MAGIC (16) | zip offset (u64 LE) | zip length (u64 LE)`. tools/scripts/make_installer.py writes it; a setup exe without a trailer is the web setup.
//! Nothing in the zip is trusted: the manifest is checked against the signature and every file against the signed hash before it is used.

use mc_update::sha::{hex, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAGIC: &[u8; 16] = b"MCRS-SUITE-PAY\x01\0";
pub const TRAILER_LEN: u64 = 32;

/// A window onto `len` bytes of a file from `start`.
pub struct SubReader {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl Read for SubReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        let want = (buf.len() as u64).min(left) as usize;
        if want == 0 {
            return Ok(0);
        }
        self.file.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.file.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SubReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::End(d) => i128::from(self.len) + i128::from(d),
            SeekFrom::Current(d) => i128::from(self.pos) + i128::from(d),
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

/// The suite zip inside a setup exe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payload {
    pub exe: PathBuf,
    pub offset: u64,
    pub len: u64,
}

impl Payload {
    /// The payload of `exe`, if it has a (plausible) trailer.
    pub fn find(exe: &Path) -> Option<Payload> {
        let mut f = File::open(exe).ok()?;
        let size = f.metadata().ok()?.len();
        if size < TRAILER_LEN {
            return None;
        }
        f.seek(SeekFrom::Start(size - TRAILER_LEN)).ok()?;
        let mut t = [0u8; TRAILER_LEN as usize];
        f.read_exact(&mut t).ok()?;
        if &t[..16] != MAGIC {
            return None;
        }
        let offset = u64::from_le_bytes(t[16..24].try_into().ok()?);
        let len = u64::from_le_bytes(t[24..32].try_into().ok()?);
        (len > 0 && offset.checked_add(len)? == size - TRAILER_LEN).then(|| Payload { exe: exe.to_path_buf(), offset, len })
    }

    /// The length of the setup program itself (the whole file when there is no payload): what the uninstaller copy is made of.
    pub fn program_len(exe: &Path) -> io::Result<u64> {
        Ok(match Payload::find(exe) {
            Some(p) => p.offset,
            None => std::fs::metadata(exe)?.len(),
        })
    }

    pub fn archive(&self) -> Result<zip::ZipArchive<SubReader>, String> {
        let file = File::open(&self.exe).map_err(|e| format!("{}: {e}", self.exe.display()))?;
        zip::ZipArchive::new(SubReader { file, start: self.offset, len: self.len, pos: 0 }).map_err(|e| format!("the installer's package is damaged ({e})"))
    }

    /// `manifest.json` and `manifest.sig` as stored.
    pub fn manifest_files(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let mut ar = self.archive()?;
        let mut read = |name: &str, max: u64| -> Result<Vec<u8>, String> {
            let f = ar.by_name(name).map_err(|_| format!("the installer's package has no {name}"))?;
            let mut v = Vec::new();
            f.take(max).read_to_end(&mut v).map_err(|e| e.to_string())?;
            Ok(v)
        };
        Ok((read(mc_update::suite::MANIFEST_FILE, mc_update::suite::MAX_MANIFEST_BYTES)?, read(mc_update::suite::SIGNATURE_FILE, 64)?))
    }
}

/// Extracts `files/<sha>` to `dst` (through `dst.part`), checking size and hash; `on_bytes` gets the bytes written.
pub fn extract_blob(ar: &mut zip::ZipArchive<SubReader>, sha: &str, size: u64, dst: &Path, cancel: &AtomicBool, on_bytes: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut input = ar.by_name(&format!("files/{sha}")).map_err(|_| format!("the installer's package lacks files/{sha}"))?;
    if input.size() != size {
        return Err(format!("files/{sha} is {} bytes in the package, the manifest says {size}", input.size()));
    }
    let part = dst.with_extension("part");
    let mut out = File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 17];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Err("cancelled".into());
        }
        let n = input.read(&mut buf).map_err(|e| format!("files/{sha}: {e}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        io::Write::write_all(&mut out, &buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
        total += n as u64;
        on_bytes(n as u64);
    }
    drop(out);
    if total != size || hex(&h.finish()) != sha {
        let _ = std::fs::remove_file(&part);
        return Err(format!("files/{sha} in the package does not match its signed hash (the installer is damaged)"));
    }
    std::fs::rename(&part, dst).map_err(|e| format!("{}: {e}", dst.display()))
}

/// Test helper and reference for tools/scripts/make_installer.py: `exe_bytes` + the zip of a suite folder + the trailer, written to `out`.
#[cfg(test)]
pub fn build_offline(exe_bytes: &[u8], suite_dir: &Path, out: &Path) {
    use std::io::Write;
    let mut buf = io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for name in [mc_update::suite::MANIFEST_FILE, mc_update::suite::SIGNATURE_FILE] {
            z.start_file(name, opt).unwrap();
            z.write_all(&std::fs::read(suite_dir.join(name)).unwrap()).unwrap();
        }
        for e in std::fs::read_dir(suite_dir.join("files")).unwrap().flatten() {
            z.start_file(format!("files/{}", e.file_name().to_string_lossy()), opt).unwrap();
            z.write_all(&std::fs::read(e.path()).unwrap()).unwrap();
        }
        z.finish().unwrap();
    }
    let zip_bytes = buf.into_inner();
    let mut all = exe_bytes.to_vec();
    let offset = all.len() as u64;
    all.extend_from_slice(&zip_bytes);
    all.extend_from_slice(MAGIC);
    all.extend_from_slice(&offset.to_le_bytes());
    all.extend_from_slice(&(zip_bytes.len() as u64).to_le_bytes());
    std::fs::write(out, all).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_update::suite::testing::{manifest_for, write_host_dir};

    #[test]
    fn an_exe_without_a_trailer_is_the_web_setup() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("setup.exe");
        std::fs::write(&exe, vec![b'M'; 100]).unwrap();
        assert_eq!(Payload::find(&exe), None);
        assert_eq!(Payload::program_len(&exe).unwrap(), 100);
        std::fs::write(&exe, b"tiny").unwrap();
        assert_eq!(Payload::find(&exe), None);
        assert_eq!(Payload::find(&t.path().join("missing.exe")), None);
        // the magic with lengths that do not add up is not a payload either
        let mut bad = vec![0u8; 50];
        bad.extend_from_slice(MAGIC);
        bad.extend_from_slice(&5u64.to_le_bytes());
        bad.extend_from_slice(&999u64.to_le_bytes());
        std::fs::write(&exe, bad).unwrap();
        assert_eq!(Payload::find(&exe), None);
    }

    #[test]
    fn the_suite_appended_to_an_exe_reads_back_and_a_flipped_byte_is_caught() {
        let t = tempfile::tempdir().unwrap();
        let seed = [9u8; 32];
        let files: [(&str, &[u8]); 2] = [("mc-launcher.exe", b"launcher bytes"), ("vendor-private/a.txt", &[7u8; 5000])];
        let m = manifest_for("0.7.0", &files);
        let host = t.path().join("suite");
        write_host_dir(&host, &seed, &m, &files);
        let exe = t.path().join("Setup.exe");
        build_offline(b"MZ the setup program", &host, &exe);
        let p = Payload::find(&exe).expect("payload");
        assert_eq!(p.offset, 20);
        assert_eq!(Payload::program_len(&exe).unwrap(), 20);
        let (mb, sb) = p.manifest_files().unwrap();
        let v = mc_update::suite::verify(&mb, &sb, Some(&mc_update::ed25519::public_key(&seed))).unwrap();
        assert_eq!(v.manifest.files.len(), 2);
        let mut ar = p.archive().unwrap();
        let cancel = AtomicBool::new(false);
        for f in &v.manifest.files {
            let dst = t.path().join(format!("{}.blob", f.sha256));
            let mut got = 0;
            extract_blob(&mut ar, &f.sha256, f.size, &dst, &cancel, &mut |n| got += n).unwrap();
            assert_eq!(got, f.size);
            assert_eq!(hex(&mc_update::sha::sha256(&std::fs::read(&dst).unwrap())), f.sha256);
        }
        // a size the manifest does not agree with, a missing blob and a cancel
        let f = &v.manifest.files[0];
        assert!(extract_blob(&mut ar, &f.sha256, f.size + 1, &t.path().join("x"), &cancel, &mut |_| {}).is_err());
        assert!(extract_blob(&mut ar, &"0".repeat(64), 1, &t.path().join("y"), &cancel, &mut |_| {}).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(extract_blob(&mut ar, &f.sha256, f.size, &t.path().join("z"), &cancel, &mut |_| {}).unwrap_err(), "cancelled");
        assert!(!t.path().join("z.part").exists());
    }

    #[test]
    fn a_package_whose_blob_does_not_match_its_signed_hash_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let seed = [9u8; 32];
        let files: [(&str, &[u8]); 1] = [("a.bin", b"original content")];
        let m = manifest_for("1", &files);
        let host = t.path().join("suite");
        write_host_dir(&host, &seed, &m, &files);
        // same length, other bytes, under the signed name
        let name = m.files[0].sha256.clone();
        std::fs::write(host.join("files").join(&name), b"tampered content").unwrap();
        let exe = t.path().join("Setup.exe");
        build_offline(b"MZ", &host, &exe);
        let mut ar = Payload::find(&exe).unwrap().archive().unwrap();
        let err = extract_blob(&mut ar, &name, m.files[0].size, &t.path().join("out"), &AtomicBool::new(false), &mut |_| {}).unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        assert!(!t.path().join("out").exists() && !t.path().join("out.part").exists());
    }
}
