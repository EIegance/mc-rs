//! Audio debug counters (not vanilla; for the voice-pop hunt, user 2026-11-05): what the audio devices, the output stream, the mixer and the voice
//! engine did, kept in atomics (no locks, nothing allocated, safe to bump from the audio callback) and printed by the flight recorder (F3 + R) in
//! its "audio" section. A pop that comes with a key press shows here as a device that opened, a stream that restarted, a callback that came late or
//! took too long, a lock the callback waited on, or a step in the voice signal.
//!
//! Two kinds: [`Global`] counters live as long as the process (devices, engine starts), [`MixerStats`] belong to one mixer (the callback and the
//! streams), so tests can read their own.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Instant;

/// The process-wide counters.
pub struct Global {
    /// Microphone capture streams opened / closed / failed to open / reported an error.
    pub mic_opens: AtomicU32,
    pub mic_closes: AtomicU32,
    pub mic_open_fails: AtomicU32,
    pub mic_errors: AtomicU32,
    /// Output (speaker) streams opened, and errors the device reported.
    pub out_opens: AtomicU32,
    pub out_errors: AtomicU32,
    /// Voice engines started / stopped (each start opens the microphone).
    pub engine_starts: AtomicU32,
    pub engine_stops: AtomicU32,
}

pub fn global() -> &'static Global {
    static G: OnceLock<Global> = OnceLock::new();
    G.get_or_init(|| Global {
        mic_opens: AtomicU32::new(0),
        mic_closes: AtomicU32::new(0),
        mic_open_fails: AtomicU32::new(0),
        mic_errors: AtomicU32::new(0),
        out_opens: AtomicU32::new(0),
        out_errors: AtomicU32::new(0),
        engine_starts: AtomicU32::new(0),
        engine_stops: AtomicU32::new(0),
    })
}

/// Milliseconds since the first call (the time stamps of the "last" fields).
pub fn now_ms() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The counters of one mixer (the audio callback and its streams).
#[derive(Default)]
pub struct MixerStats {
    /// Callbacks run, and the longest one in microseconds; callbacks that took more than half of their buffer's duration.
    pub callbacks: AtomicU64,
    pub cb_max_us: AtomicU32,
    pub cb_slow: AtomicU32,
    /// Callbacks that came more than twice (plus 5 ms) a buffer's duration after the one before (the device starved or was paused), the
    /// longest gap between two callbacks in microseconds, and when the last such gap was.
    pub cb_late: AtomicU32,
    pub cb_gap_max_us: AtomicU32,
    pub cb_late_at_ms: AtomicU64,
    /// The longest wait for the mixer's lock in a callback (microseconds) and how many waits took over a millisecond.
    pub lock_wait_max_us: AtomicU32,
    pub lock_waits_over_1ms: AtomicU32,
    /// Voice streams opened, replaced (opened over a live one), closed.
    pub stream_opens: AtomicU32,
    pub stream_replaced: AtomicU32,
    pub stream_closes: AtomicU32,
    /// Callbacks in which a voice stream ran dry (underruns), and when the last one was.
    pub underrun_callbacks: AtomicU32,
    pub underrun_at_ms: AtomicU64,
    /// `update_stream` calls whose gain moved by more than 0.25 (the mixer ramps it; this counts the asks).
    pub gain_jumps: AtomicU32,
    /// The largest step between two neighbouring samples of the voice signal alone (the streams and their reverb, in thousandths), the
    /// steps over 0.1, and when the last one was.
    pub voice_jump_max_milli: AtomicU32,
    pub voice_jumps: AtomicU32,
    pub voice_jump_at_ms: AtomicU64,
    /// The mixer's output rate and the frames of the last callback (for the report).
    pub rate: AtomicU32,
    pub last_block: AtomicU32,
}

impl MixerStats {
    pub fn max_u32(a: &AtomicU32, v: u32) {
        a.fetch_max(v, Relaxed);
    }

    /// The report lines of this mixer.
    pub fn lines(&self) -> Vec<String> {
        let g = |a: &AtomicU32| a.load(Relaxed);
        let ago = |at: &AtomicU64| {
            let t = at.load(Relaxed);
            if t == 0 {
                "never".to_string()
            } else {
                format!("{} ms ago", now_ms().saturating_sub(t))
            }
        };
        vec![
            format!(
                "output mixer: {} Hz, block {} frames, {} callbacks, longest {} us, {} slow (over half a buffer)",
                g(&self.rate),
                g(&self.last_block),
                self.callbacks.load(Relaxed),
                g(&self.cb_max_us),
                g(&self.cb_slow)
            ),
            format!("callback gaps: {} late (more than 2 buffers + 5 ms apart), longest gap {} us, last {}", g(&self.cb_late), g(&self.cb_gap_max_us), ago(&self.cb_late_at_ms)),
            format!("mixer lock: longest wait {} us, {} waits over 1 ms", g(&self.lock_wait_max_us), g(&self.lock_waits_over_1ms)),
            format!(
                "voice streams: {} opened, {} replaced, {} closed; callbacks with an underrun {} (last {}); gain asks that jumped {}",
                g(&self.stream_opens),
                g(&self.stream_replaced),
                g(&self.stream_closes),
                g(&self.underrun_callbacks),
                ago(&self.underrun_at_ms),
                g(&self.gain_jumps)
            ),
            format!("voice signal: largest step {:.3}, {} steps over 0.1 (last {})", g(&self.voice_jump_max_milli) as f32 / 1000.0, g(&self.voice_jumps), ago(&self.voice_jump_at_ms)),
        ]
    }
}

/// The counters of one voice engine (its thread and the key).
#[derive(Default)]
pub struct EngineStats {
    pub mic_opens: AtomicU32,
    pub ptt_presses: AtomicU32,
    pub ptt_releases: AtomicU32,
    pub gate_starts: AtomicU32,
    pub gate_ends: AtomicU32,
    pub packets: AtomicU32,
    /// The longest pass of the voice thread's loop in milliseconds, and the passes over 30 ms.
    pub loop_max_ms: AtomicU32,
    pub loop_slow: AtomicU32,
}

impl EngineStats {
    pub fn lines(&self) -> Vec<String> {
        let g = |a: &AtomicU32| a.load(Relaxed);
        vec![format!(
            "voice engine: microphone opened {}x; key down {}x, up {}x; gate opened {}x, closed {}x; {} packets; voice thread: longest pass {} ms, {} over 30 ms",
            g(&self.mic_opens),
            g(&self.ptt_presses),
            g(&self.ptt_releases),
            g(&self.gate_starts),
            g(&self.gate_ends),
            g(&self.packets),
            g(&self.loop_max_ms),
            g(&self.loop_slow)
        )]
    }
}

/// The "audio" section of the flight recorder: the process counters, the mixer's, the engine's (when they exist).
pub fn report(mixer: Option<&MixerStats>, engine: Option<&EngineStats>) -> String {
    let g = global();
    let n = |a: &AtomicU32| a.load(Relaxed);
    let mut out = String::from("== audio (voice-pop counters; per-run totals) ==\n");
    out.push_str(&format!(
        "devices: microphone opened {}x, closed {}x, failed {}x, errors {}; output stream opened {}x, errors {}; voice engine started {}x, stopped {}x\n",
        n(&g.mic_opens),
        n(&g.mic_closes),
        n(&g.mic_open_fails),
        n(&g.mic_errors),
        n(&g.out_opens),
        n(&g.out_errors),
        n(&g.engine_starts),
        n(&g.engine_stops)
    ));
    match mixer {
        Some(m) => {
            for l in m.lines() {
                out.push_str(&l);
                out.push('\n');
            }
        }
        None => out.push_str("output mixer: none (the game is silent)\n"),
    }
    match engine {
        Some(e) => {
            for l in e.lines() {
                out.push_str(&l);
                out.push('\n');
            }
        }
        None => out.push_str("voice engine: not running\n"),
    }
    out
}
