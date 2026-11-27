//! RM-8: resumable folder zips (`fs.zip_build`, `fs.zip_read`, `fs.zip_drop`).
//!
//! `fs.zip` streams a zip that is made while it is sent, so a lost connection can only start again from byte 0. This is the other way for big
//! folders (a world): `fs.zip_build {server, root, paths}` writes the zip to `state/zips/<id>.zip.mcpart`, renames it to `<id>.zip` when it is
//! complete and answers `{id, size, entries}`; `fs.zip_read {id, offset}` serves it like `fs.read` (DATA from `offset`, END `{sha256, size}`), so a
//! download resumes at its `.part` length after any interruption; `fs.zip_drop {id}` deletes it. A zip nobody reads for [`ZIP_TTL`] (and a part left
//! by a crash) is deleted by the next `fs.zip_build`. A build is cancelled (and its part deleted) when the client cancels or the connection drops;
//! the client then builds again. No room for the zip on the disk: `no_space` (the client falls back to the streaming `fs.zip`).

use crate::fs_api::{answer, check_space, io_err, map_io, measure, open_root, slot, str_arg, stream_err, zip_node, zip_targets, CHUNK, PART};
use crate::ops::{Ctx, Table};
use crate::state::hex;
use crate::supervisor::SupErr;
use mc_remote::Request;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// A finished zip is kept this long after its last read (or its build).
pub static ZIP_TTL_SECS: AtomicU64 = AtomicU64::new(6 * 3600);

pub fn register(t: &mut Table) {
    t.cap("zip_resume");
    t.op("fs.zip_build", build);
    t.op("fs.zip_read", read);
    t.op("fs.zip_drop", drop_zip);
}

fn zips_dir(ctx: &Ctx) -> PathBuf {
    ctx.paths.state().join("zips")
}

/// An id is 32 lower-case hex digits (it is a file name: nothing else may reach the file system).
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = Sha256::new();
    h.update(std::time::SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0).to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(N.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hex(&h.finalize())[..32].to_string()
}

/// Deletes the zips (and parts) that nobody touched for the TTL.
fn janitor(dir: &Path) {
    let ttl = Duration::from_secs(ZIP_TTL_SECS.load(Ordering::Relaxed));
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > ttl);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Counts the bytes written and tells the client now and then (`{"t":"progress","done"}`) so a long build shows life.
struct Counting<'a> {
    inner: std::io::BufWriter<std::fs::File>,
    stream: &'a mc_remote::Stream,
    done: u64,
    last: Instant,
}

impl Write for Counting<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(b)?;
        self.done += n as u64;
        if self.last.elapsed() >= Duration::from_millis(500) {
            self.last = Instant::now();
            let _ = self.stream.event(&json!({"t": "progress", "done": self.done}));
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn build(ctx: &Ctx, req: Request) {
    let r = build_impl(ctx, &req);
    answer(req, r);
}

fn build_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let _slot = slot(&req.conn)?;
    let root = open_root(ctx, &req.args)?;
    let list = req.args.get("paths").and_then(Value::as_array).ok_or_else(|| SupErr::new("bad_args", "'paths' is missing"))?;
    if list.is_empty() {
        return Err(SupErr::new("bad_args", "'paths' is empty"));
    }
    let targets = zip_targets(&root, list)?;
    let zdir = zips_dir(ctx);
    std::fs::create_dir_all(&zdir).map_err(|e| map_io(&e))?;
    janitor(&zdir);
    // the zip is smaller than its sources; the sources' size is the safe guess for the room it needs
    let need: u64 = targets.iter().map(|(d, n, _)| measure(d, n, 0).1).sum();
    check_space(&zdir, need)?;
    let id = new_id();
    let part = zdir.join(format!("{id}.zip{PART}"));
    let done = zdir.join(format!("{id}.zip"));
    let r = (|| -> Result<Value, SupErr> {
        let f = std::fs::File::create(&part).map_err(|e| map_io(&e))?;
        let out = Counting { inner: std::io::BufWriter::with_capacity(CHUNK, f), stream: &req.stream, done: 0, last: Instant::now() };
        let mut z = zip::ZipWriter::new_stream(out);
        let mut count = 0u64;
        let stream = &req.stream;
        let cancelled = move || stream.is_cancelled();
        for (dir, name, entry) in &targets {
            zip_node(&mut z, dir, name, entry, &mut count, &cancelled, 0)?;
        }
        let mut out = z.finish().map_err(|e| SupErr::new("io", e.to_string()))?.into_inner();
        out.flush().map_err(io_err)?;
        let f = out.inner.into_inner().map_err(|e| io_err(e.into_error()))?;
        f.sync_all().map_err(io_err)?;
        drop(f);
        if req.stream.is_cancelled() {
            return Err(SupErr::new("io", "cancelled"));
        }
        std::fs::rename(&part, &done).map_err(io_err)?;
        let size = std::fs::metadata(&done).map_err(io_err)?.len();
        Ok(json!({"id": id, "size": size, "entries": count}))
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&done);
    }
    r
}

fn read(ctx: &Ctx, req: Request) {
    if let Err(e) = read_impl(ctx, &req) {
        let _ = req.err(e.code, &e.msg);
    }
}

fn read_impl(ctx: &Ctx, req: &Request) -> Result<(), SupErr> {
    let _slot = slot(&req.conn)?;
    let id = str_arg(&req.args, "id")?;
    if !valid_id(id) {
        return Err(SupErr::new("bad_args", "not a zip id"));
    }
    let offset = req.args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let path = zips_dir(ctx).join(format!("{id}.zip"));
    let mut f = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(SupErr::new("not_found", "the zip is gone (it was cleaned up or the agent restarted): build it again")),
        Err(e) => return Err(map_io(&e)),
    };
    let len = f.metadata().map_err(io_err)?.len();
    if offset > len {
        return Err(SupErr::new("bad_args", "offset is beyond the end of the zip"));
    }
    // reading keeps it alive
    let _ = f.set_modified(SystemTime::now());
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    while total < offset {
        let want = buf.len().min((offset - total) as usize);
        let n = f.read(&mut buf[..want]).map_err(io_err)?;
        if n == 0 {
            return Err(SupErr::new("io", "the zip shrank while it was read"));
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

fn drop_zip(ctx: &Ctx, req: Request) {
    let r = (|| {
        let id = str_arg(&req.args, "id")?;
        if !valid_id(id) {
            return Err(SupErr::new("bad_args", "not a zip id"));
        }
        let _ = std::fs::remove_file(zips_dir(ctx).join(format!("{id}.zip")));
        Ok(json!({}))
    })();
    answer(req, r);
}
