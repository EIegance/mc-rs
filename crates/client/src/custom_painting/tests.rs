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
    Hello { enabled: true, may_upload: true, max_px: 64, max_disc_secs: 360, max_painting_bytes: 1 << 20, max_disc_bytes: 12 << 20, quota_bytes: 64 << 20, used_bytes: 0, rate_kbps: 512 }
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
fn a_chosen_picture_is_rendered_uploaded_and_written() {
    let _g = turn();
    new_connection();
    easel_opened();
    easel(|e| e.hello = Some(hello()));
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
    assert_eq!(ToServer::decode(&out[0]), Ok(ToServer::WritePainting { window: 13, hash, w: 4, h: 3, title: "My Sunset".into() }));
    assert!(matches!(easel(|e| e.status.clone()), Status::Writing(_)));
    // the output slot shows our painting: done; a stranger's does not count
    let other = mc_core::custom_art::tag::PaintingTag { hash: "ab".repeat(32), w: 4, h: 3, title: String::new(), author: String::new() };
    easel_output(Some(&other.to_stack()));
    assert!(matches!(easel(|e| e.status.clone()), Status::Writing(_)));
    let ours = mc_core::custom_art::tag::PaintingTag { hash: ch::hex(&hash), w: 4, h: 3, title: "My Sunset".into(), author: "me".into() };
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
