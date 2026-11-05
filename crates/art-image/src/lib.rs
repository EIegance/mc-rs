//! CUSTOM-ART paintings (`docs/extensions/custom-art/PLAN.md` section 6; **not vanilla**): the Easel's image pipeline, run on the uploader's PC. A picture
//! the player chose (PNG, JPEG, WebP, GIF first frame, BMP) becomes the canonical file the server stores: an 8-bit RGBA PNG of exactly `w * px` x `h * px`
//! pixels for a painting of `w` x `h` blocks.
//!
//! Steps (user answer 8, 2026-11-03: "closest to the way Minecraft paintings do it" - a vanilla painting is 16 pixels per block):
//! 1. **decode** with size limits ([`decode`]; EXIF orientation applied);
//! 2. **flatten** the alpha over the canvas colour ([`Background`]; the result is opaque);
//! 3. **shape**: [`Fit::Fill`] crops the middle of the picture to the painting's aspect (the default), [`Fit::Letterbox`] keeps the whole picture and fills the
//!    bars with the canvas colour, [`Fit::Stretch`] distorts it to fit;
//! 4. **downsample** to `px` pixels per block: [`Filter::Box`] is the area average (every source pixel counts by the part of it under the target pixel; the
//!    default), [`Filter::Nearest`] takes the source pixel under the middle of the target pixel (crisp for pixel art);
//! 5. optionally the **map palette** ([`Palette::Map`]: the 1.6.4 map colours at their three distinct shades) with Floyd-Steinberg dither
//!    ([`Palette::MapDither`]);
//! 6. **encode** ([`encode_png`]).
//!
//! Everything is deterministic (the same picture and options give the same bytes, so the server's sha256 dedup works): the averages use IEEE `f64`
//! `+ - * /` only (no libm), the dither uses integers. Averaging is done on the stored (gamma) values, as an image editor's default "bicubic/area" resize does.

use std::fmt;
use std::io::Cursor;
use std::path::Path;

/// The largest picture side (pixels) and file (bytes) taken from the player's PC.
pub const MAX_SOURCE_DIM: u32 = 8192;
pub const MAX_SOURCE_BYTES: u64 = 64 << 20;
/// The pixels per block the Easel offers (the server's `ca-max-px` caps them).
pub const PX_CHOICES: [u32; 3] = [16, 32, 64];

/// A straight-alpha 8-bit RGBA picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row by row.
    pub rgba: Vec<u8>,
}

impl Image {
    /// `None` when `rgba` is not exactly `width * height * 4` bytes or a side is 0.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Image> {
        (width > 0 && height > 0 && rgba.len() as u64 == width as u64 * height as u64 * 4).then_some(Image { width, height, rgba })
    }

    /// The pixel at x y (panics outside, like indexing).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file or a side of the picture is over the limits.
    TooBig,
    /// The bytes are not a picture this build reads.
    Decode(String),
    /// The picture has no pixels.
    Empty,
    /// The painting size or pixels per block is out of range.
    BadSize,
    /// The file could not be read.
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooBig => write!(f, "The picture is too big"),
            Error::Decode(e) => write!(f, "Not a picture I can read ({e})"),
            Error::Empty => write!(f, "The picture is empty"),
            Error::BadSize => write!(f, "That painting size is not possible"),
            Error::Io(e) => write!(f, "Could not read the file ({e})"),
        }
    }
}

impl std::error::Error for Error {}

/// How the picture is made to fit the painting's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// The middle of the picture, cropped to the painting's aspect.
    #[default]
    Fill,
    /// The whole picture, centred; the bars are the canvas colour.
    Letterbox,
    /// The whole picture, stretched to the painting's shape.
    Stretch,
}

/// How the picture is made smaller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// The area average.
    #[default]
    Box,
    /// The source pixel under the middle of the target pixel.
    Nearest,
}

/// Whether the result is limited to the 1.6.4 map colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Palette {
    #[default]
    Off,
    /// The nearest map colour of each pixel.
    Map,
    /// The nearest map colour with Floyd-Steinberg error diffusion.
    MapDither,
}

/// The colour transparent parts and letterbox bars become.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    White,
    Black,
}

impl Background {
    fn rgb(self) -> [u8; 3] {
        match self {
            Background::White => [255, 255, 255],
            Background::Black => [0, 0, 0],
        }
    }
}

/// Everything the Easel's screen chooses besides the size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub fit: Fit,
    pub filter: Filter,
    pub palette: Palette,
    pub background: Background,
    /// Pixels per block, 16 by default (a vanilla painting's).
    pub px: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { fit: Fit::Fill, filter: Filter::Box, palette: Palette::Off, background: Background::White, px: 16 }
    }
}

// ---------------------------------------------------------------------------------------------------------------- decode

/// Decodes a picture (format by content). Sides over [`MAX_SOURCE_DIM`] and files over [`MAX_SOURCE_BYTES`] are refused before anything big is allocated.
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    use image::ImageDecoder;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(Error::TooBig);
    }
    let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| Error::Decode(e.to_string()))?;
    let mut decoder = reader.into_decoder().map_err(|e| Error::Decode(e.to_string()))?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(Error::Empty);
    }
    if w > MAX_SOURCE_DIM || h > MAX_SOURCE_DIM {
        return Err(Error::TooBig);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIM);
    limits.max_image_height = Some(MAX_SOURCE_DIM);
    limits.max_alloc = Some(256 << 20);
    decoder.set_limits(limits).map_err(|e| Error::Decode(e.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut dynamic = image::DynamicImage::from_decoder(decoder).map_err(|e| Error::Decode(e.to_string()))?;
    dynamic.apply_orientation(orientation);
    let rgba = dynamic.into_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    Image::new(w, h, rgba.into_raw()).ok_or(Error::Empty)
}

/// Reads and decodes a file.
pub fn load_file(path: &Path) -> Result<Image, Error> {
    let len = std::fs::metadata(path).map_err(|e| Error::Io(e.to_string()))?.len();
    if len > MAX_SOURCE_BYTES {
        return Err(Error::TooBig);
    }
    let bytes = std::fs::read(path).map_err(|e| Error::Io(e.to_string()))?;
    decode(&bytes)
}

// ---------------------------------------------------------------------------------------------------------------- render

/// The painting of `blocks` (width, height) made from `src`: an opaque image of `w * px` x `h * px` pixels.
pub fn render(src: &Image, blocks: (u32, u32), opts: &Options) -> Result<Image, Error> {
    if src.width == 0 || src.height == 0 || src.rgba.len() as u64 != src.width as u64 * src.height as u64 * 4 {
        return Err(Error::Empty);
    }
    let (bw, bh) = blocks;
    if bw == 0 || bh == 0 || bw > 16 || bh > 16 || !(1..=64).contains(&opts.px) {
        return Err(Error::BadSize);
    }
    let (tw, th) = (bw * opts.px, bh * opts.px);
    let bg = opts.background.rgb();
    let flat = flatten(src, bg);
    let mut out: Vec<u8> = Vec::with_capacity((tw * th * 3) as usize);
    for _ in 0..tw * th {
        out.extend_from_slice(&bg);
    }
    let (sw, sh) = (src.width, src.height);
    let full = (0.0, 0.0, sw as f64, sh as f64);
    match opts.fit {
        Fit::Stretch => resample(&flat, sw, sh, full, &mut out, tw, (0, 0, tw, th), opts.filter),
        Fit::Fill => {
            // the part of the picture with the painting's aspect, in the middle: compare sw / sh with tw / th by cross-multiplying
            let wide = sw as u64 * th as u64 > sh as u64 * tw as u64;
            let rect = if wide {
                let cw = sh as f64 * tw as f64 / th as f64;
                ((sw as f64 - cw) / 2.0, 0.0, cw, sh as f64)
            } else {
                let ch = sw as f64 * th as f64 / tw as f64;
                (0.0, (sh as f64 - ch) / 2.0, sw as f64, ch)
            };
            resample(&flat, sw, sh, rect, &mut out, tw, (0, 0, tw, th), opts.filter)
        }
        Fit::Letterbox => {
            let scale = (tw as f64 / sw as f64).min(th as f64 / sh as f64);
            let ow = ((sw as f64 * scale).round() as u32).clamp(1, tw);
            let oh = ((sh as f64 * scale).round() as u32).clamp(1, th);
            resample(&flat, sw, sh, full, &mut out, tw, ((tw - ow) / 2, (th - oh) / 2, ow, oh), opts.filter)
        }
    }
    quantise(&mut out, tw, th, opts.palette);
    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
    for p in out.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    Image::new(tw, th, rgba).ok_or(Error::BadSize)
}

/// The picture over the canvas colour, RGB only: `c * a + bg * (255 - a)` rounded.
fn flatten(src: &Image, bg: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.rgba.len() / 4 * 3);
    for p in src.rgba.as_chunks::<4>().0 {
        let a = p[3] as u32;
        for k in 0..3 {
            out.push(((p[k] as u32 * a + bg[k] as u32 * (255 - a) + 127) / 255) as u8);
        }
    }
    out
}

/// Fills `dest` (x, y, width, height inside the `tw`-wide RGB buffer `out`) from the part `src_rect` (x, y, width, height, in source pixels) of the `sw` x
/// `sh` RGB picture `src`.
#[allow(clippy::too_many_arguments)]
fn resample(src: &[u8], sw: u32, sh: u32, src_rect: (f64, f64, f64, f64), out: &mut [u8], tw: u32, dest: (u32, u32, u32, u32), filter: Filter) {
    let (cx, cy, cw, ch) = src_rect;
    let (dx0, dy0, dw, dh) = dest;
    let (scale_x, scale_y) = (cw / dw as f64, ch / dh as f64);
    // the source columns / rows under each target column / row, with their weights (the overlap length)
    let axis = |origin: f64, scale: f64, n: u32, limit: u32| -> Vec<(usize, Vec<f64>)> {
        (0..n)
            .map(|d| {
                let (a, b) = (origin + d as f64 * scale, origin + (d + 1) as f64 * scale);
                match filter {
                    Filter::Nearest => {
                        let i = (((a + b) / 2.0).floor().max(0.0) as usize).min(limit as usize - 1);
                        (i, vec![1.0])
                    }
                    Filter::Box => {
                        let first = (a.floor().max(0.0) as usize).min(limit as usize - 1);
                        let last = ((b.ceil().max(1.0) as usize) - 1).min(limit as usize - 1).max(first);
                        let weights = (first..=last).map(|i| ((b.min(i as f64 + 1.0)) - a.max(i as f64)).max(0.0)).collect();
                        (first, weights)
                    }
                }
            })
            .collect()
    };
    let cols = axis(cx, scale_x, dw, sw);
    let rows = axis(cy, scale_y, dh, sh);
    for (ry, (y0, wy)) in rows.iter().enumerate() {
        for (rx, (x0, wx)) in cols.iter().enumerate() {
            let mut sum = [0.0f64; 3];
            let mut area = 0.0f64;
            for (j, &vy) in wy.iter().enumerate() {
                for (i, &vx) in wx.iter().enumerate() {
                    let w = vx * vy;
                    if w <= 0.0 {
                        continue;
                    }
                    let at = (((y0 + j) * sw as usize) + x0 + i) * 3;
                    for k in 0..3 {
                        sum[k] += src[at + k] as f64 * w;
                    }
                    area += w;
                }
            }
            let at = (((dy0 as usize + ry) * tw as usize) + dx0 as usize + rx) * 3;
            if area > 0.0 {
                for k in 0..3 {
                    out[at + k] = (sum[k] / area + 0.5).floor().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- the map palette

/// `MapColor.BY_ID[1..=13].color` of 1.6.4 (the client's map renderer reads the same table).
const MAP_BASE: [u32; 13] = [8368696, 16247203, 10987431, 16711680, 10526975, 10987431, 31744, 16777215, 10791096, 12020271, 7368816, 4210943, 6837042];
/// The shade multipliers over 255 (a map's shade 0..=3 is 180, 220, 255, 220: three distinct).
const MAP_SHADES: [u32; 3] = [180, 220, 255];

/// The distinct map colours (13 base colours, 12 are different, at three shades).
pub fn map_palette() -> Vec<[u8; 3]> {
    let mut v: Vec<[u8; 3]> = Vec::new();
    for base in MAP_BASE {
        for m in MAP_SHADES {
            let c = [((base >> 16 & 0xFF) * m / 255) as u8, ((base >> 8 & 0xFF) * m / 255) as u8, ((base & 0xFF) * m / 255) as u8];
            if !v.contains(&c) {
                v.push(c);
            }
        }
    }
    v
}

fn nearest(palette: &[[u8; 3]], c: [i32; 3]) -> [u8; 3] {
    let mut best = palette[0];
    let mut best_d = i32::MAX;
    for p in palette {
        let d: i32 = (0..3).map(|k| (p[k] as i32 - c[k]).pow(2)).sum();
        if d < best_d {
            best_d = d;
            best = *p;
        }
    }
    best
}

/// Limits the RGB buffer to the map colours (and diffuses the error with Floyd-Steinberg when asked).
fn quantise(rgb: &mut [u8], w: u32, h: u32, palette: Palette) {
    if palette == Palette::Off {
        return;
    }
    let pal = map_palette();
    let dither = palette == Palette::MapDither;
    let stride = w as usize + 2;
    // the error carried to each pixel, in pixel units (a one pixel margin on both sides)
    let mut err = vec![[0i32; 3]; stride * (h as usize + 1)];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 3;
            let e = err[y * stride + x + 1];
            let c = [(rgb[i] as i32 + e[0]).clamp(0, 255), (rgb[i + 1] as i32 + e[1]).clamp(0, 255), (rgb[i + 2] as i32 + e[2]).clamp(0, 255)];
            let q = nearest(&pal, c);
            rgb[i..i + 3].copy_from_slice(&q);
            if dither {
                for k in 0..3 {
                    let d = c[k] - q[k] as i32;
                    err[y * stride + x + 2][k] += d * 7 / 16;
                    err[(y + 1) * stride + x][k] += d * 3 / 16;
                    err[(y + 1) * stride + x + 1][k] += d * 5 / 16;
                    err[(y + 1) * stride + x + 2][k] += d / 16;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- encode

/// The canonical file: an 8-bit RGBA PNG of exactly the image's size.
pub fn encode_png(img: &Image) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("a PNG header into memory");
        writer.write_image_data(&img.rgba).expect("PNG data into memory");
    }
    out
}

/// Decodes one of our own canonical PNGs (the server's and the cache's files: 8-bit RGBA).
pub fn decode_canonical(bytes: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let (w, h) = (info.width, info.height);
    let n = info.buffer_size();
    buf.truncate(n);
    match info.color_type {
        png::ColorType::Rgba => Image::new(w, h, buf),
        png::ColorType::Rgb => Image::new(w, h, buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
