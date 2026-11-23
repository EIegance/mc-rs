//! CUSTOM-ART paintings (`docs/extensions/custom-art/PLAN.md` section 6; **not vanilla**): the Easel's image pipeline, run on the uploader's PC. A picture
//! the player chose (PNG, JPEG, WebP, GIF first frame, BMP) becomes the canonical file the server stores: an 8-bit RGBA PNG of exactly `w * px` x `h * px`
//! pixels for a painting of `w` x `h` blocks.
//!
//! Steps (user answer 8, 2026-11-03: "closest to the way Minecraft paintings do it" - a vanilla painting is 16 pixels per block):
//! 1. **decode** with size limits ([`decode`]; EXIF orientation applied);
//! 2. **flatten** the alpha over the canvas colour ([`Background`]; the result is opaque), or on a [`Background::Clear`] canvas keep it as a cutout;
//! 3. **shape**: [`Fit::Fill`] crops the picture to the painting's aspect (the default; the middle, or the part the crop mode's [`View`] pans and zooms to), [`Fit::Letterbox`] keeps the whole picture and fills the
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
/// The largest side (pixels) of one of our canonical painting files (16 blocks x 64 px); [`decode_canonical`] refuses a header over it.
pub const MAX_CANONICAL_DIM: u32 = 1024;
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
    /// No canvas (EASEL-SHAPES): the picture keeps its alpha as a cutout (a pixel is wholly there or wholly gone, [`CLEAR_ALPHA`]) and the parts the picture
    /// does not cover are transparent. Such a painting hangs with no frame and no back.
    Clear,
}

impl Background {
    fn rgb(self) -> [u8; 3] {
        match self {
            Background::White | Background::Clear => [255, 255, 255],
            Background::Black => [0, 0, 0],
        }
    }
}

/// The alpha (of 255, after the area average) from which a pixel of a transparent painting is kept; below it the pixel is gone. A cutout has no half
/// transparent pixels, which keeps the painting's edge crisp and lets the renderer use a plain alpha test.
pub const CLEAR_ALPHA: f64 = 127.5;

/// Everything the Easel's screen chooses besides the size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub fit: Fit,
    pub filter: Filter,
    pub palette: Palette,
    pub background: Background,
    /// Pixels per block, 16 by default (a vanilla painting's).
    pub px: u32,
    /// Which part of the picture [`Fit::Fill`] shows (the crop mode's pan and zoom).
    pub view: View,
}

impl Default for Options {
    fn default() -> Self {
        Options { fit: Fit::Fill, filter: Filter::Box, palette: Palette::Off, background: Background::White, px: 16, view: View::default() }
    }
}

// ---------------------------------------------------------------------------------------------------------------- crop: pan and zoom

/// The most the crop zooms in (the part shown is 1/8 of the width and height of the full crop).
pub const ZOOM_MAX: f64 = 8.0;
/// The least it zooms out on a transparent canvas (the picture then fills a quarter of the painting's width and height at least).
pub const ZOOM_MIN_CLEAR: f64 = 0.25;

/// The crop mode's window on the picture (what [`Fit::Fill`] shows). `zoom` 1 is the largest part of the picture with the painting's shape; more zoom shows
/// a smaller part. `pan_x` / `pan_y` (0..=1) place the window inside the picture: 0 against the left / top edge, 1 against the right / bottom, 0.5 in the
/// middle (the default, which is exactly the old centred crop). The window never leaves the picture, so it needs no clamping elsewhere; only on a
/// transparent canvas may it be larger than the picture (zoom below 1), and then the picture stays centred in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, pan_x: 0.5, pan_y: 0.5 }
    }
}

/// A rectangle in source pixels: x, y, width, height.
pub type Rect = (f64, f64, f64, f64);

/// The picture (`sw` x `sh` pixels) and the painting's shape (`tw` x `th`, any unit) the crop maths works in; `outside` is whether the window may be larger
/// than the picture (a transparent canvas).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub sw: u32,
    pub sh: u32,
    pub tw: u32,
    pub th: u32,
    pub outside: bool,
}

impl Frame {
    /// The size of the window at zoom 1: the part of the picture with the painting's aspect (the whole height when the picture is wider, else the whole width).
    fn base(&self) -> (f64, f64) {
        // compare sw / sh with tw / th by cross-multiplying
        let wide = self.sw as u64 * self.th as u64 > self.sh as u64 * self.tw as u64;
        if wide {
            (self.sh as f64 * self.tw as f64 / self.th as f64, self.sh as f64)
        } else {
            (self.sw as f64, self.sw as f64 * self.th as f64 / self.tw as f64)
        }
    }

    fn zoom_range(&self) -> (f64, f64) {
        (if self.outside { ZOOM_MIN_CLEAR } else { 1.0 }, ZOOM_MAX)
    }

    /// The view with a zoom in range and the pans in 0..=1 (a NaN becomes the default).
    pub fn clamp(&self, v: View) -> View {
        let (lo, hi) = self.zoom_range();
        let fix = |x: f64, d: f64| if x.is_finite() { x } else { d };
        View { zoom: fix(v.zoom, 1.0).clamp(lo, hi), pan_x: fix(v.pan_x, 0.5).clamp(0.0, 1.0), pan_y: fix(v.pan_y, 0.5).clamp(0.0, 1.0) }
    }

    /// The window of `view` in source pixels. Inside the picture unless `outside` and the window is larger than the picture (then centred on it, on that axis).
    pub fn rect(&self, view: View) -> Rect {
        let v = self.clamp(view);
        let (bw, bh) = self.base();
        let (rw, rh) = (bw / v.zoom, bh / v.zoom);
        let at = |len: f64, rl: f64, pan: f64| if rl >= len { (len - rl) * 0.5 } else { (len - rl) * pan };
        (at(self.sw as f64, rw, v.pan_x), at(self.sh as f64, rh, v.pan_y), rw, rh)
    }

    /// The view whose window has this origin and size (the inverse of [`Frame::rect`], clamped).
    fn view_of(&self, zoom: f64, x: f64, y: f64, rw: f64, rh: f64) -> View {
        let pan = |origin: f64, len: f64, rl: f64| if len - rl > 1e-9 { origin / (len - rl) } else { 0.5 };
        self.clamp(View { zoom, pan_x: pan(x, self.sw as f64, rw), pan_y: pan(y, self.sh as f64, rh) })
    }

    /// Dragging the picture: the cursor moved by `du` / `dv` (fractions of the preview's width / height, right and down positive) and the picture follows it.
    pub fn panned(&self, view: View, du: f64, dv: f64) -> View {
        let v = self.clamp(view);
        let (x, y, rw, rh) = self.rect(v);
        self.view_of(v.zoom, x - du * rw, y - dv * rh, rw, rh)
    }

    /// The wheel: the zoom times `factor`, around the point `(u, v)` of the preview (fractions of its width / height; 0..=1): the part of the picture under
    /// the cursor stays under it, as far as the picture's edges allow.
    pub fn zoomed(&self, view: View, factor: f64, u: f64, v: f64) -> View {
        let old = self.clamp(view);
        let (x, y, rw, rh) = self.rect(old);
        let (u, v) = (if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.5 }, if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 });
        let zoom = self.clamp(View { zoom: old.zoom * factor, ..old }).zoom;
        let (bw, bh) = self.base();
        let (nw, nh) = (bw / zoom, bh / zoom);
        // the source point under the cursor, and the window that keeps it there
        let (px, py) = (x + u * rw, y + v * rh);
        self.view_of(zoom, px - u * nw, py - v * nh, nw, nh)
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

/// The painting of `blocks` (width, height) made from `src`: an image of `w * px` x `h * px` pixels, opaque, except on a [`Background::Clear`] canvas where
/// every pixel is either fully opaque or fully transparent (RGB 0).
pub fn render(src: &Image, blocks: (u32, u32), opts: &Options) -> Result<Image, Error> {
    if src.width == 0 || src.height == 0 || src.rgba.len() as u64 != src.width as u64 * src.height as u64 * 4 {
        return Err(Error::Empty);
    }
    let (bw, bh) = blocks;
    if bw == 0 || bh == 0 || bw > 16 || bh > 16 || !(1..=64).contains(&opts.px) {
        return Err(Error::BadSize);
    }
    let (tw, th) = (bw * opts.px, bh * opts.px);
    let clear = opts.background == Background::Clear;
    let (sw, sh) = (src.width, src.height);
    let (src_rect, dest) = plan(opts, (sw, sh), (tw, th), clear);
    if clear {
        return render_clear(src, (tw, th), src_rect, dest, opts);
    }
    let bg = opts.background.rgb();
    let flat = flatten(src, bg);
    let mut out: Vec<u8> = Vec::with_capacity((tw * th * 3) as usize);
    for _ in 0..tw * th {
        out.extend_from_slice(&bg);
    }
    resample(&flat, sw, sh, src_rect, &mut out, tw, dest, opts.filter);
    quantise(&mut out, tw, th, opts.palette);
    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
    for p in out.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    Image::new(tw, th, rgba).ok_or(Error::BadSize)
}

/// Where the picture goes: the part of the source (x, y, w, h in source pixels) and the target rectangle (x, y, w, h in target pixels) it fills.
fn plan(opts: &Options, source: (u32, u32), target: (u32, u32), outside: bool) -> (Rect, (u32, u32, u32, u32)) {
    let ((sw, sh), (tw, th)) = (source, target);
    match opts.fit {
        Fit::Stretch => ((0.0, 0.0, sw as f64, sh as f64), (0, 0, tw, th)),
        Fit::Fill => (Frame { sw, sh, tw, th, outside }.rect(opts.view), (0, 0, tw, th)),
        Fit::Letterbox => {
            let scale = (tw as f64 / sw as f64).min(th as f64 / sh as f64);
            let ow = ((sw as f64 * scale).round() as u32).clamp(1, tw);
            let oh = ((sh as f64 * scale).round() as u32).clamp(1, th);
            ((0.0, 0.0, sw as f64, sh as f64), ((tw - ow) / 2, (th - oh) / 2, ow, oh))
        }
    }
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

/// The source columns / rows under each of `n` target columns / rows, with their weights (the overlap length): `(first index, weights)`. `origin` and `scale`
/// are in source pixels; a target pixel wholly outside `0..limit` gets weights of 0.
fn axis_weights(filter: Filter, origin: f64, scale: f64, n: u32, limit: u32) -> Vec<(usize, Vec<f64>)> {
    (0..n)
        .map(|d| {
            let (a, b) = (origin + d as f64 * scale, origin + (d + 1) as f64 * scale);
            match filter {
                Filter::Nearest => {
                    let mid = (a + b) / 2.0;
                    let i = (mid.floor().max(0.0) as usize).min(limit as usize - 1);
                    // (a middle outside the picture is nothing; inside, the pixel)
                    (i, vec![if mid >= 0.0 && mid < limit as f64 { 1.0 } else { 0.0 }])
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
}

/// Fills `dest` (x, y, width, height inside the `tw`-wide RGB buffer `out`) from the part `src_rect` (x, y, width, height, in source pixels) of the `sw` x
/// `sh` RGB picture `src`.
#[allow(clippy::too_many_arguments)]
fn resample(src: &[u8], sw: u32, sh: u32, src_rect: Rect, out: &mut [u8], tw: u32, dest: (u32, u32, u32, u32), filter: Filter) {
    let (cx, cy, cw, ch) = src_rect;
    let (dx0, dy0, dw, dh) = dest;
    let (scale_x, scale_y) = (cw / dw as f64, ch / dh as f64);
    let cols = axis_weights(filter, cx, scale_x, dw, sw);
    let rows = axis_weights(filter, cy, scale_y, dh, sh);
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

/// The transparent canvas: the colour of a target pixel is the average of the source pixels under it weighted by their alpha (so a clear pixel next to a
/// coloured one does not darken it), its alpha the covered, opaque share of the area (parts of the target the picture does not reach count as clear); the
/// pixel is then kept (alpha 255) or gone (all 0) by [`CLEAR_ALPHA`]. The map palette, if asked for, limits the kept colours.
fn render_clear(src: &Image, target: (u32, u32), src_rect: Rect, dest: (u32, u32, u32, u32), opts: &Options) -> Result<Image, Error> {
    let (tw, th) = target;
    let (sw, sh) = (src.width, src.height);
    let (cx, cy, cw, ch) = src_rect;
    let (dx0, dy0, dw, dh) = dest;
    let (scale_x, scale_y) = (cw / dw as f64, ch / dh as f64);
    let cols = axis_weights(opts.filter, cx, scale_x, dw, sw);
    let rows = axis_weights(opts.filter, cy, scale_y, dh, sh);
    // the whole footprint of one target pixel, in source pixels (nearest takes one pixel whole)
    let footprint = if opts.filter == Filter::Nearest { 1.0 } else { scale_x * scale_y };
    let mut rgb = vec![0u8; (tw * th * 3) as usize];
    let mut keep = vec![false; (tw * th) as usize];
    for (ry, (y0, wy)) in rows.iter().enumerate() {
        for (rx, (x0, wx)) in cols.iter().enumerate() {
            let mut sum = [0.0f64; 3];
            let mut alpha = 0.0f64;
            for (j, &vy) in wy.iter().enumerate() {
                for (i, &vx) in wx.iter().enumerate() {
                    let w = vx * vy;
                    if w <= 0.0 {
                        continue;
                    }
                    let at = (((y0 + j) * sw as usize) + x0 + i) * 4;
                    let a = src.rgba[at + 3] as f64 * w;
                    for (s, c) in sum.iter_mut().zip(&src.rgba[at..at + 3]) {
                        *s += *c as f64 * a;
                    }
                    alpha += a;
                }
            }
            let cell = (dy0 as usize + ry) * tw as usize + dx0 as usize + rx;
            if alpha > 0.0 && alpha / footprint >= CLEAR_ALPHA {
                for k in 0..3 {
                    rgb[cell * 3 + k] = (sum[k] / alpha + 0.5).floor().clamp(0.0, 255.0) as u8;
                }
                keep[cell] = true;
            }
        }
    }
    quantise(&mut rgb, tw, th, opts.palette);
    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
    for (p, k) in rgb.as_chunks::<3>().0.iter().zip(&keep) {
        rgba.extend_from_slice(&if *k { [p[0], p[1], p[2], 255] } else { [0, 0, 0, 0] });
    }
    Image::new(tw, th, rgba).ok_or(Error::BadSize)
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
    // (a crafted header must not make the buffer below gigabytes big)
    if reader.info().width > MAX_CANONICAL_DIM || reader.info().height > MAX_CANONICAL_DIM {
        return None;
    }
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
