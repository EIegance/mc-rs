//! The Disc Lathe's pipeline: every input format to a canonical disc (checked with lewton, the decoder of the server and the clients), the length cap, the byte
//! limit, the loudness, the down-mix and hostile input. The test sounds are generated sines (the MP3 and FLAC fixtures are 1 s sines made with ffmpeg, kept as hex).

use super::*;

fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).expect("hex")).collect()
}

fn sine(rate: u32, secs: f64, freq: f64, amp: f32) -> Vec<f32> {
    (0..(rate as f64 * secs) as usize).map(|i| amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32).collect()
}

/// A 16-bit PCM WAV file of planar channels.
fn wav(rate: u32, chans: &[Vec<f32>]) -> Vec<u8> {
    let n = chans.len() as u16;
    let frames = chans[0].len();
    let data_len = frames * n as usize * 2;
    // (more than two channels need WAVE_FORMAT_EXTENSIBLE with a channel mask)
    let ext = n > 2;
    let fmt_len: u32 = if ext { 40 } else { 16 };
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(20 + fmt_len + data_len as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&fmt_len.to_le_bytes());
    b.extend_from_slice(&(if ext { 0xFFFEu16 } else { 1 }).to_le_bytes());
    b.extend_from_slice(&n.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * n as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(n * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    if ext {
        b.extend_from_slice(&22u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(&((1u32 << n) - 1).to_le_bytes());
        b.extend_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data_len as u32).to_le_bytes());
    for i in 0..frames {
        for c in chans {
            b.extend_from_slice(&((c[i].clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    b
}

fn quick() -> Options {
    Options { max_secs: 360, max_bytes: 12 << 20, normalise: true, quality: 0.4 }
}

/// What the server's validator checks, with the same decoder: 44.1 kHz, mono or stereo, the declared length within a second.
fn check_canonical(d: &Disc, channels: usize, secs: f64) {
    let (rate, ch, data) = decode_ogg(&d.ogg).expect("lewton decodes the disc");
    assert_eq!(rate, RATE);
    assert_eq!(ch, channels);
    assert_eq!(d.channels as usize, channels);
    let length = data.len() as f64 / (ch as f64 * rate as f64);
    assert!((length - secs).abs() < 0.06, "length {length} for {secs}");
    assert!((length - d.seconds as f64).abs() <= 1.0, "declared {} for {length}", d.seconds);
    assert!(d.seconds >= 1);
}

fn run(bytes: Vec<u8>, ext: &str, opts: &Options) -> Result<Disc, AudioError> {
    let mut stages = Vec::new();
    let r = process(bytes, Some(ext), opts, &mut |s| stages.push(s));
    if r.is_ok() {
        assert_eq!(stages, vec![Stage::Decoding, Stage::Resampling, Stage::Normalising, Stage::Encoding]);
    }
    r
}

#[test]
fn a_wav_becomes_a_canonical_stereo_disc_at_the_target_loudness() {
    let (l, r) = (sine(48_000, 2.0, 440.0, 0.1), sine(48_000, 2.0, 660.0, 0.1));
    let d = run(wav(48_000, &[l, r]), "wav", &quick()).unwrap();
    check_canonical(&d, 2, 2.0);
    assert_eq!(d.seconds, 2);
    assert!(!d.cut);
    // the loudness of the result, measured again on what lewton decodes
    let (_, _, data) = decode_ogg(&d.ogg).unwrap();
    let chans: Vec<Vec<f32>> = (0..2).map(|c| data.iter().skip(c).step_by(2).map(|s| *s as f32 / 32768.0).collect()).collect();
    let lufs = loudness(&chans, RATE).unwrap();
    assert!((lufs - TARGET_LUFS).abs() < 1.0, "loudness {lufs}");
    let peak = data.iter().map(|s| (*s as i32).abs()).max().unwrap() as f32 / 32768.0;
    assert!(peak <= PEAK_LIMIT + 0.05, "peak {peak}");
}

#[test]
fn an_ogg_vorbis_at_another_rate_is_resampled() {
    let src = encode_vorbis(&[sine(22_050, 1.5, 300.0, 0.3)], 22_050, 0.3).unwrap();
    let d = run(src, "ogg", &quick()).unwrap();
    check_canonical(&d, 1, 1.5);
}

#[test]
fn an_mp3_decodes_into_a_disc() {
    let d = run(unhex(include_str!("../tests/data/sine_mp3.hex")), "mp3", &quick()).unwrap();
    // (an MP3 carries encoder delay and padding: about a frame either side)
    let (rate, ch, data) = decode_ogg(&d.ogg).unwrap();
    assert_eq!((rate, ch), (RATE, 1));
    let length = data.len() as f64 / RATE as f64;
    assert!((length - 1.0).abs() < 0.15, "{length}");
    assert_eq!(d.seconds, 1);
}

#[test]
fn a_flac_decodes_into_a_disc() {
    let d = run(unhex(include_str!("../tests/data/sine_flac.hex")), "flac", &quick()).unwrap();
    check_canonical(&d, 1, 1.0);
}

#[test]
fn the_extension_is_only_a_hint() {
    // a WAV named .mp3 still decodes (the probe reads the header)
    let d = run(wav(44_100, &[sine(44_100, 1.0, 440.0, 0.2)]), "mp3", &quick()).unwrap();
    check_canonical(&d, 1, 1.0);
}

#[test]
fn a_sound_over_the_limit_is_cut_with_a_fade_and_never_decoded_whole() {
    let opts = Options { max_secs: 2, ..quick() };
    let d = run(wav(44_100, &[sine(44_100, 5.0, 440.0, 0.3)]), "wav", &opts).unwrap();
    assert!(d.cut);
    check_canonical(&d, 1, 2.0);
    assert_eq!(d.seconds, 2);
    // the last samples are faded to silence
    let (_, _, data) = decode_ogg(&d.ogg).unwrap();
    let tail = data[data.len() - 200..].iter().map(|s| (*s as i32).abs()).max().unwrap();
    assert!(tail < 800, "tail {tail}");
    // decoding stops at the limit (plus a little for the resampler)
    let pcm = decode(Box::new(std::io::Cursor::new(wav(44_100, &[sine(44_100, 5.0, 440.0, 0.3)]))), Some("wav"), 2).unwrap();
    assert!(pcm.cut);
    assert!(pcm.seconds() < 2.2, "{}", pcm.seconds());
}

#[test]
fn a_disc_over_the_byte_limit_is_refused() {
    let noise: Vec<f32> = {
        let mut x = 1u32;
        (0..44_100 * 3)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    };
    let opts = Options { max_bytes: 4000, ..quick() };
    match run(wav(44_100, &[noise.clone(), noise]), "wav", &opts) {
        Err(AudioError::TooBig(n)) => assert!(n > 4000),
        other => panic!("too big expected, got {other:?}"),
    }
}

#[test]
fn six_channels_are_mixed_down_to_stereo_and_mono_stays_mono() {
    let chans: Vec<Vec<f32>> = (0..6).map(|i| sine(44_100, 1.0, 200.0 + 50.0 * i as f64, 0.1)).collect();
    let d = run(wav(44_100, &chans), "wav", &quick()).unwrap();
    check_canonical(&d, 2, 1.0);
    let mixed = downmix(vec![vec![1.0; 4], vec![0.0; 4], vec![0.5; 4], vec![1.0; 4], vec![0.0; 4]]);
    assert_eq!(mixed.len(), 2);
    assert!((mixed[0][0] - 0.5).abs() < 1e-6, "{}", mixed[0][0]);
    assert!((mixed[1][0] - 0.5).abs() < 1e-6, "{}", mixed[1][0]);
    assert_eq!(downmix(vec![vec![0.25; 3]]), vec![vec![0.25; 3]]);
}

#[test]
fn normalisation_off_keeps_the_level_and_silence_gets_no_gain() {
    let quiet = sine(44_100, 1.0, 440.0, 0.05);
    let opts = Options { normalise: false, ..quick() };
    let d = run(wav(44_100, std::slice::from_ref(&quiet)), "wav", &opts).unwrap();
    assert_eq!(d.gain_db, 0.0);
    let on = run(wav(44_100, &[quiet]), "wav", &quick()).unwrap();
    assert!(on.gain_db > 3.0 && on.gain_db <= MAX_GAIN_DB, "{}", on.gain_db);
    let mut silent = vec![vec![0.0f32; 44_100]];
    assert_eq!(normalise(&mut silent, RATE), 0.0);
    // a silent file still makes a (silent) disc
    let s = run(wav(44_100, &[vec![0.0; 44_100]]), "wav", &quick()).unwrap();
    check_canonical(&s, 1, 1.0);
}

#[test]
fn the_same_sound_gives_the_same_bytes() {
    let w = wav(32_000, &[sine(32_000, 1.0, 523.0, 0.2)]);
    let a = run(w.clone(), "wav", &quick()).unwrap();
    let b = run(w, "wav", &quick()).unwrap();
    assert_eq!(a.ogg, b.ogg, "deterministic, so a second upload of the same file is free (dedup)");
}

#[test]
fn the_resampler_keeps_a_tone_and_its_level() {
    let src = sine(48_000, 0.5, 1000.0, 0.5);
    let out = resample(&src, 48_000, 44_100);
    assert_eq!(out.len(), (src.len() as f64 * 44_100.0 / 48_000.0).round() as usize);
    let want = sine(44_100, 0.5, 1000.0, 0.5);
    // away from the edges the output is the same tone
    let err = out[200..out.len() - 200].iter().zip(&want[200..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(err < 0.01, "error {err}");
    let up = resample(&vec![0.25; 1000], 8_000, 44_100);
    assert!(up[100..up.len() - 100].iter().all(|s| (s - 0.25).abs() < 1e-3));
    assert_eq!(resample(&[], 8_000, 44_100), Vec::<f32>::new());
}

#[test]
fn garbage_empty_and_missing_files_are_errors_not_panics() {
    assert!(matches!(run(Vec::new(), "ogg", &quick()), Err(AudioError::Unsupported(_) | AudioError::Empty)));
    assert!(matches!(run(b"definitely not a sound file at all".repeat(50), "mp3", &quick()), Err(AudioError::Unsupported(_) | AudioError::Empty)));
    // a WAV with a header and no samples
    assert!(run(wav(44_100, &[Vec::new()]), "wav", &quick()).is_err());
    // the start of a real file, cut short
    let flac = unhex(include_str!("../tests/data/sine_flac.hex"));
    for cut in [10, 100, 1000] {
        let _ = run(flac[..cut].to_vec(), "flac", &quick());
    }
    let mut seen = Vec::new();
    assert!(matches!(process_file(Path::new("/no/such/file.ogg"), &quick(), &mut |s| seen.push(s)), Err(AudioError::Io(_))));
    assert!(seen.is_empty());
}

#[test]
fn mm_ss() {
    assert_eq!(mmss(0), "0:00");
    assert_eq!(mmss(65), "1:05");
    assert_eq!(mmss(360), "6:00");
}
