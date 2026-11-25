//! Streamed decoding of record Ogg files (MEDIA audit 1115 #5). A 15-minute disc decoded whole is about 160 MB of `i16` (and every jukebox of
//! the "Several Jukeboxes" extension decoded its own copy); here a record keeps only a **window** of its decoded samples: a producer decodes packet
//! by packet a few seconds ahead of the playing position and drops what is behind it, the mixer's callback reads the window through
//! [`crate::sound_mixer::Pcm`]. The samples are the ones `decode_ogg` gives (the same decoder, the same packets), so the output is identical.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How far ahead of the playing position the producer decodes, in seconds.
const AHEAD_SECONDS: usize = 4;
/// How long the producer sleeps when it is far enough ahead.
const PACE: Duration = Duration::from_millis(25);

/// The decoded samples from frame `base` on (interleaved), and whether the file has ended.
pub struct Window {
    pub base: usize,
    pub data: Vec<i16>,
    pub done: bool,
}

struct Shared {
    win: Mutex<Window>,
    /// The first frame the player still needs (the one before the playing position, for the interpolation): everything before it may go.
    consumed: AtomicUsize,
    /// The reader is gone (the voice ended or was replaced): the producer stops.
    closed: AtomicBool,
    rate: u32,
    channels: usize,
}

/// The mixer's end: reads the window. Dropping it stops the producer.
pub struct RecordStream {
    shared: Arc<Shared>,
}

impl RecordStream {
    pub fn rate(&self) -> u32 {
        self.shared.rate
    }

    pub fn channels(&self) -> usize {
        self.shared.channels
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Window> {
        self.shared.win.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The player is at frame `pos`: what lies before the frame under it is not needed again.
    pub(crate) fn release(&self, pos: usize) {
        self.shared.consumed.fetch_max(pos.saturating_sub(1), Ordering::Relaxed);
    }
}

impl Drop for RecordStream {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

/// The decoding end.
pub struct Producer {
    reader: lewton::inside_ogg::OggStreamReader<std::io::Cursor<Vec<u8>>>,
    shared: Arc<Shared>,
}

/// Opens `bytes` (the whole compressed file: a few MB) for streaming. Frames before `keep_from` are not kept.
pub fn open(bytes: Vec<u8>, keep_from: usize) -> Result<(RecordStream, Producer), String> {
    let reader = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("{e:?}"))?;
    let channels = (reader.ident_hdr.audio_channels as usize).max(1);
    let rate = reader.ident_hdr.audio_sample_rate;
    let shared = Arc::new(Shared {
        win: Mutex::new(Window { base: 0, data: Vec::new(), done: false }),
        consumed: AtomicUsize::new(keep_from),
        closed: AtomicBool::new(false),
        rate,
        channels,
    });
    Ok((RecordStream { shared: shared.clone() }, Producer { reader, shared }))
}

impl Producer {
    pub fn rate(&self) -> u32 {
        self.shared.rate
    }

    /// `(frames decoded so far, the file has ended)`.
    pub fn extent(&self) -> (usize, bool) {
        let w = self.shared.win.lock().unwrap_or_else(|e| e.into_inner());
        (w.base + w.data.len() / self.shared.channels, w.done)
    }

    /// Nothing before `frame` is needed (while no reader plays yet: the producer decodes toward the start of the song).
    pub fn keep_from(&self, frame: usize) {
        self.shared.consumed.fetch_max(frame, Ordering::Relaxed);
    }

    /// Decodes one packet into the window. With `paced`, a producer that is [`AHEAD_SECONDS`] ahead of the reader sleeps instead. False when
    /// there is nothing more to do: the file ended (or failed) or the reader is gone.
    pub fn step(&mut self, paced: bool) -> bool {
        let sh = &self.shared;
        if sh.closed.load(Ordering::Relaxed) {
            return false;
        }
        if paced {
            let (end, done) = self.extent();
            if done {
                return false;
            }
            if end.saturating_sub(sh.consumed.load(Ordering::Relaxed)) >= AHEAD_SECONDS * sh.rate as usize {
                std::thread::sleep(PACE);
                return true;
            }
        }
        match self.reader.read_dec_packet_itl() {
            Ok(Some(p)) => {
                let keep = sh.consumed.load(Ordering::Relaxed).saturating_sub(1);
                let mut w = sh.win.lock().unwrap_or_else(|e| e.into_inner());
                w.data.extend_from_slice(&p);
                // (dropped in halves of a second: one move of the rest per half second)
                if keep >= w.base + sh.rate as usize / 2 {
                    let n = (keep - w.base).min(w.data.len() / sh.channels);
                    w.data.drain(..n * sh.channels);
                    w.base += n;
                }
                true
            }
            other => {
                if let Err(e) = other {
                    eprintln!("record stream: {e:?}");
                }
                sh.win.lock().unwrap_or_else(|e| e.into_inner()).done = true;
                false
            }
        }
    }
}

/// What the worker thread of a record does with its file: decodes up to the place the song starts from (`start` seconds, plus the time this took)
/// and half a second more, hands the stream to `deliver` with the start it should have, then goes on decoding, paced by the player.
pub fn run(bytes: Vec<u8>, start: f64, asked: Instant, deliver: impl FnOnce(RecordStream, f64)) -> Result<(), String> {
    let (stream, prod) = open(bytes, 0)?;
    let shared = stream.shared.clone();
    // (audit 1124 S7: a server-sent file that makes the decoder panic must not leave the window open for ever: the player would wait for samples that never come)
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || run_decoding(stream, prod, start, asked, deliver)));
    if r.is_err() {
        shared.win.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        return Err("the decoder failed on this file".into());
    }
    Ok(())
}

fn run_decoding(stream: RecordStream, mut prod: Producer, start: f64, asked: Instant, deliver: impl FnOnce(RecordStream, f64)) {
    let rate = prod.rate() as usize;
    let at = |asked: Instant| if start > 0.0 { start + asked.elapsed().as_secs_f64() } else { 0.0 };
    loop {
        let (end, done) = prod.extent();
        let want = (at(asked) * rate as f64) as usize + rate / 2;
        if done || end >= want {
            break;
        }
        // (nobody plays yet: what is behind the place the song starts from goes)
        prod.keep_from((at(asked) * rate as f64) as usize);
        if !prod.step(false) {
            break;
        }
    }
    deliver(stream, at(asked));
    while prod.step(true) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An Ogg Vorbis file of `secs` seconds of a two-tone stereo sound at `rate`.
    pub(crate) fn test_ogg(rate: u32, channels: usize, secs: f32) -> Vec<u8> {
        let n = (rate as f32 * secs) as usize;
        let chans: Vec<Vec<f32>> = (0..channels)
            .map(|c| (0..n).map(|i| 0.4 * ((i as f32) * (0.03 + 0.011 * c as f32)).sin() + 0.2 * ((i as f32) * 0.31).sin()).collect())
            .collect();
        mc_disc_audio::encode_vorbis(&chans, rate, 0.3).expect("encodes")
    }

    /// Audit 1124 S7: a panic in the decoding thread is an error for the caller (it resets the record state), not an unwinding thread.
    #[test]
    fn a_panic_while_decoding_is_an_error_and_not_a_dead_thread() {
        let ogg = test_ogg(44_100, 2, 1.0);
        let r = run(ogg, 0.0, Instant::now(), |_, _| panic!("the decoder blew up"));
        assert!(r.is_err(), "{r:?}");
    }

    #[test]
    fn the_window_holds_exactly_the_samples_of_the_full_decode() {
        let ogg = test_ogg(44_100, 2, 3.0);
        let (_, _, full) = mc_disc_audio::decode_ogg(&ogg).unwrap();
        let (stream, mut prod) = open(ogg, 0).unwrap();
        assert_eq!((stream.rate(), stream.channels()), (44_100, 2));
        while prod.step(false) {}
        let w = stream.lock();
        assert!(w.done);
        assert_eq!((w.base, w.data.len()), (0, full.len()));
        assert!(w.data == full, "the streamed samples differ from the full decode");
    }

    #[test]
    fn the_window_drops_what_the_player_has_passed_and_stays_small() {
        let ogg = test_ogg(44_100, 2, 6.0);
        let (_, _, full) = mc_disc_audio::decode_ogg(&ogg).unwrap();
        let (stream, mut prod) = open(ogg, 0).unwrap();
        let mut seen = Vec::new();
        let mut next = 0usize; // next frame to read
        let mut peak_len = 0usize;
        loop {
            // the reader takes what is there, 1000 frames a time, and tells the producer where it is
            {
                let w = stream.lock();
                peak_len = peak_len.max(w.data.len());
                let end = w.base + w.data.len() / 2;
                while next + 1000 <= end {
                    let at = (next - w.base) * 2;
                    seen.extend_from_slice(&w.data[at..at + 2000]);
                    next += 1000;
                }
            }
            stream.release(next);
            if !prod.step(false) {
                break;
            }
        }
        // the rest
        {
            let w = stream.lock();
            let end = w.base + w.data.len() / 2;
            let at = (next - w.base) * 2;
            seen.extend_from_slice(&w.data[at..]);
            let _ = end;
        }
        assert!(seen == full, "what the reader saw differs from the full decode ({} vs {} samples)", seen.len(), full.len());
        assert!(peak_len < full.len() / 2, "the window stayed small ({peak_len} of {})", full.len());
    }

    #[test]
    fn a_dropped_reader_stops_the_producer() {
        let (stream, mut prod) = open(test_ogg(44_100, 1, 2.0), 0).unwrap();
        assert!(prod.step(false));
        drop(stream);
        assert!(!prod.step(false));
    }

    #[test]
    fn a_start_in_the_middle_skips_the_beginning_and_a_bad_file_is_an_error() {
        let ogg = test_ogg(44_100, 1, 4.0);
        let (_, _, full) = mc_disc_audio::decode_ogg(&ogg).unwrap();
        let got = std::sync::Mutex::new(None);
        run(ogg, 2.0, Instant::now(), |stream, start| {
            assert!((2.0..3.0).contains(&start));
            let w = stream.lock();
            // the song's start frame is in the window and holds what the full decode has there
            let f = (start * 44_100.0) as usize;
            assert!(w.base <= f && f < w.base + w.data.len(), "the start frame is in the window");
            *got.lock().unwrap() = Some((w.data[f - w.base] == full[f], w.base > 0));
        })
        .unwrap();
        assert_eq!(*got.lock().unwrap(), Some((true, true)));
        assert!(run(vec![1, 2, 3], 0.0, Instant::now(), |_, _| panic!("no stream from garbage")).is_err());
    }
}
