//! The microphone: a `cpal` input stream on a thread of its own (the stream is not `Send`), converting whatever the device delivers to mono
//! `f32` and pushing it into a lock-free ring. Nothing else runs in the audio callback. The stream is only ever opened by the voice engine
//! (never with `voice_enabled` off), and its samples are never stored: the voice thread reads them out of the ring into the capture chain.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::Sample;
use mc_voice::ring::Ring;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The names of the input devices, in the order the host lists them (cached for a few seconds: listing devices can take a while on Windows).
pub fn input_device_names() -> Vec<String> {
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((at, names)) = c.as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return names.clone();
        }
    }
    let names: Vec<String> = cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    *c = Some((Instant::now(), names.clone()));
    names
}

/// The name of the system's default input device now (`None`: there is none, or the name cannot be read, or a null microphone is in use). Not cached:
/// the engine asks from a helper thread every few seconds.
pub fn default_input_name() -> Option<String> {
    if null_mic().is_some() {
        return None;
    }
    cpal::default_host().default_input_device().and_then(|d| d.name().ok())
}

/// Which microphone the player chose: the system default, a position in [`input_device_names`] (a saved word with no name beside it), or a device
/// by its name (the stable choice: a webcam or a driver update reorders the positions, not the names).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum DeviceSel {
    #[default]
    Default,
    /// 1 is the first device of the list.
    Index(usize),
    Named(String),
}

/// What a [`DeviceSel`] means for the devices the system lists now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The system default was asked for.
    Default,
    /// The device at this (0-based) position of the list.
    At(usize),
    /// The chosen device is not there (unplugged, position past the end): the default is used meanwhile and the choice is retried.
    Missing,
}

/// Resolves `sel` against `names` (the list as [`input_device_names`] gives it).
pub fn resolve_device(sel: &DeviceSel, names: &[String]) -> Resolved {
    match sel {
        DeviceSel::Default => Resolved::Default,
        DeviceSel::Index(n) if (1..=names.len()).contains(n) => Resolved::At(n - 1),
        DeviceSel::Index(_) => Resolved::Missing,
        DeviceSel::Named(name) => names.iter().position(|n| n == name).map_or(Resolved::Missing, Resolved::At),
    }
}

/// A microphone that is not one (headless runs and tests): the voice thread reads it like a device, in real time at 48 kHz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NullMic {
    /// Digital silence.
    Silence,
    /// A quiet room on a microphone with a DC offset: the offset and a little noise (about -70 dBFS), the signal that pops when a gate cuts it.
    Offset(f32),
}

static NULL_MIC: Mutex<Option<NullMic>> = Mutex::new(None);

/// Makes the next [`MicInput::open`] a [`NullMic`] (`None`: the real device again). `MC_VOICE_NULL_MIC=silence` or `=offset` does the same for a
/// whole run.
#[allow(dead_code)] // (tests)
pub fn set_null_mic(kind: Option<NullMic>) {
    *NULL_MIC.lock().unwrap() = kind;
}

fn null_mic() -> Option<NullMic> {
    if let Some(k) = *NULL_MIC.lock().unwrap() {
        return Some(k);
    }
    match std::env::var("MC_VOICE_NULL_MIC").ok().as_deref() {
        Some("silence") => Some(NullMic::Silence),
        Some("offset") => Some(NullMic::Offset(0.08)),
        _ => None,
    }
}

/// How long an open microphone may deliver no samples at all before it counts as dead (voice audit 2026-11-25 S8: a headset unplugged on a driver
/// that reports no stream error would stay "OK" and silent until the game restarted).
pub(crate) const STALL: Duration = Duration::from_secs(2);

/// When the stream last delivered samples.
pub(crate) struct Feed {
    opened: Instant,
    /// Milliseconds since `opened` of the last delivery, plus one (0: none yet).
    last: AtomicU64,
}

impl Feed {
    fn new() -> Arc<Feed> {
        Arc::new(Feed { opened: Instant::now(), last: AtomicU64::new(0) })
    }

    /// A callback delivered samples at `at`.
    fn touch_at(&self, at: Instant) {
        self.last.store(at.saturating_duration_since(self.opened).as_millis() as u64 + 1, Ordering::Relaxed);
    }

    fn touch(&self) {
        self.touch_at(Instant::now());
    }

    /// Nothing was delivered for [`STALL`] before `now` (counted from the opening while nothing came yet).
    pub(crate) fn stalled_at(&self, now: Instant) -> bool {
        let last = self.last.load(Ordering::Relaxed);
        let since_open = now.saturating_duration_since(self.opened);
        let quiet = since_open.saturating_sub(Duration::from_millis(last.saturating_sub(1)));
        quiet > STALL
    }
}

pub struct MicInput {
    /// The device's sample rate; the samples in `ring` are mono at this rate.
    pub rate: u32,
    pub ring: Arc<Ring>,
    pub name: String,
    /// The device this was opened for.
    pub device: DeviceSel,
    /// The chosen device was not in the system's list and the default was opened instead: the engine looks for it again now and then.
    pub fell_back: bool,
    /// The stream reported an error (the device was unplugged or its driver went away): the engine drops this microphone and opens again.
    dead: Arc<AtomicBool>,
    /// When samples last arrived: a stream that stops delivering without an error is dead too ([`MicInput::is_stalled`]).
    feed: Arc<Feed>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn build<T>(device: &cpal::Device, config: &cpal::StreamConfig, ring: Arc<Ring>, dead: Arc<AtomicBool>, feed: Arc<Feed>) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + Send + 'static,
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let mut mono: Vec<f32> = Vec::with_capacity(4096);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                feed.touch();
                mono.clear();
                mono.extend(data.chunks_exact(channels).map(|f| f.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32));
                ring.push(&mono);
            },
            move |e| {
                crate::audio_stats::global().mic_errors.fetch_add(1, Ordering::Relaxed);
                eprintln!("[voice] microphone stream error: {e}");
                dead.store(true, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// A microphone open (the "voice-mic" thread in `cpal`'s setup) has not returned yet.
static OPENER_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl MicInput {
    /// Whether the stream failed (the device went away).
    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Relaxed)
    }

    /// The stream is open but has delivered no samples for [`STALL`] (the device went away without an error callback).
    pub fn is_stalled(&self) -> bool {
        self.feed.stalled_at(Instant::now())
    }

    /// Marks the stream failed, as its error callback does (tests).
    #[allow(dead_code)] // (tests)
    pub fn mark_dead(&self) {
        self.dead.store(true, Ordering::Relaxed);
    }

    /// Opens the chosen input device (or the system default).
    pub fn open(device: &DeviceSel) -> Result<MicInput, String> {
        let r = Self::open_inner(device.clone());
        let g = crate::audio_stats::global();
        match &r {
            Ok(_) => g.mic_opens.fetch_add(1, Ordering::Relaxed),
            Err(_) => g.mic_open_fails.fetch_add(1, Ordering::Relaxed),
        };
        r
    }

    fn open_null(kind: NullMic, device: DeviceSel) -> Result<MicInput, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let ring = Ring::new(48_000);
        let (r2, stop2) = (ring.clone(), stop.clone());
        let feed = Feed::new();
        let feed2 = feed.clone();
        let thread = std::thread::Builder::new()
            .name("voice-mic".into())
            .spawn(move || {
                let mut seed = 0x1234_5678u32;
                let t0 = Instant::now();
                let mut done = 0u64;
                let mut buf = [0.0f32; 480];
                while !stop2.load(Ordering::Relaxed) {
                    feed2.touch();
                    // (10 ms blocks on the clock, like a device's period)
                    while (done + 1) * 10 <= t0.elapsed().as_millis() as u64 {
                        for v in buf.iter_mut() {
                            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            let noise = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.0006;
                            *v = match kind {
                                NullMic::Silence => 0.0,
                                NullMic::Offset(dc) => dc + noise,
                            };
                        }
                        r2.push(&buf);
                        done += 1;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(MicInput { rate: 48_000, ring, name: "null microphone".into(), device, fell_back: false, dead: Arc::new(AtomicBool::new(false)), feed, stop, thread: Some(thread) })
    }

    fn open_inner(device: DeviceSel) -> Result<MicInput, String> {
        if let Some(kind) = null_mic() {
            return Self::open_null(kind, device);
        }
        // (THREADS-AUDIT 3: an open that timed out leaves its thread in the driver; no second one starts while it is there)
        if OPENER_BUSY.swap(true, Ordering::SeqCst) {
            return Err("an earlier microphone open has not returned yet".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<Result<(u32, String, Arc<Ring>, bool), String>>();
        let stop2 = stop.clone();
        let dead = Arc::new(AtomicBool::new(false));
        let (dead2, device2) = (dead.clone(), device.clone());
        let feed = Feed::new();
        let feed2 = feed.clone();
        let thread = std::thread::Builder::new()
            .name("voice-mic".into())
            .spawn(move || {
                let setup = || -> Result<(u32, String, Arc<Ring>, bool, cpal::Stream), String> {
                    let host = cpal::default_host();
                    let (picked, fell_back) = if device2 == DeviceSel::Default {
                        (None, false)
                    } else {
                        // (the same list, in the same order, as `input_device_names`)
                        let list: Vec<(cpal::Device, String)> = host.input_devices().map_err(|e| e.to_string())?.filter_map(|d| d.name().ok().map(|n| (d, n))).collect();
                        let names: Vec<String> = list.iter().map(|(_, n)| n.clone()).collect();
                        match resolve_device(&device2, &names) {
                            Resolved::At(i) => (list.into_iter().nth(i).map(|(d, _)| d), false),
                            _ => (None, true),
                        }
                    };
                    let dev = picked.or_else(|| host.default_input_device()).ok_or("no microphone found")?;
                    let name = dev.name().unwrap_or_else(|_| "microphone".into());
                    let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
                    let rate = cfg.sample_rate().0;
                    let format = cfg.sample_format();
                    let config: cpal::StreamConfig = cfg.into();
                    // one second of room: the voice thread drains it every 20 ms
                    let ring = Ring::new(rate as usize);
                    let stream = match format {
                        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, ring.clone(), dead2.clone(), feed2.clone()),
                        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, ring.clone(), dead2.clone(), feed2.clone()),
                        cpal::SampleFormat::U16 => build::<u16>(&dev, &config, ring.clone(), dead2.clone(), feed2.clone()),
                        other => Err(format!("unsupported sample format {other:?}")),
                    }?;
                    stream.play().map_err(|e| e.to_string())?;
                    Ok((rate, name, ring, fell_back, stream))
                };
                // (a panic inside the driver's setup must not leave the flag set for good: the guard clears it on the way out)
                struct BusyGuard;
                impl Drop for BusyGuard {
                    fn drop(&mut self) {
                        OPENER_BUSY.store(false, Ordering::SeqCst);
                    }
                }
                let guard = BusyGuard;
                let done = setup();
                drop(guard);
                match done {
                    Ok((rate, name, ring, fell_back, stream)) => {
                        let _ = tx.send(Ok((rate, name, ring, fell_back)));
                        while !stop2.load(Ordering::Relaxed) {
                            std::thread::park_timeout(Duration::from_millis(100));
                        }
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| {
                OPENER_BUSY.store(false, Ordering::SeqCst);
                e.to_string()
            })?;
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok((rate, name, ring, fell_back))) => {
                // (the open may have taken seconds: the grace for the first samples starts now)
                feed.touch();
                Ok(MicInput { rate, ring, name, device, fell_back, dead, feed, stop, thread: Some(thread) })
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("the microphone did not answer".into())
            }
        }
    }
}

impl Drop for MicInput {
    fn drop(&mut self) {
        crate::audio_stats::global().mic_closes.fetch_add(1, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_name_finds_its_device_after_the_list_is_reordered() {
        let before = names(&["Speakers Mic", "USB Headset", "Webcam"]);
        let after = names(&["Webcam", "Speakers Mic", "USB Headset"]);
        let sel = DeviceSel::Named("USB Headset".into());
        assert_eq!(resolve_device(&sel, &before), Resolved::At(1));
        assert_eq!(resolve_device(&sel, &after), Resolved::At(2));
        // the position the old word meant now opens another microphone: the name is what keeps the choice
        assert_eq!(resolve_device(&DeviceSel::Index(2), &after), Resolved::At(1));
    }

    #[test]
    fn a_missing_device_is_missing_not_another_one() {
        let list = names(&["A", "B"]);
        assert_eq!(resolve_device(&DeviceSel::Named("C".into()), &list), Resolved::Missing);
        assert_eq!(resolve_device(&DeviceSel::Index(3), &list), Resolved::Missing);
        assert_eq!(resolve_device(&DeviceSel::Index(1), &[]), Resolved::Missing);
        assert_eq!(resolve_device(&DeviceSel::Default, &[]), Resolved::Default);
        // plugged back in: found again by name
        assert_eq!(resolve_device(&DeviceSel::Named("C".into()), &names(&["A", "C"])), Resolved::At(1));
    }

    /// Voice audit 2026-11-25 S8: a stream that stops delivering samples without an error is a dead microphone after STALL.
    #[test]
    fn a_stream_that_stops_delivering_is_stalled_after_two_seconds() {
        let f = Feed::new();
        let t0 = f.opened;
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert!(!f.stalled_at(at(1_900)), "a device may take a moment to deliver the first samples");
        assert!(f.stalled_at(at(2_100)), "nothing ever came");
        f.touch_at(at(5_000));
        assert!(!f.stalled_at(at(6_900)) && f.stalled_at(at(7_100)), "counted from the last delivery");
        f.touch_at(at(7_000));
        assert!(!f.stalled_at(at(7_100)), "samples again: alive");
        // the engine's thread-less clock going backwards never reports a stall
        assert!(!f.stalled_at(at(0)));
    }

    #[test]
    fn a_microphone_whose_producer_stops_is_stalled_and_a_running_one_is_not() {
        let mut m = MicInput::open_null(NullMic::Silence, DeviceSel::Default).expect("a null microphone opens");
        std::thread::sleep(Duration::from_millis(50));
        assert!(!m.is_stalled() && !m.is_dead());
        // the producer stops without any error (the device went away silently)
        m.stop.store(true, Ordering::Relaxed);
        m.thread.take().unwrap().join().unwrap();
        assert!(!m.feed.stalled_at(Instant::now() + Duration::from_millis(500)));
        assert!(m.feed.stalled_at(Instant::now() + STALL + Duration::from_millis(500)), "no samples for longer than the limit: dead");
    }

    #[test]
    fn a_dead_stream_is_reported_dead() {
        let m = MicInput::open_null(NullMic::Silence, DeviceSel::Default).expect("a null microphone opens");
        assert!(!m.is_dead());
        m.mark_dead();
        assert!(m.is_dead());
    }
}
