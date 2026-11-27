//! RM-6: the file operations behind the Files page (plan section 4), over one trait with two ends: [`LocalFiles`] (`std::fs` on a server folder of
//! this PC, the same [`RelPath`] rules as the agent: nothing outside the root, no `..`) and [`RemoteFiles`] (the agent's `fs.*` ops over a
//! [`SharedConn`]). Every call blocks, so the UI runs them on worker threads. The long ones (download, upload, zip) report into an [`XCtx`]
//! (bytes, a status text, cancel) and the drivers at the bottom ([`download_file`], [`upload_tree`] ...) resume them after a lost connection:
//! a download continues from the length of its `.part` file, an upload from the `resume_from` the agent answers.

use crate::remote::shared::SharedConn;
use mc_remote::{RelPath, Transfer};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Text files the editor opens (the agent's limit, `fs_api::TEXT_MAX`).
pub const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// The tail shown of a text file that is too big for the editor.
pub const TAIL_MAX: u64 = 256 * 1024;
const PART: &str = ".mcpart";
const SHORT: Duration = Duration::from_secs(20);
const LONG: Duration = Duration::from_secs(600);
/// The least a transfer waits before it tries again after a lost connection or a `busy` host (milliseconds; the tests shorten it).
pub static RETRY_PAUSE_MS: AtomicU64 = AtomicU64::new(1000);

// ------------------------------------------------------------------------------------------------ types

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// A symbolic link (listed, never followed by list; the agent follows it inside the root for read / write).
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Unix seconds (0: unknown).
    pub mtime: u64,
}

/// An error of an operation. `code` is the agent's (`not_found`, `exists`, `conflict`, `binary`, `too_large`, `denied`, `busy`, `no_space`,
/// `bad_path`, `bad_args`, `io`) plus `cancelled` and `offline`; `lost` says the connection is gone (a transfer waits and resumes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsError {
    pub code: String,
    pub msg: String,
    pub lost: bool,
}

impl FsError {
    pub fn new(code: &str, msg: impl Into<String>) -> Self {
        FsError { code: code.to_string(), msg: msg.into(), lost: false }
    }

    pub fn cancelled() -> Self {
        FsError::new("cancelled", "cancelled")
    }

    pub fn offline(msg: impl Into<String>) -> Self {
        FsError { code: "offline".into(), msg: msg.into(), lost: true }
    }

    pub fn is(&self, code: &str) -> bool {
        self.code == code
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl From<mc_remote::Error> for FsError {
    fn from(e: mc_remote::Error) -> Self {
        match e {
            mc_remote::Error::Remote { code, msg } => FsError { msg: if msg.is_empty() { code.clone() } else { msg }, code, lost: false },
            mc_remote::Error::Cancelled => FsError::cancelled(),
            e => FsError::offline(e.to_string()),
        }
    }
}

fn io_err(e: io::Error) -> FsError {
    use io::ErrorKind as K;
    let code = match e.kind() {
        K::NotFound => "not_found",
        K::AlreadyExists => "exists",
        K::PermissionDenied => "denied",
        _ => "io",
    };
    FsError::new(code, e.to_string())
}

/// A text file read whole (`fs.text_get`): the text and the sha256 the next `text_put` names as `if_sha256`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFile {
    pub text: String,
    pub sha256: String,
}

/// The end of a download: sha256 and size of the whole file (also when it started at an offset).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Trailer {
    pub sha256: String,
    pub size: u64,
}

/// A zip the host made (`fs.zip_build`): its id for `zip_read`, its size and the number of entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedZip {
    pub id: String,
    pub size: u64,
    pub entries: u64,
}

/// What a running transfer reports and what cancels it.
#[derive(Default)]
pub struct XCtx {
    /// Bytes of the files finished so far (and the part a resumed download already had).
    base: AtomicU64,
    /// Bytes of the file in flight.
    cur: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
    status: Mutex<String>,
}

impl XCtx {
    pub fn new(total: u64) -> Self {
        let c = XCtx::default();
        c.total.store(total, Ordering::Relaxed);
        c
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn set_cur(&self, n: u64) {
        self.cur.store(n, Ordering::Relaxed);
    }

    pub fn add_cur(&self, n: u64) {
        self.cur.fetch_add(n, Ordering::Relaxed);
    }

    pub fn set_base(&self, n: u64) {
        self.base.store(n, Ordering::Relaxed);
    }

    /// A file of `size` bytes is complete: it moves from "in flight" to "done".
    pub fn finish_file(&self, size: u64) {
        self.base.fetch_add(size, Ordering::Relaxed);
        self.cur.store(0, Ordering::Relaxed);
    }

    pub fn set_total(&self, n: u64) {
        self.total.store(n, Ordering::Relaxed);
    }

    pub fn done(&self) -> u64 {
        self.base.load(Ordering::Relaxed) + self.cur.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    pub fn set_status(&self, s: &str) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = s.to_string();
    }

    pub fn status(&self) -> String {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A `Write` into a shared buffer (a transfer's sink must be `'static`).
#[derive(Clone, Default)]
pub struct MemSink(pub Arc<Mutex<Vec<u8>>>);

impl Write for MemSink {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MemSink {
    pub fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// A local read / write error that happened inside a transfer's thread: `Conn` reports it as `Error::Io`, which is not a lost connection.
type ErrSlot = Arc<Mutex<Option<String>>>;

struct GuardWrite<W: Write> {
    inner: W,
    slot: ErrSlot,
}

impl<W: Write> Write for GuardWrite<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.inner.write(b).inspect_err(|e| *self.slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string()))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush().inspect_err(|e| *self.slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string()))
    }
}

struct GuardRead<R: Read> {
    inner: R,
    slot: ErrSlot,
}

impl<R: Read> Read for GuardRead<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.inner.read(b).inspect_err(|e| *self.slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string()))
    }
}

// ------------------------------------------------------------------------------------------------ the trait

/// The operations of the Files page on one root (a server folder or its backups folder). All paths are relative to that root.
pub trait FileOps: Send + Sync {
    /// False while a remote host is not reachable (a transfer waits for it).
    fn available(&self) -> bool;
    /// The whole folder (every page), folders first, then by name.
    fn list(&self, path: &RelPath) -> Result<Vec<Entry>, FsError>;
    /// Streams the file from `offset` into `sink`; the trailer holds the sha256 and size of the whole file.
    fn download(&self, path: &RelPath, offset: u64, sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError>;
    /// Writes `size` bytes of `src` as the file (replaces it; `mtime` in unix seconds is kept). The parent folder must exist.
    fn upload(&self, path: &RelPath, src: Box<dyn Read + Send>, size: u64, mtime: Option<u64>, cx: &XCtx) -> Result<(), FsError>;
    /// The given files and folders as one zip (`""` = the whole root without a folder name). Returns the number of entries.
    fn zip(&self, paths: &[RelPath], sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<u64, FsError>;
    /// RM-8: a zip made on the host first (a file there), so the download can resume after a lost connection. `Ok(None)`: not offered (a local
    /// server, an agent without `fs.zip_build`, no room for it on the host's disk): the caller streams with [`FileOps::zip`] instead.
    fn zip_prepare(&self, _paths: &[RelPath], _cx: &XCtx) -> Result<Option<PreparedZip>, FsError> {
        Ok(None)
    }
    /// RM-8: the prepared zip from `offset` (like `download`; the trailer is the sha256 and size of the whole zip). `not_found`: the host cleaned it up.
    fn zip_read(&self, _id: &str, _offset: u64, _sink: Box<dyn Write + Send>, _cx: &XCtx) -> Result<Trailer, FsError> {
        Err(FsError::new("unsupported", "this host cannot resume zip downloads"))
    }
    /// RM-8: the host may delete the prepared zip now (best effort).
    fn zip_drop(&self, _id: &str) {}
    /// `binary` / `too_large` when the file is not a text file for the editor.
    fn text_get(&self, path: &RelPath) -> Result<TextFile, FsError>;
    /// `conflict` when `if_sha256` is given and the file changed (or is gone). Returns the new sha256.
    fn text_put(&self, path: &RelPath, text: &str, if_sha256: Option<&str>) -> Result<String, FsError>;
    fn mkdir(&self, path: &RelPath) -> Result<(), FsError>;
    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError>;
    fn copy(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError>;
    fn delete(&self, paths: &[RelPath]) -> Result<(), FsError>;
    /// The last `max` bytes of a file of `size` bytes.
    fn tail(&self, path: &RelPath, size: u64, max: u64) -> Result<Vec<u8>, FsError>;
}

fn sort_entries(v: &mut [Entry]) {
    v.sort_by_key(|e| (e.kind != Kind::Dir, e.name.to_lowercase()));
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The text of a file's bytes, or `binary` / `too_large`.
fn decode_text(bytes: Vec<u8>) -> Result<TextFile, FsError> {
    if bytes.len() as u64 > TEXT_MAX {
        return Err(FsError::new("too_large", "the file is larger than 2 MiB"));
    }
    if bytes.contains(&0) {
        return Err(FsError::new("binary", "the file is not UTF-8 text"));
    }
    let sha256 = mc_remote::sha256_hex(&bytes);
    match String::from_utf8(bytes) {
        Ok(text) => Ok(TextFile { text, sha256 }),
        Err(_) => Err(FsError::new("binary", "the file is not UTF-8 text")),
    }
}

// ------------------------------------------------------------------------------------------------ local

/// A server folder (or backups folder) of this PC.
pub struct LocalFiles {
    root: PathBuf,
}

type Z = zip::ZipWriter<zip::write::StreamWriter<Box<dyn Write + Send>>>;

impl LocalFiles {
    pub fn new(root: PathBuf) -> Self {
        LocalFiles { root }
    }

    /// The disk path of `rel`. The folder that holds it (or the target itself when `follow`) must resolve inside the root: a link that leaves
    /// the root is refused (`bad_path`), like the agent's cap-std.
    fn path_of(&self, rel: &RelPath, follow: bool) -> Result<PathBuf, FsError> {
        if !self.root.exists() {
            let _ = std::fs::create_dir_all(&self.root);
        }
        let mut p = self.root.clone();
        for c in rel.components() {
            p.push(c);
        }
        let canon_root = std::fs::canonicalize(&self.root).map_err(io_err)?;
        let mut probe = if follow || rel.is_root() { p.clone() } else { p.parent().map(Path::to_path_buf).unwrap_or_else(|| p.clone()) };
        let canon = loop {
            match std::fs::canonicalize(&probe) {
                Ok(c) => break c,
                Err(_) => {
                    if !probe.pop() {
                        break canon_root.clone();
                    }
                }
            }
        };
        if !canon.starts_with(&canon_root) {
            return Err(FsError::new("bad_path", "the path leaves the folder it is confined to"));
        }
        Ok(p)
    }

    fn node(&self, rel: &RelPath) -> Result<PathBuf, FsError> {
        if rel.is_root() {
            return Err(FsError::new("bad_path", "the root itself cannot be used here"));
        }
        self.path_of(rel, false)
    }
}

fn copy_tree(from: &Path, to: &Path, depth: usize) -> Result<(), FsError> {
    let md = std::fs::symlink_metadata(from).map_err(io_err)?;
    if md.file_type().is_symlink() {
        return Ok(()); // links are not copied
    }
    if md.is_dir() {
        if depth >= 64 {
            return Err(FsError::new("bad_path", "the folder is nested too deep"));
        }
        std::fs::create_dir(to).map_err(io_err)?;
        for e in std::fs::read_dir(from).map_err(io_err)?.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().ends_with(PART) {
                continue;
            }
            copy_tree(&e.path(), &to.join(&name), depth + 1)?;
        }
        return Ok(());
    }
    std::fs::copy(from, to).map_err(io_err)?;
    Ok(())
}

fn zip_tree(z: &mut Z, path: &Path, entry: &str, count: &mut u64, cx: &XCtx, depth: usize) -> Result<(), FsError> {
    let zerr = |e: zip::result::ZipError| FsError::new("io", e.to_string());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let md = std::fs::symlink_metadata(path).map_err(io_err)?;
    if md.file_type().is_symlink() {
        return Ok(()); // links are not zipped
    }
    if cx.cancelled() {
        return Err(FsError::cancelled());
    }
    if md.is_dir() {
        if depth >= 64 {
            return Err(FsError::new("bad_path", "the folder is nested too deep"));
        }
        if !entry.is_empty() {
            z.add_directory(format!("{entry}/"), opts).map_err(zerr)?;
            *count += 1;
        }
        let mut names: Vec<String> = std::fs::read_dir(path).map_err(io_err)?.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| !n.ends_with(PART)).collect();
        names.sort();
        for n in names {
            let e = if entry.is_empty() { n.clone() } else { format!("{entry}/{n}") };
            zip_tree(z, &path.join(&n), &e, count, cx, depth + 1)?;
        }
        return Ok(());
    }
    z.start_file(entry, opts).map_err(zerr)?;
    let mut f = std::fs::File::open(path).map_err(io_err)?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        z.write_all(&buf[..n]).map_err(io_err)?;
        cx.add_cur(n as u64);
        if cx.cancelled() {
            return Err(FsError::cancelled());
        }
    }
    *count += 1;
    Ok(())
}

impl FileOps for LocalFiles {
    fn available(&self) -> bool {
        true
    }

    fn list(&self, path: &RelPath) -> Result<Vec<Entry>, FsError> {
        let p = self.path_of(path, true)?;
        let mut out = Vec::new();
        for e in std::fs::read_dir(&p).map_err(io_err)?.flatten() {
            let Ok(name) = e.file_name().into_string() else { continue };
            if name.ends_with(PART) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let kind = if ft.is_symlink() {
                Kind::Link
            } else if ft.is_dir() {
                Kind::Dir
            } else {
                Kind::File
            };
            let md = e.metadata().ok();
            let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = md.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            out.push(Entry { name, kind, size, mtime });
        }
        sort_entries(&mut out);
        Ok(out)
    }

    fn download(&self, path: &RelPath, offset: u64, mut sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError> {
        let p = self.path_of(path, true)?;
        let mut f = std::fs::File::open(&p).map_err(io_err)?;
        let md = f.metadata().map_err(io_err)?;
        if !md.is_file() {
            return Err(FsError::new("bad_path", "not a file"));
        }
        if offset > md.len() {
            return Err(FsError::new("bad_args", "offset is beyond the end of the file"));
        }
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut total = 0u64;
        while total < offset {
            let want = buf.len().min((offset - total) as usize);
            let n = f.read(&mut buf[..want]).map_err(io_err)?;
            if n == 0 {
                return Err(FsError::new("io", "the file shrank while it was read"));
            }
            hasher.update(&buf[..n]);
            total += n as u64;
        }
        loop {
            if cx.cancelled() {
                return Err(FsError::cancelled());
            }
            let n = f.read(&mut buf).map_err(io_err)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            sink.write_all(&buf[..n]).map_err(io_err)?;
            total += n as u64;
            cx.set_cur(total - offset);
        }
        sink.flush().map_err(io_err)?;
        Ok(Trailer { sha256: hex(&hasher.finalize()), size: total })
    }

    fn upload(&self, path: &RelPath, mut src: Box<dyn Read + Send>, size: u64, mtime: Option<u64>, cx: &XCtx) -> Result<(), FsError> {
        let p = self.node(path)?;
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
            return Err(FsError::new("exists", "a folder of that name exists"));
        }
        let part = PathBuf::from(format!("{}{PART}", p.display()));
        let r = (|| -> Result<(), FsError> {
            let mut f = std::fs::File::create(&part).map_err(io_err)?;
            let mut buf = vec![0u8; 1 << 16];
            let mut done = 0u64;
            while done < size {
                if cx.cancelled() {
                    return Err(FsError::cancelled());
                }
                let want = buf.len().min((size - done) as usize);
                src.read_exact(&mut buf[..want]).map_err(io_err)?;
                f.write_all(&buf[..want]).map_err(io_err)?;
                done += want as u64;
                cx.set_cur(done);
            }
            f.sync_all().map_err(io_err)?;
            if let Some(secs) = mtime {
                let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs));
            }
            drop(f);
            std::fs::rename(&part, &p).map_err(io_err)
        })();
        if r.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        r
    }

    fn zip(&self, paths: &[RelPath], sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<u64, FsError> {
        let mut z: Z = zip::ZipWriter::new_stream(sink);
        let mut count = 0u64;
        for rel in paths {
            if rel.is_root() {
                let p = self.path_of(rel, true)?;
                zip_tree(&mut z, &p, "", &mut count, cx, 0)?;
            } else {
                let p = self.node(rel)?;
                if std::fs::symlink_metadata(&p).is_err() {
                    return Err(FsError::new("not_found", format!("'{rel}' does not exist")));
                }
                zip_tree(&mut z, &p, rel.file_name().unwrap_or(""), &mut count, cx, 0)?;
            }
        }
        z.finish().map_err(|e| FsError::new("io", e.to_string()))?;
        Ok(count)
    }

    fn text_get(&self, path: &RelPath) -> Result<TextFile, FsError> {
        let p = self.path_of(path, true)?;
        let f = std::fs::File::open(&p).map_err(io_err)?;
        if !f.metadata().map_err(io_err)?.is_file() {
            return Err(FsError::new("bad_path", "not a file"));
        }
        let mut bytes = Vec::new();
        f.take(TEXT_MAX + 1).read_to_end(&mut bytes).map_err(io_err)?;
        decode_text(bytes)
    }

    fn text_put(&self, path: &RelPath, text: &str, if_sha256: Option<&str>) -> Result<String, FsError> {
        let p = self.node(path)?;
        if text.len() as u64 > TEXT_MAX {
            return Err(FsError::new("too_large", "a text file is at most 2 MiB"));
        }
        if text.contains('\0') {
            return Err(FsError::new("binary", "the text is not UTF-8"));
        }
        let check = |p: &Path| -> Result<(), FsError> {
            let Some(expect) = if_sha256.filter(|s| !s.is_empty()) else { return Ok(()) };
            match std::fs::read(p) {
                Ok(b) if mc_remote::sha256_hex(&b).eq_ignore_ascii_case(expect) => Ok(()),
                _ => Err(FsError::new("conflict", "the file changed since it was loaded")),
            }
        };
        check(&p)?;
        let part = PathBuf::from(format!("{}{PART}", p.display()));
        let w = std::fs::File::create(&part).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()));
        if let Err(e) = w {
            let _ = std::fs::remove_file(&part);
            return Err(io_err(e));
        }
        if let Err(e) = check(&p) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, &p).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            io_err(e)
        })?;
        Ok(mc_remote::sha256_hex(text.as_bytes()))
    }

    fn mkdir(&self, path: &RelPath) -> Result<(), FsError> {
        let p = self.path_of(path, false)?;
        if p.exists() && !p.is_dir() {
            return Err(FsError::new("exists", "a file of that name exists"));
        }
        std::fs::create_dir_all(&p).map_err(io_err)
    }

    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        let (f, t) = (self.node(from)?, self.node(to)?);
        if std::fs::symlink_metadata(&f).is_err() {
            return Err(FsError::new("not_found", "the source does not exist"));
        }
        if std::fs::symlink_metadata(&t).is_ok() {
            return Err(FsError::new("exists", "the target exists already"));
        }
        if to.as_str().starts_with(&format!("{}/", from.as_str())) {
            return Err(FsError::new("bad_args", "a folder cannot be moved into itself"));
        }
        std::fs::rename(&f, &t).map_err(io_err)
    }

    fn copy(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        let (f, t) = (self.node(from)?, self.node(to)?);
        if std::fs::symlink_metadata(&f).is_err() {
            return Err(FsError::new("not_found", "the source does not exist"));
        }
        if std::fs::symlink_metadata(&t).is_ok() {
            return Err(FsError::new("exists", "the target exists already"));
        }
        if from == to || to.as_str().starts_with(&format!("{}/", from.as_str())) {
            return Err(FsError::new("bad_args", "a folder cannot be copied into itself"));
        }
        let r = copy_tree(&f, &t, 0);
        if r.is_err() {
            // a half copy is not left behind
            let _ = std::fs::remove_dir_all(&t).or_else(|_| std::fs::remove_file(&t));
        }
        r
    }

    fn delete(&self, paths: &[RelPath]) -> Result<(), FsError> {
        let mut targets = Vec::new();
        for rel in paths {
            if rel.is_root() {
                return Err(FsError::new("bad_path", "the root itself cannot be deleted"));
            }
            let p = self.node(rel)?;
            if std::fs::symlink_metadata(&p).is_err() {
                return Err(FsError::new("not_found", format!("'{rel}' does not exist")));
            }
            targets.push(p);
        }
        for p in targets {
            let md = std::fs::symlink_metadata(&p).map_err(io_err)?;
            if md.file_type().is_symlink() {
                // the link itself goes, never its target
                std::fs::remove_file(&p).or_else(|_| std::fs::remove_dir(&p)).map_err(io_err)?;
            } else if md.is_dir() {
                std::fs::remove_dir_all(&p).map_err(io_err)?;
            } else {
                std::fs::remove_file(&p).map_err(io_err)?;
            }
        }
        Ok(())
    }

    fn tail(&self, path: &RelPath, size: u64, max: u64) -> Result<Vec<u8>, FsError> {
        let p = self.path_of(path, true)?;
        let mut f = std::fs::File::open(&p).map_err(io_err)?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(size);
        f.seek(SeekFrom::Start(len.saturating_sub(max))).map_err(io_err)?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).map_err(io_err)?;
        Ok(bytes)
    }
}

// ------------------------------------------------------------------------------------------------ remote

/// A server's folder (`root` = `server`) or backups folder (`backups`) on a Linux host, over the agent's `fs.*` ops.
pub struct RemoteFiles {
    conn: Box<dyn Fn() -> Option<Arc<SharedConn>> + Send + Sync>,
    server: String,
    root: &'static str,
}

impl RemoteFiles {
    /// `conn` answers the current connection of the host (none while it is offline); it is asked again for every operation, so a reconnect is used
    /// at once.
    pub fn new(server: &str, root: &'static str, conn: impl Fn() -> Option<Arc<SharedConn>> + Send + Sync + 'static) -> Self {
        RemoteFiles { conn: Box::new(conn), server: server.to_string(), root }
    }

    fn conn(&self) -> Result<Arc<SharedConn>, FsError> {
        match (self.conn)() {
            Some(c) if !c.is_closed() => Ok(c),
            _ => Err(FsError::offline("the host is not connected")),
        }
    }

    fn args(&self, path: &str) -> Value {
        json!({"server": self.server, "root": self.root, "path": path})
    }

    fn call(&self, op: &str, args: Value, timeout: Duration) -> Result<Value, FsError> {
        Ok(self.conn()?.request(op, args).wait(timeout)?)
    }
}

/// Waits for a transfer, copying its progress into `cx`; cancelling `cx` cancels the transfer.
fn drive(mut t: Transfer, cx: &XCtx) -> Result<Value, mc_remote::Error> {
    loop {
        cx.set_cur(t.bytes());
        if let Some(r) = t.poll() {
            cx.set_cur(t.bytes());
            return r;
        }
        if cx.cancelled() {
            t.cancel();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn local_or(slot: &ErrSlot, e: mc_remote::Error) -> FsError {
    match slot.lock().unwrap_or_else(|p| p.into_inner()).take() {
        Some(m) if matches!(e, mc_remote::Error::Io(_)) => FsError::new("io", format!("this PC's file: {m}")),
        _ => e.into(),
    }
}

impl FileOps for RemoteFiles {
    fn available(&self) -> bool {
        self.conn().is_ok()
    }

    fn list(&self, path: &RelPath) -> Result<Vec<Entry>, FsError> {
        let mut out = Vec::new();
        for page in 0.. {
            let mut args = self.args(path.as_str());
            args["page"] = json!(page);
            let v = self.call("fs.list", args, SHORT)?;
            for e in v["entries"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let Some(name) = e["name"].as_str() else { continue };
                let kind = match e["kind"].as_str() {
                    Some("dir") => Kind::Dir,
                    Some("link") => Kind::Link,
                    _ => Kind::File,
                };
                out.push(Entry { name: name.to_string(), kind, size: e["size"].as_u64().unwrap_or(0), mtime: e["mtime"].as_u64().unwrap_or(0) });
            }
            if !v["has_more"].as_bool().unwrap_or(false) || page > 1000 {
                break;
            }
        }
        sort_entries(&mut out);
        Ok(out)
    }

    fn download(&self, path: &RelPath, offset: u64, sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError> {
        let conn = self.conn()?;
        let slot = ErrSlot::default();
        let mut args = self.args(path.as_str());
        args["offset"] = json!(offset);
        let t = conn.download("fs.read", args, GuardWrite { inner: sink, slot: slot.clone() });
        let v = drive(t, cx).map_err(|e| local_or(&slot, e))?;
        Ok(Trailer { sha256: v["sha256"].as_str().unwrap_or("").to_string(), size: v["size"].as_u64().unwrap_or(0) })
    }

    fn upload(&self, path: &RelPath, src: Box<dyn Read + Send>, size: u64, mtime: Option<u64>, cx: &XCtx) -> Result<(), FsError> {
        let conn = self.conn()?;
        let slot = ErrSlot::default();
        let mut args = self.args(path.as_str());
        args["size"] = json!(size);
        if let Some(m) = mtime {
            args["mtime"] = json!(m);
        }
        let t = conn.upload("fs.write", args, GuardRead { inner: src, slot: slot.clone() }, size);
        drive(t, cx).map(|_| ()).map_err(|e| local_or(&slot, e))
    }

    fn zip(&self, paths: &[RelPath], sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<u64, FsError> {
        let conn = self.conn()?;
        let slot = ErrSlot::default();
        let mut args = self.args("");
        args["paths"] = json!(paths.iter().map(RelPath::as_str).collect::<Vec<_>>());
        let t = conn.download("fs.zip", args, GuardWrite { inner: sink, slot: slot.clone() });
        let v = drive(t, cx).map_err(|e| local_or(&slot, e))?;
        Ok(v["entries"].as_u64().unwrap_or(0))
    }

    fn zip_prepare(&self, paths: &[RelPath], cx: &XCtx) -> Result<Option<PreparedZip>, FsError> {
        let conn = self.conn()?;
        let mut args = self.args("");
        args["paths"] = json!(paths.iter().map(RelPath::as_str).collect::<Vec<_>>());
        let mut pending = conn.request("fs.zip_build", args);
        cx.set_status("Preparing the zip on the host...");
        let r = loop {
            if let Some(r) = pending.try_get() {
                break r;
            }
            if cx.cancelled() {
                pending.cancel();
                cx.set_status("");
                return Err(FsError::cancelled());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        cx.set_status("");
        match r {
            Ok(v) => match v["id"].as_str() {
                Some(id) => Ok(Some(PreparedZip { id: id.to_string(), size: v["size"].as_u64().unwrap_or(0), entries: v["entries"].as_u64().unwrap_or(0) })),
                None => Err(FsError::new("io", "the host's answer to fs.zip_build has no id")),
            },
            // an older agent, or no room for the zip on the host: the zip is streamed instead (and starts again if the connection is lost)
            Err(mc_remote::Error::Remote { code, .. }) if code == "unsupported" || code == "no_space" => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn zip_read(&self, id: &str, offset: u64, sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError> {
        let conn = self.conn()?;
        let slot = ErrSlot::default();
        let t = conn.download("fs.zip_read", json!({"id": id, "offset": offset}), GuardWrite { inner: sink, slot: slot.clone() });
        let v = drive(t, cx).map_err(|e| local_or(&slot, e))?;
        Ok(Trailer { sha256: v["sha256"].as_str().unwrap_or("").to_string(), size: v["size"].as_u64().unwrap_or(0) })
    }

    fn zip_drop(&self, id: &str) {
        let _ = self.call("fs.zip_drop", json!({"id": id}), SHORT);
    }

    fn text_get(&self, path: &RelPath) -> Result<TextFile, FsError> {
        let conn = self.conn()?;
        let sink = MemSink::default();
        let t = conn.download("fs.text_get", self.args(path.as_str()), sink.clone());
        t.wait()?;
        decode_text(sink.take())
    }

    fn text_put(&self, path: &RelPath, text: &str, if_sha256: Option<&str>) -> Result<String, FsError> {
        let conn = self.conn()?;
        let mut args = self.args(path.as_str());
        if let Some(s) = if_sha256.filter(|s| !s.is_empty()) {
            args["if_sha256"] = json!(s);
        }
        let bytes = text.as_bytes().to_vec();
        let size = bytes.len() as u64;
        let v = conn.upload("fs.text_put", args, io::Cursor::new(bytes), size).wait()?;
        Ok(v["sha256"].as_str().map(String::from).unwrap_or_else(|| mc_remote::sha256_hex(text.as_bytes())))
    }

    fn mkdir(&self, path: &RelPath) -> Result<(), FsError> {
        self.call("fs.mkdir", self.args(path.as_str()), SHORT).map(|_| ())
    }

    fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        let mut args = self.args("");
        args["from"] = json!(from.as_str());
        args["to"] = json!(to.as_str());
        self.call("fs.rename", args, SHORT).map(|_| ())
    }

    fn copy(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        let mut args = self.args("");
        args["from"] = json!(from.as_str());
        args["to"] = json!(to.as_str());
        self.call("fs.copy", args, LONG).map(|_| ())
    }

    fn delete(&self, paths: &[RelPath]) -> Result<(), FsError> {
        let mut args = self.args("");
        args["paths"] = json!(paths.iter().map(RelPath::as_str).collect::<Vec<_>>());
        self.call("fs.delete", args, LONG).map(|_| ())
    }

    fn tail(&self, path: &RelPath, size: u64, max: u64) -> Result<Vec<u8>, FsError> {
        let conn = self.conn()?;
        let sink = MemSink::default();
        let mut args = self.args(path.as_str());
        args["offset"] = json!(size.saturating_sub(max));
        conn.download("fs.read", args, sink.clone()).wait()?;
        Ok(sink.take())
    }
}

// ------------------------------------------------------------------------------------------------ drivers

/// Runs `attempt` until it does not fail with a lost connection or a `busy` host: then it waits (status text in `cx`) for the connection and
/// tries again, for ever, until the user cancels.
pub fn retrying<T>(ops: &dyn FileOps, cx: &XCtx, mut attempt: impl FnMut() -> Result<T, FsError>) -> Result<T, FsError> {
    loop {
        if cx.cancelled() {
            return Err(FsError::cancelled());
        }
        match attempt() {
            Err(e) if e.lost || e.is("busy") => {
                cx.set_status(if e.lost { "Connection lost. Waiting to resume..." } else { "Waiting for a free transfer on the host..." });
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(RETRY_PAUSE_MS.load(Ordering::Relaxed)) || !ops.available() {
                    if cx.cancelled() {
                        return Err(FsError::cancelled());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                cx.set_status("");
            }
            other => {
                cx.set_status("");
                return other;
            }
        }
    }
}

fn part_of(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn file_sha(path: &Path) -> io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

fn finish_part(part: &Path, dest: &Path) -> Result<(), FsError> {
    let _ = std::fs::remove_file(dest);
    std::fs::rename(part, dest).map_err(|e| FsError::new("io", format!("could not write {}: {e}", dest.display())))
}

/// Downloads `rel` to `dest` through `dest.part` (checked against the sha256, then renamed). A part left by an interrupted download is continued
/// (also after a restart of the Manager). `size_hint` is the size from the listing (for the progress bar).
pub fn download_file(ops: &dyn FileOps, rel: &RelPath, dest: &Path, size_hint: u64, cx: &XCtx) -> Result<(), FsError> {
    let part = part_of(dest);
    cx.set_total(size_hint);
    let mut restarted = false;
    loop {
        let r = retrying(ops, cx, || {
            let mut offset = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if size_hint > 0 && offset > size_hint {
                let _ = std::fs::remove_file(&part);
                offset = 0;
            }
            cx.set_base(offset);
            cx.set_cur(0);
            let f = std::fs::OpenOptions::new().create(true).append(true).open(&part).map_err(|e| FsError::new("io", format!("could not write {}: {e}", part.display())))?;
            ops.download(rel, offset, Box::new(f), cx)
        });
        match r {
            Ok(t) => {
                if !t.sha256.is_empty() && file_sha(&part).map_err(io_err)? != t.sha256 {
                    let _ = std::fs::remove_file(&part);
                    return Err(FsError::new("io", "the downloaded file does not match its checksum"));
                }
                return finish_part(&part, dest);
            }
            // the file on the host is shorter than the part (it changed): start again from the beginning, once
            Err(e) if e.is("bad_args") && !restarted => {
                restarted = true;
                let _ = std::fs::remove_file(&part);
            }
            Err(e) => {
                if !e.is("cancelled") && !e.lost {
                    let _ = std::fs::remove_file(&part);
                }
                return Err(e);
            }
        }
    }
}

/// Downloads files / folders as one zip at `dest` (through `dest.part`, renamed only when the zip is complete and checked).
///
/// A host that can (RM-8) builds the zip into a file first; the download of that file then resumes after any interruption, from the length of the
/// part. Anything else (a local server, an older agent, a full disk on the host) streams the zip, which starts again from the beginning after a lost
/// connection. Either way the `.part` is renamed to `dest` only after the whole zip arrived (checksum and zip directory checked): an interrupted or
/// cancelled download never leaves a file at `dest` that looks complete. A part from an earlier run is not continued (the host's zip has a new id).
pub fn download_zip(ops: &dyn FileOps, rels: &[RelPath], dest: &Path, cx: &XCtx) -> Result<u64, FsError> {
    let part = part_of(dest);
    let mut rebuilt = 0;
    loop {
        let Some(prep) = retrying(ops, cx, || ops.zip_prepare(rels, cx))? else {
            return download_zip_streaming(ops, rels, dest, &part, cx);
        };
        let _ = std::fs::remove_file(&part);
        cx.set_total(prep.size);
        let r = download_prepared(ops, &prep, dest, &part, cx);
        let gone = r.as_ref().is_err_and(|e| e.is("not_found"));
        if r.is_ok() || !gone || rebuilt >= 3 {
            ops.zip_drop(&prep.id);
            if r.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            return r.map(|()| prep.entries);
        }
        // the host lost the zip (restarted, cleaned up): build it again
        rebuilt += 1;
    }
}

fn download_prepared(ops: &dyn FileOps, prep: &PreparedZip, dest: &Path, part: &Path, cx: &XCtx) -> Result<(), FsError> {
    let t = retrying(ops, cx, || {
        let mut offset = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        if offset > prep.size {
            let _ = std::fs::remove_file(part);
            offset = 0;
        }
        cx.set_base(offset);
        cx.set_cur(0);
        let f = std::fs::OpenOptions::new().create(true).append(true).open(part).map_err(|e| FsError::new("io", format!("could not write {}: {e}", part.display())))?;
        ops.zip_read(&prep.id, offset, Box::new(io::BufWriter::new(f)), cx)
    });
    let checked = t.and_then(|t| {
        let len = std::fs::metadata(part).map(|m| m.len()).map_err(io_err)?;
        if len != prep.size || (t.size != 0 && t.size != prep.size) {
            return Err(FsError::new("io", "the downloaded zip has the wrong size"));
        }
        if !t.sha256.is_empty() && file_sha(part).map_err(io_err)? != t.sha256 {
            return Err(FsError::new("io", "the downloaded zip does not match its checksum"));
        }
        // the zip's own directory must read (a zip that ends early has none)
        let f = std::fs::File::open(part).map_err(io_err)?;
        zip::ZipArchive::new(f).map_err(|e| FsError::new("io", format!("the downloaded zip is damaged: {e}")))?;
        Ok(())
    });
    match checked {
        Ok(()) => finish_part(part, dest),
        Err(e) => {
            // a damaged or cancelled download is not kept (the part belongs to one zip of the host and is not resumed by a later run)
            let _ = std::fs::remove_file(part);
            Err(e)
        }
    }
}

/// The streamed zip (no resume: it is made while it is sent, so it starts again).
fn download_zip_streaming(ops: &dyn FileOps, rels: &[RelPath], dest: &Path, part: &Path, cx: &XCtx) -> Result<u64, FsError> {
    let r = retrying(ops, cx, || {
        cx.set_cur(0);
        let f = std::fs::File::create(part).map_err(|e| FsError::new("io", format!("could not write {}: {e}", part.display())))?;
        ops.zip(rels, Box::new(io::BufWriter::new(f)), cx)
    });
    match r {
        Ok(n) => finish_part(part, dest).map(|()| n),
        Err(e) => {
            let _ = std::fs::remove_file(part);
            Err(e)
        }
    }
}

fn mtime_of(md: &std::fs::Metadata) -> Option<u64> {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs())
}

/// Uploads one file of this PC as `rel` (an interrupted upload continues where the host's `.mcpart` stopped).
pub fn upload_file(ops: &dyn FileOps, local: &Path, rel: &RelPath, cx: &XCtx) -> Result<(), FsError> {
    let md = std::fs::metadata(local).map_err(|e| FsError::new("io", format!("could not read {}: {e}", local.display())))?;
    let (size, mtime) = (md.len(), mtime_of(&md));
    retrying(ops, cx, || {
        let f = std::fs::File::open(local).map_err(|e| FsError::new("io", format!("could not read {}: {e}", local.display())))?;
        ops.upload(rel, Box::new(f), size, mtime, cx)
    })
}

/// What an upload of a folder of this PC will create: its folders (parents first) and files, as paths below the destination folder.
fn walk_local(root: &Path, rel: &RelPath, dirs: &mut Vec<RelPath>, files: &mut Vec<(PathBuf, RelPath, u64)>, depth: usize) -> Result<(), FsError> {
    if depth > 30 {
        return Err(FsError::new("bad_path", "the folder is nested too deep"));
    }
    let mut names: Vec<(String, std::fs::Metadata)> = std::fs::read_dir(root)
        .map_err(|e| FsError::new("io", format!("could not read {}: {e}", root.display())))?
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, std::fs::symlink_metadata(e.path()).ok()?)))
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, md) in names {
        if md.file_type().is_symlink() {
            continue;
        }
        let child = rel.join(&name).map_err(|e| FsError::new("bad_path", format!("'{name}' cannot be uploaded: {e}")))?;
        if md.is_dir() {
            dirs.push(child.clone());
            walk_local(&root.join(&name), &child, dirs, files, depth + 1)?;
        } else {
            files.push((root.join(&name), child, md.len()));
        }
    }
    Ok(())
}

/// Uploads a file or a whole folder of this PC into the folder `dest_dir` (a folder keeps its name). One transfer for the folder: its
/// sub-folders are created first, then the files one by one.
pub fn upload_tree(ops: &dyn FileOps, local: &Path, dest_dir: &RelPath, cx: &XCtx) -> Result<(), FsError> {
    let name = local.file_name().and_then(|n| n.to_str()).ok_or_else(|| FsError::new("bad_path", "this file has no usable name"))?;
    let target = dest_dir.join(name).map_err(|e| FsError::new("bad_path", format!("'{name}' cannot be uploaded: {e}")))?;
    let md = std::fs::metadata(local).map_err(|e| FsError::new("io", format!("could not read {}: {e}", local.display())))?;
    if !md.is_dir() {
        cx.set_total(md.len());
        return upload_file(ops, local, &target, cx);
    }
    let (mut dirs, mut files) = (vec![target.clone()], Vec::new());
    walk_local(local, &target, &mut dirs, &mut files, 0)?;
    cx.set_total(files.iter().map(|f| f.2).sum());
    for d in &dirs {
        retrying(ops, cx, || ops.mkdir(d))?;
    }
    for (path, rel, size) in &files {
        upload_file(ops, path, rel, cx)?;
        cx.finish_file(*size);
    }
    Ok(())
}

/// At most N transfers run at a time (the agent allows 4 per PC); the others wait in "Waiting for a free slot".
pub struct Slots {
    used: Mutex<usize>,
    cv: Condvar,
    max: usize,
}

impl Slots {
    pub fn new(max: usize) -> Self {
        Slots { used: Mutex::new(0), cv: Condvar::new(), max }
    }

    /// False when `cx` was cancelled while waiting.
    pub fn acquire(&self, cx: &XCtx) -> bool {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        while *used >= self.max {
            if cx.cancelled() {
                return false;
            }
            cx.set_status("Waiting for a free slot...");
            used = self.cv.wait_timeout(used, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        }
        *used += 1;
        cx.set_status("");
        true
    }

    pub fn release(&self) {
        *self.used.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.cv.notify_one();
    }
}

/// "name copy.ext", then "name copy 2.ext", ... : the first name not in `taken` (paste of a copy next to the original).
pub fn copy_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 1u32;
    loop {
        let cand = if n == 1 { format!("{stem} copy{ext}") } else { format!("{stem} copy {n}{ext}") };
        if !taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

// ------------------------------------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn rp(s: &str) -> RelPath {
        RelPath::parse(s).unwrap()
    }

    fn names(v: &[Entry]) -> Vec<String> {
        v.iter().map(|e| e.name.clone()).collect()
    }

    /// The op suite both ends pass: list / mkdir / upload / text with conflict / copy / move / zip / download (also from an offset) / delete / tail.
    pub(super) fn suite(ops: &dyn FileOps) {
        let cx = XCtx::new(0);
        ops.mkdir(&rp("t")).unwrap();
        ops.mkdir(&rp("t/sub")).unwrap();
        // upload: a small text file and a 200 kB binary one
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8 + 1).chain([0, 7]).collect();
        ops.upload(&rp("t/a.txt"), Box::new(io::Cursor::new(b"hello".to_vec())), 5, Some(1_700_000_000), &cx).unwrap();
        ops.upload(&rp("t/sub/b.bin"), Box::new(io::Cursor::new(big.clone())), big.len() as u64, None, &cx).unwrap();
        let l = ops.list(&rp("t")).unwrap();
        assert_eq!(names(&l), ["sub", "a.txt"], "folders first");
        assert_eq!((l[1].kind, l[1].size, l[1].mtime), (Kind::File, 5, 1_700_000_000));
        assert_eq!(l[0].kind, Kind::Dir);
        assert!(ops.list(&rp("nope")).unwrap_err().is("not_found"));
        // text: read, save with the version, a stale version is a conflict, binary is refused
        let t = ops.text_get(&rp("t/a.txt")).unwrap();
        assert_eq!(t.text, "hello");
        let sha2 = ops.text_put(&rp("t/a.txt"), "hello world\n", Some(&t.sha256)).unwrap();
        let e = ops.text_put(&rp("t/a.txt"), "other", Some(&t.sha256)).unwrap_err();
        assert!(e.is("conflict"), "{e:?}");
        let now = ops.text_get(&rp("t/a.txt")).unwrap();
        assert_eq!((now.text.as_str(), now.sha256.as_str()), ("hello world\n", sha2.as_str()));
        ops.text_put(&rp("t/new.txt"), "fresh", None).unwrap();
        assert_eq!(ops.text_get(&rp("t/new.txt")).unwrap().text, "fresh");
        assert!(ops.text_put(&rp("t/gone.txt"), "x", Some("00")).unwrap_err().is("conflict"), "a missing file with a version is a conflict");
        assert!(ops.text_get(&rp("t/sub/b.bin")).unwrap_err().is("binary"));
        // copy a folder, onto an existing name, a folder into itself
        ops.copy(&rp("t/sub"), &rp("t/sub2")).unwrap();
        assert_eq!(names(&ops.list(&rp("t/sub2")).unwrap()), ["b.bin"]);
        assert!(ops.copy(&rp("t/sub"), &rp("t/sub2")).unwrap_err().is("exists"));
        assert!(ops.copy(&rp("t/sub"), &rp("t/sub/in")).unwrap_err().is("bad_args"));
        // move (rename), onto an existing name, from a missing source
        ops.rename(&rp("t/a.txt"), &rp("t/c.txt")).unwrap();
        assert!(ops.rename(&rp("t/c.txt"), &rp("t/new.txt")).unwrap_err().is("exists"));
        assert!(ops.rename(&rp("t/zzz"), &rp("t/yyy")).unwrap_err().is("not_found"));
        ops.rename(&rp("t/new.txt"), &rp("t/sub/moved.txt")).unwrap();
        assert_eq!(names(&ops.list(&rp("t/sub")).unwrap()), ["b.bin", "moved.txt"]);
        // zip of a folder and a file
        let mem = MemSink::default();
        let n = ops.zip(&[rp("t/sub"), rp("t/c.txt")], Box::new(mem.clone()), &cx).unwrap();
        let mut z = zip::ZipArchive::new(io::Cursor::new(mem.take())).unwrap();
        let mut got: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        got.sort();
        assert_eq!(got, ["c.txt", "sub/", "sub/b.bin", "sub/moved.txt"]);
        assert_eq!(n, 4);
        let mut buf = Vec::new();
        z.by_name("sub/b.bin").unwrap().read_to_end(&mut buf).unwrap();
        assert_eq!(buf, big);
        assert!(ops.zip(&[rp("t/missing")], Box::new(MemSink::default()), &cx).is_err());
        // download whole and from an offset (the trailer is of the whole file)
        let sha = mc_remote::sha256_hex(&big);
        let mem = MemSink::default();
        let tr = ops.download(&rp("t/sub/b.bin"), 0, Box::new(mem.clone()), &cx).unwrap();
        assert_eq!((tr.sha256.as_str(), tr.size), (sha.as_str(), big.len() as u64));
        assert_eq!(mem.take(), big);
        let tr = ops.download(&rp("t/sub/b.bin"), 150_000, Box::new(mem.clone()), &cx).unwrap();
        assert_eq!((tr.sha256.as_str(), tr.size), (sha.as_str(), big.len() as u64));
        assert_eq!(mem.take(), big[150_000..]);
        assert!(ops.download(&rp("t/sub/b.bin"), big.len() as u64 + 1, Box::new(MemSink::default()), &cx).is_err());
        assert!(ops.download(&rp("t/nope"), 0, Box::new(MemSink::default()), &cx).unwrap_err().is("not_found"));
        // tail
        assert_eq!(ops.tail(&rp("t/sub/b.bin"), big.len() as u64, 1000).unwrap(), big[big.len() - 1000..]);
        // delete (several at once), a missing one, the root
        ops.delete(&[rp("t/sub2"), rp("t/c.txt")]).unwrap();
        assert_eq!(names(&ops.list(&rp("t")).unwrap()), ["sub"]);
        assert!(ops.delete(&[rp("t/c.txt")]).unwrap_err().is("not_found"));
        assert!(ops.delete(&[RelPath::root()]).is_err());
        ops.delete(&[rp("t")]).unwrap();
        assert!(!names(&ops.list(&RelPath::root()).unwrap()).contains(&"t".to_string()));
    }

    #[test]
    fn local_files_pass_the_op_suite() {
        let d = tempfile::tempdir().unwrap();
        suite(&LocalFiles::new(d.path().to_path_buf()));
    }

    #[test]
    fn local_files_stay_inside_their_root() {
        let d = tempfile::tempdir().unwrap();
        let (root, outside) = (d.path().join("root"), d.path().join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "s").unwrap();
        let ops = LocalFiles::new(root.clone());
        // `..` and absolute paths cannot even be named
        assert!(RelPath::parse("../outside").is_err() && RelPath::parse("/etc").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            assert_eq!(ops.list(&RelPath::root()).unwrap()[0].kind, Kind::Link);
            assert!(ops.list(&rp("link")).unwrap_err().is("bad_path"));
            assert!(ops.text_get(&rp("link/secret.txt")).unwrap_err().is("bad_path"));
            assert!(ops.text_put(&rp("link/x.txt"), "x", None).unwrap_err().is("bad_path"));
            // deleting the link removes the link, not its target
            ops.delete(&[rp("link")]).unwrap();
            assert!(outside.join("secret.txt").exists());
        }
        let _ = &ops;
    }

    #[test]
    fn a_new_name_for_a_pasted_copy() {
        let taken = |n: &str| ["a.txt", "a copy.txt", "world", "world copy"].contains(&n);
        assert_eq!(copy_name("a.txt", &taken), "a copy 2.txt");
        assert_eq!(copy_name("world", &taken), "world copy 2");
        assert_eq!(copy_name("b.tar.gz", &taken), "b.tar copy.gz");
        assert_eq!(copy_name(".hidden", &taken), ".hidden copy");
    }

    /// A connection that is "lost" for the first attempts: the driver waits and resumes; a cancelled one ends.
    #[test]
    fn a_transfer_waits_for_the_connection_and_resumes() {
        struct Flaky {
            fails: Mutex<u32>,
            inner: LocalFiles,
        }
        impl FileOps for Flaky {
            fn available(&self) -> bool {
                true
            }
            fn list(&self, p: &RelPath) -> Result<Vec<Entry>, FsError> {
                self.inner.list(p)
            }
            fn download(&self, p: &RelPath, offset: u64, mut sink: Box<dyn Write + Send>, cx: &XCtx) -> Result<Trailer, FsError> {
                let mut f = self.fails.lock().unwrap();
                if *f > 0 {
                    *f -= 1;
                    // the connection drops after 3 kB: that much arrived
                    let mem = MemSink::default();
                    let _ = self.inner.download(p, offset, Box::new(mem.clone()), cx);
                    let part = mem.take();
                    sink.write_all(&part[..3000.min(part.len())]).unwrap();
                    return Err(FsError::offline("the connection is gone"));
                }
                self.inner.download(p, offset, sink, cx)
            }
            fn upload(&self, p: &RelPath, s: Box<dyn Read + Send>, size: u64, m: Option<u64>, cx: &XCtx) -> Result<(), FsError> {
                let mut f = self.fails.lock().unwrap();
                if *f > 0 {
                    *f -= 1;
                    return Err(FsError::new("busy", "too many transfers"));
                }
                self.inner.upload(p, s, size, m, cx)
            }
            fn zip(&self, p: &[RelPath], s: Box<dyn Write + Send>, cx: &XCtx) -> Result<u64, FsError> {
                self.inner.zip(p, s, cx)
            }
            fn text_get(&self, p: &RelPath) -> Result<TextFile, FsError> {
                self.inner.text_get(p)
            }
            fn text_put(&self, p: &RelPath, t: &str, i: Option<&str>) -> Result<String, FsError> {
                self.inner.text_put(p, t, i)
            }
            fn mkdir(&self, p: &RelPath) -> Result<(), FsError> {
                self.inner.mkdir(p)
            }
            fn rename(&self, a: &RelPath, b: &RelPath) -> Result<(), FsError> {
                self.inner.rename(a, b)
            }
            fn copy(&self, a: &RelPath, b: &RelPath) -> Result<(), FsError> {
                self.inner.copy(a, b)
            }
            fn delete(&self, p: &[RelPath]) -> Result<(), FsError> {
                self.inner.delete(p)
            }
            fn tail(&self, p: &RelPath, s: u64, m: u64) -> Result<Vec<u8>, FsError> {
                self.inner.tail(p, s, m)
            }
        }
        RETRY_PAUSE_MS.store(10, Ordering::Relaxed);
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("srv");
        std::fs::create_dir_all(&root).unwrap();
        let data: Vec<u8> = (0..50_000u32).map(|i| (i % 253) as u8).collect();
        std::fs::write(root.join("big.bin"), &data).unwrap();
        let ops = Flaky { fails: Mutex::new(2), inner: LocalFiles::new(root.clone()) };
        // download: two drops, each after 3000 bytes; the third attempt continues from the part and the checksum matches
        let dest = d.path().join("got.bin");
        let cx = XCtx::new(0);
        download_file(&ops, &rp("big.bin"), &dest, data.len() as u64, &cx).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_of(&dest).exists());
        assert_eq!(cx.done(), data.len() as u64);
        // upload of a folder tree: a busy answer is retried
        let src = d.path().join("pack");
        std::fs::create_dir_all(src.join("inner")).unwrap();
        std::fs::write(src.join("one.txt"), "1").unwrap();
        std::fs::write(src.join("inner/two.txt"), "22").unwrap();
        *ops.fails.lock().unwrap() = 1;
        let cx = XCtx::new(0);
        upload_tree(&ops, &src, &RelPath::root(), &cx).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("pack/inner/two.txt")).unwrap(), "22");
        assert_eq!((cx.done(), cx.total()), (3, 3));
        // a cancelled transfer returns `cancelled`
        let cx = XCtx::new(0);
        cx.cancel();
        assert!(download_file(&ops, &rp("big.bin"), &d.path().join("x.bin"), 0, &cx).unwrap_err().is("cancelled"));
    }

    #[test]
    fn a_dropped_download_keeps_its_part_and_a_bad_checksum_removes_it() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("srv");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("f.txt"), "0123456789").unwrap();
        let ops = LocalFiles::new(root);
        // a part from an earlier run with wrong bytes: the checksum of the whole file catches it
        let dest = d.path().join("f.txt");
        std::fs::write(part_of(&dest), "XXXX").unwrap();
        let e = download_file(&ops, &rp("f.txt"), &dest, 10, &XCtx::new(0)).unwrap_err();
        assert!(e.is("io") && !part_of(&dest).exists() && !dest.exists(), "{e:?}");
        // a right part continues
        std::fs::write(part_of(&dest), "0123").unwrap();
        download_file(&ops, &rp("f.txt"), &dest, 10, &XCtx::new(0)).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "0123456789");
    }

    #[test]
    fn slots_limit_the_running_transfers() {
        let s = Slots::new(1);
        let a = XCtx::new(0);
        assert!(s.acquire(&a));
        let b = XCtx::new(0);
        b.cancel();
        assert!(!s.acquire(&b), "a cancelled wait gives up");
        s.release();
        assert!(s.acquire(&b));
    }

    #[test]
    fn a_zip_download_writes_a_zip_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("srv");
        std::fs::create_dir_all(root.join("w/region")).unwrap();
        std::fs::write(root.join("w/level.dat"), "L").unwrap();
        std::fs::write(root.join("w/region/r.mca"), "R").unwrap();
        let dest = d.path().join("w.zip");
        let n = download_zip(&LocalFiles::new(root), &[rp("w")], &dest, &XCtx::new(0)).unwrap();
        assert_eq!(n, 4);
        let mut z = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        assert!(z.by_name("w/region/r.mca").is_ok() && z.by_name("w/level.dat").is_ok());
        assert!(!part_of(&dest).exists());
    }

    /// RM-8: a zip the host built is downloaded in pieces: a lost connection continues at the part's length, a zip the host lost is built again, and a
    /// download that is damaged, short or cancelled never leaves a file at the destination.
    #[test]
    fn a_zip_download_resumes_and_never_leaves_a_broken_zip() {
        use std::sync::atomic::AtomicU32;
        #[derive(Clone, Copy)]
        enum Step {
            Lost(usize),
            Gone,
            BadSha,
            Short,
        }
        struct ZipHost {
            bytes: Vec<u8>,
            steps: Mutex<Vec<Step>>,
            prepares: AtomicU32,
            offer: bool,
        }
        impl FileOps for ZipHost {
            fn available(&self) -> bool {
                true
            }
            fn zip_prepare(&self, _p: &[RelPath], _cx: &XCtx) -> Result<Option<PreparedZip>, FsError> {
                self.prepares.fetch_add(1, Ordering::Relaxed);
                Ok(self.offer.then(|| PreparedZip { id: "id".into(), size: self.bytes.len() as u64, entries: 2 }))
            }
            fn zip_read(&self, _id: &str, offset: u64, mut sink: Box<dyn Write + Send>, _cx: &XCtx) -> Result<Trailer, FsError> {
                let rest = &self.bytes[offset as usize..];
                let step = {
                    let mut s = self.steps.lock().unwrap();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.remove(0))
                    }
                };
                let full = Trailer { sha256: mc_remote::sha256_hex(&self.bytes), size: self.bytes.len() as u64 };
                match step {
                    Some(Step::Lost(n)) => {
                        sink.write_all(&rest[..n.min(rest.len())]).unwrap();
                        sink.flush().unwrap();
                        Err(FsError::offline("the connection is gone"))
                    }
                    Some(Step::Gone) => Err(FsError::new("not_found", "the zip is gone")),
                    Some(Step::BadSha) => {
                        sink.write_all(rest).unwrap();
                        sink.flush().unwrap();
                        Ok(Trailer { sha256: "00".repeat(32), size: full.size })
                    }
                    Some(Step::Short) => {
                        let half = &rest[..rest.len() / 2];
                        sink.write_all(half).unwrap();
                        sink.flush().unwrap();
                        Ok(Trailer { sha256: full.sha256.clone(), size: full.size })
                    }
                    None => {
                        sink.write_all(rest).unwrap();
                        sink.flush().unwrap();
                        Ok(full)
                    }
                }
            }
            fn zip(&self, _p: &[RelPath], mut s: Box<dyn Write + Send>, _cx: &XCtx) -> Result<u64, FsError> {
                s.write_all(&self.bytes).unwrap();
                s.flush().unwrap();
                Ok(2)
            }
            fn list(&self, _p: &RelPath) -> Result<Vec<Entry>, FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn download(&self, _p: &RelPath, _o: u64, _s: Box<dyn Write + Send>, _c: &XCtx) -> Result<Trailer, FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn upload(&self, _p: &RelPath, _s: Box<dyn Read + Send>, _z: u64, _m: Option<u64>, _c: &XCtx) -> Result<(), FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn text_get(&self, _p: &RelPath) -> Result<TextFile, FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn text_put(&self, _p: &RelPath, _t: &str, _i: Option<&str>) -> Result<String, FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn mkdir(&self, _p: &RelPath) -> Result<(), FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn rename(&self, _a: &RelPath, _b: &RelPath) -> Result<(), FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn copy(&self, _a: &RelPath, _b: &RelPath) -> Result<(), FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn delete(&self, _p: &[RelPath]) -> Result<(), FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
            fn tail(&self, _p: &RelPath, _s: u64, _m: u64) -> Result<Vec<u8>, FsError> {
                Err(FsError::new("unsupported", "not in this test"))
            }
        }
        RETRY_PAUSE_MS.store(10, Ordering::Relaxed);
        // a real zip (so the check of its directory passes)
        let mut buf = io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("world/level.dat", o).unwrap();
            z.write_all(&(0..30_000u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>()).unwrap();
            z.finish().unwrap();
        }
        let bytes = buf.into_inner();
        let host = |steps: Vec<Step>, offer: bool| ZipHost { bytes: bytes.clone(), steps: Mutex::new(steps), prepares: AtomicU32::new(0), offer };
        let d = tempfile::tempdir().unwrap();
        let rels = [rp("world")];

        // two lost connections: the third read continues at the part's length; the zip was built once
        let (dest, h) = (d.path().join("a.zip"), host(vec![Step::Lost(1000), Step::Lost(500)], true));
        let cx = XCtx::new(0);
        assert_eq!(download_zip(&h, &rels, &dest, &cx).unwrap(), 2);
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        assert!(!part_of(&dest).exists());
        assert_eq!(h.prepares.load(Ordering::Relaxed), 1);
        assert_eq!((cx.done(), cx.total()), (bytes.len() as u64, bytes.len() as u64));

        // the host lost the zip half way (restarted): it is built again and the download starts from the beginning
        let (dest, h) = (d.path().join("b.zip"), host(vec![Step::Lost(700), Step::Gone], true));
        download_zip(&h, &rels, &dest, &XCtx::new(0)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        assert_eq!(h.prepares.load(Ordering::Relaxed), 2);

        // a wrong checksum, or a zip that ends early, is an error and leaves nothing
        for (name, step) in [("c.zip", Step::BadSha), ("d.zip", Step::Short)] {
            let (dest, h) = (d.path().join(name), host(vec![step], true));
            let e = download_zip(&h, &rels, &dest, &XCtx::new(0)).unwrap_err();
            assert!(e.is("io"), "{name}: {e:?}");
            assert!(!dest.exists() && !part_of(&dest).exists(), "{name}: nothing is left");
        }
        // a host that keeps losing the zip is given up on (no endless rebuilding)
        let (dest, h) = (d.path().join("e.zip"), host(vec![Step::Gone, Step::Gone, Step::Gone, Step::Gone, Step::Gone], true));
        assert!(download_zip(&h, &rels, &dest, &XCtx::new(0)).unwrap_err().is("not_found"));
        assert!(!dest.exists() && !part_of(&dest).exists());
        // cancelled: no file at all
        let (dest, h) = (d.path().join("f.zip"), host(vec![], true));
        let cx = XCtx::new(0);
        cx.cancel();
        assert!(download_zip(&h, &rels, &dest, &cx).unwrap_err().is("cancelled"));
        assert!(!dest.exists() && !part_of(&dest).exists());
        // a host without the resumable zip (an older agent): the streamed zip, through the same part and rename
        let (dest, h) = (d.path().join("g.zip"), host(vec![], false));
        assert_eq!(download_zip(&h, &rels, &dest, &XCtx::new(0)).unwrap(), 2);
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        assert!(!part_of(&dest).exists());
        // a part left by an earlier run is not mistaken for this zip's
        let (dest, h) = (d.path().join("h.zip"), host(vec![], true));
        std::fs::write(part_of(&dest), b"leftover of another zip").unwrap();
        download_zip(&h, &rels, &dest, &XCtx::new(0)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    }

    /// The same suite against the real agent (in-process, 127.0.0.1, a temp root).
    #[cfg(unix)]
    #[test]
    fn remote_files_pass_the_op_suite() {
        use mc_agent::daemon::{Daemon, DaemonOptions};
        use mc_agent::state;
        use mc_remote::{Conn, Keypair, Options};
        let fast = || Options { pair_interval: Duration::ZERO, recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() };
        let t = tempfile::tempdir().unwrap();
        let mut o = DaemonOptions::new(t.path());
        o.port = Some(0);
        o.bind = Some("127.0.0.1".into());
        o.timing = mc_agent::supervisor::Timing::fast();
        o.remote = fast();
        o.policy_poll = Duration::ZERO;
        o.schedule = false;
        o.boot = false;
        let d = Daemon::start(o).unwrap();
        d.supervisor().create("s1").unwrap();
        let code = state::write_new_code(d.paths()).unwrap();
        let key = Keypair::generate().unwrap();
        let (c, _) = Conn::pair_with(d.addr, &code, &key, &fast()).unwrap();
        c.request("pair.finish", json!({"pc_name": "test"})).wait(Duration::from_secs(10)).unwrap();
        drop(c);
        let conn = Arc::new(SharedConn::new(Conn::connect_with(d.addr, &key, &d.public_key, &fast()).unwrap()));
        let c2 = conn.clone();
        let ops = RemoteFiles::new("s1", "server", move || Some(c2.clone()));
        assert!(ops.available());
        suite(&ops);
        // the root switch: the backups folder is another root of the same server
        let c3 = conn.clone();
        let backups = RemoteFiles::new("s1", "backups", move || Some(c3.clone()));
        assert!(backups.list(&RelPath::root()).unwrap().is_empty());
        backups.upload(&rp("x.zip"), Box::new(io::Cursor::new(vec![1u8, 2, 3])), 3, None, &XCtx::new(0)).unwrap();
        assert_eq!(names(&backups.list(&RelPath::root()).unwrap()), ["x.zip"]);
        assert!(d.paths().backups().join("s1").join("x.zip").exists());
        // folders upload as one transfer and come back as a zip, through the same drivers the page uses
        let src = t.path().join("pack");
        std::fs::create_dir_all(src.join("inner")).unwrap();
        std::fs::write(src.join("one.txt"), "1").unwrap();
        std::fs::write(src.join("inner/two.txt"), "22").unwrap();
        let cx = XCtx::new(0);
        upload_tree(&ops, &src, &RelPath::root(), &cx).unwrap();
        assert_eq!((cx.done(), cx.total()), (3, 3));
        assert_eq!(std::fs::read_to_string(d.paths().server_dir("s1").join("pack/inner/two.txt")).unwrap(), "22");
        let dest = t.path().join("pack.zip");
        download_zip(&ops, &[rp("pack")], &dest, &XCtx::new(0)).unwrap();
        let z = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        assert!(z.file_names().any(|n| n.is_ok_and(|n| n == "pack/inner/two.txt")));
        let one = t.path().join("one.txt");
        download_file(&ops, &rp("pack/one.txt"), &one, 1, &XCtx::new(0)).unwrap();
        assert_eq!(std::fs::read_to_string(one).unwrap(), "1");
        // a closed connection: `lost`, and the driver waits for it (a cancel ends the wait)
        conn.close();
        assert!(!ops.available());
        let e = ops.list(&RelPath::root()).unwrap_err();
        assert!(e.lost, "{e:?}");
        let cx = XCtx::new(0);
        cx.cancel();
        assert!(download_file(&ops, &rp("pack/one.txt"), &t.path().join("two.txt"), 1, &cx).unwrap_err().is("cancelled"));
        d.shutdown();
    }
}
