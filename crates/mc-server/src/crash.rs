//! Crash safety, as the original does it.
//!
//! - `ConnectionListener.tick` catches the exception of one connection's `ServerPlayNetworkHandler.tick`, logs "Failed to handle
//!   packet for NAME/IP: ..." and kicks that player with "Internal server error"; the server keeps running
//!   ([`Net::contain_packet_panic`]).
//! - `MinecraftServer.run` catches whatever the tick loop throws, writes `crash-reports/crash-<date>-server.txt`, and its
//!   `finally` runs `shutdown()`, which saves the players and the worlds ([`write_crash_report`], `mc_serve`'s loop).
//!
//! The panics themselves stay (they are this port's "not ported" guards); this only contains them.

use crate::{Net, Server};
use mc_core::world::World;
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the panic hook saw of the last panic.
#[derive(Clone, Debug, Default)]
pub struct PanicRecord {
    pub message: String,
    pub location: String,
    pub backtrace: String,
}

static LAST: Mutex<Option<PanicRecord>> = Mutex::new(None);

/// Keeps the message, the location and a backtrace of every panic (the default hook still prints the message). A crash report
/// and the "Failed to handle packet" log read it back with [`last_panic`].
pub fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                s.to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "Box<dyn Any>".to_string()
            };
            let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let record = PanicRecord { message, location, backtrace };
            // (DEEP-BEACON-2: the breadcrumb, for a process that aborts right after: `crash_watch`)
            crate::crash_watch::note_panic(&record);
            if let Ok(mut last) = LAST.lock() {
                *last = Some(record);
            }
            previous(info);
        }));
    });
}

/// The last panic the hook saw (none when the hook is not installed).
pub fn last_panic() -> Option<PanicRecord> {
    LAST.lock().ok().and_then(|l| l.clone())
}

/// The message of a panic payload.
pub fn payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".to_string()
    }
}

/// (year, month, day) of the day `days` after 1970-01-01 (the proleptic Gregorian calendar).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `yyyy-MM-dd_HH.mm.ss` of the Unix time `secs` (UTC: the original uses the local time zone).
pub fn file_stamp(secs: i64) -> String {
    let (y, mo, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{mo:02}-{d:02}_{:02}.{:02}.{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// `CrashReport.asString` for a panic of the tick loop ("Exception in server tick loop").
pub fn crash_report_text(secs: i64, description: &str, panic: &PanicRecord, ticks: i32) -> String {
    let stamp = file_stamp(secs).replace('_', " ").replace('.', ":");
    let mut s = String::new();
    s.push_str("---- Minecraft Crash Report ----\n");
    s.push_str("// The Rust port of 1.6.4 stopped\n\n");
    s.push_str(&format!("Time: {stamp} (UTC)\n"));
    s.push_str(&format!("Description: {description}\n\n"));
    s.push_str(&format!("panic: {}\n", panic.message));
    s.push_str(&format!("\tat {}\n\n", panic.location));
    s.push_str("A detailed walkthrough of the error, its code path and all known details is as follows:\n");
    s.push_str("---------------------------------------------------------------------------------------\n\n");
    s.push_str("-- Head --\nStacktrace:\n");
    s.push_str(&panic.backtrace);
    s.push_str("\n\n-- System Details --\nDetails:\n");
    s.push_str(&format!("\tServer ticks: {ticks}\n"));
    s.push_str(&format!("\tOperating System: {}\n", std::env::consts::OS));
    s.push_str(&format!("\tArchitecture: {}\n", std::env::consts::ARCH));
    s
}

/// Writes `<run_dir>/crash-reports/crash-<date>-server.txt` and returns its path.
pub fn write_crash_report(run_dir: &Path, description: &str, panic: &PanicRecord, ticks: i32) -> std::io::Result<PathBuf> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let dir = run_dir.join("crash-reports");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("crash-{}-server.txt", file_stamp(secs)));
    std::fs::write(&path, crash_report_text(secs, description, panic, ticks))?;
    Ok(path)
}

impl Net {
    /// A packet handler of connection `conn` panicked (`ConnectionListener.tick`'s `catch (Exception)`): logs
    /// "Failed to handle packet for NAME/IP: ..." and kicks the player with "Internal server error" (`disconnect`), as a normal
    /// disconnect. Returns false when the state cannot be trusted - the player is gone or its entity is not in the world of its
    /// dimension, or the kick itself panics - and the panic has to go on as a panic of the tick.
    pub(crate) fn contain_packet_panic(&mut self, world: &mut World, conn: u32, payload: &(dyn Any + Send)) -> bool {
        let Some(idx) = self.players.iter().position(|p| p.conn == conn) else { return false };
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        if catch_unwind(AssertUnwindSafe(|| self.enter_dim(world, dim))).is_err() {
            return false;
        }
        if world.dimension != dim || !world.entity_map.contains_key(&eid) {
            return false;
        }
        let who = format!("{}/{}", self.players[idx].name, self.players[idx].ip.as_deref().unwrap_or(""));
        crate::slog!("Failed to handle packet for {who}: {}", payload_message(payload));
        if let Some(rec) = last_panic() {
            crate::slog!("\tat {}\n{}", rec.location, rec.backtrace);
        }
        catch_unwind(AssertUnwindSafe(|| self.disconnect(world, idx, "Internal server error"))).is_ok()
    }
}

impl Server {
    /// After a panic of the tick: the overworld back in the world slot, so that the players and the worlds can be saved
    /// (`MinecraftServer.shutdown`). False when even that panics.
    pub fn recover_after_panic(&mut self) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            self.with_net(|net, world| net.enter_dim(world, 0))
        }))
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stamp_is_the_vanilla_pattern() {
        assert_eq!(file_stamp(0), "1970-01-01_00.00.00");
        assert_eq!(file_stamp(1_791_000_000), "2026-10-03_04.00.00");
        assert_eq!(file_stamp(951_782_400 + 86_399), "2000-02-29_23.59.59");
    }
}
