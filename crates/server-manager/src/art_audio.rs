//! ART-MANAGE M4: listening to an uploaded disc in the Uploads section. The Manager has no audio library, so a disc is decoded with `lewton` (the
//! decoder the game uses; pure Rust) to a temporary WAV file that Windows plays by itself (`PlaySoundW`, asynchronous), and "Stop" ends it. Off Windows
//! (the test machines) the decoding works and playing says it is not available.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// A decoded disc: 16-bit samples, interleaved.
pub struct Pcm {
    pub channels: u16,
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// The longest disc the preview decodes (seconds), a guard against a damaged file.
const MAX_SECONDS: u64 = 1800;

/// Decodes an Ogg Vorbis file.
pub fn decode_ogg(bytes: &[u8]) -> Result<Pcm, String> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("Not a readable Ogg file: {e}"))?;
    let (channels, rate) = (r.ident_hdr.audio_channels as u16, r.ident_hdr.audio_sample_rate);
    if channels == 0 || rate == 0 {
        return Err("The file has no audio.".into());
    }
    let limit = MAX_SECONDS * rate as u64 * channels as u64;
    let mut samples = Vec::new();
    while let Some(p) = r.read_dec_packet_itl().map_err(|e| format!("The file is damaged: {e}"))? {
        samples.extend_from_slice(&p);
        if samples.len() as u64 > limit {
            return Err("The file is too long to preview.".into());
        }
    }
    Ok(Pcm { channels, rate, samples })
}

/// The bytes of a PCM WAV file.
pub fn wav_bytes(p: &Pcm) -> Vec<u8> {
    let data = (p.samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&p.channels.to_le_bytes());
    v.extend_from_slice(&p.rate.to_le_bytes());
    v.extend_from_slice(&(p.rate * p.channels as u32 * 2).to_le_bytes());
    v.extend_from_slice(&(p.channels * 2).to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    for s in &p.samples {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

/// The temporary file the preview plays.
pub fn preview_path() -> PathBuf {
    std::env::temp_dir().join(format!("mcrs-manager-preview-{}.wav", std::process::id()))
}

/// Decodes `source` on a worker thread and writes the WAV to `out`; the answer arrives on the channel.
pub fn prepare(source: PathBuf, out: PathBuf) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = std::fs::read(&source).map_err(|e| format!("Could not read the file: {e}")).and_then(|b| decode_ogg(&b)).and_then(|p| std::fs::write(&out, wav_bytes(&p)).map(|_| out.clone()).map_err(|e| e.to_string()));
        let _ = tx.send(r);
    });
    rx
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(name: *const u16, module: *mut c_void, flags: u32) -> i32;
    }
    const SND_ASYNC: u32 = 0x1;
    const SND_NODEFAULT: u32 = 0x2;
    const SND_FILENAME: u32 = 0x2_0000;

    pub fn play(path: &std::path::Path) -> Result<(), String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call; SND_FILENAME makes the system open and read the file itself.
        let ok = unsafe { PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), SND_ASYNC | SND_NODEFAULT | SND_FILENAME) };
        if ok != 0 {
            Ok(())
        } else {
            Err("Windows could not play the sound.".into())
        }
    }

    pub fn stop() {
        // SAFETY: a null name with no flags stops the sound that is playing.
        unsafe {
            PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
        }
    }
}

#[cfg(not(windows))]
mod os {
    pub fn play(_: &std::path::Path) -> Result<(), String> {
        Err("Playing sound is only available on Windows.".into())
    }
    pub fn stop() {}
}

pub fn play(path: &Path) -> Result<(), String> {
    os::play(path)
}

pub fn stop() {
    os::stop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_has_the_riff_header_and_the_samples() {
        let w = wav_bytes(&Pcm { channels: 2, rate: 44_100, samples: vec![1, -2, 3, 4] });
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 44_100);
        assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 44_100 * 4);
        assert_eq!(&w[36..40], b"data");
        assert_eq!(w.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes(w[46..48].try_into().unwrap()), -2);
    }

    #[test]
    fn a_real_ogg_decodes_to_about_a_second_of_samples_and_writes_a_wav() {
        // the server's own test fixture: a 1 s mono sine at 44.1 kHz
        let hex = include_str!("../../mc-server/tests/data/sine_44100_mono_1s.hex").trim();
        let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let pcm = decode_ogg(&bytes).unwrap();
        assert_eq!((pcm.channels, pcm.rate), (1, 44_100));
        assert!((40_000..=48_000).contains(&pcm.samples.len()), "{}", pcm.samples.len());
        assert!(pcm.samples.iter().any(|s| s.abs() > 1000), "a sine is not silence");
        let dir = tempfile::tempdir().unwrap();
        let (src, out) = (dir.path().join("a.ogg"), dir.path().join("a.wav"));
        std::fs::write(&src, &bytes).unwrap();
        let done = prepare(src, out.clone()).recv().unwrap().unwrap();
        assert_eq!(done, out);
        assert_eq!(std::fs::metadata(&out).unwrap().len() as usize, 44 + pcm.samples.len() * 2);
    }

    #[test]
    fn a_file_that_is_not_ogg_is_an_error_not_a_crash() {
        assert!(decode_ogg(b"not an ogg file at all").is_err());
        assert!(decode_ogg(&[]).is_err());
    }
}
