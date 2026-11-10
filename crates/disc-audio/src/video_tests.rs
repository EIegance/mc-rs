//! LATHE-VIDEO: the sound of video files (MP4 / MKV / WebM fixtures built here, no media is committed), the part chooser's window, the fit-to-size ladder and
//! cancelling. The containers are written by hand: just enough boxes / elements for symphonia's demuxers.

use super::*;
use std::cell::Cell;

// ---------------------------------------------------------------------------------------------------------------- fixtures

fn sine(rate: u32, secs: f64, freq: f64, amp: f32) -> Vec<f32> {
    (0..(rate as f64 * secs) as usize).map(|i| amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32).collect()
}

fn pcm16(chans: &[Vec<f32>]) -> Vec<u8> {
    let mut b = Vec::new();
    for i in 0..chans[0].len() {
        for c in chans {
            b.extend_from_slice(&((c[i].clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    b
}

/// An MP4 box.
fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut b = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(payload);
    b
}

fn full(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 4];
    p.extend_from_slice(body);
    mp4_box(kind, &p)
}

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A track of an MP4: a video stub or 16-bit PCM audio (`sowt`, one frame per sample).
enum Mp4Track {
    Video,
    Pcm { rate: u32, channels: u16, data: Vec<u8> },
}

fn mp4_trak(id: u32, t: &Mp4Track, offset: u32) -> Vec<u8> {
    let (handler, timescale, frames, entry, size) = match t {
        Mp4Track::Video => (*b"vide", 1000u32, 50u32, {
            // an `avc1` entry nobody here decodes: the base fields, then 70 bytes of video fields
            let mut e = vec![0u8; 6];
            e.extend_from_slice(&1u16.to_be_bytes());
            e.extend_from_slice(&[0u8; 70]);
            mp4_box(b"avc1", &e)
        }, 100u32),
        Mp4Track::Pcm { rate, channels, data } => (*b"soun", *rate, (data.len() / (2 * *channels as usize)) as u32, {
            let mut e = vec![0u8; 6];
            e.extend_from_slice(&1u16.to_be_bytes()); // data reference
            e.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]); // version 0, revision, vendor
            e.extend_from_slice(&channels.to_be_bytes());
            e.extend_from_slice(&16u16.to_be_bytes());
            e.extend_from_slice(&[0, 0, 0, 0]); // compression id, packet size
            e.extend_from_slice(&(rate << 16).to_be_bytes());
            mp4_box(b"sowt", &e)
        }, 2 * *channels as u32),
    };
    let mut tkhd = Vec::new();
    tkhd.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]); // times
    tkhd.extend_from_slice(&be32(id));
    tkhd.extend_from_slice(&[0u8; 4]);
    tkhd.extend_from_slice(&be32(frames));
    tkhd.extend_from_slice(&[0u8; 8 + 2 + 2 + 2 + 2]);
    tkhd.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0]);
    tkhd.extend_from_slice(&[0u8; 8]);
    let mut mdhd = vec![0u8; 8];
    mdhd.extend_from_slice(&be32(timescale));
    mdhd.extend_from_slice(&be32(frames));
    mdhd.extend_from_slice(&[0x55, 0xC4, 0, 0]);
    let mut hdlr = vec![0u8; 4];
    hdlr.extend_from_slice(&handler);
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.push(0);
    let mut stsd = be32(1).to_vec();
    stsd.extend_from_slice(&entry);
    let stts = [&be32(1)[..], &be32(frames), &be32(1)].concat();
    let stsc = [&be32(1)[..], &be32(1), &be32(frames), &be32(1)].concat();
    let stsz = [&be32(size)[..], &be32(frames)].concat();
    let stco = [&be32(1)[..], &be32(offset)].concat();
    let stbl = mp4_box(b"stbl", &[full(b"stsd", &stsd), full(b"stts", &stts), full(b"stsc", &stsc), full(b"stsz", &stsz), full(b"stco", &stco)].concat());
    let minf = mp4_box(b"minf", &stbl);
    let mdia = mp4_box(b"mdia", &[full(b"mdhd", &mdhd), full(b"hdlr", &hdlr), minf].concat());
    mp4_box(b"trak", &[full(b"tkhd", &tkhd), mdia].concat())
}

fn mp4(tracks: &[Mp4Track]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isomiso2");
    let mvhd = {
        let mut m = vec![0u8; 8];
        m.extend_from_slice(&be32(1000));
        m.extend_from_slice(&be32(2000));
        m.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        m.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0]);
        m.extend_from_slice(&[0u8; 24]);
        m.extend_from_slice(&be32(tracks.len() as u32 + 1));
        full(b"mvhd", &m)
    };
    // the moov's size does not depend on the offsets, so it is built twice: once to learn it
    let build = |first: u32| -> Vec<u8> {
        let mut at = first;
        let mut traks = Vec::new();
        for (i, t) in tracks.iter().enumerate() {
            traks.extend(mp4_trak(i as u32 + 1, t, at));
            at += match t {
                Mp4Track::Video => 100 * 50,
                Mp4Track::Pcm { data, .. } => data.len() as u32,
            };
        }
        mp4_box(b"moov", &[mvhd.clone(), traks].concat())
    };
    let moov_len = build(0).len();
    let first = (ftyp.len() + moov_len + 8) as u32;
    let mut mdat = Vec::new();
    for t in tracks {
        match t {
            Mp4Track::Video => mdat.extend(vec![0x17u8; 100 * 50]),
            Mp4Track::Pcm { data, .. } => mdat.extend_from_slice(data),
        }
    }
    [ftyp, build(first), mp4_box(b"mdat", &mdat)].concat()
}

/// An EBML element with an 8-byte size.
fn el(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut b: Vec<u8> = id.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
    b.push(1);
    b.extend_from_slice(&(payload.len() as u64).to_be_bytes()[1..]);
    b.extend_from_slice(payload);
    b
}

fn el_u(id: u32, v: u64) -> Vec<u8> {
    let mut bytes: Vec<u8> = v.to_be_bytes().iter().copied().skip_while(|x| *x == 0).collect();
    if bytes.is_empty() {
        bytes.push(0);
    }
    el(id, &bytes)
}

fn el_f(id: u32, v: f64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

fn el_s(id: u32, s: &str) -> Vec<u8> {
    el(id, s.as_bytes())
}

/// A Matroska / WebM track: video stub, or audio with its codec id, private data, rate and channels.
struct MkvTrack {
    number: u64,
    video: bool,
    codec: &'static str,
    private: Vec<u8>,
    rate: u32,
    channels: u64,
    /// The blocks: (milliseconds, data).
    blocks: Vec<(u64, Vec<u8>)>,
}

fn mkv(doc_type: &str, tracks: &[MkvTrack], duration_ms: f64) -> Vec<u8> {
    let header = el(0x1A45DFA3, &el_s(0x4282, doc_type));
    let info = el(0x1549A966, &[el_u(0x2AD7B1, 1_000_000), el_f(0x4489, duration_ms)].concat());
    let entries: Vec<u8> = tracks
        .iter()
        .flat_map(|t| {
            let mut e = [el_u(0xD7, t.number), el_u(0x73C5, t.number), el_u(0x83, if t.video { 1 } else { 2 }), el_s(0x86, t.codec)].concat();
            if !t.private.is_empty() {
                e.extend(el(0x63A2, &t.private));
            }
            if !t.video {
                e.extend(el(0xE1, &[el_f(0xB5, t.rate as f64), el_u(0x9F, t.channels), el_u(0x6264, 16)].concat()));
            }
            el(0xAE, &e)
        })
        .collect();
    let tracks_el = el(0x1654AE6B, &entries);
    // clusters of 5 s, each with the blocks of every track in time order
    let mut all: Vec<(u64, u64, &Vec<u8>)> = tracks.iter().flat_map(|t| t.blocks.iter().map(move |(ms, d)| (*ms, t.number, d))).collect();
    all.sort_by_key(|(ms, n, _)| (*ms, *n));
    let mut clusters = Vec::new();
    let mut at = 0usize;
    while at < all.len() {
        let base = all[at].0 / 5000 * 5000;
        let mut body = el_u(0xE7, base);
        while at < all.len() && all[at].0 < base + 5000 {
            let (ms, number, data) = &all[at];
            let mut block = vec![0x80 | *number as u8];
            block.extend_from_slice(&((*ms - base) as i16).to_be_bytes());
            block.push(0);
            block.extend_from_slice(data);
            body.extend(el(0xA3, &block));
            at += 1;
        }
        clusters.extend(el(0x1F43B675, &body));
    }
    let segment = el(0x18538067, &[info, tracks_el, clusters].concat());
    [header, segment].concat()
}

/// Audio blocks of 100 ms of 16-bit PCM.
fn pcm_blocks(rate: u32, chans: &[Vec<f32>]) -> Vec<(u64, Vec<u8>)> {
    let step = rate as usize / 10;
    let frames = chans[0].len();
    (0..frames.div_ceil(step))
        .map(|i| {
            let (a, b) = (i * step, ((i + 1) * step).min(frames));
            let part: Vec<Vec<f32>> = chans.iter().map(|c| c[a..b].to_vec()).collect();
            (i as u64 * 100, pcm16(&part))
        })
        .collect()
}

fn video_stub() -> MkvTrack {
    MkvTrack { number: 1, video: true, codec: "V_VP8", private: Vec::new(), rate: 0, channels: 0, blocks: (0..60).map(|i| (i * 100, vec![0x55; 200])).collect() }
}

fn pcm_track(number: u64, rate: u32, chans: &[Vec<f32>]) -> MkvTrack {
    MkvTrack { number, video: false, codec: "A_PCM/INT/LIT", private: Vec::new(), rate, channels: chans.len() as u64, blocks: pcm_blocks(rate, chans) }
}

/// Opus packets (20 ms) of a stereo sound, with the `OpusHead` the container keeps.
fn opus_track(number: u64, chans: &[Vec<f32>]) -> MkvTrack {
    let (rate, n) = (48_000i32, chans.len());
    let mut err = 0;
    let enc = unsafe { unsafe_libopus::opus_encoder_create(rate, n as i32, unsafe_libopus::OPUS_APPLICATION_AUDIO, &mut err) };
    assert_eq!(err, unsafe_libopus::OPUS_OK);
    let pre_skip = 312u16;
    let frame = 960usize;
    let mut blocks = Vec::new();
    let mut out = vec![0u8; 4000];
    for (i, at) in (0..chans[0].len()).step_by(frame).enumerate() {
        if at + frame > chans[0].len() {
            break;
        }
        let mut pcm = Vec::with_capacity(frame * n);
        for k in 0..frame {
            for c in chans {
                pcm.push(c[at + k]);
            }
        }
        let len = unsafe { unsafe_libopus::opus_encode_float(enc, pcm.as_ptr(), frame as i32, out.as_mut_ptr(), out.len() as i32) };
        assert!(len > 0);
        blocks.push((i as u64 * 20, out[..len as usize].to_vec()));
    }
    unsafe { unsafe_libopus::opus_encoder_destroy(enc) };
    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(n as u8);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0u16.to_le_bytes());
    head.push(0);
    MkvTrack { number, video: false, codec: "A_OPUS", private: head, rate: 48_000, channels: n as u64, blocks }
}

fn quick() -> Options {
    Options { max_secs: 360, max_bytes: 12 << 20, normalise: true, quality: 0.4 }
}

/// The disc's sound decoded the way the server does, and its pitch (zero crossings per second).
fn pitch(d: &Disc) -> f64 {
    let (rate, ch, data) = decode_ogg(&d.ogg).expect("lewton decodes the disc");
    let left: Vec<i16> = data.iter().step_by(ch).copied().collect();
    let crossings = left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    crossings as f64 / 2.0 / (left.len() as f64 / rate as f64)
}

fn disc_of(bytes: Vec<u8>, ext: &str) -> Result<Disc, AudioError> {
    process(bytes, Some(ext), &quick(), &mut |_| {})
}

// ---------------------------------------------------------------------------------------------------------------- demux

#[test]
fn the_sound_of_an_mp4_with_a_picture_track_becomes_a_disc() {
    let tone = sine(8000, 2.0, 400.0, 0.3);
    let file = mp4(&[Mp4Track::Video, Mp4Track::Pcm { rate: 8000, channels: 1, data: pcm16(&[tone]) }]);
    let d = disc_of(file.clone(), "mp4").expect("the audio track is found past the video track");
    assert!((d.length - 2.0).abs() < 0.06, "{}", d.length);
    assert_eq!(d.channels, 1);
    assert!((pitch(&d) - 400.0).abs() < 10.0, "pitch {}", pitch(&d));
    // the waveform sees the same sound, and says how long it is
    let w = analyse_bytes(file, Some("mp4")).unwrap();
    assert!((w.length - 2.0).abs() < 0.01 && w.peaks.iter().any(|p| *p > 0.2));
}

#[test]
fn the_sound_of_an_mkv_and_a_webm_is_found_past_the_video_track() {
    // (Opus: symphonia's own Matroska reader gives no usable PCM track, and Opus is what WebM carries)
    let tone = sine(48_000, 3.0, 500.0, 0.3);
    for doc in ["matroska", "webm"] {
        let ext = if doc == "webm" { "webm" } else { "mkv" };
        let file = mkv(doc, &[video_stub(), opus_track(2, &[tone.clone(), tone.clone()])], 3000.0);
        let d = disc_of(file.clone(), ext).unwrap_or_else(|e| panic!("{doc}: {e}"));
        assert!((d.length - 3.0).abs() < 0.08, "{doc}: {}", d.length);
        assert_eq!(d.channels, 2);
        assert!((pitch(&d) - 500.0).abs() < 12.0, "{doc}: pitch {}", pitch(&d));
        let w = analyse_bytes(file, Some(ext)).unwrap();
        assert!((w.length - 3.0).abs() < 0.08 && w.peaks.iter().any(|p| *p > 0.1), "{doc}: {}", w.length);
    }
}

#[test]
fn opus_in_a_webm_decodes_with_its_start_delay_removed() {
    let tone = sine(48_000, 3.0, 600.0, 0.3);
    let file = mkv("webm", &[video_stub(), opus_track(2, &[tone.clone(), tone])], 3000.0);
    let d = disc_of(file, "webm").expect("Opus is decoded");
    assert_eq!(d.channels, 2);
    // 3 s of packets less the 312-frame delay
    assert!((d.length - (3.0 - 312.0 / 48_000.0)).abs() < 0.06, "{}", d.length);
    assert!((pitch(&d) - 600.0).abs() < 12.0, "pitch {}", pitch(&d));
}

#[test]
fn a_video_without_sound_says_so() {
    let m = mp4(&[Mp4Track::Video]);
    assert_eq!(disc_of(m.clone(), "mp4").unwrap_err(), AudioError::NoAudioTrack);
    assert_eq!(analyse_bytes(m, Some("mp4")).unwrap_err(), AudioError::NoAudioTrack);
    let k = mkv("matroska", &[video_stub()], 3000.0);
    assert_eq!(disc_of(k, "mkv").unwrap_err(), AudioError::NoAudioTrack);
    assert!(AudioError::NoAudioTrack.to_string().contains("no sound track"));
}

#[test]
fn a_sound_in_a_codec_nobody_decodes_names_the_codec() {
    // AC-3 is not a codec symphonia knows; MP2 is known but not enabled here
    let blocks: Vec<(u64, Vec<u8>)> = (0..30).map(|i| (i * 100, vec![0x0B; 300])).collect();
    for codec in ["A_AC3", "A_MPEG/L2"] {
        let t = MkvTrack { number: 2, video: false, codec, private: Vec::new(), rate: 48_000, channels: 2, blocks: blocks.clone() };
        let e = disc_of(mkv("matroska", &[video_stub(), t], 3000.0), "mkv").unwrap_err();
        assert!(matches!(e, AudioError::Codec(_)), "{codec}: {e:?}");
        assert!(e.to_string().starts_with("cannot read this sound format"), "{e}");
    }
}

#[test]
fn video_extensions_are_the_picker_list_and_a_film_may_be_big() {
    for e in ["mp4", "m4v", "mov", "mkv", "webm"] {
        assert!(is_video_ext(Some(e)), "{e}");
    }
    assert!(!is_video_ext(Some("ogg")) && !is_video_ext(None));
    const { assert!(MAX_VIDEO_BYTES > MAX_INPUT_BYTES) };
}

#[test]
fn a_damaged_container_is_an_error_not_a_crash() {
    let mut file = mkv("matroska", &[video_stub(), pcm_track(2, 8000, &[sine(8000, 2.0, 300.0, 0.3)])], 2000.0);
    file.truncate(file.len() / 2);
    // the half that is there still gives sound or an error, never a panic
    let _ = disc_of(file, "mkv");
    let _ = disc_of(mp4(&[Mp4Track::Video])[..40].to_vec(), "mp4");
    let _ = disc_of(vec![0x1A, 0x45, 0xDF, 0xA3, 0x01], "mkv");
}

// ---------------------------------------------------------------------------------------------------------------- the part of a long sound

#[test]
fn a_part_deep_in_a_long_file_is_cut_where_it_was_chosen() {
    // 0..11 s at 440 Hz, 11..20 s at 880 Hz
    let mut s = sine(8000, 11.0, 440.0, 0.3);
    s.extend(sine(8000, 9.0, 880.0, 0.3));
    let d = process_range(mp4(&[Mp4Track::Pcm { rate: 8000, channels: 1, data: pcm16(&[s.clone()]) }]), Some("mp4"), &quick(), (12.0, 15.0), &mut |_| {}).unwrap();
    assert!((d.length - 3.0).abs() < 0.06, "{}", d.length);
    assert!((pitch(&d) - 880.0).abs() < 15.0, "pitch {}", pitch(&d));
    // a part that straddles the change has both
    let d = process_range(mp4(&[Mp4Track::Pcm { rate: 8000, channels: 1, data: pcm16(&[s]) }]), Some("mp4"), &quick(), (10.0, 12.0), &mut |_| {}).unwrap();
    assert!((d.length - 2.0).abs() < 0.06);
    let p = pitch(&d);
    assert!(p > 500.0 && p < 800.0, "pitch {p}");
}

#[test]
fn what_the_decoder_keeps_before_a_range_is_one_second() {
    assert_eq!(range_decode_secs((0.0, 10.0)), (0, 11));
    assert_eq!(range_decode_secs((0.5, 10.0)), (0, 11));
    assert_eq!(range_decode_secs((60.0, 120.0)), (59, 62));
    assert_eq!(range_decode_secs((60.5, 120.2)), (59, 63));
    let (skip, take) = range_decode_secs((9000.0, 9360.0));
    assert_eq!(skip + take, 9361);
    // the end past what the lathe reads is held to it
    let (skip, take) = range_decode_secs((1e9, 2e9));
    assert!(skip + take <= ANALYSE_MAX_SECS + 1 && take >= 1);
}

#[test]
fn the_window_slides_over_the_file_keeping_its_length() {
    let len = 600.0;
    assert_eq!(move_window((0.0, 360.0), 100.0, len), (100.0, 460.0));
    assert_eq!(move_window((0.0, 360.0), -5.0, len), (0.0, 360.0));
    assert_eq!(move_window((100.0, 460.0), 500.0, len), (240.0, 600.0), "stops at the end of the file");
    assert_eq!(move_window((10.0, 14.0), 3.0, len), (3.0, 7.0));
    // a window longer than a short file is the file
    assert_eq!(move_window((0.0, 100.0), 7.0, 50.0), (0.0, 50.0));
    // an empty file
    assert_eq!(move_window((0.0, 0.0), 5.0, 0.0), (0.0, 0.0));
}

// ---------------------------------------------------------------------------------------------------------------- fit to size

#[test]
fn the_ladder_goes_from_the_wanted_quality_down_and_then_to_mono() {
    let l = ladder(0.4, true);
    assert_eq!(l[0], Step { quality: 0.4, mono: false });
    assert_eq!(l.len(), 12);
    assert_eq!(l[5], Step { quality: -0.1, mono: false });
    assert_eq!(l[6], Step { quality: 0.4, mono: true });
    assert_eq!(l[11], Step { quality: -0.1, mono: true });
    assert!(l[..6].windows(2).all(|w| w[0].quality > w[1].quality));
    // mono sound has no mono step; a lower wanted quality starts lower
    assert_eq!(ladder(0.4, false).len(), 6);
    let low = ladder(0.15, true);
    assert_eq!(low[0].quality, 0.15);
    assert!(low.iter().all(|s| s.quality <= 0.15));
    // the wanted quality is not repeated
    assert_eq!(ladder(0.3, false).iter().filter(|s| s.quality == 0.3).count(), 1);
}

/// A fake encoder: the file of a step is `size(step)` bytes; counts the calls.
fn fake(sizes: &[usize], steps: &[Step], calls: &Cell<usize>, step: Step) -> Result<Vec<u8>, AudioError> {
    calls.set(calls.get() + 1);
    let i = steps.iter().position(|s| *s == step).unwrap();
    Ok(vec![0u8; sizes[i]])
}

#[test]
fn the_best_step_that_fits_is_found_with_few_encodes() {
    let steps = ladder(0.4, true);
    let sizes = [1000, 900, 800, 700, 600, 500, 450, 400, 350, 300, 250, 200];
    for (limit, want) in [(5000, 0usize), (1000, 0), (999, 1), (700, 3), (650, 4), (499, 6), (300, 9), (200, 11)] {
        let calls = Cell::new(0);
        let f = fit_to_size(&steps, limit, &mut |s| fake(&sizes, &steps, &calls, s), &|| false).unwrap();
        assert_eq!(f.step, steps[want], "limit {limit}");
        assert!(f.ogg.len() <= limit);
        assert_eq!(f.ogg.len(), sizes[want]);
        assert_eq!(f.compressed, want > 0, "limit {limit}");
        // the first step, the last, then a binary search: never more than 2 + log2(12) encodes
        assert!(calls.get() <= 6, "limit {limit}: {} encodes", calls.get());
        if want == 0 {
            assert_eq!(calls.get(), 1, "a disc that fits is encoded once");
        }
    }
}

#[test]
fn a_disc_that_fits_at_no_step_is_refused_with_the_smallest_size() {
    let steps = ladder(0.4, true);
    let sizes = [1000, 900, 800, 700, 600, 500, 450, 400, 350, 300, 250, 200];
    let calls = Cell::new(0);
    assert_eq!(fit_to_size(&steps, 199, &mut |s| fake(&sizes, &steps, &calls, s), &|| false).unwrap_err(), AudioError::TooBig(200));
    assert_eq!(calls.get(), 2);
    // a ladder of one step
    let one = [Step { quality: 0.4, mono: false }];
    assert_eq!(fit_to_size(&one, 10, &mut |_| Ok(vec![0; 50]), &|| false).unwrap_err(), AudioError::TooBig(50));
}

#[test]
fn an_encoder_error_and_a_cancel_stop_the_search() {
    let steps = ladder(0.4, true);
    let r = fit_to_size(&steps, 10, &mut |_| Err(AudioError::Encode("boom".into())), &|| false);
    assert_eq!(r.unwrap_err(), AudioError::Encode("boom".into()));
    let calls = Cell::new(0);
    let sizes = [1000; 12];
    let r = fit_to_size(&steps, 10, &mut |s| fake(&sizes, &steps, &calls, s), &|| true);
    assert_eq!(r.unwrap_err(), AudioError::Cancelled);
    assert_eq!(calls.get(), 1);
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.6
        })
        .collect()
}

fn wav_bytes(rate: u32, chans: &[Vec<f32>]) -> Vec<u8> {
    let n = chans.len() as u16;
    let data = pcm16(chans);
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&n.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * n as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(n * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    b
}

#[test]
fn a_disc_over_the_limit_is_made_smaller_until_it_fits_and_says_so() {
    // 4 s of two different noises
    let wav = wav_bytes(44_100, &[noise(44_100 * 4, 1), noise(44_100 * 4, 2)]);
    let roomy = process(wav.clone(), Some("wav"), &quick(), &mut |_| {}).unwrap();
    assert!(!roomy.compressed);
    assert_eq!((roomy.step, roomy.channels), (Step { quality: 0.4, mono: false }, 2));
    let lowest = process(wav.clone(), Some("wav"), &Options { quality: -0.1, ..quick() }, &mut |_| {}).unwrap();
    assert!(lowest.ogg.len() < roomy.ogg.len());
    // a limit between the two: lower quality, still stereo
    let limit = (roomy.ogg.len() + lowest.ogg.len()) / 2;
    let d = process(wav.clone(), Some("wav"), &Options { max_bytes: limit, ..quick() }, &mut |_| {}).unwrap();
    assert!(d.compressed && !d.step.mono && d.step.quality < 0.4, "{:?}", d.step);
    assert!(d.ogg.len() <= limit);
    assert_eq!(d.channels, 2);
    let (rate, ch, data) = decode_ogg(&d.ogg).unwrap();
    assert_eq!((rate, ch), (RATE, 2));
    assert!((data.len() as f64 / 2.0 / rate as f64 - 4.0).abs() < 0.06);
    // a limit under the smallest stereo file: mono
    let limit = lowest.ogg.len() * 9 / 10;
    let d = process(wav, Some("wav"), &Options { max_bytes: limit, ..quick() }, &mut |_| {}).unwrap();
    assert!(d.compressed && d.step.mono && d.channels == 1, "{:?}", d.step);
    assert!(d.ogg.len() <= limit);
    let (rate, ch, _) = decode_ogg(&d.ogg).unwrap();
    assert_eq!((rate, ch), (RATE, 1));
    assert_eq!(describe(d.step), "Compressed to fit (mono)");
    assert_eq!(describe(Step { quality: 0.1, mono: false }), "Compressed to fit");
}

#[test]
fn the_mono_mix_is_the_average() {
    assert_eq!(to_mono(&[vec![1.0, 0.0, -1.0], vec![0.0, 0.5, 1.0]]), vec![vec![0.5, 0.25, 0.0]]);
    assert_eq!(to_mono(&[vec![0.2, 0.4]]), vec![vec![0.2, 0.4]]);
}

// ---------------------------------------------------------------------------------------------------------------- progress and cancel

#[test]
fn a_cancel_stops_the_decoder_and_progress_is_reported() {
    let wav = wav_bytes(8000, &[sine(8000, 20.0, 300.0, 0.3)]);
    // progress: the seconds read rise, the length is known for a wav
    let seen = std::cell::RefCell::new(Vec::new());
    let mut read = |s: f64, t: Option<f64>| seen.borrow_mut().push((s, t));
    let mut stage = |_: Stage| {};
    let never = || false;
    let w = analyse_bytes_with(wav.clone(), Some("wav"), &mut Hooks { stage: &mut stage, read: &mut read, cancelled: &never }).unwrap();
    assert!((w.length - 20.0).abs() < 0.01);
    let seen = seen.into_inner();
    assert!(seen.len() >= 5, "{} reports", seen.len());
    assert!(seen.windows(2).all(|p| p[0].0 <= p[1].0));
    assert!(seen.iter().all(|(_, t)| t.is_none_or(|t| (t - 20.0).abs() < 0.01)));
    // a cancel after some blocks
    let asked = Cell::new(0);
    let cancel = || {
        asked.set(asked.get() + 1);
        asked.get() > 3
    };
    let mut read = |_: f64, _: Option<f64>| {};
    let mut stage = |_: Stage| {};
    let r = analyse_bytes_with(wav.clone(), Some("wav"), &mut Hooks { stage: &mut stage, read: &mut read, cancelled: &cancel });
    assert_eq!(r.unwrap_err(), AudioError::Cancelled);
    assert!(asked.get() < 50, "stops soon: {}", asked.get());
    // a cancel while the disc is made
    let yes = || true;
    let r = process_bytes_range_with(wav, Some("wav"), &quick(), (0.0, 10.0), &mut Hooks { stage: &mut stage, read: &mut read, cancelled: &yes });
    assert_eq!(r.unwrap_err(), AudioError::Cancelled);
}

/// The test's way to the `_with` functions over bytes (the lathe uses files).
fn analyse_bytes_with(bytes: Vec<u8>, ext: Option<&str>, h: &mut Hooks) -> Result<Waveform, AudioError> {
    analyse(Box::new(std::io::Cursor::new(bytes)), ext, h)
}

fn process_bytes_range_with(bytes: Vec<u8>, ext: Option<&str>, opts: &Options, range: (f64, f64), h: &mut Hooks) -> Result<Disc, AudioError> {
    (h.stage)(Stage::Decoding);
    let (skip, take) = range_decode_secs(range);
    let pcm = decode_part(Box::new(std::io::Cursor::new(bytes)), ext, skip, take, h)?;
    finish(pcm, opts, Some((range.0 - skip as f64, range.1 - skip as f64)), h)
}
