//! The client's half of `MCRS|Chunks` (HZ-2, `mc_net::chunk_pace`): what the mesher reports to a server whose `chunk-send-rate` is Auto. The game
//! publishes the sections waiting in the mesh queue each frame ([`publish`]) and counts the sections it compiled ([`compiled`]); the network
//! client reads [`snapshot`] when it answers a chunk batch. Sections the fill gate holds back are not counted: they wait for the arrivals to
//! stop, so counting them would stop the arrivals.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static BACKLOG: AtomicU32 = AtomicU32::new(0);
static THROUGHPUT: AtomicU32 = AtomicU32::new(0);
static COMPILED: AtomicU64 = AtomicU64::new(0);

/// Sections a frame the fill budget meshes (`game.rs` `fill_budget`: ~50 with meshes made ahead), taken at four fifths.
const SECTIONS_PER_FRAME: f64 = 40.0;
/// Below this many sections a second the measured rate says the mesher had little to do, not that it is slow.
const IDLE_RATE: u32 = 100;

struct State {
    meter: mc_net::chunk_pace::Meter,
    origin: Instant,
    last: Option<f64>,
    fps: f64,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { meter: Default::default(), origin: Instant::now(), last: None, fps: 0.0 }))
}

/// `n` sections were compiled.
pub fn compiled(n: usize) {
    COMPILED.fetch_add(n as u64, Ordering::Relaxed);
}

/// The sections reported for a measured rate: the measured rate once the mesher has had work to do, else what the frame rate allows it.
pub fn throughput_for(measured: u32, fps: f64) -> u32 {
    if measured >= IDLE_RATE {
        measured
    } else {
        measured.max((fps * SECTIONS_PER_FRAME) as u32)
    }
}

/// One frame: `backlog` sections wait in the mesh queue.
pub fn publish(backlog: usize) {
    let Ok(mut s) = state().lock() else { return };
    let now = s.origin.elapsed().as_secs_f64();
    if let Some(last) = s.last {
        let dt = (now - last).max(1e-4);
        s.fps = if s.fps == 0.0 { 1.0 / dt } else { s.fps * 0.9 + 0.1 / dt };
    }
    s.last = Some(now);
    let rate = s.meter.rate(now, COMPILED.load(Ordering::Relaxed));
    BACKLOG.store(backlog.min(u32::MAX as usize) as u32, Ordering::Relaxed);
    THROUGHPUT.store(throughput_for(rate, s.fps), Ordering::Relaxed);
}

/// (sections waiting, sections meshed a second) as of the last frame.
pub fn snapshot() -> (u32, u32) {
    (BACKLOG.load(Ordering::Relaxed), THROUGHPUT.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_mesher_is_reported_at_what_its_frame_rate_allows_and_a_busy_one_at_its_measured_rate() {
        assert_eq!(throughput_for(0, 60.0), 2400, "nothing to mesh yet: 60 fps x 40");
        assert_eq!(throughput_for(0, 20.0), 800);
        assert_eq!(throughput_for(1500, 60.0), 1500, "measured while busy: the measure, whatever the frame rate");
        assert_eq!(throughput_for(150, 200.0), 150);
        assert_eq!(throughput_for(50, 0.0), 50);
    }
}
