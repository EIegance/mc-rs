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
use std::time::{Duration, Instant};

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

/// The size of the world the zip holds (for the free-space check).
fn unpacked_size(zip: &std::path::Path) -> u64 {
    let Ok(f) = std::fs::File::open(zip) else { return 0 };
    let Ok(mut a) = zip::ZipArchive::new(f) else { return 0 };
    (0..a.len()).filter_map(|i| a.by_index(i).ok().map(|e| e.size())).sum()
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
    check_space(&dir, unpacked_size(&zip))?;
    let stamp = worlds::now_stamp();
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
