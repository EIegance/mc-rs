//! RM-3: backups (plan section 5 "Backups", section 3 `backup.*`).
//!
//! * `backup.now {server, world?}`: zips the world (default: the `level-name` of `server.properties`) into `backups/<server>/<world>-<stamp>.zip`.
//!   A running server is saved first (`save-off`, `save-all`, wait for the written line) and gets `save-on` in every exit path
//!   (`mc_host::console::with_save_off`). Then the retention (`keep` of the server's config) deletes the oldest backups of that world.
//! * `backup.list {server}`, `backup.delete {server, file}`.
//! * The schedule ([`tick`], run every few seconds by the daemon's thread): fires at `at` (machine local time) and every `every_hours` after;
//!   skipped when `only_if_played` and nobody played since the last backup. A backup and a world delete / copy never run at once
//!   per server ([`try_task_lock`] -> `busy`).

use crate::fs_api::{answer, check_space, str_arg};
use crate::ops::{Ctx, Table};
use crate::state::{now_unix, Paths, ServerConfig};
use crate::supervisor::SupErr;
use mc_host::console::{with_save_off, SaveState};
use mc_host::profiles;
use mc_host::worlds;
use mc_remote::Request;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// How long a running server may take to print that the world is written.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(120);
/// How often the daemon looks at the schedule.
pub const TICK: Duration = Duration::from_secs(5);

pub fn register(t: &mut Table) {
    t.cap("backups");
    t.op("backup.now", backup_now);
    t.op("backup.list", backup_list);
    t.op("backup.delete", backup_delete);
}

// ---- the per-server task lock ----

fn tasks() -> &'static Mutex<HashSet<(PathBuf, String)>> {
    static T: OnceLock<Mutex<HashSet<(PathBuf, String)>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Held while a backup or a world delete / copy of the server runs.
pub struct TaskGuard(PathBuf, String);

/// `None` when another task of this server runs (`busy`).
pub fn try_task_lock(paths: &Paths, server: &str) -> Option<TaskGuard> {
    let key = (paths.root.clone(), server.to_string());
    if tasks().lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone()) {
        Some(TaskGuard(key.0, key.1))
    } else {
        None
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        tasks().lock().unwrap_or_else(|e| e.into_inner()).remove(&(self.0.clone(), self.1.clone()));
    }
}

pub fn busy() -> SupErr {
    SupErr::new("busy", "a backup or world task of this server is running")
}

// ---- files ----

/// The world the server uses (`level-name`, default `world`).
pub fn level_name(paths: &Paths, server: &str) -> String {
    mc_host::props::PropsFile::load(&paths.server_dir(server).join("server.properties"))
        .ok()
        .and_then(|p| p.get("level-name").map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "world".to_string())
}

/// `<world>` of `<world>-YYYYMMDD-HHMMSS.zip`.
pub fn world_of_backup(file: &str) -> Option<&str> {
    let stem = file.strip_suffix(".zip")?;
    let b = stem.as_bytes();
    if b.len() < 17 {
        return None;
    }
    let st = &b[b.len() - 15..];
    let ok = b[b.len() - 16] == b'-' && st[8] == b'-' && st.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit());
    ok.then(|| &stem[..stem.len() - 16])
}

/// Deletes the oldest backups of `world` beyond `keep`; the names of the deleted ones.
pub fn apply_retention(backups_dir: &Path, world: &str, keep: usize) -> Vec<String> {
    apply_retention_at(backups_dir, world, keep, now_unix())
}

/// How far ahead of the clock a stamp or a schedule time may lie before it counts as written under a wrong clock (L4).
const FUTURE_SLACK: u64 = 86_400;

/// [`apply_retention`] at the time `now`: a zip stamped more than a day ahead of `now` (made while the clock was wrong) counts as the
/// oldest, so it cannot fill all `keep` slots and get every new backup deleted right after it is made.
pub fn apply_retention_at(backups_dir: &Path, world: &str, keep: usize, now: u64) -> Vec<String> {
    let future = worlds::stamp(now.saturating_add(FUTURE_SLACK));
    let is_future = |n: &str| n.len() >= 20 && n[n.len() - 19..n.len() - 4] > *future.as_str();
    let mut mine: Vec<String> = worlds::list_backups(backups_dir)
        .into_iter()
        .filter_map(|(p, _)| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .filter(|n| world_of_backup(n) == Some(world))
        .collect();
    // newest first (the stamp sorts like the time); the stamps from the future last
    mine.sort_by(|a, b| is_future(a).cmp(&is_future(b)).then_with(|| b.cmp(a)));
    let mut deleted = Vec::new();
    for old in mine.into_iter().skip(keep.max(1)) {
        if std::fs::remove_file(backups_dir.join(&old)).is_ok() {
            deleted.push(old);
        }
    }
    deleted
}

pub struct Made {
    pub file: String,
    pub size: u64,
    pub world: String,
    pub save: &'static str,
    pub deleted: Vec<String>,
}

/// One backup of `world` of `server` (the lock is taken here; `busy` when a task runs).
pub fn make_backup(ctx: &Ctx, server: &str, world: &str) -> Result<Made, SupErr> {
    profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
    profiles::valid_world_folder(world).map_err(|m| SupErr::new("bad_path", m))?;
    let srv = ctx.sup.server(server)?;
    let _guard = try_task_lock(&ctx.paths, server).ok_or_else(busy)?;
    let profile = ctx.paths.server_dir(server);
    if !profiles::has_level(&profile.join(world)) {
        return Err(SupErr::new("not_found", format!("'{world}' is not a world (no level.dat)")));
    }
    let backups = ctx.paths.backups().join(server);
    std::fs::create_dir_all(&backups).map_err(|e| SupErr::new("io", e.to_string()))?;
    // M2: no room, no backup (and no `save-off`): a disk that ends at 0 bytes free makes the server fail its saves
    if let Err(e) = check_space(&backups, worlds::tree_size(&profile.join(world)).1) {
        srv.ring.push_system(&format!("not enough free space for a backup of '{world}'"));
        return Err(e);
    }
    let mut unix = now_unix();
    let stamp = loop {
        let s = worlds::stamp(unix);
        if !backups.join(format!("{world}-{s}.zip")).exists() {
            break s;
        }
        unix += 1;
    };
    srv.ring.push_system(&format!("backup of '{world}' started"));
    let sender = ctx.sup.sender(server);
    let mut save = "none";
    let made = with_save_off(sender.as_ref(), SAVE_TIMEOUT, |saved| {
        save = match saved {
            None => "none",
            Some(SaveState::Confirmed) => "confirmed",
            Some(SaveState::Unconfirmed) => "unconfirmed",
            Some(SaveState::ServerGone) => "server_gone",
        };
        worlds::backup(&profile, world, &backups, &stamp)
    });
    let zip = match made {
        Ok(z) => z,
        Err(m) => {
            srv.ring.push_system(&format!("backup of '{world}' failed: {m}"));
            return Err(SupErr::new("io", m));
        }
    };
    let keep = ServerConfig::load(&ctx.paths, server).backup.keep.max(1) as usize;
    let deleted = apply_retention(&backups, world, keep);
    let file = zip.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let size = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
    srv.ring.push_system(&format!("backup {file} written ({size} bytes{})", if save == "unconfirmed" { ", the save was not confirmed" } else { "" }));
    Ok(Made { file, size, world: world.to_string(), save, deleted })
}

fn backup_now(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = str_arg(&req.args, "server")?;
        let world = match req.args.get("world").and_then(Value::as_str).filter(|w| !w.is_empty()) {
            Some(w) => w.to_string(),
            None => level_name(&ctx.paths, server),
        };
        let m = make_backup(ctx, server, &world)?;
        Ok(json!({"file": m.file, "size": m.size, "world": m.world, "save": m.save, "deleted": m.deleted}))
    })();
    answer(req, r);
}

pub(crate) fn valid_backup_file(file: &str) -> bool {
    !file.contains(['/', '\\', '\0']) && world_of_backup(file).is_some()
}

fn backup_list(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = str_arg(&req.args, "server")?;
        profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
        ctx.sup.server(server)?;
        let dir = ctx.paths.backups().join(server);
        let list: Vec<Value> = worlds::list_backups(&dir)
            .into_iter()
            .filter_map(|(p, size)| {
                let file = p.file_name()?.to_str()?.to_string();
                let world = world_of_backup(&file)?.to_string();
                let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                Some(json!({"file": file, "world": world, "size": size, "mtime": mtime}))
            })
            .collect();
        Ok(json!({"backups": list}))
    })();
    answer(req, r);
}

fn backup_delete(ctx: &Ctx, req: Request) {
    let r = (|| {
        let server = str_arg(&req.args, "server")?;
        profiles::valid_name(server).map_err(|m| SupErr::new("bad_path", m))?;
        ctx.sup.server(server)?;
        let file = str_arg(&req.args, "file")?;
        if !valid_backup_file(file) {
            return Err(SupErr::new("bad_path", "not a backup file name"));
        }
        let path = ctx.paths.backups().join(server).join(file);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(json!({})),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(SupErr::new("not_found", "no such backup")),
            Err(e) => Err(SupErr::new("io", e.to_string())),
        }
    })();
    answer(req, r);
}

// ---- the schedule ----

/// The latest scheduled time at or before `now` (unix seconds): `at` ("HH:MM", local time, `utc_offset` seconds east of UTC) and every
/// `every_hours` hours from the most recent `at`.
pub fn latest_slot(now: u64, utc_offset: i64, at: &str, every_hours: u32) -> u64 {
    let (h, m) = at.split_once(':').map(|(h, m)| (h.parse::<i64>().unwrap_or(4), m.parse::<i64>().unwrap_or(0))).unwrap_or((4, 0));
    let step = i64::from(every_hours.max(1)) * 3600;
    let local = now as i64 + utc_offset;
    let mut anchor = local - local.rem_euclid(86_400) + h * 3600 + m * 60;
    if anchor > local {
        anchor -= 86_400;
    }
    let slot_local = anchor + (local - anchor).div_euclid(step) * step;
    (slot_local - utc_offset).max(0) as u64
}

/// Seconds east of UTC of the machine's local time at `unix`.
#[cfg(unix)]
pub fn local_offset(unix: u64) -> i64 {
    // SAFETY: localtime_r fills the zeroed struct from a valid time_t.
    unsafe {
        let t = unix as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            0
        } else {
            tm.tm_gmtoff as i64
        }
    }
}

#[cfg(not(unix))]
pub fn local_offset(_unix: u64) -> i64 {
    0
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SchedState {
    /// The last slot handled (a backup made, or skipped), as a unix time.
    last_unix: u64,
    /// Somebody played since the last backup (or no backup has been made yet).
    played: bool,
}

fn sched_path(paths: &Paths, server: &str) -> PathBuf {
    paths.state().join("backups").join(format!("{server}.json"))
}

fn load_state(paths: &Paths, server: &str) -> Option<SchedState> {
    serde_json::from_str(&std::fs::read_to_string(sched_path(paths, server)).ok()?).ok()
}

fn save_state(paths: &Paths, server: &str, s: &SchedState) {
    let p = sched_path(paths, server);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("json.tmp");
    if let Ok(text) = serde_json::to_string_pretty(s) {
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A backup was made (its file name).
    Backed(String),
    /// A slot passed without a backup (the reason).
    Skipped(&'static str),
    Failed(String),
    /// Another task of the server runs: tried again at the next tick.
    Busy,
}

fn seen_joins() -> &'static Mutex<HashMap<(PathBuf, String), u64>> {
    static S: OnceLock<Mutex<HashMap<(PathBuf, String), u64>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// One look at the schedule of every server at time `now`; the backups it makes run here (the daemon's thread calls it every [`TICK`]).
/// Returns what happened per server (nothing for a server whose slot did not come).
pub fn tick(ctx: &Ctx, now: u64, utc_offset: i64) -> Vec<(String, Outcome)> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for name in ctx.sup.names() {
        let Ok(srv) = ctx.sup.server(&name) else { continue };
        let cfg = ServerConfig::load(&ctx.paths, &name);
        let b = &cfg.backup;
        // somebody played: a join since the last look (the counter is the agent's own) or a player online now
        let joins = srv.joins();
        let key = (ctx.paths.root.clone(), name.clone());
        let grew = {
            let mut m = seen_joins().lock().unwrap_or_else(|e| e.into_inner());
            let seen = m.insert(key, joins).unwrap_or(0);
            joins > seen
        };
        let online = srv.info().players > 0;
        let mut st = match load_state(&ctx.paths, &name) {
            Some(s) => s,
            None => {
                // first sight: no backup now, the first one at the next slot (and it counts as "played": the world may hold earlier play)
                let s = SchedState { last_unix: now, played: true };
                save_state(&ctx.paths, &name, &s);
                s
            }
        };
        if (grew || online) && !st.played {
            st.played = true;
            save_state(&ctx.paths, &name, &st);
        }
        if st.last_unix > now.saturating_add(FUTURE_SLACK) {
            // L4: written under a clock that was ahead: the schedule would wait for that time; start over from now
            st.last_unix = now;
            save_state(&ctx.paths, &name, &st);
        }
        let slot = latest_slot(now, utc_offset, &b.at, b.every_hours);
        if slot <= st.last_unix {
            continue;
        }
        if b.only_if_played && !st.played {
            st.last_unix = now;
            save_state(&ctx.paths, &name, &st);
            out.push((name, Outcome::Skipped("nobody played since the last backup")));
            continue;
        }
        let world = level_name(&ctx.paths, &name);
        if !profiles::has_level(&ctx.paths.server_dir(&name).join(&world)) {
            st.last_unix = now;
            save_state(&ctx.paths, &name, &st);
            out.push((name, Outcome::Skipped("no world yet")));
            continue;
        }
        match make_backup(ctx, &name, &world) {
            Ok(m) => {
                st.last_unix = now;
                st.played = srv.info().players > 0;
                save_state(&ctx.paths, &name, &st);
                out.push((name, Outcome::Backed(m.file)));
            }
            Err(e) if e.code == "busy" => out.push((name, Outcome::Busy)),
            Err(e) => {
                // wait for the next slot instead of failing every few seconds (the reason is in the server's console)
                st.last_unix = now;
                save_state(&ctx.paths, &name, &st);
                out.push((name, Outcome::Failed(e.msg)));
            }
        }
    }
    out
}
