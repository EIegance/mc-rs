//! CUSTOM-ART A2: the server's check of an uploaded file (`docs/extensions/custom-art/PLAN.md` section 6, "Server validation"). The server never decodes a player's
//! original file, only the two canonical formats the Easel and the Disc Lathe produce: a PNG painting and an Ogg Vorbis disc. Both decoders are pure Rust with caps
//! on size, samples and time. These functions run on a worker thread (never on the tick thread); they take the bytes after the sha256 was checked.

use mc_net::art_channel::Meta;
use std::time::{Duration, Instant};

/// The 12 bytes that end every PNG: the length 0, `IEND` and its CRC. A file with anything after them is not canonical.
const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// The longest a disc may take to decode here.
/// (A5: 2 s was too short for a 6-minute stereo disc on a slow server - lewton decodes about 100x real time; this runs on a worker thread, so 30 s.)
pub const OGG_BUDGET: Duration = Duration::from_secs(30);
/// The rates a disc may have.
pub const OGG_RATES: [u32; 2] = [44_100, 48_000];

/// A painting: an 8-bit RGBA PNG of exactly `w*px` x `h*px` pixels, ending at its IEND, that decodes completely. The decoder's allocation is capped by the
/// declared size, which is checked from the header before anything is allocated.
pub fn validate_png(bytes: &[u8], w: u32, h: u32, px: u32) -> Result<(), String> {
    if bytes.len() < PNG_MAGIC.len() + PNG_END.len() || !bytes.starts_with(&PNG_MAGIC) || !bytes.ends_with(&PNG_END) {
        return Err("not a PNG".into());
    }
    let (want_w, want_h) = (w * px, h * px);
    let limits = png::Limits { bytes: (want_w as usize * want_h as usize * 4).max(1 << 16) + (1 << 16) };
    let dec = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    let mut reader = dec.read_info().map_err(|e| format!("png header: {e}"))?;
    let info = reader.info();
    if (info.width, info.height) != (want_w, want_h) {
        return Err(format!("png is {}x{}, declared {}x{}", info.width, info.height, want_w, want_h));
    }
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("png is not 8-bit RGBA".into());
    }
    let size = reader.output_buffer_size().ok_or("png too large")?;
    if size != want_w as usize * want_h as usize * 4 {
        return Err("png buffer size".into());
    }
    let mut buf = vec![0u8; size];
    reader.next_frame(&mut buf).map_err(|e| format!("png data: {e}"))?;
    reader.finish().map_err(|e| format!("png end: {e}"))?;
    Ok(())
}

/// A disc: an Ogg Vorbis stream of mono or stereo at 44.1 or 48 kHz that decodes completely within [`OGG_BUDGET`], at most `max_secs` + 1 s long, whose length is
/// within a second of the declared `seconds`.
pub fn validate_ogg(bytes: &[u8], seconds: u32, max_secs: u32, budget: Duration) -> Result<(), String> {
    let mut r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("ogg header: {e:?}"))?;
    let channels = r.ident_hdr.audio_channels as u64;
    let rate = r.ident_hdr.audio_sample_rate;
    if !(1..=2).contains(&channels) {
        return Err(format!("{channels} channels"));
    }
    if !OGG_RATES.contains(&rate) {
        return Err(format!("{rate} Hz"));
    }
    let cap = (max_secs as u64 + 1) * rate as u64 * channels;
    let started = Instant::now();
    let mut samples: u64 = 0;
    while let Some(p) = r.read_dec_packet_itl().map_err(|e| format!("ogg data: {e:?}"))? {
        samples += p.len() as u64;
        if samples > cap {
            return Err("longer than the limit".into());
        }
        if started.elapsed() > budget {
            return Err("took too long to decode".into());
        }
    }
    let length = samples as f64 / (channels * rate as u64) as f64;
    if length < 0.5 || (length - seconds as f64).abs() > 1.0 {
        return Err(format!("{length:.1} s long, declared {seconds} s"));
    }
    Ok(())
}

/// The check of an upload by its declared metadata.
pub fn validate(meta: &Meta, bytes: &[u8], max_disc_secs: u32) -> Result<(), String> {
    match *meta {
        Meta::Painting { w, h, px } => validate_png(bytes, w as u32, h as u32, px as u32),
        Meta::Disc { seconds, .. } => validate_ogg(bytes, seconds as u32, max_disc_secs, OGG_BUDGET),
    }
}

/// Test fixtures: a 1 s sine as Ogg Vorbis (mono, 44.1 kHz / 22.05 kHz), made with ffmpeg, kept as hex text because `*.ogg` is not committed.
#[cfg(test)]
pub(crate) fn sine_44100() -> Vec<u8> {
    unhex(include_str!("../tests/data/sine_44100_mono_1s.hex"))
}

#[cfg(test)]
pub(crate) fn sine_22050() -> Vec<u8> {
    unhex(include_str!("../tests/data/sine_22050_mono_1s.hex"))
}

#[cfg(test)]
fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).expect("hex")).collect()
}

/// A canonical PNG (8-bit RGBA, no interlace) of `w` x `h` pixels from RGBA bytes: what the Easel will produce, used by the tests.
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("a PNG header");
        writer.write_image_data(rgba).expect("PNG data");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, seed: u8) -> Vec<u8> {
        (0..w * h * 4).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
    }

    fn ogg() -> Vec<u8> {
        sine_44100()
    }

    #[test]
    fn a_canonical_png_of_the_declared_size_passes() {
        let png = encode_png(32, 16, &picture(32, 16, 1));
        assert_eq!(validate_png(&png, 2, 1, 16), Ok(()));
        assert!(validate_png(&png, 1, 1, 16).is_err(), "wrong declared size");
        assert!(validate_png(&png, 2, 1, 32).is_err());
    }

    #[test]
    fn broken_hostile_and_non_canonical_pngs_are_refused_without_a_panic() {
        let png = encode_png(16, 16, &picture(16, 16, 2));
        assert!(validate_png(&[], 1, 1, 16).is_err());
        assert!(validate_png(b"not a png at all, just text", 1, 1, 16).is_err());
        for cut in [8, 20, 33, png.len() / 2, png.len() - 13, png.len() - 1] {
            assert!(validate_png(&png[..cut], 1, 1, 16).is_err(), "cut at {cut}");
        }
        let mut trailing = png.clone();
        trailing.extend_from_slice(b"extra");
        assert!(validate_png(&trailing, 1, 1, 16).is_err(), "bytes after IEND");
        // a flipped byte in the pixel data breaks the CRC
        let mut flipped = png.clone();
        let mid = png.len() / 2;
        flipped[mid] ^= 0xff;
        assert!(validate_png(&flipped, 1, 1, 16).is_err());
        // a header that claims a huge image (valid CRC) is refused from the header, before any allocation
        let mut huge = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut huge, 60_000, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![0u8; 60_000 * 2 * 4]).unwrap();
        }
        assert!(validate_png(&huge, 1, 1, 16).is_err());
        // not RGBA8: RGB, 16-bit, indexed
        let mut rgb = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut rgb, 16, 16);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![9u8; 16 * 16 * 3]).unwrap();
        }
        assert!(validate_png(&rgb, 1, 1, 16).is_err());
        let mut deep = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut deep, 16, 16);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Sixteen);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![9u8; 16 * 16 * 8]).unwrap();
        }
        assert!(validate_png(&deep, 1, 1, 16).is_err());
    }

    #[test]
    fn a_real_ogg_passes_and_wrong_ones_do_not() {
        let (ogg, ogg_22k) = (ogg(), sine_22050());
        assert_eq!(validate_ogg(&ogg, 1, 360, OGG_BUDGET), Ok(()));
        assert_eq!(validate_ogg(&ogg, 2, 360, OGG_BUDGET), Ok(()), "within a second of the declared length");
        assert!(validate_ogg(&ogg, 30, 360, OGG_BUDGET).is_err(), "declared 30 s");
        assert!(validate_ogg(&ogg_22k, 1, 360, OGG_BUDGET).is_err(), "22.05 kHz is not offered");
        assert!(validate_ogg(&ogg, 1, 360, Duration::ZERO).is_err(), "no time left");
    }

    #[test]
    fn bogus_truncated_and_hostile_oggs_are_refused_without_a_panic() {
        let ogg = ogg();
        assert!(validate_ogg(&[], 1, 360, OGG_BUDGET).is_err());
        assert!(validate_ogg(b"OggS this is not vorbis at all", 1, 360, OGG_BUDGET).is_err());
        assert!(validate_ogg(&[0xffu8; 4096], 1, 360, OGG_BUDGET).is_err());
        for cut in [10, 50, 300, ogg.len() / 2, ogg.len() - 40] {
            assert!(validate_ogg(&ogg[..cut], 1, 360, OGG_BUDGET).is_err(), "cut at {cut}");
        }
        let mut damaged = ogg.clone();
        for i in (damaged.len() / 3..damaged.len() / 3 + 64).step_by(3) {
            damaged[i] ^= 0x5a;
        }
        let _ = validate_ogg(&damaged, 1, 360, OGG_BUDGET); // (an error or, rarely, still decodable: only a panic would fail)
    }

    #[test]
    fn validate_dispatches_on_the_metadata() {
        let ogg = ogg();
        let png = encode_png(16, 16, &picture(16, 16, 3));
        assert!(validate(&Meta::Painting { w: 1, h: 1, px: 16 }, &png, 360).is_ok());
        assert!(validate(&Meta::Painting { w: 1, h: 1, px: 16 }, &ogg, 360).is_err());
        assert!(validate(&Meta::Disc { seconds: 1, signal: 1 }, &ogg, 360).is_ok());
        assert!(validate(&Meta::Disc { seconds: 1, signal: 1 }, &png, 360).is_err());
    }
}
