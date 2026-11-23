//! CUSTOM-ART paintings on the client (`docs/extensions/custom-art/PLAN.md` slices A3 / A4; not vanilla; the server's `ca-enabled`).
//!
//! - **The Easel** ([`Easel`]): the screen (`container_screens::easel`) asks for a picture ([`pick_file`]: the system's file picker on a worker thread), which
//!   `mc_art_image` decodes, shapes to the chosen size and downsamples (box filter, 16 pixels per block by default) on that thread. Every change of size or
//!   look renders again ([`changed`]); the result is the preview and the canonical PNG. "Paint" ([`request_write`]) hands the PNG to the connection: [`pump`]
//!   starts the `MCRS|Art` upload, and when the server says it is stored, sends `WritePainting`; the server then puts the Custom Painting in the easel's output.
//! - **The pictures on walls** ([`wanted`], [`on_ready`], [`texture_key`]): a Custom Painting entity names its picture by hash; it is downloaded on demand (the
//!   `MCRS|Art` cache, shared between servers), decoded once and kept here for the renderer, which binds it as a texture named `ca:<hash>` (see `Ctx::bind`).
//!   Until it is there the front shows the painting's blank back. When the server says it is gone (removed, missing, damaged, or pushed as `Revoked`, which also
//!   deletes the cached copy) or the picture has not arrived within the server's fetch timeout, the front shows the server's **fallback** ([`front`], ART-MANAGE M2):
//!   the blank canvas, the canvas with a "?", a vanilla painting of the same size or the owner's picture; the real picture replaces it the moment it arrives, a
//!   restored one is asked for again, and a removal with a "show instead" file shows that file.
//!
//! All of it is process-wide (one connection, one Easel screen at a time); a new connection resets it ([`new_connection`]).

use mc_art_image::{Background, Filter, Fit, Frame, Image as ArtImage, Options, Palette, View};
use mc_net::art_channel::{self as ch, Code, Hash, Hello, Kind, Meta, PaintingFallback};
use mc_net::art_client::{ArtCache, ArtClient, ArtEvent};
use render_gl::Image as GlImage;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------------------------- the Easel

/// Where the Easel is.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// No picture chosen.
    Idle,
    /// The file picker is open.
    Picking,
    /// The picture is read or rendered.
    Working,
    /// A painting is rendered; "Paint" uploads it.
    Ready,
    /// The upload runs: bytes sent, total.
    Uploading(u32, u32),
    /// Stored; the server is asked to write it (since then).
    Writing(Instant),
    /// The output holds the written painting.
    Done,
    Error(String),
}

/// The Easel's state, shared by the screen, the worker threads and the connection.
pub struct Easel {
    pub status: Status,
    /// The chosen file's name (no folders).
    pub file_name: String,
    /// The decoded picture (shared with the render threads).
    source: Option<Arc<ArtImage>>,
    /// The size in blocks, one of `mc_core::custom_art::SIZES`.
    pub size: (i32, i32),
    pub opts: Options,
    /// The painting as it will be stored: pixels and PNG.
    pub rendered: Option<(Arc<ArtImage>, Arc<Vec<u8>>)>,
    /// Whether `rendered` is a transparent painting (the canvas choice at the time of the render; the preview draws no frame and a checkerboard behind it).
    pub rendered_clear: bool,
    /// The hash of the PNG once it is being uploaded.
    pub hash: Option<Hash>,
    /// The write the player asked for: (window id, title).
    write: Option<(u8, String)>,
    /// Bumped by every new file or render: a worker that finishes for an older one is ignored.
    job: u64,
    /// The preview's number (it changes with every render, so the texture key does).
    pub serial: u64,
    pub hello: Option<Hello>,
    /// A crop-mode render (pan / zoom) runs on a worker; a change that came meanwhile asks it for one more round with the newest options.
    rendering: bool,
    again: bool,
}

impl Easel {
    const fn new() -> Easel {
        Easel {
            status: Status::Idle,
            file_name: String::new(),
            source: None,
            size: (2, 1),
            opts: Options { fit: Fit::Fill, filter: Filter::Box, palette: Palette::Off, background: Background::White, px: 16, view: View { zoom: 1.0, pan_x: 0.5, pan_y: 0.5 } },
            rendered: None,
            rendered_clear: false,
            hash: None,
            write: None,
            job: 0,
            serial: 0,
            hello: None,
            rendering: false,
            again: false,
        }
    }

    /// The most pixels per block the server allows (16 before a `Hello`).
    pub fn max_px(&self) -> u32 {
        self.hello.filter(|h| h.enabled).map_or(16, |h| (h.max_px as u32).clamp(16, 64))
    }

    /// The crop mode's frame (the picture against the painting's shape), if a picture is loaded and the shape mode is "Crop" - the only one the pan and zoom act on.
    pub fn crop_frame(&self) -> Option<Frame> {
        let src = self.source.as_ref()?;
        (self.opts.fit == Fit::Fill).then_some(Frame { sw: src.width, sh: src.height, tw: self.size.0 as u32, th: self.size.1 as u32, outside: self.opts.background == Background::Clear })
    }

    /// Whether a file can be chosen now.
    pub fn can_pick(&self) -> bool {
        !matches!(self.status, Status::Picking | Status::Working | Status::Uploading(..) | Status::Writing(_))
    }

    /// Whether "Paint" has something to write.
    pub fn can_paint(&self) -> bool {
        self.rendered.is_some() && matches!(self.status, Status::Ready | Status::Error(_))
    }

    /// The line the screen shows, and whether it is an error.
    pub fn line(&self) -> (String, bool) {
        let dims = self.rendered.as_ref().map(|(i, _)| format!(" {} x {} px", i.width, i.height)).unwrap_or_default();
        match &self.status {
            Status::Idle => ("Choose an image file".into(), false),
            Status::Picking => ("Choosing a file...".into(), false),
            Status::Working => ("Painting the preview...".into(), false),
            Status::Ready => (format!("{}{dims}", self.file_name), false),
            Status::Uploading(s, t) => (format!("Uploading {}%", if *t == 0 { 0 } else { (*s as u64 * 100 / *t as u64) as u32 }), false),
            Status::Writing(_) => ("Painting...".into(), false),
            Status::Done => (format!("Painted!{dims}"), false),
            Status::Error(e) => (e.clone(), true),
        }
    }
}

static EASEL: Mutex<Easel> = Mutex::new(Easel::new());

/// Runs `f` on the Easel's state.
pub fn easel<R>(f: impl FnOnce(&mut Easel) -> R) -> R {
    f(&mut EASEL.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A write that the server did not answer with a painting in the output for this long is a refusal (the materials are missing, the output was full).
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(8);

/// The visual scenes' set-up (`--menu` with `menu=easel`): the picture `path` loaded and rendered now (synchronously) at `size` blocks on `background`, with the
/// crop `view`; the Easel screen that opens next starts from it. False when the file cannot be read.
pub fn scene_open(path: &Path, size: (i32, i32), background: Background, view: View) -> bool {
    easel_opened();
    easel(|e| {
        e.size = size;
        e.opts = Options { background, ..Options::default() };
    });
    let job = easel(|e| {
        e.job += 1;
        e.job
    });
    load_path(path, job);
    // (the view after the load, which starts every picture from the whole crop)
    let todo = easel(|e| {
        e.opts.view = e.crop_frame().map_or(e.opts.view, |f| f.clamp(view));
        e.source.clone().map(|src| (src, e.size, e.opts))
    });
    let Some((src, size, opts)) = todo else { return false };
    let r = render_png(&src, size, &opts);
    let preview = easel(|e| apply_render(e, r));
    set_preview(preview);
    HOLD_NEXT_OPEN.store(true, std::sync::atomic::Ordering::SeqCst);
    true
}

static HOLD_NEXT_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The Easel's screen opened: a fresh start (the size and look chosen last time, and the server's limits, are kept).
pub fn easel_opened() {
    if HOLD_NEXT_OPEN.swap(false, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    easel(|e| {
        let (hello, size, opts, job, serial) = (e.hello, e.size, e.opts, e.job + 1, e.serial + 1);
        *e = Easel::new();
        e.hello = hello;
        e.size = size;
        e.opts = opts;
        e.opts.view = View::default();
        e.job = job;
        e.serial = serial;
        e.opts.px = e.opts.px.min(e.max_px());
    });
    set_preview(None);
}

/// "Choose Image...": the system's file picker on a worker thread, then the picture is read and rendered on the same thread.
pub fn pick_file() {
    let job = easel(|e| {
        if !e.can_pick() {
            return None;
        }
        e.job += 1;
        e.status = Status::Picking;
        Some(e.job)
    });
    let Some(job) = job else { return };
    std::thread::spawn(move || {
        let file = rfd::FileDialog::new()
            .set_title("Choose an image for the painting")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .add_filter("All files", &["*"])
            .pick_file();
        match file {
            Some(path) => load_path(&path, job),
            None => easel(|e| {
                if e.job == job {
                    e.status = if e.rendered.is_some() { Status::Ready } else { Status::Idle };
                }
            }),
        }
    });
}

/// Reads a picture (on the caller's thread) and renders it with the current size and look; the result goes to the Easel unless a newer file was chosen meanwhile.
pub fn load_path(path: &Path, job: u64) {
    easel(|e| {
        if e.job == job {
            e.status = Status::Working;
        }
    });
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let loaded = mc_art_image::load_file(path);
    // (a new picture starts with the whole crop: no pan, no zoom)
    let (size, opts) = easel(|e| {
        e.opts.view = View::default();
        (e.size, e.opts)
    });
    let result = loaded.map(|img| {
        let img = Arc::new(img);
        let r = render_png(&img, size, &opts);
        (img, r)
    });
    finish(job, name, result);
}

/// Renders and encodes (blocks, options): the painting and its PNG.
fn render_png(src: &ArtImage, size: (i32, i32), opts: &Options) -> Rendered {
    let img = mc_art_image::render(src, (size.0 as u32, size.1 as u32), opts)?;
    let png = mc_art_image::encode_png(&img);
    Ok((img, png, opts.background == Background::Clear))
}

/// A render: the painting, its PNG, and whether it is a transparent one.
type Rendered = Result<(ArtImage, Vec<u8>, bool), mc_art_image::Error>;

fn finish(job: u64, name: String, result: Result<(Arc<ArtImage>, Rendered), mc_art_image::Error>) {
    let preview = easel(|e| {
        if e.job != job {
            return None;
        }
        if !name.is_empty() {
            e.file_name = name;
        }
        e.hash = None;
        match result {
            Err(err) => {
                e.source = None;
                e.rendered = None;
                e.status = Status::Error(err.to_string());
                None
            }
            Ok((src, rendered)) => {
                e.source = Some(src);
                apply_render(e, rendered)
            }
        }
    });
    if let Some(p) = preview {
        set_preview(Some(p));
    }
}

/// Stores a render in the state; the preview image to publish, if there is one.
fn apply_render(e: &mut Easel, rendered: Rendered) -> Option<Arc<ArtImage>> {
    match rendered {
        Err(err) => {
            e.rendered = None;
            e.status = Status::Error(err.to_string());
            None
        }
        Ok((img, png, clear)) => {
            let limit = e.hello.filter(|h| h.enabled).map_or(u32::MAX, |h| h.max_painting_bytes);
            let img = Arc::new(img);
            let too_big = png.len() as u64 > limit as u64;
            e.rendered = Some((img.clone(), Arc::new(png)));
            e.rendered_clear = clear;
            e.status = if too_big { Status::Error("Too big for this server: use less detail".into()) } else { Status::Ready };
            e.serial += 1;
            Some(img)
        }
    }
}

/// The size or the look changed: the picture is rendered again on a worker thread.
pub fn changed() {
    let todo = easel(|e| {
        let src = e.source.clone()?;
        if matches!(e.status, Status::Uploading(..) | Status::Writing(_) | Status::Picking) {
            return None;
        }
        e.job += 1;
        e.status = Status::Working;
        Some((src, e.size, e.opts, e.job))
    });
    let Some((src, size, opts, job)) = todo else { return };
    std::thread::spawn(move || {
        let r = render_png(&src, size, &opts);
        let preview = easel(|e| {
            if e.job != job {
                return None;
            }
            e.hash = None;
            apply_render(e, r)
        });
        if let Some(p) = preview {
            set_preview(Some(p));
        }
    });
}

/// The crop mode's pan or zoom changed the view: the picture is rendered again on a worker thread. Unlike [`changed`] it keeps the status and the picture shown, and
/// asks one running render for another round instead of starting more (a drag fires this every frame; a render of a big picture takes longer than a frame).
pub fn view_changed() {
    let todo = easel(|e| {
        let src = e.source.clone()?;
        if matches!(e.status, Status::Uploading(..) | Status::Writing(_) | Status::Picking | Status::Working) {
            return None;
        }
        if e.rendering {
            e.again = true;
            return None;
        }
        e.rendering = true;
        Some((src, e.job))
    });
    let Some((src, job)) = todo else { return };
    std::thread::spawn(move || loop {
        let (size, opts) = easel(|e| (e.size, e.opts));
        let r = render_png(&src, size, &opts);
        let (preview, again) = easel(|e| {
            if e.job != job {
                // (a new file or a full re-render took over)
                e.rendering = false;
                e.again = false;
                return (None, false);
            }
            e.hash = None;
            let p = apply_render(e, r);
            let again = std::mem::take(&mut e.again);
            e.rendering = again;
            (p, again)
        });
        if let Some(p) = preview {
            set_preview(Some(p));
        }
        if !again {
            break;
        }
    });
}

/// A drag on the preview: the picture follows the cursor, which moved by `du` / `dv` of the preview's width / height. False when there is nothing to pan.
pub fn pan_view(du: f64, dv: f64) -> bool {
    let moved = easel(|e| {
        let f = e.crop_frame()?;
        let v = f.panned(e.opts.view, du, dv);
        (v != e.opts.view).then(|| e.opts.view = v)
    });
    if moved.is_some() {
        view_changed();
    }
    moved.is_some()
}

/// A wheel turn over the preview at `(u, v)` (fractions of its width / height): zoom by `factor` (above 1: in) around that point.
pub fn zoom_view(factor: f64, u: f64, v: f64) -> bool {
    let moved = easel(|e| {
        let f = e.crop_frame()?;
        let z = f.zoomed(e.opts.view, factor, u, v);
        (z != e.opts.view).then(|| e.opts.view = z)
    });
    if moved.is_some() {
        view_changed();
    }
    moved.is_some()
}

/// The window the crop shows, as fractions of the picture (x, y, width, height); `None` without a picture (tests).
#[cfg(test)]
pub fn crop_fractions() -> Option<(f64, f64, f64, f64)> {
    easel(|e| {
        let f = e.crop_frame()?;
        let (x, y, w, h) = f.rect(e.opts.view);
        let (sw, sh) = (f.sw as f64, f.sh as f64);
        Some((x / sw, y / sh, w / sw, h / sh))
    })
}

/// "Paint": the painting goes to the server, then into the output of the easel of window `window`. False when there is nothing to write.
pub fn request_write(window: u8, title: &str) -> bool {
    easel(|e| {
        if !e.can_paint() {
            return false;
        }
        let Some((_, png)) = e.rendered.as_ref() else { return false };
        let total = png.len() as u32;
        e.write = Some((window, mc_core::custom_art::tag::clean_text(title)));
        e.hash = None;
        e.status = Status::Uploading(0, total);
        true
    })
}

/// The output slot shows a Custom Painting: written, if it is ours. A write the server never answers turns into an error after [`WRITE_TIMEOUT`].
pub fn easel_output(stack: Option<&mc_core::item::ItemStack>) {
    easel(|e| {
        let Status::Writing(since) = e.status else { return };
        let ours = e.hash.map(|h| ch::hex(&h));
        let written = stack.and_then(mc_core::custom_art::tag::PaintingTag::from_stack).is_some_and(|t| Some(t.hash) == ours);
        if written {
            e.status = Status::Done;
            e.write = None;
        } else if since.elapsed() > WRITE_TIMEOUT {
            e.status = Status::Error("Not painted: a painting and dye in, the output empty".into());
            e.write = None;
        }
    })
}

/// The connection's part, each tick: a write that was asked for starts its upload; the upload's progress shows.
pub fn pump(art: &mut ArtClient) {
    trim_pictures(Instant::now());
    easel(|e| {
        let Some((window, title)) = e.write.clone() else { return };
        if e.hash.is_none() {
            let Some((img, png)) = e.rendered.clone() else { return };
            let meta = Meta::Painting { w: e.size.0 as u8, h: e.size.1 as u8, px: (img.width / e.size.0 as u32) as u8 };
            match art.start_upload(meta, &title, window, png.as_ref().clone()) {
                Ok(h) => e.hash = Some(h),
                Err(err) => {
                    e.status = Status::Error(match err {
                        mc_net::art_client::UploadError::NoServer => "This server has no Custom Art".into(),
                        mc_net::art_client::UploadError::NotAllowed => "You may not upload here".into(),
                        mc_net::art_client::UploadError::Busy => "Another upload is running".into(),
                        mc_net::art_client::UploadError::TooBig => "The painting is too big for this server".into(),
                        mc_net::art_client::UploadError::Invalid => "The server does not take that size or detail".into(),
                    });
                    e.write = None;
                    return;
                }
            }
        }
        if let (Status::Uploading(..), Some((s, t))) = (&e.status, art.upload_progress()) {
            e.status = Status::Uploading(s, t);
        }
    });
}

// ---------------------------------------------------------------------------------------------------------------- the pictures

/// What the client knows of a picture on a wall.
enum Art {
    /// Asked for; on its way.
    Loading,
    /// Decoded, ready for the renderer.
    Ready(Arc<GlImage>),
    /// Decoded before and dropped from memory (nothing drew it for a while, see [`trim_pictures`]): decoded again from the cache file when drawn.
    Cached,
    /// The fetch timeout passed: the fallback shows; the picture is still on its way and replaces it.
    Slow,
    /// The server does not have it, it was removed, or the file is damaged: the fallback shows.
    Gone,
    /// Removed, and the server says to show this other file in its place.
    Instead(Hash),
}

struct Pictures {
    by_hash: BTreeMap<Hash, Art>,
    /// The Easel's preview: its number and the image.
    preview: Option<(u64, Arc<GlImage>)>,
    /// The server's painting fallback (its `Hello`) and, for an owner's image, the picture (its hash's first 8 digits and the decoded image).
    fallback: PaintingFallback,
    fallback_img: Option<(String, Arc<GlImage>)>,
    /// Removed pictures the server says to show another file for (kept for paintings that come into view later).
    instead: BTreeMap<Hash, Hash>,
    /// When each decoded picture was last drawn (or decoded): the least recently drawn go first (A1, audit 1122).
    used: BTreeMap<Hash, Instant>,
    /// The pictures of a visual scene (no file in the cache): never dropped.
    scene: BTreeSet<Hash>,
    /// The cache the pictures came from, to decode a `Cached` one again.
    cache: Option<ArtCache>,
}

static PICTURES: Mutex<Pictures> =
    Mutex::new(Pictures {
        by_hash: BTreeMap::new(),
        preview: None,
        fallback: PaintingFallback::Canvas,
        fallback_img: None,
        instead: BTreeMap::new(),
        used: BTreeMap::new(),
        scene: BTreeSet::new(),
        cache: None,
    });

fn pictures<R>(f: impl FnOnce(&mut Pictures) -> R) -> R {
    f(&mut PICTURES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn to_gl(img: &ArtImage) -> GlImage {
    GlImage { width: img.width, height: img.height, rgba: img.rgba.clone() }
}

fn set_preview(img: Option<Arc<ArtImage>>) {
    let serial = easel(|e| e.serial);
    pictures(|p| p.preview = img.map(|i| (serial, Arc::new(to_gl(&i)))));
}

/// The texture key of the Easel's preview (it changes with every render), if there is one.
pub fn preview_key() -> Option<String> {
    pictures(|p| p.preview.as_ref().map(|(n, _)| format!("ca:preview/{n}")))
}

/// A Custom Painting with this picture exists in the world: it is asked for (once) and decoded when it arrives (`on_ready`).
pub fn wanted(art: &mut ArtClient, hash: Hash) {
    let ask = pictures(|p| match p.by_hash.get(&hash) {
        // (asked already, or here: keep what it is)
        Some(Art::Loading | Art::Slow | Art::Ready(_) | Art::Cached | Art::Instead(_)) => None,
        _ => match p.instead.get(&hash).copied() {
            // (removed with another file to show: that one is asked for)
            Some(i) => {
                p.by_hash.insert(hash, Art::Instead(i));
                if matches!(p.by_hash.get(&i), Some(Art::Loading | Art::Slow | Art::Ready(_) | Art::Cached)) {
                    None
                } else {
                    p.by_hash.insert(i, Art::Loading);
                    Some(i)
                }
            }
            None => {
                p.by_hash.insert(hash, Art::Loading);
                Some(hash)
            }
        },
    });
    if let Some(h) = ask {
        art.want(h, Kind::Painting);
    }
}

/// The painting file `hash` is in the cache (verified): decoded for the renderer.
pub fn on_ready(art: &ArtClient, hash: Hash) {
    let img = art.cache().get(&hash, Kind::Painting).and_then(|bytes| {
        let img = mc_art_image::decode_canonical(&bytes);
        if img.is_none() {
            // not a picture we can show (corrupt, or a header over the size limit): the file is dropped, so it is not tried again by every server
            eprintln!("[custom-art] the cached painting {} cannot be decoded: dropped", &ch::hex(&hash)[..8]);
            art.cache().remove(&hash);
        }
        img
    });
    pictures(|p| match img {
        Some(i) => {
            let gl = Arc::new(to_gl(&i));
            if p.fallback == PaintingFallback::Image(hash) {
                p.fallback_img = Some((ch::hex(&hash)[..8].to_string(), gl.clone()));
            }
            p.by_hash.insert(hash, Art::Ready(gl));
            p.used.insert(hash, Instant::now());
            p.cache.get_or_insert_with(|| art.cache().clone());
        }
        None => {
            p.by_hash.insert(hash, Art::Gone);
        }
    });
}

fn gone(hash: Hash) {
    pictures(|p| {
        // (a removal with a file to show instead keeps it)
        if !matches!(p.by_hash.get(&hash), Some(Art::Instead(_))) {
            p.by_hash.insert(hash, Art::Gone);
        }
    });
}

/// The server's `Hello`: its painting fallback; an owner's image is fetched ahead.
fn set_fallback(art: &mut ArtClient, h: &Hello) {
    let fb = if h.enabled { h.painting_fallback } else { PaintingFallback::Canvas };
    pictures(|p| {
        p.fallback = fb;
        if !matches!(fb, PaintingFallback::Image(_)) {
            p.fallback_img = None;
        }
    });
    if let PaintingFallback::Image(hash) = fb {
        art.want(hash, Kind::Painting);
    }
}

/// The server pushed the removal of `hash` (its cached copy is deleted): a painting of it shows the fallback, or the `instead` file.
fn revoked(art: &mut ArtClient, hash: Hash, instead: Option<Hash>) {
    let ask = pictures(|p| {
        match instead {
            Some(i) => p.instead.insert(hash, i),
            None => p.instead.remove(&hash),
        };
        if !p.by_hash.contains_key(&hash) {
            // (not one of ours, or no such painting in view yet: `wanted` finds the removal when one comes)
            return None;
        }
        match instead {
            Some(i) => {
                p.by_hash.insert(hash, Art::Instead(i));
                if matches!(p.by_hash.get(&i), Some(Art::Loading | Art::Slow | Art::Ready(_) | Art::Cached)) {
                    None
                } else {
                    p.by_hash.insert(i, Art::Loading);
                    Some(i)
                }
            }
            None => {
                p.by_hash.insert(hash, Art::Gone);
                None
            }
        }
    });
    if let Some(i) = ask {
        art.want(i, Kind::Painting);
    }
}

/// The server restored `hash`: a painting that showed the fallback for it asks for the picture again.
fn restored(art: &mut ArtClient, hash: Hash) {
    let ask = pictures(|p| {
        p.instead.remove(&hash);
        if matches!(p.by_hash.get(&hash), Some(Art::Gone | Art::Slow | Art::Instead(_))) {
            p.by_hash.insert(hash, Art::Loading);
            true
        } else {
            false
        }
    });
    if ask {
        art.want(hash, Kind::Painting);
    }
}

/// What the front of a custom painting shows (ART-MANAGE M2).
#[derive(Clone, Debug, PartialEq)]
pub enum Front {
    /// The picture is on its way: the blank back as the front (a transparent painting draws nothing yet).
    Loading,
    /// The picture: one texture over the whole painting.
    Picture(String),
    /// The fallback is the blank canvas (also for a transparent painting, so it stays findable on the wall).
    Canvas,
    /// The blank canvas with this transparent texture (a "?" mark) in front of it.
    Overlay(String),
    /// A region of the vanilla painting sheet, in pixels (x, y, w, h).
    Sheet { x: i32, y: i32, w: i32, h: i32 },
}

/// A vanilla motive of `w` x `h` blocks, picked by the hash (`None`: vanilla has none of that size): its region of the painting sheet.
pub fn vanilla_motive(hash: &Hash, w: i32, h: i32) -> Option<(i32, i32, i32, i32)> {
    let fits: Vec<&(&str, i32, i32, i32, i32)> = mc_core::entity::MOTIVES.iter().filter(|m| m.1 == w * 16 && m.2 == h * 16).collect();
    if fits.is_empty() {
        return None;
    }
    let n = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) as usize % fits.len();
    let m = fits[n];
    Some((m.3, m.4, m.1, m.2))
}

fn fallback_front(p: &Pictures, hash: &Hash, w: i32, h: i32) -> Front {
    match p.fallback {
        PaintingFallback::Canvas => Front::Canvas,
        PaintingFallback::Placeholder => Front::Overlay(format!("ca:fb/q/{w}x{h}")),
        PaintingFallback::Vanilla => vanilla_motive(hash, w, h).map_or(Front::Canvas, |(x, y, w, h)| Front::Sheet { x, y, w, h }),
        PaintingFallback::Image(_) => match &p.fallback_img {
            Some((tag, _)) => Front::Picture(format!("ca:fb/i/{tag}/{w}x{h}")),
            None => Front::Canvas,
        },
    }
}

fn front_of(p: &mut Pictures, hash: &Hash, w: i32, h: i32, depth: u8) -> Front {
    match p.by_hash.get(hash) {
        Some(Art::Ready(_) | Art::Cached) => {
            p.used.insert(*hash, Instant::now());
            Front::Picture(format!("ca:{}", ch::hex(hash)))
        }
        Some(Art::Instead(i)) if depth == 0 => {
            let i = *i;
            front_of(p, &i, w, h, 1)
        }
        Some(Art::Slow | Art::Gone | Art::Instead(_)) => fallback_front(p, hash, w, h),
        Some(Art::Loading) | None => Front::Loading,
    }
}

/// What the front of the Custom Painting of picture `hash_hex` (w x h blocks) shows now.
pub fn front(hash_hex: &str, w: i32, h: i32) -> Front {
    let Some(hash) = ch::unhex(hash_hex) else { return Front::Loading };
    pictures(|p| front_of(p, &hash, w, h, 0))
}

/// The "?" overlay of a placeholder painting of w x h blocks: transparent, a dark question mark in the middle (16 pixels per block).
pub fn placeholder_image(w: u32, h: u32) -> GlImage {
    const GLYPH: [&str; 7] = [".###.", "#...#", "....#", "...#.", "..#..", ".....", "..#.."];
    let (iw, ih) = (w * 16, h * 16);
    let mut rgba = vec![0u8; (iw * ih * 4) as usize];
    let s = (w.min(h) * 2).clamp(2, 8);
    let (x0, y0) = ((iw - 5 * s) / 2, (ih - 7 * s) / 2);
    for (gy, row) in GLYPH.iter().enumerate() {
        for (gx, c) in row.bytes().enumerate() {
            if c != b'#' {
                continue;
            }
            for dy in 0..s {
                for dx in 0..s {
                    let (x, y) = (x0 + gx as u32 * s + dx, y0 + gy as u32 * s + dy);
                    let i = ((y * iw + x) * 4) as usize;
                    rgba[i..i + 4].copy_from_slice(&[0x3b, 0x2a, 0x1a, 0xff]);
                }
            }
        }
    }
    GlImage { width: iw, height: ih, rgba }
}

/// The picture cut to the shape of `tw` x `th` pixels: scaled until it covers that, the middle kept, nearest pixels.
pub fn cover_crop(src: &GlImage, tw: u32, th: u32) -> GlImage {
    let (sw, sh) = (src.width.max(1) as f64, src.height.max(1) as f64);
    let scale = (tw as f64 / sw).max(th as f64 / sh);
    let (ox, oy) = ((sw - tw as f64 / scale) / 2.0, (sh - th as f64 / scale) / 2.0);
    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        let sy = ((oy + (y as f64 + 0.5) / scale).floor().max(0.0) as u32).min(src.height.saturating_sub(1));
        for x in 0..tw {
            let sx = ((ox + (x as f64 + 0.5) / scale).floor().max(0.0) as u32).min(src.width.saturating_sub(1));
            let i = ((sy * src.width + sx) * 4) as usize;
            rgba.extend_from_slice(src.rgba.get(i..i + 4).unwrap_or(&[0, 0, 0, 255]));
        }
    }
    GlImage { width: tw, height: th, rgba }
}

fn parse_dims(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    ((1..=16).contains(&w) && (1..=16).contains(&h)).then_some((w, h))
}

/// The texture key to bind for the picture `hash_hex` of a painting, once it is there (`None`: draw the blank back). (The renderer asks [`front`], which also knows the
/// fallbacks.)
#[cfg_attr(not(test), allow(dead_code))]
pub fn texture_key(hash_hex: &str) -> Option<String> {
    let hash = ch::unhex(hash_hex)?;
    pictures(|p| matches!(p.by_hash.get(&hash), Some(Art::Ready(_) | Art::Cached))).then(|| format!("ca:{hash_hex}"))
}

/// The image behind a `ca:` texture key (the part after `ca:`): a painting's picture by hash, or the Easel's preview.
pub fn texture_image(rest: &str) -> Option<Arc<GlImage>> {
    if let Some(n) = rest.strip_prefix("preview/") {
        let n: u64 = n.parse().ok()?;
        return pictures(|p| p.preview.as_ref().filter(|(s, _)| *s == n).map(|(_, i)| i.clone()));
    }
    if let Some(dims) = rest.strip_prefix("fb/q/") {
        let (w, h) = parse_dims(dims)?;
        return Some(Arc::new(placeholder_image(w, h)));
    }
    if let Some(r) = rest.strip_prefix("fb/i/") {
        let (tag, dims) = r.split_once('/')?;
        let (w, h) = parse_dims(dims)?;
        let src = pictures(|p| p.fallback_img.as_ref().filter(|(t, _)| t == tag).map(|(_, i)| i.clone()))?;
        return Some(Arc::new(cover_crop(&src, w * 16, h * 16)));
    }
    let hash = ch::unhex(rest)?;
    let (ready, cache) = pictures(|p| {
        let ready = match p.by_hash.get(&hash) {
            Some(Art::Ready(i)) => Some(i.clone()),
            _ => None,
        };
        if ready.is_some() {
            p.used.insert(hash, Instant::now());
        }
        let cache = if matches!(p.by_hash.get(&hash), Some(Art::Cached)) { p.cache.clone() } else { None };
        (ready, cache)
    });
    if ready.is_some() {
        return ready;
    }
    // (dropped from memory: decoded again from the cache file, outside the lock)
    let img = cache?.get(&hash, Kind::Painting).and_then(|bytes| mc_art_image::decode_canonical(&bytes));
    pictures(|p| match img {
        Some(i) => {
            let gl = Arc::new(to_gl(&i));
            p.by_hash.insert(hash, Art::Ready(gl.clone()));
            p.used.insert(hash, Instant::now());
            Some(gl)
        }
        None => {
            p.by_hash.insert(hash, Art::Gone);
            None
        }
    })
}

/// The visual scenes' custom painting (`e<N>=custompainting`): the picture file `path` made into a painting of `size` blocks (a transparent canvas if `clear`) and
/// put straight into the pictures as if it had been downloaded. Its (made-up) hash, 64 hex digits; `None` when the file cannot be read.
pub fn scene_picture(path: &Path, size: (i32, i32), clear: bool) -> Option<String> {
    let src = mc_art_image::load_file(path).ok()?;
    let opts = Options { background: if clear { Background::Clear } else { Background::White }, ..Options::default() };
    let img = mc_art_image::render(&src, (size.0 as u32, size.1 as u32), &opts).ok()?;
    let mut hash: Hash = [0; 32];
    for (i, b) in path.to_string_lossy().bytes().chain(size.0.to_le_bytes()).chain(size.1.to_le_bytes()).enumerate() {
        hash[i % 32] = hash[i % 32].wrapping_mul(31).wrapping_add(b).wrapping_add(i as u8);
    }
    pictures(|p| {
        p.scene.insert(hash);
        p.by_hash.insert(hash, Art::Ready(Arc::new(to_gl(&img))));
    });
    Some(ch::hex(&hash))
}

/// A decoded picture nobody drew for this long leaves memory (it is decoded again from the cache when drawn).
const PICTURE_IDLE: Duration = Duration::from_secs(60);
/// The decoded pictures kept in memory at most: 64 MB (about 256 pictures of 4 x 4 blocks at 64 pixels).
const PICTURE_CACHE_BYTES: usize = 64 << 20;

/// Drops the decoded pictures nobody drew for [`PICTURE_IDLE`], then the least recently drawn while they are over [`PICTURE_CACHE_BYTES`] (A1, audit 1122).
/// Called each tick by [`pump`]; the file stays in the cache, so the picture comes back when drawn. Scene pictures stay.
pub fn trim_pictures(now: Instant) {
    pictures(|p| trim_with(p, now, PICTURE_IDLE, PICTURE_CACHE_BYTES));
}

fn trim_with(p: &mut Pictures, now: Instant, idle: Duration, cap: usize) {
    let mut ready: Vec<(Instant, Hash, usize)> = {
        let (scene, used) = (&p.scene, &p.used);
        p.by_hash
            .iter()
            .filter_map(|(h, a)| match a {
                Art::Ready(i) if !scene.contains(h) => Some((used.get(h).copied().unwrap_or(now), *h, i.rgba.len())),
                _ => None,
            })
            .collect()
    };
    ready.sort();
    let mut total: usize = ready.iter().map(|r| r.2).sum();
    for (used, hash, len) in ready {
        if now.saturating_duration_since(used) > idle || total > cap {
            total -= len;
            p.by_hash.insert(hash, Art::Cached);
            p.used.remove(&hash);
        }
    }
}

static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts the connections (`new_connection`): the client frees the GPU textures of the pictures of an earlier one when it changes.
pub fn epoch() -> u64 {
    EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// A new connection: no pictures, and the Easel forgets the old server.
pub fn new_connection() {
    EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    pictures(|p| {
        p.by_hash.clear();
        p.used.clear();
        p.scene.clear();
        p.fallback = PaintingFallback::Canvas;
        p.fallback_img = None;
        p.instead.clear();
    });
    easel(|e| {
        e.hello = None;
        if matches!(e.status, Status::Uploading(..) | Status::Writing(_)) {
            e.status = Status::Error("The connection was lost".into());
        }
        e.write = None;
    });
}

/// The `MCRS|Art` events of the connection (called each tick with what `take_events` returned). The payloads to send go into `out`.
pub fn on_event(art: &mut ArtClient, ev: &ArtEvent, out: &mut Vec<Vec<u8>>) {
    match ev {
        ArtEvent::Hello(h) => {
            easel(|e| {
                e.hello = Some(*h);
                e.opts.px = e.opts.px.min(e.max_px());
            });
            set_fallback(art, h);
        }
        ArtEvent::Upload { hash, code } => easel(|e| {
            if e.hash != Some(*hash) {
                return;
            }
            let Some((window, title)) = e.write.clone() else { return };
            if *code == Code::Ok {
                if let Some(p) = art.write_painting(window, *hash, e.size.0 as u8, e.size.1 as u8, e.opts.background == Background::Clear, &title) {
                    out.push(p);
                }
                e.status = Status::Writing(Instant::now());
            } else {
                e.status = Status::Error(format!("Not stored: {}", code.text()));
                e.write = None;
                e.hash = None;
            }
        }),
        ArtEvent::Ready { hash, kind: Kind::Painting } => on_ready(art, *hash),
        ArtEvent::Missing(h) | ArtEvent::Removed(h) | ArtEvent::Damaged(h) => gone(*h),
        ArtEvent::Revoked { hash, instead } => revoked(art, *hash, *instead),
        ArtEvent::Restored(h) => restored(art, *h),
        ArtEvent::TimedOut { hash, kind: Kind::Painting } => pictures(|p| {
            if matches!(p.by_hash.get(hash), Some(Art::Loading)) {
                p.by_hash.insert(*hash, Art::Slow);
            }
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
