//! RM-3: the file API of the agent (plan section 2 "Path safety" and section 3 `fs.*`).
//!
//! Every request names `{server, root, path}`; `root` is `"server"` (`servers/<server>/`) or `"backups"` (`backups/<server>/`) and nothing else
//! is reachable. The path is a [`RelPath`] (no `..`, no absolute path, no `\`, no NUL) and every operation goes through a
//! `cap_std::fs::Dir` opened on the root, so a symlink that points outside the root fails (`bad_path`) whatever the path says. Listings report
//! symlinks as `link` and never follow them; copy keeps a link a link, zip leaves links out, delete removes the link itself.
//!
//! Writes go to `<name>.mcpart` in the same folder, are synced and renamed; a cancelled or broken upload keeps the part for the next try
//! (`resume_from`). `*.mcpart` files are hidden from listings. At most [`MAX_TRANSFERS`] data transfers run at once per paired PC (`busy`).

use crate::ops::{Ctx, Table};
use crate::state::hex;
use crate::supervisor::SupErr;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use mc_remote::{ConnHandle, Inbound, RelPath, Request, Stream};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// A write is refused (`no_space`) when the free space would drop below this.
pub static MIN_FREE_BYTES: AtomicU64 = AtomicU64::new(1 << 30);
/// Concurrent data transfers per paired PC; the rest get `busy`.
pub const MAX_TRANSFERS: usize = 4;
/// Entries per `fs.list` page (a page must fit one JSON frame).
pub const LIST_PAGE: usize = 200;
/// `fs.text_get` / `fs.text_put` size limit.
pub const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// `fs.watch` poll interval.
pub const WATCH_POLL: Duration = Duration::from_secs(2);
pub(crate) const PART: &str = ".mcpart";
const MAX_WATCHED: usize = 64;
pub(crate) const CHUNK: usize = 60_000;

pub fn register(t: &mut Table) {
    t.cap("files");
    t.op("fs.list", |c, r| run(c, r, list));
    t.op("fs.read", read);
    t.op("fs.write", write);
    t.op("fs.text_get", text_get);
    t.op("fs.text_put", text_put);
    t.op("fs.mkdir", |c, r| run(c, r, mkdir));
    t.op("fs.rename", |c, r| run(c, r, rename));
    t.op("fs.copy", |c, r| run(c, r, copy));
    t.op("fs.delete", |c, r| run(c, r, delete));
    t.op("fs.zip", zip);
    t.op("fs.watch", watch);
}

// ---- shared helpers (also used by worlds_api / backup) ----

pub(crate) fn answer(req: Request, r: Result<Value, SupErr>) {
    let _ = match r {
        Ok(v) => req.ok(v),
        Err(e) => req.err(e.code, &e.msg),
    };
}

fn run(ctx: &Ctx, req: Request, f: fn(&Ctx, &Request) -> Result<Value, SupErr>) {
    let r = f(ctx, &req);
    answer(req, r);
}

pub(crate) fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, SupErr> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| SupErr::new("bad_args", format!("'{key}' is missing")))
}

pub(crate) fn u64_arg(args: &Value, key: &str) -> Result<u64, SupErr> {
    args.get(key).and_then(Value::as_u64).ok_or_else(|| SupErr::new("bad_args", format!("'{key}' is missing")))
}

fn rel_arg(args: &Value, key: &str) -> Result<RelPath, SupErr> {
    RelPath::parse(str_arg(args, key)?).map_err(|e| SupErr::new("bad_path", e.to_string()))
}

/// A path that names a file or folder inside the root (not the root itself).
fn node_arg(args: &Value, key: &str) -> Result<RelPath, SupErr> {
    let p = rel_arg(args, key)?;
    if p.is_root() {
        return Err(SupErr::new("bad_path", "the root itself cannot be used here"));
    }
    Ok(p)
}

/// The plan's error code of an I/O error. A path that leaves the root (cap-std's "outside" error, `EXDEV` of `RESOLVE_BENEATH`, a link loop) is
/// `bad_path`.
pub(crate) fn map_io(e: &io::Error) -> SupErr {
    use io::ErrorKind as K;
    let text = e.to_string();
    #[cfg(unix)]
    let escape = matches!(e.raw_os_error(), Some(c) if c == libc::EXDEV || c == libc::ELOOP) || text.contains("outside");
    #[cfg(not(unix))]
    let escape = text.contains("outside");
    if escape {
        return SupErr::new("bad_path", "the path leaves the folder it is confined to");
    }
    match e.kind() {
        K::NotFound => SupErr::new("not_found", text),
        K::AlreadyExists => SupErr::new("exists", text),
        K::PermissionDenied => SupErr::new("denied", text),
        K::DirectoryNotEmpty => SupErr::new("not_empty", text),
        K::NotADirectory | K::IsADirectory => SupErr::new("bad_path", text),
        _ => SupErr::new("io", text),
    }
}

pub(crate) fn io_err(e: io::Error) -> SupErr {
    map_io(&e)
}

pub(crate) fn stream_err(e: impl std::fmt::Display) -> SupErr {
    SupErr::new("io", format!("the connection is gone: {e}"))
}

/// An opened root: the confined handle and its path (for the free-space check).
pub struct Root {
    pub dir: Dir,
    pub path: PathBuf,
}

/// `{server, root}` of a request -> the root folder. `backups/<server>` is created when missing.
pub fn open_root(ctx: &Ctx, args: &Value) -> Result<Root, SupErr> {
    let server = str_arg(args, "server")?;
    mc_host::profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
    let sdir = ctx.paths.server_dir(server);
    if !sdir.is_dir() {
        return Err(SupErr::new("not_found", format!("no server named '{server}'")));
    }
    let path = match str_arg(args, "root")? {
        "server" => sdir,
        "backups" => {
            let b = ctx.paths.backups().join(server);
            std::fs::create_dir_all(&b).map_err(io_err)?;
            b
        }
        other => return Err(SupErr::new("bad_path", format!("unknown root '{other}'"))),
    };
    let dir = Dir::open_ambient_dir(&path, ambient_authority()).map_err(io_err)?;
    Ok(Root { dir, path })
}

/// The folder that holds `rel` and its last component.
fn split(root: &Dir, rel: &RelPath) -> Result<(Dir, String), SupErr> {
    let name = rel.file_name().ok_or_else(|| SupErr::new("bad_path", "a file name is needed"))?.to_string();
    let parent = match rel.parent() {
        Some(par) if !par.is_root() => root.open_dir(par.as_str()).map_err(io_err)?,
        _ => root.try_clone().map_err(io_err)?,
    };
    Ok((parent, name))
}

/// Whether something (a file, a folder, a link itself) is at `path`; a path that cannot be resolved inside the root is the error, not "no".
fn exists(dir: &Dir, path: &str) -> Result<bool, SupErr> {
    match dir.symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_err(e)),
    }
}

/// The names in a folder (not UTF-8 names left out); the first read error is the error (a failing iterator must not be spun on).
pub(crate) fn entry_names(dir: &Dir) -> Result<Vec<String>, SupErr> {
    let mut v = Vec::new();
    for e in dir.entries().map_err(io_err)? {
        let e = e.map_err(io_err)?;
        if let Ok(n) = e.file_name().into_string() {
            v.push(n);
        }
    }
    Ok(v)
}

/// A guard for one of the (at most [`MAX_TRANSFERS`]) data transfers of a paired PC.
pub struct Slot([u8; 32]);

fn slots() -> &'static Mutex<HashMap<[u8; 32], usize>> {
    static S: OnceLock<Mutex<HashMap<[u8; 32], usize>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn slot(conn: &ConnHandle) -> Result<Slot, SupErr> {
    let key = *conn.peer_key();
    let mut m = slots().lock().unwrap_or_else(|e| e.into_inner());
    let n = m.entry(key).or_insert(0);
    if *n >= MAX_TRANSFERS {
        return Err(SupErr::new("busy", format!("{MAX_TRANSFERS} transfers are running already")));
    }
    *n += 1;
    Ok(Slot(key))
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut m = slots().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.0);
            }
        }
    }
}

#[cfg(unix)]
fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs reads the NUL-terminated path and fills the zeroed struct.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)]
        Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
    }
}

#[cfg(not(unix))]
fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

/// `no_space` when writing `need` more bytes would leave less than [`MIN_FREE_BYTES`] free.
pub fn check_space(path: &Path, need: u64) -> Result<(), SupErr> {
    if let Some(free) = free_bytes(path) {
        if free.saturating_sub(need) < MIN_FREE_BYTES.load(Ordering::Relaxed) {
            return Err(SupErr::new("no_space", "not enough free space on the machine"));
        }
    }
    Ok(())
}

fn unix_secs(t: cap_std::time::SystemTime) -> u64 {
    t.into_std().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// sha256 of a file's bytes (None when it does not exist or is not a file).
fn file_sha(dir: &Dir, name: &str) -> Result<Option<String>, SupErr> {
    let mut f = match dir.open(name) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(e)),
    };
    if !f.metadata().map_err(io_err)?.is_file() {
        return Ok(None);
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some(hex(&h.finalize())))
}

// ---- fs.list ----

fn list(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let root = open_root(ctx, &req.args)?;
    let rel = rel_arg(&req.args, "path")?;
    let page = req.args.get("page").and_then(Value::as_u64).unwrap_or(0) as usize;
    let dir = if rel.is_root() { root.dir.try_clone() } else { root.dir.open_dir(rel.as_str()) }.map_err(io_err)?;
    let mut entries: Vec<(bool, String, Value)> = Vec::new();
    for e in dir.entries().map_err(io_err)? {
        let e = e.map_err(io_err)?;
        let Ok(name) = e.file_name().into_string() else { continue };
        if name.ends_with(PART) {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        let kind = if ft.is_symlink() {
            "link"
        } else if ft.is_dir() {
            "dir"
        } else {
            "file"
        };
        let md = e.metadata().ok();
        let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = md.and_then(|m| m.modified().ok()).map(unix_secs).unwrap_or(0);
        entries.push((kind != "dir", name.to_lowercase(), json!({"name": name, "kind": kind, "size": size, "mtime": mtime})));
    }
    entries.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let total = entries.len();
    let from = page.saturating_mul(LIST_PAGE).min(total);
    let to = (from + LIST_PAGE).min(total);
    let page_entries: Vec<Value> = entries.drain(from..to).map(|e| e.2).collect();
    Ok(json!({"entries": page_entries, "has_more": to < total, "total": total, "page": page}))
}

// ---- fs.read ----

fn read(ctx: &Ctx, req: Request) {
    match read_impl(ctx, &req) {
        Ok(()) => {}
        Err(e) => {
            let _ = req.err(e.code, &e.msg);
        }
    }
}

fn read_impl(ctx: &Ctx, req: &Request) -> Result<(), SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let rel = node_arg(&req.args, "path")?;
    let offset = req.args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let mut f = root.dir.open(rel.as_str()).map_err(io_err)?;
    let md = f.metadata().map_err(io_err)?;
    if !md.is_file() {
        return Err(SupErr::new("bad_path", "not a file"));
    }
    if offset > md.len() {
        return Err(SupErr::new("bad_args", "offset is beyond the end of the file"));
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    // the hash is of the whole file: the skipped prefix is read once for it
    while total < offset {
        let want = buf.len().min((offset - total) as usize);
        let n = f.read(&mut buf[..want]).map_err(io_err)?;
        if n == 0 {
            return Err(SupErr::new("io", "the file shrank while it was read"));
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        req.stream.data(&buf[..n]).map_err(stream_err)?;
        total += n as u64;
    }
    req.stream.end(&json!({"sha256": hex(&hasher.finalize()), "size": total})).map_err(stream_err)
}

// ---- fs.write ----

fn write(ctx: &Ctx, req: Request) {
    match write_impl(ctx, &req) {
        Ok(v) => answer(req, Ok(v)),
        Err(e) => answer(req, Err(e)),
    }
}

/// The receiving end of an upload. `Err` from [`Inbox::next`] when the client cancelled or the connection is gone (the `.mcpart` stays for a
/// resume). `Conn::upload` does not watch for an early answer while it sends, so an upload that fails midway is read to its END first
/// ([`Inbox::fail`]) and answered after it; otherwise the client would wait for credit that never comes.
pub(crate) struct Inbox<'a> {
    stream: &'a Stream,
    done: bool,
}

impl<'a> Inbox<'a> {
    pub(crate) fn new(stream: &'a Stream) -> Self {
        Inbox { stream, done: false }
    }

    pub(crate) fn next(&mut self) -> Result<Inbound, SupErr> {
        loop {
            match self.stream.recv_timeout(Duration::from_millis(250)) {
                Ok(Some(Inbound::Cancel)) => {
                    self.done = true;
                    return Err(SupErr::new("io", "the upload was cancelled"));
                }
                Ok(Some(m)) => {
                    if matches!(m, Inbound::End(_)) {
                        self.done = true;
                    }
                    return Ok(m);
                }
                Ok(None) if self.stream.is_cancelled() => {
                    self.done = true;
                    return Err(SupErr::new("io", "the upload was cancelled"));
                }
                Ok(None) => {}
                Err(e) => {
                    self.done = true;
                    return Err(stream_err(e));
                }
            }
        }
    }

    /// Discards what the client still sends (up to its END), then hands the error back.
    pub(crate) fn fail(&mut self, e: SupErr) -> SupErr {
        while !self.done {
            if self.next().is_err() {
                break;
            }
        }
        e
    }
}

fn write_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let rel = node_arg(&req.args, "path")?;
    let size = u64_arg(&req.args, "size")?;
    let mtime = req.args.get("mtime").and_then(Value::as_u64);
    let (parent, name) = split(&root.dir, &rel)?;
    if let Ok(m) = parent.symlink_metadata(&name) {
        if m.is_dir() {
            return Err(SupErr::new("exists", "a folder of that name exists"));
        }
    }
    let part_name = format!("{name}{PART}");
    let have = parent.symlink_metadata(&part_name).ok().filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0);
    let resume = if have <= size { have } else { 0 };
    check_space(&root.path, size - resume)?;
    let mut f = parent.open_with(&part_name, OpenOptions::new().read(true).write(true).create(true)).map_err(io_err)?;
    f.set_len(resume).map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    while done < resume {
        let want = buf.len().min((resume - done) as usize);
        f.read_exact(&mut buf[..want]).map_err(io_err)?;
        hasher.update(&buf[..want]);
        done += want as u64;
    }
    req.stream.res_more(json!({"resume_from": resume})).map_err(stream_err)?;
    let mut inbox = Inbox::new(&req.stream);
    let r = (|| -> Result<Value, SupErr> {
        let mut got = resume;
        let trailer = loop {
            match inbox.next()? {
                Inbound::Data(d) => {
                    got += d.len() as u64;
                    if got > size {
                        let _ = parent.remove_file(&part_name);
                        return Err(SupErr::new("io", "more data than announced"));
                    }
                    hasher.update(&d);
                    f.write_all(&d).map_err(io_err)?;
                }
                Inbound::End(v) => break v,
                _ => {}
            }
        };
        let sha = hex(&hasher.finalize());
        if got != size || trailer.get("sha256").and_then(Value::as_str).is_some_and(|s| !s.eq_ignore_ascii_case(&sha)) {
            // a part that does not add up (a different file with the same name, a damaged byte) is useless for a resume
            drop(f);
            let _ = parent.remove_file(&part_name);
            return Err(SupErr::new("io", "the upload does not match its size / checksum"));
        }
        f.sync_all().map_err(io_err)?;
        if let Some(secs) = mtime {
            let _ = f.into_std().set_modified(UNIX_EPOCH + Duration::from_secs(secs));
        }
        parent.rename(&part_name, &parent, &name).map_err(io_err)?;
        Ok(json!({"size": size, "sha256": sha}))
    })();
    r.map_err(|e| inbox.fail(e))
}

// ---- fs.text_get / fs.text_put ----

fn text_get(ctx: &Ctx, req: Request) {
    match text_get_impl(ctx, &req) {
        Ok(()) => {}
        Err(e) => {
            let _ = req.err(e.code, &e.msg);
        }
    }
}

fn text_get_impl(ctx: &Ctx, req: &Request) -> Result<(), SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let rel = node_arg(&req.args, "path")?;
    let f = root.dir.open(rel.as_str()).map_err(io_err)?;
    if !f.metadata().map_err(io_err)?.is_file() {
        return Err(SupErr::new("bad_path", "not a file"));
    }
    let mut bytes = Vec::new();
    f.take(TEXT_MAX + 1).read_to_end(&mut bytes).map_err(io_err)?;
    if bytes.len() as u64 > TEXT_MAX {
        return Err(SupErr::new("too_large", "the file is larger than 2 MiB"));
    }
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        return Err(SupErr::new("binary", "the file is not UTF-8 text"));
    }
    req.stream.data(&bytes).map_err(stream_err)?;
    req.stream.end(&json!({"sha256": hex(&Sha256::digest(&bytes)), "size": bytes.len()})).map_err(stream_err)
}

fn text_put(ctx: &Ctx, req: Request) {
    match text_put_impl(ctx, &req) {
        Ok(v) => answer(req, Ok(v)),
        Err(e) => answer(req, Err(e)),
    }
}

/// `conflict` when the file's sha256 differs from the one the editor loaded (`if_sha256`; absent = no check).
fn check_version(parent: &Dir, name: &str, expect: Option<&str>) -> Result<(), SupErr> {
    let Some(expect) = expect else { return Ok(()) };
    match file_sha(parent, name)? {
        Some(cur) if cur.eq_ignore_ascii_case(expect) => Ok(()),
        _ => Err(SupErr::new("conflict", "the file changed since it was loaded")),
    }
}

fn text_put_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let rel = node_arg(&req.args, "path")?;
    let expect = req.args.get("if_sha256").and_then(Value::as_str).filter(|s| !s.is_empty());
    let (parent, name) = split(&root.dir, &rel)?;
    check_version(&parent, &name, expect)?;
    req.stream.res_more(json!({})).map_err(stream_err)?;
    let mut inbox = Inbox::new(&req.stream);
    let r = (|| -> Result<Value, SupErr> {
        let mut bytes: Vec<u8> = Vec::new();
        let trailer = loop {
            match inbox.next()? {
                Inbound::Data(d) => {
                    if (bytes.len() + d.len()) as u64 > TEXT_MAX {
                        return Err(SupErr::new("too_large", "a text file is at most 2 MiB"));
                    }
                    bytes.extend_from_slice(&d);
                }
                Inbound::End(v) => break v,
                _ => {}
            }
        };
        let sha = hex(&Sha256::digest(&bytes));
        if trailer.get("sha256").and_then(Value::as_str).is_some_and(|s| !s.eq_ignore_ascii_case(&sha)) {
            return Err(SupErr::new("io", "the text does not match its checksum"));
        }
        if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
            return Err(SupErr::new("binary", "the text is not UTF-8"));
        }
        check_space(&root.path, bytes.len() as u64)?;
        // the version is checked again right before the rename (the upload took time)
        check_version(&parent, &name, expect)?;
        let part_name = format!("{name}{PART}");
        let mut f = parent.open_with(&part_name, OpenOptions::new().write(true).create(true).truncate(true)).map_err(io_err)?;
        let w = f.write_all(&bytes).and_then(|()| f.sync_all());
        drop(f);
        if let Err(e) = w {
            let _ = parent.remove_file(&part_name);
            return Err(io_err(e));
        }
        parent.rename(&part_name, &parent, &name).map_err(io_err)?;
        Ok(json!({"size": bytes.len(), "sha256": sha}))
    })();
    r.map_err(|e| inbox.fail(e))
}

// ---- fs.mkdir / fs.rename ----

fn mkdir(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let root = open_root(ctx, &req.args)?;
    let rel = rel_arg(&req.args, "path")?;
    if !rel.is_root() {
        if let Ok(m) = root.dir.symlink_metadata(rel.as_str()) {
            if !m.is_dir() {
                return Err(SupErr::new("exists", "a file of that name exists"));
            }
        }
        root.dir.create_dir_all(rel.as_str()).map_err(io_err)?;
    }
    Ok(json!({}))
}

fn rename(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let root = open_root(ctx, &req.args)?;
    let from = node_arg(&req.args, "from")?;
    let to = node_arg(&req.args, "to")?;
    if !exists(&root.dir, from.as_str())? {
        return Err(SupErr::new("not_found", "the source does not exist"));
    }
    if exists(&root.dir, to.as_str())? {
        return Err(SupErr::new("exists", "the target exists already"));
    }
    if to.as_str().starts_with(&format!("{}/", from.as_str())) {
        return Err(SupErr::new("bad_args", "a folder cannot be moved into itself"));
    }
    let (to_parent, to_name) = split(&root.dir, &to)?;
    let (from_parent, from_name) = split(&root.dir, &from)?;
    from_parent.rename(&from_name, &to_parent, &to_name).map_err(io_err)?;
    Ok(json!({}))
}

// ---- progress (copy, delete) ----

struct Progress<'a> {
    stream: &'a Stream,
    done: u64,
    total: u64,
    last: Instant,
}

impl<'a> Progress<'a> {
    fn new(stream: &'a Stream, total: u64) -> Self {
        Progress { stream, done: 0, total, last: Instant::now() }
    }
    fn add(&mut self, n: u64) -> Result<(), SupErr> {
        self.done += n;
        if self.stream.is_cancelled() {
            return Err(SupErr::new("io", "cancelled"));
        }
        if self.last.elapsed() >= Duration::from_millis(200) {
            self.last = Instant::now();
            let _ = self.stream.event(&json!({"t": "progress", "done": self.done, "total": self.total}));
        }
        Ok(())
    }
}

/// Files, links and folders under `name` (the unit of delete progress) and their bytes (the unit of copy progress).
pub(crate) fn measure(dir: &Dir, name: &str, depth: usize) -> (u64, u64) {
    let Ok(md) = dir.symlink_metadata(name) else { return (0, 0) };
    if !md.file_type().is_dir() {
        return (1, md.len());
    }
    let (mut items, mut bytes) = (1, 0);
    if depth < 64 {
        if let Ok(sub) = dir.open_dir(name) {
            for n in entry_names(&sub).unwrap_or_default() {
                let (i, b) = measure(&sub, &n, depth + 1);
                items += i;
                bytes += b;
            }
        }
    }
    (items, bytes)
}

fn copy_node(src: &Dir, from: &str, dst: &Dir, to: &str, prog: &mut Progress, depth: usize) -> Result<(), SupErr> {
    let md = src.symlink_metadata(from).map_err(io_err)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        // a link is copied as a link (not followed)
        #[cfg(unix)]
        {
            let target = src.read_link(from).map_err(io_err)?;
            dst.symlink(target, to).map_err(io_err)?;
        }
        return prog.add(1);
    }
    if ft.is_dir() {
        if depth >= 64 {
            return Err(SupErr::new("bad_path", "the folder is nested too deep"));
        }
        dst.create_dir(to).map_err(io_err)?;
        let (sub_src, sub_dst) = (src.open_dir(from).map_err(io_err)?, dst.open_dir(to).map_err(io_err)?);
        for n in entry_names(&sub_src)? {
            copy_node(&sub_src, &n, &sub_dst, &n, prog, depth + 1)?;
        }
        return Ok(());
    }
    let mut fin = src.open(from).map_err(io_err)?;
    let mut fout = dst.open_with(to, OpenOptions::new().write(true).create_new(true)).map_err(io_err)?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = fin.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        fout.write_all(&buf[..n]).map_err(io_err)?;
        prog.add(n as u64)?;
    }
    fout.sync_all().map_err(io_err)
}

fn copy(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let root = open_root(ctx, &req.args)?;
    let from = node_arg(&req.args, "from")?;
    let to = node_arg(&req.args, "to")?;
    if !exists(&root.dir, from.as_str())? {
        return Err(SupErr::new("not_found", "the source does not exist"));
    }
    if exists(&root.dir, to.as_str())? {
        return Err(SupErr::new("exists", "the target exists already"));
    }
    if from == to || to.as_str().starts_with(&format!("{}/", from.as_str())) {
        return Err(SupErr::new("bad_args", "a folder cannot be copied into itself"));
    }
    let (_, bytes) = measure(&root.dir, from.as_str(), 0);
    check_space(&root.path, bytes)?;
    let (from_parent, from_name) = split(&root.dir, &from)?;
    let (to_parent, to_name) = split(&root.dir, &to)?;
    let mut prog = Progress::new(&req.stream, bytes);
    let r = copy_node(&from_parent, &from_name, &to_parent, &to_name, &mut prog, 0);
    if r.is_err() {
        // a half copy is not left behind
        let _ = delete_node(&to_parent, &to_name, &mut Progress::new(&req.stream, 0), 0);
    }
    r?;
    Ok(json!({"bytes": prog.done}))
}

fn delete_node(dir: &Dir, name: &str, prog: &mut Progress, depth: usize) -> Result<(), SupErr> {
    let md = dir.symlink_metadata(name).map_err(io_err)?;
    if md.file_type().is_dir() {
        if depth >= 64 {
            return Err(SupErr::new("bad_path", "the folder is nested too deep"));
        }
        let sub = dir.open_dir(name).map_err(io_err)?;
        let names = entry_names(&sub)?;
        for n in names {
            delete_node(&sub, &n, prog, depth + 1)?;
        }
        drop(sub);
        dir.remove_dir(name).map_err(io_err)?;
    } else {
        // a file or a link: the link itself goes, never its target
        dir.remove_file(name).map_err(io_err)?;
    }
    prog.add(1)
}

fn delete(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let root = open_root(ctx, &req.args)?;
    let list = req.args.get("paths").and_then(Value::as_array).ok_or_else(|| SupErr::new("bad_args", "'paths' is missing"))?;
    if list.is_empty() {
        return Err(SupErr::new("bad_args", "'paths' is empty"));
    }
    let mut targets = Vec::new();
    for v in list {
        let s = v.as_str().ok_or_else(|| SupErr::new("bad_args", "'paths' holds a non-string"))?;
        let rel = RelPath::parse(s).map_err(|e| SupErr::new("bad_path", e.to_string()))?;
        if rel.is_root() {
            return Err(SupErr::new("bad_path", "the root itself cannot be deleted"));
        }
        let (parent, name) = split(&root.dir, &rel)?;
        if !exists(&parent, &name)? {
            return Err(SupErr::new("not_found", format!("'{s}' does not exist")));
        }
        targets.push((parent, name));
    }
    let total: u64 = targets.iter().map(|(d, n)| measure(d, n, 0).0).sum();
    let mut prog = Progress::new(&req.stream, total);
    for (d, n) in &targets {
        delete_node(d, n, &mut prog, 0)?;
    }
    Ok(json!({"deleted": prog.done}))
}

// ---- fs.zip ----

struct Sink<'a> {
    stream: &'a Stream,
    buf: Vec<u8>,
}

impl Sink<'_> {
    fn flush_buf(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            self.stream.data(&self.buf).map_err(io::Error::other)?;
            self.buf.clear();
        }
        Ok(())
    }
}

/// The `Write` the streaming zip writer needs, over the shared [`Sink`] (so the tail can be flushed after `finish`).
struct DataWriter<'a, 'b>(&'a RefCell<Sink<'b>>);

impl Write for DataWriter<'_, '_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut s = self.0.borrow_mut();
        s.buf.extend_from_slice(b);
        if s.buf.len() >= CHUNK {
            s.flush_buf()?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type ZipOut<'a, 'b> = zip::ZipWriter<zip::write::StreamWriter<DataWriter<'a, 'b>>>;

pub(crate) fn zip_node<W: Write>(z: &mut zip::ZipWriter<zip::write::StreamWriter<W>>, dir: &Dir, name: &str, entry: &str, count: &mut u64, cancelled: &dyn Fn() -> bool, depth: usize) -> Result<(), SupErr> {
    let zerr = |e: zip::result::ZipError| SupErr::new("io", e.to_string());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let md = dir.symlink_metadata(name).map_err(io_err)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        return Ok(()); // links are not zipped
    }
    if cancelled() {
        return Err(SupErr::new("io", "cancelled"));
    }
    if ft.is_dir() {
        if depth >= 64 {
            return Err(SupErr::new("bad_path", "the folder is nested too deep"));
        }
        if !entry.is_empty() {
            z.add_directory(format!("{entry}/"), opts).map_err(zerr)?;
            *count += 1;
        }
        let sub = dir.open_dir(name).map_err(io_err)?;
        let mut names = entry_names(&sub)?;
        names.retain(|n| !n.ends_with(PART));
        names.sort();
        for n in names {
            let e = if entry.is_empty() { n.clone() } else { format!("{entry}/{n}") };
            zip_node(z, &sub, &n, &e, count, cancelled, depth + 1)?;
        }
        return Ok(());
    }
    z.start_file(entry, opts).map_err(zerr)?;
    let mut f = dir.open(name).map_err(io_err)?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        z.write_all(&buf[..n]).map_err(io_err)?;
        if cancelled() {
            return Err(SupErr::new("io", "cancelled"));
        }
    }
    *count += 1;
    Ok(())
}

/// The `paths` of an `fs.zip` / `fs.zip_build` request as (folder handle, name, name in the zip); the root itself is its content without a folder name.
pub(crate) fn zip_targets(root: &Root, list: &[Value]) -> Result<Vec<(Dir, String, String)>, SupErr> {
    let mut targets: Vec<(Dir, String, String)> = Vec::new();
    for v in list {
        let s = v.as_str().ok_or_else(|| SupErr::new("bad_args", "'paths' holds a non-string"))?;
        let rel = RelPath::parse(s).map_err(|e| SupErr::new("bad_path", e.to_string()))?;
        if rel.is_root() {
            // the whole root: its content, without a folder name around it
            targets.push((root.dir.try_clone().map_err(io_err)?, ".".into(), String::new()));
            continue;
        }
        let (parent, name) = split(&root.dir, &rel)?;
        if !exists(&parent, &name)? {
            return Err(SupErr::new("not_found", format!("'{s}' does not exist")));
        }
        targets.push((parent, name.clone(), name));
    }
    Ok(targets)
}

fn zip(ctx: &Ctx, req: Request) {
    match zip_impl(ctx, &req) {
        Ok(()) => {}
        Err(e) => {
            let _ = req.err(e.code, &e.msg);
        }
    }
}

fn zip_impl(ctx: &Ctx, req: &Request) -> Result<(), SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let list = req.args.get("paths").and_then(Value::as_array).ok_or_else(|| SupErr::new("bad_args", "'paths' is missing"))?;
    if list.is_empty() {
        return Err(SupErr::new("bad_args", "'paths' is empty"));
    }
    let targets = zip_targets(&root, list)?;
    let sink = RefCell::new(Sink { stream: &req.stream, buf: Vec::with_capacity(CHUNK + 4096) });
    let mut z: ZipOut = zip::ZipWriter::new_stream(DataWriter(&sink));
    let mut count = 0u64;
    let stream = &req.stream;
    let cancelled = move || stream.is_cancelled();
    for (dir, name, entry) in &targets {
        zip_node(&mut z, dir, name, entry, &mut count, &cancelled, 0)?;
    }
    z.finish().map_err(|e| SupErr::new("io", e.to_string()))?;
    sink.borrow_mut().flush_buf().map_err(io_err)?;
    req.stream.end(&json!({"entries": count})).map_err(stream_err)
}

// ---- fs.watch ----

fn watch(ctx: &Ctx, req: Request) {
    if let Err(e) = watch_impl(ctx, &req) {
        let _ = req.err(e.code, &e.msg);
    }
}

type Signature = Option<(u64, u64)>;

fn signature(dir: &Dir, rel: &RelPath) -> Signature {
    let md = dir.metadata(rel.as_str()).ok().filter(|m| m.is_file())?;
    Some((md.len(), md.modified().ok().map(|t| t.into_std().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)).unwrap_or(0)))
}

/// `fs.watch {server, names[]}`: a header RES `{files: {name: sha256 | null}}`, then an EVENT `{"t":"change","name","sha256"}` (`sha256` null:
/// the file is gone) whenever one of the named files of the server folder changes (polled every [`WATCH_POLL`]). Ends when the client cancels.
fn watch_impl(ctx: &Ctx, req: &Request) -> Result<(), SupErr> {
    let mut args = req.args.clone();
    args["root"] = json!("server");
    let root = open_root(ctx, &args)?;
    let names = req.args.get("names").and_then(Value::as_array).ok_or_else(|| SupErr::new("bad_args", "'names' is missing"))?;
    if names.len() > MAX_WATCHED {
        return Err(SupErr::new("bad_args", "too many names"));
    }
    let mut watched: Vec<(RelPath, Signature)> = Vec::new();
    for v in names {
        let rel = RelPath::parse(v.as_str().ok_or_else(|| SupErr::new("bad_args", "'names' holds a non-string"))?).map_err(|e| SupErr::new("bad_path", e.to_string()))?;
        if rel.is_root() {
            return Err(SupErr::new("bad_path", "a file name is needed"));
        }
        let sig = signature(&root.dir, &rel);
        watched.push((rel, sig));
    }
    let mut files = serde_json::Map::new();
    for (rel, sig) in &watched {
        let sha = if sig.is_some() { file_sha(&root.dir, rel.as_str()).ok().flatten() } else { None };
        files.insert(rel.as_str().to_string(), sha.map(Value::from).unwrap_or(Value::Null));
    }
    req.stream.res_more(json!({"files": files})).map_err(stream_err)?;
    let mut next = Instant::now() + WATCH_POLL;
    while !req.stream.is_cancelled() {
        std::thread::sleep(Duration::from_millis(50));
        if Instant::now() < next {
            continue;
        }
        next = Instant::now() + WATCH_POLL;
        for (rel, old) in watched.iter_mut() {
            let now = signature(&root.dir, rel);
            if now != *old {
                *old = now;
                let sha = if now.is_some() { file_sha(&root.dir, rel.as_str()).ok().flatten() } else { None };
                let ev = json!({"t": "change", "name": rel.as_str(), "sha256": sha});
                req.stream.event(&ev).map_err(stream_err)?;
            }
        }
    }
    Ok(())
}
