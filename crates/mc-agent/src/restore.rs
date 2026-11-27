//! RM-8: `backup.restore {server, file, stop_first?, start_after?}` (plan section 3 table, gap of RM-7).
//!
//! Puts the world of a backup zip back into the server folder with `mc_host::worlds::restore` (the same code as the local Manager's Restore): the zip is
//! extracted beside the world, the current world folder of that name is renamed `<world>.before-restore-<stamp>` (kept: the Worlds list shows it and
//! deletes it on request) and the new folder is renamed into place, so a failure never leaves a half world under the real name. The server must be
//! stopped: a running one is refused with `running`, unless `stop_first` asks the agent to stop it gracefully first (it waits up to the update stop
//! wait). `start_after` starts the server again afterwards. A backup, a world delete / copy and a restore of one server never run at once (`busy`).

use crate::backup::{busy, try_task_lock, valid_backup_file};
use crate::fs_api::{answer, check_space, str_arg};
use crate::ops::{Ctx, Table};
use crate::supervisor::{Status, SupErr};
use mc_host::{profiles, worlds};
use mc_remote::Request;
use serde_json::{json, Value};
use mc_remote::RelPath;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Limits of a restorable zip (the files of a backup come from `backup.now`, but the backups folder is also writable through `fs.write`, so a zip is
/// never trusted): bytes of one entry, of all entries, entries, and the largest ratio of an entry over 16 MiB (a zip bomb; deflate cannot pass about 1000, a real world file is far below 250).
pub static MAX_ENTRY_BYTES: AtomicU64 = AtomicU64::new(4 << 30);
pub static MAX_TOTAL_BYTES: AtomicU64 = AtomicU64::new(64 << 30);
pub static MAX_RATIO: AtomicU64 = AtomicU64::new(250);
const MAX_ENTRIES: usize = 1_000_000;
const RATIO_FROM: u64 = 16 << 20;

pub fn register(t: &mut Table) {
    t.cap("restore");
    t.op("backup.restore", restore);
}

fn alive(s: Status) -> bool {
    matches!(s, Status::Starting | Status::Running | Status::Stopping | Status::Backoff)
}

fn restore(ctx: &Ctx, req: Request) {
    let r = restore_impl(ctx, &req);
    answer(req, r);
}

/// Looks at every entry before anything is written: each name must be a `RelPath` (no `..`, no absolute path, no `\`, no NUL), no entry may be a link or a
/// device, the sizes and the ratio stay under the limits. Returns the unpacked size of the zip (for the free-space check).
fn check_zip(zip: &std::path::Path) -> Result<u64, SupErr> {
    let bad = |m: String| SupErr::new("bad_args", m);
    let f = std::fs::File::open(zip).map_err(|e| SupErr::new("io", e.to_string()))?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| bad(format!("not a readable zip ({e})")))?;
    if a.len() > MAX_ENTRIES {
        return Err(bad("the zip has too many entries".into()));
    }
    let (max_entry, max_total, max_ratio) = (MAX_ENTRY_BYTES.load(Ordering::Relaxed), MAX_TOTAL_BYTES.load(Ordering::Relaxed), MAX_RATIO.load(Ordering::Relaxed));
    let mut total = 0u64;
    for i in 0..a.len() {
        let e = a.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
        let name = e.name().map(|n| n.into_owned()).map_err(|err| bad(format!("a name in the zip does not read: {err}")))?;
        RelPath::parse(name.trim_end_matches('/')).map_err(|err| bad(format!("unsafe path in the zip: {name} ({err})")))?;
        if let Some(mode) = e.unix_mode() {
            // only regular files and folders (a link could point out of the server folder, a device is no world file)
            if !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000) {
                return Err(bad(format!("the zip holds a link or special file: {name}")));
            }
        }
        let (size, packed) = (e.size(), e.compressed_size());
        if size > max_entry {
            return Err(bad(format!("{name} is too big to restore ({size} bytes)")));
        }
        if size > RATIO_FROM && size / packed.max(1) > max_ratio {
            return Err(bad(format!("{name} unpacks to {size} bytes from {packed}: not a world backup")));
        }
        total = total.saturating_add(size);
        if total > max_total {
            return Err(bad("the zip unpacks to too much data".into()));
        }
    }
    Ok(total)
}

/// A stamp no `<world>.before-restore-<stamp>` of the folder has yet (two restores in one second must not meet on one folder name).
fn unique_stamp(dir: &std::path::Path) -> String {
    let mut unix = crate::state::now_unix();
    loop {
        let stamp = worlds::stamp(unix);
        let suffix = format!(".before-restore-{stamp}");
        let taken = std::fs::read_dir(dir).is_ok_and(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().ends_with(&suffix)));
        if !taken {
            return stamp;
        }
        unix += 1;
    }
}

fn restore_impl(ctx: &Ctx, req: &Request) -> Result<Value, SupErr> {
    let server = str_arg(&req.args, "server")?;
    profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
    let srv = ctx.sup.server(server)?;
    let file = str_arg(&req.args, "file")?;
    if !valid_backup_file(file) {
        return Err(SupErr::new("bad_path", "not a backup file name"));
    }
    let flag = |k: &str| req.args.get(k).and_then(Value::as_bool).unwrap_or(false);
    let (stop_first, start_after) = (flag("stop_first"), flag("start_after"));
    let zip = ctx.paths.backups().join(server).join(file);
    if !zip.is_file() {
        return Err(SupErr::new("not_found", "no such backup"));
    }
    let _guard = try_task_lock(&ctx.paths, server).ok_or_else(busy)?;
    // (nothing is stopped or written for a zip that is refused)
    let unpacked = check_zip(&zip)?;
    let was_running = alive(srv.status());
    if was_running {
        if !stop_first {
            return Err(SupErr::new("running", "stop the server first"));
        }
        ctx.sup.stop(server)?;
        let deadline = Instant::now() + ctx.update_stop_wait;
        while srv.status() != Status::Stopped {
            if Instant::now() >= deadline {
                return Err(SupErr::new("busy", "the server did not stop in time; nothing was changed"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let dir = ctx.paths.server_dir(server);
    // the new world and (until it is deleted) the old one are both on the disk
    check_space(&dir, unpacked)?;
    let stamp = unique_stamp(&dir);
    srv.ring.push_system(&format!("restoring {file} ..."));
    let world = worlds::restore(&dir, &zip, &stamp).map_err(|m| {
        srv.ring.push_system(&format!("restore of {file} failed: {m}"));
        // a zip that is not a world is the caller's mistake, the rest is the disk
        if m.contains("not a world backup") || m.contains("not a readable zip") || m.contains("no level.dat") || m.contains("top-level") || m.contains("is empty") {
            SupErr::new("bad_args", m)
        } else {
            SupErr::new("io", m)
        }
    })?;
    srv.ring.push_system(&format!("restored the world '{world}' from {file}"));
    let kept = format!("{world}.before-restore-{stamp}");
    let kept = dir.join(&kept).is_dir().then_some(kept);
    if start_after {
        let _ = ctx.sup.start(server);
    }
    Ok(json!({"world": world, "kept": kept, "was_running": was_running, "started": start_after}))
}
