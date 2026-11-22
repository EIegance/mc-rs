use super::*;
use mc_net::art_channel::{ToClient, ToServer};
use mc_net::art_client::{ArtCache, DEFAULT_CACHE_BYTES};
use std::path::PathBuf;

/// The state is process-wide: the tests that touch it take turns.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("mc_custom_painting_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn hello() -> Hello {
    Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 360, max_painting_bytes: 1 << 20, max_disc_bytes: 12 << 20, quota_bytes: 64 << 20, used_bytes: 0, rate_kbps: 512, ..Hello::disabled() }
}

fn client(dir: &Path) -> ArtClient {
    let mut c = ArtClient::new(ArtCache::new(dir.join("cache"), DEFAULT_CACHE_BYTES));
    c.on_message(&ToClient::Hello(hello()).encode().unwrap()).unwrap();
    c.take_events();
    c
}

fn picture(w: u32, h: u32) -> ArtImage {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]);
        }
    }
    ArtImage::new(w, h, v).unwrap()
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

fn fresh_job() -> u64 {
    easel(|e| {
        e.job += 1;
        e.job
    })
}

#[test]
fn a_new_connection_changes_the_epoch_the_client_frees_textures_by() {
    let _g = turn();
    let before = epoch();
    new_connection();
    assert!(epoch() > before);
}

#[test]
fn a_chosen_picture_is_rendered_uploaded_and_written() {
    let _g = turn();
    new_connection();
    easel_opened();
    // (the Easel keeps its size and look between openings, and the tests share it: start from the defaults)
    easel(|e| {
        e.hello = Some(hello());
        e.size = (2, 1);
        e.opts = Options::default();
    });
    let dir = tmp("flow");
    let file = dir.join("photo.png");
    std::fs::write(&file, mc_art_image::encode_png(&picture(60, 40))).unwrap();
    assert!(!request_write(13, "x"), "nothing chosen yet");
    load_path(&file, fresh_job());
    let (status, dims, name) = easel(|e| (e.status.clone(), e.rendered.as_ref().map(|(i, _)| (i.width, i.height)), e.file_name.clone()));
    assert_eq!((status, dims, name.as_str()), (Status::Ready, Some((32, 16)), "photo.png"), "2 x 1 blocks at 16 pixels");
    let key = preview_key().expect("a preview");
    let rest = key.strip_prefix("ca:").unwrap();
    let shown = texture_image(rest).expect("the preview image");
    assert_eq!((shown.width, shown.height), (32, 16));
    assert!(texture_image("preview/999999").is_none(), "an old preview is gone");

    // another size renders again (on a worker thread)
    easel(|e| {
        e.size = (4, 3);
        e.opts.palette = Palette::MapDither;
    });
    changed();
    wait_until("the new render", || easel(|e| e.status == Status::Ready));
    assert_eq!(easel(|e| e.rendered.as_ref().map(|(i, _)| (i.width, i.height))), Some((64, 48)));
    assert_ne!(preview_key(), Some(key), "a new preview has a new key");

    // Paint: upload over the channel, then the write
    assert!(request_write(13, "My \u{a7}Sunset"));
    let mut art = client(&dir);
    pump(&mut art);
    let hash = easel(|e| e.hash).expect("the upload started");
    let sent = art.poll();
    let Ok(ToServer::Begin(begin)) = ToServer::decode(&sent[0]) else { panic!("a Begin first") };
    assert_eq!((begin.hash, begin.window, begin.meta, begin.title.as_str()), (hash, 13, Meta::Painting { w: 4, h: 3, px: 16 }, "My Sunset"));
    art.on_message(&ToClient::Result { hash, code: Code::Ok, offset: 0 }.encode().unwrap()).unwrap();
    let mut out = Vec::new();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert_eq!(out.len(), 1, "the write is asked for");
    assert_eq!(ToServer::decode(&out[0]), Ok(ToServer::WritePainting { window: 13, hash, w: 4, h: 3, clear: false, title: "My Sunset".into() }));
    assert!(matches!(easel(|e| e.status.clone()), Status::Writing(_)));
    // the output slot shows our painting: done; a stranger's does not count
    let other = mc_core::custom_art::tag::PaintingTag { hash: "ab".repeat(32), w: 4, h: 3, title: String::new(), author: String::new(), clear: false };
    easel_output(Some(&other.to_stack()));
    assert!(matches!(easel(|e| e.status.clone()), Status::Writing(_)));
    let ours = mc_core::custom_art::tag::PaintingTag { hash: ch::hex(&hash), w: 4, h: 3, title: "My Sunset".into(), author: "me".into(), clear: false };
    easel_output(Some(&ours.to_stack()));
    assert_eq!(easel(|e| e.status.clone()), Status::Done);
    easel_opened();
    assert_eq!(easel(|e| (e.status.clone(), e.size)), (Status::Idle, (4, 3)), "a new window starts empty but keeps the size");
    assert!(preview_key().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_write_the_server_never_answers_times_out_and_a_refused_upload_says_why() {
    let _g = turn();
    new_connection();
    easel_opened();
    easel(|e| {
        e.hello = Some(hello());
        e.status = Status::Writing(Instant::now() - WRITE_TIMEOUT - Duration::from_secs(1));
    });
    easel_output(None);
    assert!(matches!(easel(|e| e.status.clone()), Status::Error(_)));
    // a refusal from the server
    let dir = tmp("refused");
    let mut art = client(&dir);
    let png = mc_art_image::encode_png(&mc_art_image::render(&picture(30, 30), (1, 1), &Options::default()).unwrap());
    easel(|e| {
        e.rendered = Some((Arc::new(picture(16, 16)), Arc::new(png)));
        e.size = (1, 1);
        e.status = Status::Ready;
    });
    assert!(request_write(13, ""));
    pump(&mut art);
    let hash = easel(|e| e.hash).unwrap();
    art.on_message(&ToClient::Result { hash, code: Code::Quota, offset: 0 }.encode().unwrap()).unwrap();
    let mut out = Vec::new();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert!(out.is_empty());
    let (line, error) = easel(|e| e.line());
    assert!(error && line.starts_with("Not stored"), "{line}");
    // a server without Custom Art refuses before a byte is sent
    let mut bare = ArtClient::new(ArtCache::new(dir.join("cache2"), DEFAULT_CACHE_BYTES));
    easel(|e| e.status = Status::Ready);
    assert!(request_write(13, ""));
    pump(&mut bare);
    assert_eq!(easel(|e| e.line()), ("This server has no Custom Art".to_string(), true));
    easel_opened();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_that_are_not_pictures_leave_the_easel_usable() {
    let _g = turn();
    new_connection();
    easel_opened();
    let dir = tmp("bad");
    let junk = dir.join("junk.png");
    std::fs::write(&junk, b"this is not a picture at all").unwrap();
    load_path(&junk, fresh_job());
    let (line, error) = easel(|e| e.line());
    assert!(error && line.starts_with("Not a picture"), "{line}");
    assert!(!easel(|e| e.can_paint()) && !request_write(13, "x"));
    assert!(easel(|e| e.can_pick()));
    load_path(&dir.join("missing.png"), fresh_job());
    assert!(easel(|e| e.line().1));
    // a good file afterwards works, and a stale job is ignored
    let good = dir.join("good.png");
    std::fs::write(&good, mc_art_image::encode_png(&picture(8, 8))).unwrap();
    let stale = fresh_job();
    let current = fresh_job();
    load_path(&good, stale);
    assert!(easel(|e| e.rendered.is_none()), "an older job does not publish");
    load_path(&good, current);
    assert!(easel(|e| e.can_paint()));
    // `changed` with no picture does nothing
    easel_opened();
    changed();
    assert_eq!(easel(|e| e.status.clone()), Status::Idle);
    // the server's detail cap and byte cap
    easel(|e| e.hello = Some(Hello { max_px: 32, max_painting_bytes: 50, ..hello() }));
    assert_eq!(easel(|e| e.max_px()), 32);
    load_path(&good, fresh_job());
    let (line, error) = easel(|e| e.line());
    assert!(error && line.starts_with("Too big"), "{line}");
    easel_opened();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_picture_on_a_wall_is_asked_for_downloaded_decoded_and_bound() {
    let _g = turn();
    new_connection();
    let dir = tmp("wall");
    let mut art = client(&dir);
    let png = mc_art_image::encode_png(&mc_art_image::render(&picture(40, 30), (2, 2), &Options::default()).unwrap());
    let hash = ch::sha256(&png);
    let hex = ch::hex(&hash);
    assert!(texture_key(&hex).is_none() && texture_image(&hex).is_none(), "nothing before it is asked for");
    // on a server it comes in chunks; here the cache already has it: Ready at once
    art.cache().put(&hash, Kind::Painting, &png).unwrap();
    wanted(&mut art, hash);
    assert!(texture_key(&hex).is_none(), "not decoded yet");
    let mut out = Vec::new();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert_eq!(texture_key(&hex), Some(format!("ca:{hex}")));
    let img = texture_image(&hex).expect("the picture");
    assert_eq!((img.width, img.height, img.rgba.len()), (32, 32, 32 * 32 * 4));
    wanted(&mut art, hash);
    assert!(art.take_events().is_empty(), "a picture that is here is not asked for again");

    // one the server does not have: the blank back stays
    let missing = ch::sha256(b"nothing");
    wanted(&mut art, missing);
    assert!(art.is_wanted(&missing));
    art.on_message(&ToClient::Missing(missing).encode().unwrap()).unwrap();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert!(texture_key(&ch::hex(&missing)).is_none());
    // a file that hashes right but is not a PNG is gone too, without a panic
    let junk = b"definitely not a png".to_vec();
    let jh = ch::sha256(&junk);
    art.cache().put(&jh, Kind::Painting, &junk).unwrap();
    wanted(&mut art, jh);
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert!(texture_key(&ch::hex(&jh)).is_none());
    // names that are not hashes never find anything
    for name in ["", "../../etc/passwd", "zz", "preview/x", "preview/", &"G".repeat(64)] {
        assert!(texture_image(name).is_none() && texture_key(name).is_none(), "{name}");
    }
    new_connection();
    assert!(texture_key(&hex).is_none(), "a new connection forgets the pictures");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_picture_nobody_draws_for_a_while_leaves_memory_and_is_decoded_again_when_drawn() {
    let _g = turn();
    new_connection();
    let dir = tmp("trim");
    let mut art = client(&dir);
    let (a, hex_a, _) = store_picture(&art, 2, 2, 1);
    let (b, hex_b, _) = store_picture(&art, 2, 2, 2);
    wanted(&mut art, a);
    wanted(&mut art, b);
    let mut out = Vec::new();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert!(texture_key(&hex_a).is_some() && texture_key(&hex_b).is_some());
    let later = Instant::now() + Duration::from_secs(600);
    // A is drawn at `later`; B was last drawn ten minutes before: B leaves memory, A stays, and both stay on the wall
    pictures(|p| {
        p.used.insert(a, later);
        trim_with(p, later, PICTURE_IDLE, PICTURE_CACHE_BYTES);
    });
    assert!(pictures(|p| matches!(p.by_hash.get(&a), Some(Art::Ready(_)))));
    assert!(pictures(|p| matches!(p.by_hash.get(&b), Some(Art::Cached))));
    assert_eq!(texture_key(&hex_b), Some(format!("ca:{hex_b}")), "still a picture on the wall");
    // drawn again: decoded from the cache file
    let img = texture_image(&hex_b).expect("decoded again from the cache");
    assert_eq!((img.width, img.height), (32, 32));
    assert!(pictures(|p| matches!(p.by_hash.get(&b), Some(Art::Ready(_)))));
    // over the size cap (one picture) the least recently drawn goes first: B was drawn just now, A later
    let one = img.rgba.len();
    pictures(|p| trim_with(p, later, Duration::from_secs(3600), one));
    assert!(pictures(|p| matches!(p.by_hash.get(&a), Some(Art::Ready(_)))), "the most recently drawn stays");
    assert!(pictures(|p| matches!(p.by_hash.get(&b), Some(Art::Cached))), "the cap drops the older one");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------------------------- EASEL-SHAPES

/// A picture whose left half is a red/green gradient and whose right half is clear.
fn half_clear(w: u32, h: u32) -> ArtImage {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&if x < w / 2 { [200, (y * 255 / h) as u8, 30, 255] } else { [10, 200, 10, 0] });
        }
    }
    ArtImage::new(w, h, v).unwrap()
}

#[test]
fn a_transparent_canvas_renders_a_cutout_and_the_write_carries_the_flag() {
    let _g = turn();
    new_connection();
    easel_opened();
    easel(|e| {
        e.hello = Some(hello());
        e.size = (3, 3);
        e.opts = Options { background: Background::Clear, ..Options::default() };
    });
    let dir = tmp("clear");
    let file = dir.join("ghost.png");
    std::fs::write(&file, mc_art_image::encode_png(&half_clear(90, 90))).unwrap();
    load_path(&file, fresh_job());
    let (status, clear, dims) = easel(|e| (e.status.clone(), e.rendered_clear, e.rendered.as_ref().map(|(i, _)| (i.width, i.height))));
    assert_eq!((status, clear, dims), (Status::Ready, true, Some((48, 48))), "3 x 3 blocks at 16 pixels");
    let img = easel(|e| e.rendered.as_ref().unwrap().0.clone());
    assert_eq!(img.pixel(2, 20)[3], 255, "the left half is there");
    assert_eq!(img.pixel(45, 20), [0, 0, 0, 0], "the right half is gone");
    assert!(img.rgba.chunks(4).all(|p| p[3] == 0 || p[3] == 255), "a cutout: no half transparent pixel");
    // the preview image the screen draws is the same cutout
    let shown = texture_image(preview_key().unwrap().strip_prefix("ca:").unwrap()).expect("the preview");
    assert_eq!(shown.rgba, img.rgba);
    // an opaque canvas flattens the same picture: no alpha left, and the flag is off
    easel(|e| e.opts.background = Background::White);
    changed();
    wait_until("the opaque render", || easel(|e| e.status == Status::Ready && !e.rendered_clear));
    assert!(easel(|e| e.rendered.as_ref().unwrap().0.rgba.chunks(4).all(|p| p[3] == 255)));
    // Paint with a transparent canvas: the Begin is a normal 3 x 3 painting, the WritePainting says "transparent"
    easel(|e| e.opts.background = Background::Clear);
    changed();
    wait_until("the cutout again", || easel(|e| e.status == Status::Ready && e.rendered_clear));
    assert!(request_write(13, "Ghost"));
    let mut art = client(&dir);
    pump(&mut art);
    let hash = easel(|e| e.hash).expect("the upload started");
    art.poll();
    art.on_message(&ToClient::Result { hash, code: Code::Ok, offset: 0 }.encode().unwrap()).unwrap();
    let mut out = Vec::new();
    for ev in art.take_events() {
        on_event(&mut art, &ev, &mut out);
    }
    assert_eq!(ToServer::decode(&out[0]), Ok(ToServer::WritePainting { window: 13, hash, w: 3, h: 3, clear: true, title: "Ghost".into() }));
}

#[test]
fn dragging_and_zooming_the_crop_re_renders_the_preview_and_stays_inside_the_picture() {
    let _g = turn();
    new_connection();
    easel_opened();
    easel(|e| {
        e.hello = Some(hello());
        e.size = (1, 1);
        e.opts = Options::default();
    });
    let dir = tmp("crop");
    let file = dir.join("wide.png");
    // 120 x 40: red on the left third, green in the middle, blue on the right: a 1 x 1 crop shows 40 x 40 of it
    let mut v = Vec::new();
    for _y in 0..40 {
        for x in 0..120u32 {
            let px = if x < 40 { [250, 0, 0, 255] } else if x < 80 { [0, 250, 0, 255] } else { [0, 0, 250, 255] };
            v.extend_from_slice(&px);
        }
    }
    std::fs::write(&file, mc_art_image::encode_png(&ArtImage::new(120, 40, v).unwrap())).unwrap();
    load_path(&file, fresh_job());
    let mid = |e: &Easel| e.rendered.as_ref().unwrap().0.pixel(8, 8);
    assert_eq!(easel(|e| mid(e)), [0, 250, 0, 255], "the middle third at first");
    assert_eq!(easel(|e| e.opts.view), View::default());
    let first_key = preview_key();

    // drag the picture to the right by a whole preview width: the window moves left to the red third
    assert!(pan_view(1.0, 0.0));
    wait_until("the pan render", || easel(|e| !e.rendering && mid(e) == [250, 0, 0, 255]));
    assert_ne!(preview_key(), first_key, "the preview follows");
    // more of the same is held at the picture's edge: nothing changes, no render
    assert!(!pan_view(5.0, 0.0), "already at the left edge");
    assert_eq!(easel(|e| e.opts.view.pan_x), 0.0);
    // the other way past the right edge
    assert!(pan_view(-10.0, 0.0));
    wait_until("the far pan", || easel(|e| !e.rendering && mid(e) == [0, 0, 250, 255]));
    assert_eq!(easel(|e| e.opts.view.pan_x), 1.0);
    // dragging up and down does nothing (the window is as tall as the picture)
    assert!(!pan_view(0.0, 0.5));

    // zoom in around the left edge of the preview: 8x is the most, and the window keeps the point under the cursor
    for _ in 0..40 {
        zoom_view(1.12, 0.0, 0.5);
    }
    wait_until("the zoom render", || easel(|e| !e.rendering));
    assert_eq!(easel(|e| e.opts.view.zoom), mc_art_image::ZOOM_MAX);
    let (x, _, w, _) = crop_fractions().expect("a picture");
    assert!((w - 1.0 / 3.0 / mc_art_image::ZOOM_MAX).abs() < 1e-9, "the window is 1/8 of the full crop's width: {w}");
    assert!(x + w <= 1.0 + 1e-9 && x >= 0.0, "inside the picture");
    // zooming out never goes below the whole crop on an opaque canvas
    for _ in 0..80 {
        zoom_view(1.0 / 1.12, 0.5, 0.5);
    }
    wait_until("the zoom-out render", || easel(|e| !e.rendering));
    assert_eq!(easel(|e| e.opts.view.zoom), 1.0);

    // the other shapes have no crop: pan and zoom do nothing
    easel(|e| e.opts.fit = Fit::Stretch);
    assert!(!pan_view(0.3, 0.0) && !zoom_view(2.0, 0.5, 0.5) && crop_fractions().is_none());
    easel(|e| e.opts.fit = Fit::Fill);
    // a new picture starts with the whole crop again
    assert!(zoom_view(2.0, 0.5, 0.5));
    wait_until("the render", || easel(|e| !e.rendering));
    load_path(&file, fresh_job());
    assert_eq!(easel(|e| e.opts.view), View::default());
    // and with no picture there is nothing to pan
    easel_opened();
    assert!(!pan_view(0.1, 0.1) && !zoom_view(2.0, 0.5, 0.5) && crop_fractions().is_none());
}

#[test]
fn zooming_out_below_the_picture_is_for_a_transparent_canvas_only() {
    let _g = turn();
    new_connection();
    easel_opened();
    easel(|e| {
        e.hello = Some(hello());
        e.size = (2, 2);
        e.opts = Options { background: Background::Clear, ..Options::default() };
    });
    let dir = tmp("outside");
    let file = dir.join("sq.png");
    std::fs::write(&file, mc_art_image::encode_png(&picture(64, 64))).unwrap();
    load_path(&file, fresh_job());
    assert!(zoom_view(0.5, 0.5, 0.5));
    wait_until("the zoomed-out render", || easel(|e| !e.rendering && e.opts.view.zoom == 0.5));
    let img = easel(|e| e.rendered.as_ref().unwrap().0.clone());
    assert_eq!((img.pixel(0, 0), img.pixel(31, 31)[3], img.pixel(16, 16)[3]), ([0, 0, 0, 0], 0, 255), "the picture sits in the middle, the rest is clear");
    // back to an opaque canvas: the view is held to the picture (what the Canvas button does)
    easel(|e| {
        e.opts.background = Background::White;
        e.opts.view = e.crop_frame().unwrap().clamp(e.opts.view);
    });
    assert_eq!(easel(|e| e.opts.view.zoom), 1.0);
}

#[test]
fn a_transparent_painting_draws_no_frame_and_no_blank_back() {
    use crate::entity_render::{painting_parts, PaintingParts};
    // opaque: the frame always; the blank back as the front while the picture is not here; the picture once it is
    assert_eq!(painting_parts(false, false), PaintingParts { frame: true, blank_front: true, picture: false });
    assert_eq!(painting_parts(false, true), PaintingParts { frame: true, blank_front: false, picture: true });
    // transparent: nothing but the picture - no sides, no back tile, not even the blank front while it downloads
    assert_eq!(painting_parts(true, false), PaintingParts { frame: false, blank_front: false, picture: false });
    assert_eq!(painting_parts(true, true), PaintingParts { frame: false, blank_front: false, picture: true });
}

// ---------------------------------------------------------------------------------------------------------------- ART-MANAGE M2: removal, restore, timeout, fallbacks

/// Feeds the events to the painting layer until there are none (a handled event may want a file, which answers with another).
fn drain(art: &mut ArtClient) {
    let mut out = Vec::new();
    loop {
        let events = art.take_events();
        if events.is_empty() {
            return;
        }
        for ev in events {
            on_event(art, &ev, &mut out);
        }
    }
}

fn say(art: &mut ArtClient, m: ToClient) {
    art.on_message(&m.encode().unwrap()).unwrap();
    drain(art);
}

fn set_fallback_mode(art: &mut ArtClient, mode: PaintingFallback) {
    say(art, ToClient::Hello(Hello { painting_fallback: mode, ..hello() }));
}

fn store_picture(art: &ArtClient, w: u32, h: u32, seed: u8) -> (Hash, String, Vec<u8>) {
    let png = mc_art_image::encode_png(&mc_art_image::render(&picture(40 + seed as u32, 30), (w, h), &Options::default()).unwrap());
    let hash = ch::sha256(&png);
    art.cache().put(&hash, Kind::Painting, &png).unwrap();
    (hash, ch::hex(&hash), png)
}

#[test]
fn a_pushed_removal_deletes_the_cached_copy_shows_the_fallback_and_a_restore_brings_the_picture_back() {
    let _g = turn();
    new_connection();
    let dir = tmp("revoke");
    let mut art = client(&dir);
    let (hash, hex, png) = store_picture(&art, 2, 2, 1);
    wanted(&mut art, hash);
    assert_eq!(front(&hex, 2, 2), Front::Loading, "not decoded yet");
    drain(&mut art);
    assert_eq!(front(&hex, 2, 2), Front::Picture(format!("ca:{hex}")));
    // the server removes it: the cache file is deleted, the picture is dropped
    say(&mut art, ToClient::Revoked(vec![(hash, None)]));
    assert!(!art.cache().has(&hash, Kind::Painting), "the cached copy is deleted");
    assert_eq!(front(&hex, 2, 2), Front::Canvas, "the default fallback is the blank canvas");
    assert!(texture_image(&hex).is_none() && texture_key(&hex).is_none());
    // the owner's fallback modes
    set_fallback_mode(&mut art, PaintingFallback::Placeholder);
    assert_eq!(front(&hex, 2, 2), Front::Overlay("ca:fb/q/2x2".into()));
    let q = texture_image("fb/q/2x2").expect("the placeholder");
    assert_eq!((q.width, q.height), (32, 32));
    let px = |x: usize, y: usize| q.rgba[(y * 32 + x) * 4 + 3];
    assert_eq!((px(0, 0), px(31, 31)), (0, 0), "transparent around the mark");
    assert!(q.rgba.chunks(4).any(|p| p[3] == 255), "and a mark in the middle");
    set_fallback_mode(&mut art, PaintingFallback::Vanilla);
    let (x, y, w, h) = vanilla_motive(&hash, 2, 2).expect("vanilla has 2x2 motives");
    assert_eq!(front(&hex, 2, 2), Front::Sheet { x, y, w: 32, h: 32 });
    assert!(mc_core::entity::MOTIVES.iter().any(|m| (m.1, m.2, m.3, m.4) == (w, h, x, y)));
    assert_eq!(front(&hex, 3, 1), Front::Canvas, "vanilla has no 3x1: the canvas");
    // an owner's picture, fetched ahead and cropped to the painting's shape
    let (img_hash, _, _) = store_picture(&art, 4, 2, 2);
    set_fallback_mode(&mut art, PaintingFallback::Image(img_hash));
    let tag = &ch::hex(&img_hash)[..8];
    assert_eq!(front(&hex, 2, 2), Front::Picture(format!("ca:fb/i/{tag}/2x2")));
    assert_eq!(front(&hex, 4, 1), Front::Picture(format!("ca:fb/i/{tag}/4x1")));
    let cropped = texture_image(&format!("fb/i/{tag}/4x1")).expect("the cropped picture");
    assert_eq!((cropped.width, cropped.height), (64, 16));
    assert!(texture_image("fb/i/zzzzzzzz/4x1").is_none() && texture_image("fb/i/x/0x1").is_none() && texture_image("fb/q/99x1").is_none());
    // a server that changes its mind: the next Hello changes what is shown
    set_fallback_mode(&mut art, PaintingFallback::Canvas);
    assert_eq!(front(&hex, 2, 2), Front::Canvas);
    // a painting that comes into view later, after the removal, shows the fallback too (asked once, answered Removed from the removed set)
    let late_hash = ch::sha256(b"late");
    say(&mut art, ToClient::Revoked(vec![(late_hash, None)]));
    wanted(&mut art, late_hash);
    drain(&mut art);
    assert_eq!(front(&ch::hex(&late_hash), 1, 1), Front::Canvas);
    // the restore: the picture is asked for again from the server and replaces the fallback when it arrives
    say(&mut art, ToClient::Restored(hash));
    assert_eq!(front(&hex, 2, 2), Front::Loading);
    assert!(art.is_wanted(&hash));
    assert_eq!(art.poll().len(), 1, "one Want");
    say(&mut art, ToClient::Chunk { hash, total: png.len() as u32, offset: 0, data: png.clone() });
    assert_eq!(front(&hex, 2, 2), Front::Picture(format!("ca:{hex}")));
    assert_eq!(art.cache().get(&hash, Kind::Painting).unwrap(), png);
    new_connection();
    assert_eq!(front(&hex, 2, 2), Front::Loading, "a new connection forgets all of it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_slow_download_shows_the_fallback_after_the_timeout_and_the_picture_replaces_it() {
    let _g = turn();
    new_connection();
    let dir = tmp("slow");
    let mut art = client(&dir);
    set_fallback_mode(&mut art, PaintingFallback::Placeholder);
    let png = mc_art_image::encode_png(&mc_art_image::render(&picture(40, 30), (1, 1), &Options::default()).unwrap());
    let hash = ch::sha256(&png);
    let hex = ch::hex(&hash);
    wanted(&mut art, hash);
    art.poll();
    assert_eq!(front(&hex, 1, 1), Front::Loading, "before the timeout: today's blank back");
    art.advance_clock(Duration::from_secs(19));
    art.poll();
    drain(&mut art);
    assert_eq!(front(&hex, 1, 1), Front::Loading);
    art.advance_clock(Duration::from_secs(2));
    art.poll();
    drain(&mut art);
    assert_eq!(front(&hex, 1, 1), Front::Overlay("ca:fb/q/1x1".into()), "the fallback after 20 s");
    assert!(art.is_wanted(&hash) && art.is_slow(&hash), "the download goes on");
    // a second painting of the same picture comes into view meanwhile: it shows the fallback at once (it is not a new want, so no new event)
    wanted(&mut art, hash);
    assert_eq!(front(&hex, 1, 1), Front::Overlay("ca:fb/q/1x1".into()));
    // it arrives: the real picture
    say(&mut art, ToClient::Chunk { hash, total: png.len() as u32, offset: 0, data: png });
    assert_eq!(front(&hex, 1, 1), Front::Picture(format!("ca:{hex}")));
    new_connection();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_removal_with_a_file_to_show_instead_shows_that_file_also_for_paintings_that_appear_later() {
    let _g = turn();
    new_connection();
    let dir = tmp("instead");
    let mut art = client(&dir);
    let (hash, hex, _) = store_picture(&art, 2, 1, 3);
    let (other, other_hex, _) = store_picture(&art, 2, 1, 4);
    wanted(&mut art, hash);
    drain(&mut art);
    say(&mut art, ToClient::Revoked(vec![(hash, Some(other))]));
    drain(&mut art);
    assert_eq!(front(&hex, 2, 1), Front::Picture(format!("ca:{other_hex}")), "the other file's picture");
    // a removal that names a file that is not there: the fallback, not a hole
    let missing = ch::sha256(b"not there");
    say(&mut art, ToClient::Revoked(vec![(hash, Some(missing))]));
    say(&mut art, ToClient::Missing(missing));
    assert_eq!(front(&hex, 2, 1), Front::Canvas);
    // a painting of a removed picture that was not in view when the removal came
    let later = ch::sha256(b"later");
    say(&mut art, ToClient::Revoked(vec![(later, Some(other))]));
    wanted(&mut art, later);
    drain(&mut art);
    assert_eq!(front(&ch::hex(&later), 2, 1), Front::Picture(format!("ca:{other_hex}")));
    // a restore puts the real file back
    say(&mut art, ToClient::Restored(later));
    assert_eq!(front(&ch::hex(&later), 2, 1), Front::Loading);
    new_connection();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_fallback_front_is_drawn_with_a_frame_even_for_a_transparent_painting() {
    use crate::entity_render::{painting_parts_for, PaintingParts};
    let p = |clear, f: &Front| painting_parts_for(clear, f);
    assert_eq!(p(false, &Front::Loading), PaintingParts { frame: true, blank_front: true, picture: false });
    assert_eq!(p(true, &Front::Loading), PaintingParts { frame: false, blank_front: false, picture: false }, "loading: as before");
    assert_eq!(p(true, &Front::Picture("ca:x".into())), PaintingParts { frame: false, blank_front: false, picture: true });
    // the fallbacks: a removed transparent painting stays findable
    assert_eq!(p(true, &Front::Canvas), PaintingParts { frame: true, blank_front: true, picture: false });
    assert_eq!(p(false, &Front::Overlay("ca:fb/q/1x1".into())), PaintingParts { frame: true, blank_front: true, picture: true });
    assert_eq!(p(true, &Front::Sheet { x: 0, y: 0, w: 16, h: 16 }), PaintingParts { frame: true, blank_front: false, picture: true });
}

#[test]
fn cropping_to_a_shape_keeps_the_middle_of_the_picture() {
    // a 4x2 picture: columns red, green, blue, white; cut to a square: the middle two columns
    let cols = [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]];
    let mut rgba = Vec::new();
    for _ in 0..2 {
        for c in cols {
            rgba.extend_from_slice(&c);
        }
    }
    let src = GlImage { width: 4, height: 2, rgba };
    let sq = cover_crop(&src, 2, 2);
    assert_eq!(sq.rgba[..8], [0, 255, 0, 255, 0, 0, 255, 255]);
    // the same shape: unchanged; a narrower shape keeps the middle
    assert_eq!(cover_crop(&src, 4, 2).rgba, src.rgba);
    let tall = cover_crop(&src, 1, 2);
    assert_eq!((tall.width, tall.height), (1, 2));
    // an empty-looking source never panics
    let _ = cover_crop(&GlImage { width: 0, height: 0, rgba: Vec::new() }, 2, 2);
}
