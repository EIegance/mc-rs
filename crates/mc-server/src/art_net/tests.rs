//! Tests of the server's `MCRS|Art` (CUSTOM-ART A2): the registration, the upload (chunks, hash, quota, permissions, validation, dedup, resume, hostile input) and
//! the download (rate, resume, missing / removed files). The loop over a real socket is `tests/art_live.rs`.

use super::*;
use crate::art_validate::encode_png;
use crate::ServerPlayer;
use crate::art_fallback;
use mc_net::art_channel::{ToClient, ToServer};
use mc_net::Packet;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("mc_art_net_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PAINTING: Meta = Meta::Painting { w: 1, h: 1, px: 16 };

/// A 16x16 canonical PNG that differs by `seed`.
fn png(seed: u8) -> Vec<u8> {
    encode_png(16, 16, &(0..16 * 16 * 4).map(|i| ((i as u32 * 37 + seed as u32 * 11) % 251) as u8).collect::<Vec<u8>>())
}

/// A 64x64 PNG of noise (several kB, so it takes several chunks of a small size).
fn big_png(seed: u8) -> Vec<u8> {
    let mut x = seed as u32 + 1;
    let px: Vec<u8> = (0..64 * 64 * 4)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    encode_png(64, 64, &px)
}

fn begin_of(bytes: &[u8], meta: Meta) -> Begin {
    Begin { hash: ch::sha256(bytes), total: bytes.len() as u32, window: 13, meta, title: "Sunset".into() }
}

fn who(name: &str, conn: u32) -> Who<'_> {
    Who { conn, name, op: false }
}

fn state(dir: &Tmp, cfg: ArtConfig) -> ArtState {
    ArtState::open(&dir.0, cfg).unwrap()
}

fn only_result(v: Vec<ToClient>) -> (Code, u32) {
    match v.as_slice() {
        [ToClient::Result { code, offset, .. }] => (*code, *offset),
        other => panic!("one Result expected, got {other:?}"),
    }
}

/// Sends the whole file after a `Begin` that answered `Continue`, in pieces of `piece` bytes; returns the answers of the chunks.
fn send_all(a: &mut ArtState, w: &Who, bytes: &[u8], from: usize, piece: usize) -> Vec<ToClient> {
    let hash = ch::sha256(bytes);
    let mut out = Vec::new();
    let mut at = from;
    while at < bytes.len() {
        let end = (at + piece).min(bytes.len());
        out.extend(a.upload_chunk(w, hash, at as u32, &bytes[at..end], 10));
        at = end;
    }
    out
}

/// Runs the checks that are waiting until they are done.
fn finish(a: &mut ArtState) -> Vec<Finished> {
    let mut done = Vec::new();
    let t = Instant::now();
    while a.validating() > 0 {
        done.extend(a.poll_validations());
        assert!(t.elapsed().as_secs() < 30, "the check did not finish");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    done
}

fn upload(a: &mut ArtState, w: &Who, bytes: &[u8], meta: Meta) -> Code {
    let (code, offset) = only_result(a.begin(w, begin_of(bytes, meta), 1));
    if code != Code::Continue {
        return code;
    }
    let early = send_all(a, w, bytes, offset as usize, 7000);
    assert!(early.is_empty(), "no answer while the file is going well: {early:?}");
    let done = finish(a);
    assert_eq!(done.len(), 1);
    done[0].code
}

fn chunks_of(msgs: &[(u32, ToClient)], conn: u32) -> Vec<(u32, u32, Vec<u8>)> {
    msgs.iter()
        .filter_map(|(c, m)| match m {
            ToClient::Chunk { total, offset, data, .. } if *c == conn => Some((*total, *offset, data.clone())),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------- the Net layer

fn net(names: &[&str], art: Option<ArtState>) -> Net {
    let mut n = Net::new(3, 10, 0);
    n.net_mode = true;
    for (i, name) in names.iter().enumerate() {
        let mut p = ServerPlayer::new(1, 1, name.to_string(), 0);
        p.conn = i as u32 + 1;
        p.network_id = 100 + i as i32;
        n.players.push(p);
    }
    if let Some(a) = art {
        n.art = a;
    }
    n
}

/// The `MCRS|Art` messages in a player's outbox.
fn inbox(n: &mut Net, i: usize) -> Vec<ToClient> {
    let out = std::mem::take(&mut n.players[i].outbox);
    let mut r = mc_net::In::new(&out);
    let mut v = Vec::new();
    while let Ok(id) = r.byte() {
        assert_eq!(id as u8, 250, "only this channel is sent in these tests");
        let mut p = CustomPayload::default();
        p.read(&mut r).unwrap();
        assert_eq!(p.channel.to_string_lossy(), ch::CHANNEL);
        v.push(ToClient::decode(p.data.as_deref().unwrap()).unwrap());
    }
    v
}

fn say(n: &mut Net, i: usize, m: &ToServer) {
    // (packets audit 1125 S1: without `server-hardening` a short gap holds too: each message of a test is a person's, a few ticks after the last)
    if !n.hardening {
        n.ticks += 2;
    }
    n.art_message(i, Some(&m.encode().unwrap()));
}

/// A message in the tick as it is, whatever the gap (a flood).
fn say_now(n: &mut Net, i: usize, m: &ToServer) {
    n.art_message(i, Some(&m.encode().unwrap()));
}

fn register(n: &mut Net, i: usize) {
    n.art_register(i, Some(&ch::register_payload()));
}

fn tick_until_idle(n: &mut Net) {
    let t = Instant::now();
    loop {
        n.ticks += 1;
        n.art_tick();
        if n.art.validating() == 0 {
            return;
        }
        assert!(t.elapsed().as_secs() < 30, "the check did not finish");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn a_client_that_registers_gets_one_hello_with_its_rights_and_others_get_nothing() {
    let t = Tmp::new("hello");
    let mut n = net(&["Alice", "Bob", "Vanilla"], Some(state(&t, ArtConfig::default())));
    n.ops.insert(JString::from("bob"), ());
    register(&mut n, 0);
    register(&mut n, 0);
    n.art_register(1, Some(b"MC|Other\0MCRS|Art"));
    n.art_register(2, Some(b"MC|Other"));
    let a = inbox(&mut n, 0);
    assert_eq!(a.len(), 1, "one Hello per connection");
    let ToClient::Hello(h) = &a[0] else { panic!("a Hello") };
    assert_eq!((h.enabled, h.may_upload, h.max_px, h.max_disc_secs, h.quota_bytes, h.used_bytes, h.rate_kbps), (true, true, 64, 360, 160 << 20, 0, 512));
    let ToClient::Hello(hb) = &inbox(&mut n, 1)[0] else { panic!("a Hello") };
    assert_eq!(hb.quota_bytes, u64::MAX, "an operator has no quota");
    assert!(n.players[2].outbox.is_empty(), "a client that did not register gets nothing");
    // a message of a client that did not register is ignored
    say(&mut n, 2, &ToServer::Begin(begin_of(&png(1), PAINTING)));
    say(&mut n, 2, &ToServer::Want(vec![([1; 32], 0)]));
    assert!(n.players[2].outbox.is_empty());
}

#[test]
fn a_server_with_custom_art_off_says_so_and_serves_nothing() {
    let mut n = net(&["Alice"], None);
    register(&mut n, 0);
    assert_eq!(inbox(&mut n, 0), vec![ToClient::Hello(Hello::disabled())]);
    let p = png(1);
    say(&mut n, 0, &ToServer::Begin(begin_of(&p, PAINTING)));
    assert_eq!(only_result(inbox(&mut n, 0)), (Code::Disabled, 0));
    say(&mut n, 0, &ToServer::Chunk { hash: ch::sha256(&p), offset: 0, data: p.clone() });
    say(&mut n, 0, &ToServer::Want(vec![(ch::sha256(&p), 0)]));
    n.art_tick();
    assert!(n.players[0].outbox.is_empty());
}

#[test]
fn an_upload_over_the_connection_is_stored_by_hash_and_served_to_another_player() {
    let t = Tmp::new("roundtrip");
    let mut n = net(&["Alice", "Bob"], Some(state(&t, ArtConfig::default())));
    register(&mut n, 0);
    register(&mut n, 1);
    inbox(&mut n, 0);
    inbox(&mut n, 1);
    let bytes = big_png(1);
    assert!(bytes.len() > 10_000, "{}", bytes.len());
    let hash = ch::sha256(&bytes);
    let b = Begin { meta: Meta::Painting { w: 4, h: 4, px: 16 }, ..begin_of(&bytes, PAINTING) };
    say(&mut n, 0, &ToServer::Begin(b));
    assert_eq!(only_result(inbox(&mut n, 0)), (Code::Continue, 0));
    for (i, part) in bytes.chunks(4000).enumerate() {
        say(&mut n, 0, &ToServer::Chunk { hash, offset: (i * 4000) as u32, data: part.to_vec() });
    }
    assert!(inbox(&mut n, 0).is_empty(), "nothing is said until the check is done");
    tick_until_idle(&mut n);
    let a = inbox(&mut n, 0);
    assert_eq!(a.len(), 2, "{a:?}");
    assert_eq!(a[0], ToClient::Result { hash, code: Code::Ok, offset: 0 });
    let ToClient::Hello(h) = &a[1] else { panic!("the used space is sent again") };
    assert_eq!(h.used_bytes, bytes.len() as u64);
    // the file is in the world folder under its hash, and in the index
    let blob = art_store::blob_path(&t.0, &ch::hex(&hash), Kind::Painting).unwrap();
    assert_eq!(std::fs::read(&blob).unwrap(), bytes);
    let row = n.art.store().unwrap().row(&ch::hex(&hash)).unwrap();
    assert_eq!((row.uploader(), row.title.as_str(), row.bytes, row.state), ("Alice", "Sunset", bytes.len() as u64, State::Live));
    assert!(t.0.join("index.json").exists());
    // Bob asks for it, and for a file nobody has
    let nothing = ch::sha256(b"nothing");
    say(&mut n, 1, &ToServer::Want(vec![(hash, 0), (nothing, 0)]));
    let mut got = Vec::new();
    let mut missing = false;
    for _ in 0..40 {
        n.ticks += 1;
        n.art_tick();
        for m in inbox(&mut n, 1) {
            match m {
                ToClient::Chunk { hash: h, total, offset, data } => {
                    assert_eq!((h, total, offset as usize), (hash, bytes.len() as u32, got.len()));
                    got.extend(data);
                }
                ToClient::Missing(h) => {
                    assert_eq!(h, nothing);
                    missing = true;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        if got.len() == bytes.len() && missing {
            break;
        }
    }
    assert_eq!(got, bytes);
    assert!(missing);
    assert_eq!(ch::sha256(&got), hash);
    // the same file offered again by Bob is stored already: the answer is immediate and nothing is sent
    say(&mut n, 1, &ToServer::Begin(begin_of(&bytes, Meta::Painting { w: 4, h: 4, px: 16 })));
    assert_eq!(only_result(inbox(&mut n, 1)), (Code::Ok, 0));
    assert_eq!(n.art.store().unwrap().len(), 1, "no second copy");
}

// ---------------------------------------------------------------------------------------------------------------- uploads

#[test]
fn a_hash_mismatch_is_rejected_and_nothing_is_stored() {
    let t = Tmp::new("mismatch");
    let mut a = state(&t, ArtConfig::default());
    let good = png(1);
    let other = png(2);
    let w = who("Alice", 1);
    let b = Begin { total: other.len() as u32, ..begin_of(&good, PAINTING) };
    assert_eq!(only_result(a.begin(&w, b, 1)).0, Code::Continue);
    // (the hash is checked by the check thread, not on the tick: the answer comes with the finished checks)
    assert!(a.upload_chunk(&w, ch::sha256(&good), 0, &other, 1).is_empty());
    let done = finish(&mut a);
    assert_eq!((done.len(), done[0].code), (1, Code::Mismatch));
    assert_eq!(a.validating(), 0);
    assert_eq!(a.partials(), 0);
    assert!(a.store().unwrap().is_empty());
    assert!(!art_store::blob_path(&t.0, &ch::hex(&ch::sha256(&other)), Kind::Painting).unwrap().exists());
    assert!(!art_store::blob_path(&t.0, &ch::hex(&ch::sha256(&good)), Kind::Painting).unwrap().exists());
}

#[test]
fn a_file_that_is_not_what_it_says_is_refused_after_the_check() {
    let t = Tmp::new("invalid");
    let mut a = state(&t, ArtConfig::default());
    let w = who("Alice", 1);
    // right hash, but not a PNG; a PNG of the wrong size; an Ogg declared for a painting
    let text = b"this is plainly not an image, but its hash is what it says".to_vec();
    assert_eq!(upload(&mut a, &w, &text, PAINTING), Code::Invalid);
    let p = png(3);
    assert_eq!(upload(&mut a, &w, &p, Meta::Painting { w: 2, h: 1, px: 16 }), Code::Invalid, "16x16 declared as 32x16");
    let ogg = &crate::art_validate::sine_44100()[..];
    assert_eq!(upload(&mut a, &w, ogg, PAINTING), Code::Invalid);
    assert_eq!(upload(&mut a, &w, &p, Meta::Disc { seconds: 1, signal: 1 }), Code::Invalid, "a PNG declared as a disc");
    assert!(a.store().unwrap().is_empty());
    for bytes in [&text[..], &p[..], ogg] {
        for kind in [Kind::Painting, Kind::Disc] {
            assert!(!art_store::blob_path(&t.0, &ch::hex(&ch::sha256(bytes)), kind).unwrap().exists(), "no blob of a refused file");
        }
    }
    // the right declarations pass: the PNG and the Ogg
    assert_eq!(upload(&mut a, &w, &p, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &w, ogg, Meta::Disc { seconds: 1, signal: 9 }), Code::Ok);
    let row = a.store().unwrap().row(&ch::hex(&ch::sha256(ogg))).unwrap();
    assert_eq!(row.meta, Meta::Disc { seconds: 1, signal: 9 });
}

#[test]
fn the_quota_is_enforced_for_bytes_and_for_counts_and_operators_have_none() {
    let t = Tmp::new("quota");
    let (p1, p2, p3) = (png(1), png(2), png(3));
    let cfg = ArtConfig { painting_quota_bytes: (p1.len() + p2.len() + 200) as u64, max_paintings: 2, ..ArtConfig::default() };
    let mut a = state(&t, cfg);
    let alice = who("Alice", 1);
    assert_eq!(upload(&mut a, &alice, &p1, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &p2, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &p3, PAINTING), Code::Quota, "the count is full");
    assert_eq!(a.hello(&alice).used_bytes, (p1.len() + p2.len()) as u64);
    // another player has a quota of her own
    assert_eq!(upload(&mut a, &who("Bob", 2), &p3, PAINTING), Code::Ok);
    // an operator has none
    let op = Who { op: true, ..who("Carol", 3) };
    for seed in 10..14 {
        assert_eq!(upload(&mut a, &op, &png(seed), PAINTING), Code::Ok);
    }
    assert_eq!(a.hello(&op).quota_bytes, u64::MAX);
    // removing a file frees its space
    a.store_mut().unwrap().set_state(&ch::hex(&ch::sha256(&p1)), State::Removed).unwrap();
    assert_eq!(upload(&mut a, &alice, &png(20), PAINTING), Code::Ok);
    // the byte quota alone
    let t2 = Tmp::new("quota_bytes");
    let mut b = state(&t2, ArtConfig { painting_quota_bytes: 100, ..ArtConfig::default() });
    assert_eq!(upload(&mut b, &alice, &p1, PAINTING), Code::Quota);
    // discs have their own count
    let t3 = Tmp::new("quota_discs");
    let mut c = state(&t3, ArtConfig { max_discs: 0, ..ArtConfig::default() });
    let ogg = &crate::art_validate::sine_44100()[..];
    assert_eq!(upload(&mut c, &alice, ogg, Meta::Disc { seconds: 1, signal: 1 }), Code::Quota);
}

#[test]
fn who_may_upload_follows_the_setting() {
    let p = png(1);
    for (uploads, alice_op, want) in [(Uploads::Everyone, false, Code::Continue), (Uploads::Ops, false, Code::NotAllowed), (Uploads::Ops, true, Code::Continue), (Uploads::Nobody, true, Code::NotAllowed)] {
        let t = Tmp::new("who");
        let mut a = state(&t, ArtConfig { uploads, ..ArtConfig::default() });
        let w = Who { op: alice_op, ..who("Alice", 1) };
        assert_eq!(only_result(a.begin(&w, begin_of(&p, PAINTING), 1)).0, want, "{uploads:?} op {alice_op}");
        assert_eq!(a.hello(&w).may_upload, want == Code::Continue);
    }
    // downloads do not depend on it
    let t = Tmp::new("who_dl");
    let mut a = state(&t, ArtConfig::default());
    assert_eq!(upload(&mut a, &who("Alice", 1), &p, PAINTING), Code::Ok);
    a.cfg.uploads = Uploads::Nobody;
    a.register(2);
    a.want(2, &[(ch::sha256(&p), 0)]);
    assert_eq!(chunks_of(&a.poll_downloads(|_| true), 2).len(), 1);
}

#[test]
fn bad_declarations_and_hostile_chunks_are_refused_without_a_panic() {
    let t = Tmp::new("hostile");
    let mut a = state(&t, ArtConfig::default());
    let w = who("Alice", 1);
    let p = png(1);
    let begin = |f: &dyn Fn(&mut Begin)| {
        let mut b = begin_of(&p, PAINTING);
        f(&mut b);
        b
    };
    let cases: Vec<(Begin, Code)> = vec![
        (begin(&|b| b.total = 0), Code::Invalid),
        (begin(&|b| b.total = 2 << 20), Code::TooBig),
        (begin(&|b| b.meta = Meta::Painting { w: 5, h: 5, px: 16 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Painting { w: 2, h: 3, px: 16 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Painting { w: 1, h: 1, px: 8 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Painting { w: 1, h: 1, px: 128 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Painting { w: 0, h: 0, px: 16 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Disc { seconds: 0, signal: 1 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Disc { seconds: 361, signal: 1 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Disc { seconds: 30, signal: 0 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Disc { seconds: 30, signal: 16 }), Code::Invalid),
        (begin(&|b| b.meta = Meta::Disc { seconds: 30, signal: 5 }), Code::Continue),
    ];
    for (i, (b, want)) in cases.into_iter().enumerate() {
        assert_eq!(only_result(a.begin(&w, b, 1)).0, want, "case {i}");
    }
    assert_eq!(a.partials(), 1, "only the valid declaration left a partial upload");
    // a lower limit of the server
    a.cfg.max_px = 16;
    assert_eq!(only_result(a.begin(&who("Bob", 2), begin_of(&p, Meta::Painting { w: 1, h: 1, px: 32 }), 1)).0, Code::Invalid);
    // chunks: for an upload nobody began, for another file, past the declared total
    let hash = ch::sha256(&p);
    assert_eq!(only_result(a.upload_chunk(&who("Nobody", 9), hash, 0, &[1, 2, 3], 1)).0, Code::Invalid);
    assert_eq!(only_result(a.begin(&who("Bob", 2), begin_of(&p, PAINTING), 1)).0, Code::Continue);
    assert_eq!(only_result(a.upload_chunk(&who("Bob", 2), [7; 32], 0, &[1], 1)).0, Code::Invalid);
    assert_eq!(only_result(a.upload_chunk(&who("Bob", 2), hash, 0, &vec![0; p.len() + 1], 1)).0, Code::TooBig);
    assert_eq!(a.partials(), 1, "(Alice's remains; Bob's was dropped)");
    // a chunk out of order is answered with where the server is
    assert_eq!(only_result(a.begin(&who("Bob", 2), begin_of(&p, PAINTING), 1)).0, Code::Continue);
    assert!(a.upload_chunk(&who("Bob", 2), hash, 0, &p[..100], 1).is_empty());
    assert_eq!(only_result(a.upload_chunk(&who("Bob", 2), hash, 500, &p[100..200], 1)), (Code::Continue, 100));
    assert_eq!(only_result(a.upload_chunk(&who("Bob", 2), hash, 0, &p[..100], 1)), (Code::Continue, 100), "a repeated chunk too");
    assert!(a.upload_chunk(&who("Bob", 2), hash, 100, &[], 1).is_empty(), "an empty chunk is nothing");
    // wants: more than the queue holds, for a connection that did not register
    a.want(77, &[([1; 32], 0)]);
    a.register(5);
    let many: Vec<(Hash, u32)> = (0..16u8).flat_map(|r| (0..8u8).map(move |i| ([r * 8 + i; 32], 0))).collect();
    for c in many.chunks(16) {
        a.want(5, c);
    }
    // (packets audit 1125 S3: the answers of misses count against the per-tick budget: CHUNKS_PER_TICK a tick)
    let mut sent = Vec::new();
    for _ in 0..MAX_QUEUE {
        let tick = a.poll_downloads(|_| true);
        assert!(tick.len() <= CHUNKS_PER_TICK, "{} answers in one tick", tick.len());
        sent.extend(tick);
    }
    assert!(sent.iter().all(|(c, m)| *c == 5 && matches!(m, ToClient::Missing(_))));
    assert_eq!(sent.len(), MAX_QUEUE, "the queue holds {MAX_QUEUE}; the rest of the wants were dropped");
    a.housekeeping(1, &HashSet::new());
    assert!(!a.is_registered(5), "connections that left are forgotten");
}

#[test]
fn only_one_upload_is_checked_at_a_time_per_player_and_a_second_begin_is_busy() {
    let t = Tmp::new("busy");
    let mut a = state(&t, ArtConfig::default());
    let w = who("Alice", 1);
    let (p1, p2) = (big_png(1), png(2));
    let b1 = Begin { meta: Meta::Painting { w: 4, h: 4, px: 16 }, ..begin_of(&p1, PAINTING) };
    assert_eq!(only_result(a.begin(&w, b1, 1)).0, Code::Continue);
    send_all(&mut a, &w, &p1, 0, 30_000);
    // the check of the first runs on its own thread; the second Begin may come before it is done
    let r = a.begin(&w, begin_of(&p2, PAINTING), 1);
    let (code, _) = only_result(r);
    assert!(code == Code::Busy || code == Code::Continue, "{code:?}");
    finish(&mut a);
    assert_eq!(a.store().unwrap().len(), 1);
    // many players at once are held, up to a limit of partial uploads
    let mut full = state(&Tmp::new("busy_many"), ArtConfig::default());
    for i in 0..MAX_PARTIALS {
        let name = format!("P{i}");
        assert_eq!(only_result(full.begin(&who(&name, i as u32), begin_of(&png(i as u8), PAINTING), 1)).0, Code::Continue);
    }
    assert_eq!(only_result(full.begin(&who("Late", 99), begin_of(&png(200), PAINTING), 1)).0, Code::Busy);
    assert_eq!(only_result(full.begin(&who("P3", 3), begin_of(&png(250), PAINTING), 1)).0, Code::Continue, "a player already holding a partial may replace it");
}

#[test]
fn a_partial_upload_resumes_after_a_disconnect_and_expires_when_abandoned() {
    let t = Tmp::new("resume");
    let mut a = state(&t, ArtConfig::default());
    let bytes = big_png(5);
    let hash = ch::sha256(&bytes);
    let b = Begin { meta: Meta::Painting { w: 4, h: 4, px: 16 }, ..begin_of(&bytes, PAINTING) };
    let first = who("Alice", 1);
    a.register(1);
    assert_eq!(only_result(a.begin(&first, b.clone(), 10)), (Code::Continue, 0));
    assert!(a.upload_chunk(&first, hash, 0, &bytes[..5000], 11).is_empty());
    assert!(a.upload_chunk(&first, hash, 5000, &bytes[5000..9000], 12).is_empty());
    // the connection is lost: the client comes back on another connection and begins again
    a.housekeeping(20, &HashSet::new());
    assert_eq!(a.partials(), 1, "kept for the player");
    let second = who("alice", 2);
    assert_eq!(only_result(a.begin(&second, b.clone(), 30)), (Code::Continue, 9000), "(names compare without case)");
    assert!(send_all(&mut a, &second, &bytes, 9000, 8000).is_empty());
    let done = finish(&mut a);
    assert_eq!((done[0].code, done[0].hash), (Code::Ok, hash));
    assert_eq!(std::fs::read(art_store::blob_path(&t.0, &ch::hex(&hash), Kind::Painting).unwrap()).unwrap(), bytes);
    // an abandoned upload is dropped after its time
    let other = png(9);
    assert_eq!(only_result(a.begin(&who("Bob", 3), begin_of(&other, PAINTING), 100)).0, Code::Continue);
    a.housekeeping(100 + PARTIAL_TTL_TICKS - 1, &HashSet::new());
    assert_eq!(a.partials(), 1);
    a.housekeeping(100 + PARTIAL_TTL_TICKS, &HashSet::new());
    assert_eq!(a.partials(), 0);
    assert_eq!(only_result(a.upload_chunk(&who("Bob", 3), ch::sha256(&other), 0, &other, 100 + PARTIAL_TTL_TICKS)).0, Code::Invalid, "a late chunk of a dropped upload");
}

#[test]
fn a_removed_file_is_refused_for_upload_and_served_as_removed() {
    let t = Tmp::new("removed");
    let mut a = state(&t, ArtConfig::default());
    let p = png(4);
    let hash = ch::sha256(&p);
    assert_eq!(upload(&mut a, &who("Alice", 1), &p, PAINTING), Code::Ok);
    a.store_mut().unwrap().set_state(&ch::hex(&hash), State::Removed).unwrap();
    assert_eq!(only_result(a.begin(&who("Alice", 1), begin_of(&p, PAINTING), 1)).0, Code::NotAllowed);
    a.register(2);
    a.want(2, &[(hash, 0)]);
    assert_eq!(a.poll_downloads(|_| true), vec![(2, ToClient::Removed(hash))]);
    // the file stays on disk (items elsewhere may still point at it)
    assert!(art_store::blob_path(&t.0, &ch::hex(&hash), Kind::Painting).unwrap().exists());
    // a restart keeps it all
    drop(a);
    let b = state(&t, ArtConfig::default());
    assert_eq!(b.store().unwrap().row(&ch::hex(&hash)).unwrap().state, State::Removed);
}

// ---------------------------------------------------------------------------------------------------------------- downloads

#[test]
fn downloads_are_paced_by_the_rate_and_resume_from_an_offset() {
    let t = Tmp::new("rate");
    let mut a = state(&t, ArtConfig { rate_kbps: 64, ..ArtConfig::default() });
    let bytes = big_png(7);
    let big = {
        // a file of about 100 kB: eight noise images are too small for a pacing test, so the blob is written by hand
        let data: Vec<u8> = (0..100_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let hash = ch::hex(&ch::sha256(&data));
        art_store::write_blob(&t.0, &hash, Kind::Disc, &data).unwrap();
        a.store_mut().unwrap().add(art_store::Row::new(hash, Meta::Disc { seconds: 5, signal: 1 }, "Op", 1, 100_000, String::new())).unwrap();
        data
    };
    assert_eq!(upload(&mut a, &who("Alice", 1), &bytes, Meta::Painting { w: 4, h: 4, px: 16 }), Code::Ok);
    let hash = ch::sha256(&big);
    a.register(1);
    a.want(1, &[(hash, 0)]);
    let mut got = Vec::new();
    let mut per_tick = Vec::new();
    for _ in 0..80 {
        let msgs = a.poll_downloads(|_| true);
        let chunks = chunks_of(&msgs, 1);
        per_tick.push(chunks.len());
        for (total, offset, data) in chunks {
            assert_eq!((total, offset as usize), (100_000, got.len()));
            got.extend(data);
        }
        if got.len() == big.len() {
            break;
        }
    }
    assert_eq!(got, big);
    assert!(per_tick.iter().all(|n| *n <= 1), "64 kB/s is about one 30 kB chunk every ten ticks: {per_tick:?}");
    let ticks = per_tick.len();
    assert!((20..=45).contains(&ticks), "4 chunks of 30 kB at 3.2 kB per tick: {ticks} ticks");
    // a client that holds the first 60 000 bytes asks for the rest; an offset past the end starts over
    a.want(1, &[(hash, 60_000)]);
    let first = (0..40).find_map(|_| chunks_of(&a.poll_downloads(|_| true), 1).first().cloned());
    assert_eq!(first.expect("a chunk arrives").1, 60_000);
    let mut b = state(&Tmp::new("rate2"), ArtConfig::default());
    b.register(1);
    let tiny = png(1);
    assert_eq!(upload(&mut b, &who("Alice", 1), &tiny, PAINTING), Code::Ok);
    b.want(1, &[(ch::sha256(&tiny), 99_999)]);
    assert_eq!(chunks_of(&b.poll_downloads(|_| true), 1)[0].1, 0);
    // a client whose outbox is full is skipped this tick, and its credit does not pile up past two chunks
    b.want(1, &[(ch::sha256(&tiny), 0)]);
    for _ in 0..100 {
        assert!(b.poll_downloads(|_| false).is_empty());
    }
    assert_eq!(chunks_of(&b.poll_downloads(|_| true), 1).len(), 1);
}

#[test]
fn art_ticks_with_a_full_outbox_send_nothing_and_a_client_that_left_is_forgotten() {
    let t = Tmp::new("outbox");
    let mut n = net(&["Alice", "Bob"], Some(state(&t, ArtConfig::default())));
    register(&mut n, 0);
    register(&mut n, 1);
    inbox(&mut n, 0);
    inbox(&mut n, 1);
    let p = png(1);
    assert_eq!(upload(&mut n.art, &who("Alice", 1), &p, PAINTING), Code::Ok);
    say(&mut n, 1, &ToServer::Want(vec![(ch::sha256(&p), 0)]));
    n.players[1].outbox = vec![0; OUTBOX_LIMIT + 1];
    n.art_tick();
    assert_eq!(n.players[1].outbox.len(), OUTBOX_LIMIT + 1, "nothing added to a full outbox");
    n.players[1].outbox.clear();
    n.art_tick();
    assert!(matches!(inbox(&mut n, 1).as_slice(), [ToClient::Chunk { .. }]));
    // Bob leaves: his link goes at the next tick
    n.players[1].disconnected = true;
    n.art_tick();
    assert!(!n.art.is_registered(2) && n.art.is_registered(1));
}

#[test]
fn malformed_payloads_from_a_registered_client_are_ignored() {
    let t = Tmp::new("garbage");
    let mut n = net(&["Alice"], Some(state(&t, ArtConfig::default())));
    register(&mut n, 0);
    inbox(&mut n, 0);
    for junk in [vec![], vec![1], vec![ch::VERSION, 99], vec![ch::VERSION, 16, 1, 2, 3], vec![0xff; 40_000], vec![ch::VERSION, 18, 200]] {
        n.art_message(0, Some(&junk));
    }
    n.art_message(0, None);
    assert!(n.players[0].outbox.is_empty());
    assert_eq!(n.art.partials(), 0);
}

// ---------------------------------------------------------------------------------------------------------------- ART-MANAGE M1: owners, limits, bans, cap, trash

use crate::art_limits::KindLimit;

fn hex_of(bytes: &[u8]) -> String {
    ch::hex(&ch::sha256(bytes))
}

#[test]
fn the_same_file_uploaded_again_makes_the_second_player_a_charged_co_owner() {
    let t = Tmp::new("coowner");
    let mut a = state(&t, ArtConfig::default());
    let p = png(1);
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    assert_eq!(upload(&mut a, &alice, &p, PAINTING), Code::Ok);
    // Bob uploads the same bytes: answered Ok at once, nothing is sent, and the file is his too
    assert_eq!(only_result(a.begin(&bob, begin_of(&p, PAINTING), 1)), (Code::Ok, 0));
    let row = a.store().unwrap().row(&hex_of(&p)).unwrap();
    assert_eq!(row.owners, ["Alice", "Bob"]);
    assert_eq!(a.store().unwrap().usage("bob").bytes, p.len() as u64, "charged");
    assert_eq!(a.hello(&bob).used_bytes, p.len() as u64);
    assert_eq!(a.store().unwrap().total_bytes(), p.len() as u64, "stored once");
    // Alice again: nothing changes
    assert_eq!(only_result(a.begin(&alice, begin_of(&p, PAINTING), 1)).0, Code::Ok);
    assert_eq!(a.store().unwrap().row(&hex_of(&p)).unwrap().owners.len(), 2);
    // who may write it: the owners and an operator, nobody else
    let h = hex_of(&p);
    assert!(a.may_write(&h, "alice", false) && a.may_write(&h, "BOB", false) && !a.may_write(&h, "carol", false) && a.may_write(&h, "carol", true));
    assert!(!a.may_write(&hex_of(b"unknown"), "alice", false));

    // a co-owner's own limits apply: Bob's count is full, so he cannot claim it
    let t2 = Tmp::new("coowner_full");
    let mut b = state(&t2, ArtConfig { max_paintings: 1, ..ArtConfig::default() });
    assert_eq!(upload(&mut b, &alice, &p, PAINTING), Code::Ok);
    assert_eq!(upload(&mut b, &bob, &png(2), PAINTING), Code::Ok);
    assert_eq!(only_result(b.begin(&bob, begin_of(&p, PAINTING), 1)).0, Code::Quota);
    assert_eq!(b.store().unwrap().row(&hex_of(&p)).unwrap().owners, ["Alice"], "not added");

    // two players uploading the same new file at once: the second finds it stored when its last chunk arrives and co-owns it
    let t3 = Tmp::new("coowner_race");
    let mut c = state(&t3, ArtConfig::default());
    let q = png(5);
    assert_eq!(only_result(c.begin(&alice, begin_of(&q, PAINTING), 1)).0, Code::Continue);
    assert_eq!(only_result(c.begin(&bob, begin_of(&q, PAINTING), 1)).0, Code::Continue);
    assert!(send_all(&mut c, &alice, &q, 0, 7000).is_empty());
    assert_eq!(finish(&mut c).len(), 1);
    // (MEDIA audit 1115 #6: the hash is checked off the tick, the answer comes with the check)
    assert!(send_all(&mut c, &bob, &q, 0, 7000).is_empty());
    let done = finish(&mut c);
    assert_eq!((done.len(), done[0].code), (1, Code::Ok));
    assert_eq!(c.store().unwrap().row(&hex_of(&q)).unwrap().owners, ["Alice", "Bob"]);
}

#[test]
fn limits_count_per_kind_and_the_bytes_of_each_kind_are_separate() {
    let t = Tmp::new("kinds");
    let ogg = &crate::art_validate::sine_44100()[..];
    let disc = Meta::Disc { seconds: 1, signal: 1 };
    let cfg = ArtConfig { max_paintings: 1, max_discs: 1, ..ArtConfig::default() };
    let mut a = state(&t, cfg);
    let alice = who("Alice", 1);
    assert_eq!(upload(&mut a, &alice, &png(1), PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &png(2), PAINTING), Code::Quota, "paintings are full");
    assert_eq!(upload(&mut a, &alice, ogg, disc), Code::Ok, "the discs have their own count");
    assert_eq!(a.hello(&alice).used_bytes, (png(1).len() + ogg.len()) as u64);
    // bytes per kind: a painting quota that is too small leaves the disc quota alone
    let t2 = Tmp::new("kinds_bytes");
    let mut b = state(&t2, ArtConfig { painting_quota_bytes: 10, disc_quota_bytes: 1 << 20, ..ArtConfig::default() });
    assert_eq!(upload(&mut b, &alice, &png(1), PAINTING), Code::Quota);
    assert_eq!(upload(&mut b, &alice, ogg, disc), Code::Ok);
    // and the other way round
    let t3 = Tmp::new("kinds_bytes2");
    let mut c = state(&t3, ArtConfig { painting_quota_bytes: 1 << 20, disc_quota_bytes: 10, ..ArtConfig::default() });
    assert_eq!(upload(&mut c, &alice, ogg, disc), Code::Quota);
    assert_eq!(upload(&mut c, &alice, &png(1), PAINTING), Code::Ok);
    // the hello adds the two kinds for a client that shows one bar
    assert_eq!(c.hello(&alice).quota_bytes, (1 << 20) + 10);
}

#[test]
fn a_player_override_replaces_the_default_and_an_operator_is_unlimited_only_while_the_setting_says_so() {
    let t = Tmp::new("override");
    let cfg = ArtConfig { max_paintings: 1, ..ArtConfig::default() };
    let mut a = state(&t, cfg.clone());
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    assert_eq!(upload(&mut a, &alice, &png(1), PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &png(2), PAINTING), Code::Quota);
    // an override of 3 paintings for Alice (any spelling of her name); Bob keeps the default
    a.store_mut().unwrap().players_mut().edit("ALICE", |e| e.paintings = Some(KindLimit { count: Some(3), bytes: None })).unwrap();
    assert_eq!(upload(&mut a, &alice, &png(2), PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &png(3), PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &png(4), PAINTING), Code::Quota, "the override's count");
    assert_eq!(upload(&mut a, &bob, &png(5), PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &bob, &png(6), PAINTING), Code::Quota);
    // an unlimited override
    a.store_mut().unwrap().players_mut().edit("bob", |e| e.paintings = Some(KindLimit::UNLIMITED)).unwrap();
    for seed in 7..12 {
        assert_eq!(upload(&mut a, &bob, &png(seed), PAINTING), Code::Ok);
    }
    assert_eq!(a.hello(&bob).quota_bytes, u64::MAX, "unlimited paintings: no byte limit to show");
    // an override of 0 closes one kind for one player
    a.store_mut().unwrap().players_mut().edit("bob", |e| e.paintings = Some(KindLimit { count: Some(0), bytes: Some(0) })).unwrap();
    assert_eq!(upload(&mut a, &bob, &png(20), PAINTING), Code::Quota);
    // the override is removed again: the default is back
    a.store_mut().unwrap().players_mut().edit("bob", |e| e.paintings = None).unwrap();
    assert_eq!(a.limits("bob", false).0, KindLimit { count: Some(1), bytes: Some(32 << 20) });

    // operators: unlimited by default, limited when ca-ops-unlimited is off
    let op = Who { op: true, ..who("Carol", 3) };
    assert_eq!(a.limits("carol", true), (KindLimit::UNLIMITED, KindLimit::UNLIMITED));
    let t2 = Tmp::new("override_ops");
    let mut b = state(&t2, ArtConfig { ops_unlimited: false, ..cfg });
    assert_eq!(upload(&mut b, &op, &png(1), PAINTING), Code::Ok);
    assert_eq!(upload(&mut b, &op, &png(2), PAINTING), Code::Quota, "an operator under the limits");
    assert_ne!(b.hello(&op).quota_bytes, u64::MAX);
}

#[test]
fn an_upload_ban_refuses_every_upload_and_the_hello_says_so_until_it_is_lifted() {
    let t = Tmp::new("ban");
    let mut a = state(&t, ArtConfig::default());
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    let p = png(1);
    assert_eq!(upload(&mut a, &alice, &p, PAINTING), Code::Ok);
    a.store_mut().unwrap().players_mut().edit("bob", |e| e.uploads_off = true).unwrap();
    assert!(!a.hello(&bob).may_upload && a.hello(&alice).may_upload);
    assert_eq!(only_result(a.begin(&bob, begin_of(&png(2), PAINTING), 1)).0, Code::NotAllowed);
    assert_eq!(only_result(a.begin(&bob, begin_of(&p, PAINTING), 1)).0, Code::NotAllowed, "not even a claim of an existing file");
    assert_eq!(a.store().unwrap().row(&hex_of(&p)).unwrap().owners, ["Alice"]);
    // an operator is banned too
    let op = Who { op: true, ..who("Bob", 2) };
    assert_eq!(only_result(a.begin(&op, begin_of(&png(2), PAINTING), 1)).0, Code::NotAllowed);
    a.store_mut().unwrap().players_mut().edit("BOB", |e| e.uploads_off = false).unwrap();
    assert!(a.hello(&bob).may_upload);
    assert_eq!(only_result(a.begin(&bob, begin_of(&png(2), PAINTING), 1)).0, Code::Continue);
}

#[test]
fn the_global_cap_counts_every_file_once_and_stops_new_bytes_for_everybody_but_not_claims() {
    let t = Tmp::new("cap");
    let (p1, p2, p3) = (png(1), png(2), png(3));
    let cap = (p1.len() + p2.len() + 10) as u64;
    let mut a = state(&t, ArtConfig { total_bytes: cap, ..ArtConfig::default() });
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    assert_eq!(upload(&mut a, &alice, &p1, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &bob, &p2, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &bob, &p3, PAINTING), Code::ServerFull, "the store is full");
    let op = Who { op: true, ..who("Carol", 3) };
    assert_eq!(only_result(a.begin(&op, begin_of(&p3, PAINTING), 1)).0, Code::ServerFull, "operators are under the cap too");
    // a claim of a stored file adds no bytes
    assert_eq!(only_result(a.begin(&bob, begin_of(&p1, PAINTING), 1)).0, Code::Ok);
    assert_eq!(a.store().unwrap().total_bytes(), (p1.len() + p2.len()) as u64);
    // deleting frees room
    a.store_mut().unwrap().remove_owner(&hex_of(&p2), "bob", 1).unwrap();
    assert_eq!(upload(&mut a, &bob, &p3, PAINTING), Code::Ok);
}

#[test]
fn a_file_its_owners_deleted_comes_back_when_one_uploads_it_again_but_an_operators_removal_stays() {
    let t = Tmp::new("trash_net");
    let mut a = state(&t, ArtConfig::default());
    a.clock = Some(1_800_000_000);
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    let (p, q) = (png(1), png(2));
    assert_eq!(upload(&mut a, &alice, &p, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &alice, &q, PAINTING), Code::Ok);
    let now = a.now();
    // Alice deletes p (the last owner): trash
    assert!(matches!(a.store_mut().unwrap().remove_owner(&hex_of(&p), "alice", now), Ok(crate::art_store::OwnerRemoved::Trashed)));
    assert_eq!(a.store().unwrap().usage("alice").paintings, 1);
    // (a download of it is answered Removed meanwhile)
    a.register(9);
    a.want(9, &[(ch::sha256(&p), 0)]);
    assert_eq!(a.poll_downloads(|_| true), vec![(9, ToClient::Removed(ch::sha256(&p)))]);
    // Bob uploads the same bytes while it is in the trash: it comes back, owned by Alice and Bob
    assert_eq!(only_result(a.begin(&bob, begin_of(&p, PAINTING), 1)).0, Code::Ok);
    let row = a.store().unwrap().row(&hex_of(&p)).unwrap();
    assert_eq!((row.state, row.owners.as_slice()), (State::Live, ["Alice".to_string(), "Bob".to_string()].as_slice()));
    assert!(art_store::blob_path(&t.0, &hex_of(&p), Kind::Painting).unwrap().exists());
    // an operator's removal: refused, the owners cannot undo it by uploading
    assert!(a.store_mut().unwrap().trash(&hex_of(&q), art_store::BY_OPERATOR, now).unwrap());
    assert_eq!(only_result(a.begin(&alice, begin_of(&q, PAINTING), 1)).0, Code::NotAllowed);
    assert_eq!(a.store().unwrap().row(&hex_of(&q)).unwrap().state, State::Removed);
    // after the purge the file is simply new again
    a.clock = Some(now + 30 * 86_400);
    assert!(a.purge_expired());
    assert!(a.store().unwrap().row(&hex_of(&q)).is_none());
    assert_eq!(only_result(a.begin(&alice, begin_of(&q, PAINTING), 1)).0, Code::Continue);
}

#[test]
fn the_trash_is_purged_at_open_and_every_hour_by_the_tick_on_a_fake_clock() {
    let t = Tmp::new("trash_clock");
    let mut a = state(&t, ArtConfig::default());
    let p = png(1);
    assert_eq!(upload(&mut a, &who("Alice", 1), &p, PAINTING), Code::Ok);
    let removed_at = a.now();
    a.store_mut().unwrap().trash(&hex_of(&p), "Alice", removed_at).unwrap();
    // 29 days later: still there
    a.clock = Some(removed_at + 29 * 86_400);
    assert!(!a.purge_expired());
    drop(a);
    let mut b = state(&t, ArtConfig::default());
    assert!(b.store().unwrap().row(&hex_of(&p)).is_some());
    // the world's own tick purges it once the days are over (at the tick of the hour)
    b.clock = Some(removed_at + 31 * 86_400);
    let mut n = net(&["Alice"], Some(b));
    n.ticks = PURGE_EVERY_TICKS - 1;
    n.art_tick();
    assert!(n.art.store().unwrap().row(&hex_of(&p)).is_some(), "not at this tick");
    n.ticks = PURGE_EVERY_TICKS;
    n.art_tick();
    assert!(n.art.store().unwrap().row(&hex_of(&p)).is_none());
    // ca-trash-days = 0: a delete is final at the next purge
    let t2 = Tmp::new("trash_zero");
    let mut z = state(&t2, ArtConfig { trash_days: 0, ..ArtConfig::default() });
    assert_eq!(upload(&mut z, &who("Alice", 1), &p, PAINTING), Code::Ok);
    let now = z.now();
    z.store_mut().unwrap().trash(&hex_of(&p), "Alice", now).unwrap();
    assert!(z.purge_expired());
    assert!(z.store().unwrap().is_empty());
}

#[test]
fn reload_applies_new_settings_and_a_changed_player_table_and_a_broken_table_changes_nothing() {
    let t = Tmp::new("reload");
    let mut a = state(&t, ArtConfig::default());
    assert!(a.hello(&who("Eve", 1)).may_upload);
    std::fs::write(t.0.join("players.json"), r#"{"version":1,"players":{"Eve":{"uploads_off":true,"note":"x","discs":{"count":2,"mb":null}}}}"#).unwrap();
    a.reload(ArtConfig { max_paintings: 7, ..ArtConfig::default() }).unwrap();
    assert_eq!(a.cfg.max_paintings, 7);
    assert!(!a.hello(&who("eve", 1)).may_upload);
    assert_eq!(a.limits("EVE", false).1, KindLimit { count: Some(2), bytes: None });
    // a broken file: an error, the old table and settings stay
    std::fs::write(t.0.join("players.json"), "{{{").unwrap();
    assert!(a.reload(ArtConfig { max_paintings: 9, ..ArtConfig::default() }).is_err());
    assert_eq!(a.cfg.max_paintings, 7);
    assert!(!a.hello(&who("eve", 1)).may_upload, "still banned");
    // a disabled state has nothing to reload
    assert!(ArtState::disabled().reload(ArtConfig::default()).is_ok());
}

// ---------------------------------------------------------------------------------------------------------------- ART-MANAGE M2: pushed removals, fallbacks, codes

fn run(a: &mut ArtState, line: &str) -> Result<crate::art_admin::Outcome, String> {
    let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    a.command(&args, &|_| false)
}

/// Stores a file of `bytes` (a blob on disk) owned by `owner`, without the upload check.
fn put(a: &mut ArtState, bytes: &[u8], meta: Meta, owner: &str) -> String {
    let hex = hex_of(bytes);
    let dir = a.store().unwrap().dir().to_path_buf();
    art_store::write_blob(&dir, &hex, meta.kind(), bytes).unwrap();
    a.store_mut().unwrap().add(Row::new(hex.clone(), meta, owner, 1_000, bytes.len() as u64, "t".into())).unwrap();
    hex
}

fn tick(n: &mut Net) {
    n.ticks += 1;
    n.art_tick();
}

#[test]
fn a_removal_and_a_restore_are_pushed_to_every_registered_client() {
    let t = Tmp::new("push");
    let mut a = state(&t, ArtConfig::default());
    let p = png(1);
    assert_eq!(upload(&mut a, &who("Alice", 1), &p, PAINTING), Code::Ok);
    let hash = ch::sha256(&p);
    let mut n = net(&["Alice", "Bob", "Vanilla"], Some(a));
    register(&mut n, 0);
    register(&mut n, 1);
    n.art_register(2, Some(b"MC|Other"));
    for i in 0..3 {
        inbox(&mut n, i);
    }
    // the operator removes it: both Rust clients are told (the one that never registered is not)
    run(&mut n.art, &format!("delete {}", ch::hex(&hash))).unwrap();
    assert!(n.players[0].outbox.is_empty(), "nothing goes out before the tick");
    tick(&mut n);
    assert_eq!(inbox(&mut n, 0), vec![ToClient::Revoked(vec![(hash, None)])]);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Revoked(vec![(hash, None)])]);
    assert!(n.players[2].outbox.is_empty());
    tick(&mut n);
    assert!(n.players[0].outbox.is_empty(), "once");
    // the last owner's own delete is a removal too; a co-owner's is not
    run(&mut n.art, &format!("restore {}", ch::hex(&hash))).unwrap();
    tick(&mut n);
    assert_eq!(inbox(&mut n, 0), vec![ToClient::Restored(hash)]);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Restored(hash)]);
    run(&mut n.art, &format!("delete {} Bob", ch::hex(&hash))).unwrap_err();
    run(&mut n.art, &format!("delete {} Alice", ch::hex(&hash))).unwrap();
    tick(&mut n);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Revoked(vec![(hash, None)])], "the last owner deleted it: removed for everybody");
    // a re-upload of the bytes by its former owner brings it back from the trash, and tells everybody
    let alice = who("Alice", 1);
    assert_eq!(only_result(n.art.begin(&alice, begin_of(&p, PAINTING), 1)).0, Code::Ok);
    tick(&mut n);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Restored(hash)]);
    // a co-owner leaving a shared file removes nothing
    assert_eq!(only_result(n.art.begin(&who("Bob", 2), begin_of(&p, PAINTING), 1)).0, Code::Ok);
    run(&mut n.art, &format!("delete {} Bob", ch::hex(&hash))).unwrap();
    tick(&mut n);
    assert!(n.players[1].outbox.is_empty());
    // a purge sends nothing: the files were revoked when they were removed
    run(&mut n.art, &format!("delete {}", ch::hex(&hash))).unwrap();
    tick(&mut n);
    inbox(&mut n, 1);
    run(&mut n.art, "purge all").unwrap();
    tick(&mut n);
    assert!(n.players[1].outbox.is_empty());
}

#[test]
fn a_client_that_joins_later_is_told_every_removed_file_in_pages() {
    let t = Tmp::new("revoked_join");
    let mut a = state(&t, ArtConfig::default());
    let kept = put(&mut a, b"kept", PAINTING, "alice");
    let mut gone = Vec::new();
    for i in 0..(ch::MAX_REVOKED + 6) {
        let hex = put(&mut a, format!("gone {i}").as_bytes(), PAINTING, "alice");
        a.store_mut().unwrap().trash(&hex, art_store::BY_OPERATOR, 2_000 + i as u64).unwrap();
        gone.push(ch::unhex(&hex).unwrap());
    }
    let mut n = net(&["Alice"], Some(a));
    register(&mut n, 0);
    let msgs = inbox(&mut n, 0);
    assert!(matches!(msgs[0], ToClient::Hello(_)));
    let pages: Vec<&Vec<(Hash, Option<Hash>)>> = msgs[1..].iter().map(|m| if let ToClient::Revoked(l) = m { l } else { panic!("a Revoked page: {m:?}") }).collect();
    assert_eq!(pages.iter().map(|p| p.len()).collect::<Vec<_>>(), vec![ch::MAX_REVOKED, 6]);
    let told: HashSet<Hash> = pages.iter().flat_map(|p| p.iter().map(|(h, _)| *h)).collect();
    assert_eq!(told, gone.iter().copied().collect::<HashSet<_>>());
    assert!(!told.contains(&ch::unhex(&kept).unwrap()), "a live file is not revoked");
    // nothing removed: just the Hello
    let t2 = Tmp::new("revoked_none");
    let mut m = net(&["Alice"], Some(state(&t2, ArtConfig::default())));
    register(&mut m, 0);
    assert_eq!(inbox(&mut m, 0).len(), 1);
}

#[test]
fn the_hello_carries_the_timeout_and_the_fallbacks_and_a_change_reaches_everybody() {
    let t = Tmp::new("fallbacks");
    let cfg = ArtConfig { fetch_timeout_secs: 7, fallback_painting: PaintingFallback::Placeholder, fallback_disc: DiscFallback::Record(1), ..ArtConfig::default() };
    let mut a = state(&t, cfg.clone());
    let img = put(&mut a, b"an image", PAINTING, "#server");
    let snd = put(&mut a, b"a sound", Meta::Disc { seconds: 5, signal: 3 }, "#server");
    let h = a.hello(&who("Alice", 1));
    assert_eq!((h.fetch_timeout_secs, h.painting_fallback, h.disc_fallback), (7, PaintingFallback::Placeholder, DiscFallback::Record(1)));
    assert_eq!(run(&mut a, "fallback").unwrap().lines, vec!["[art] fallback painting=placeholder disc=record disc_record=cat".to_string()]);
    // the commands: a mode, an image, a record, a sound; each saved and sent to everybody
    let mut n = net(&["Alice", "Bob"], Some(a));
    register(&mut n, 0);
    register(&mut n, 1);
    inbox(&mut n, 0);
    inbox(&mut n, 1);
    assert!(run(&mut n.art, "fallback painting vanilla").unwrap().changed);
    tick(&mut n);
    for i in 0..2 {
        let ToClient::Hello(h) = &inbox(&mut n, i)[0] else { panic!("a Hello") };
        assert_eq!((h.painting_fallback, h.disc_fallback), (PaintingFallback::Vanilla, DiscFallback::Record(1)));
    }
    tick(&mut n);
    assert!(n.players[0].outbox.is_empty(), "sent once");
    assert_eq!(run(&mut n.art, &format!("fallback painting image {}", &img[..10])).unwrap().lines, vec![format!("[art] fallback kind=painting mode=image hash={img}")]);
    assert_eq!(run(&mut n.art, &format!("fallback disc sound {snd}")).unwrap().lines, vec![format!("[art] fallback kind=disc mode=sound hash={snd}")]);
    tick(&mut n);
    let ToClient::Hello(h) = &inbox(&mut n, 0)[0] else { panic!("a Hello") };
    assert_eq!((h.painting_fallback, h.disc_fallback), (PaintingFallback::Image(ch::unhex(&img).unwrap()), DiscFallback::Sound(ch::unhex(&snd).unwrap())));
    // refused: a disc where a painting is wanted, an unknown record, a trashed file, junk
    assert!(run(&mut n.art, &format!("fallback painting image {snd}")).is_err());
    assert!(run(&mut n.art, &format!("fallback disc sound {img}")).is_err());
    assert!(run(&mut n.art, "fallback disc record nonsense").is_err());
    assert!(run(&mut n.art, "fallback painting purple").is_err());
    n.art.store_mut().unwrap().trash(&img, art_store::BY_OPERATOR, 5).unwrap();
    assert!(run(&mut n.art, &format!("fallback painting image {img}")).is_err(), "a removed file cannot be the fallback");
    // saved in the world: a restart keeps it; "default" drops the override
    let dir = t.0.clone();
    drop(n);
    let mut b = ArtState::open(&dir, cfg).unwrap();
    assert_eq!((b.painting_fallback(), b.disc_fallback()), (PaintingFallback::Image(ch::unhex(&img).unwrap()), DiscFallback::Sound(ch::unhex(&snd).unwrap())));
    run(&mut b, "fallback painting default").unwrap();
    run(&mut b, "fallback disc record 13").unwrap();
    assert_eq!((b.painting_fallback(), b.disc_fallback()), (PaintingFallback::Placeholder, DiscFallback::Record(0)), "the setting's default again; record 13 is index 0");
    run(&mut b, "fallback disc default").unwrap();
    assert_eq!(b.disc_fallback(), DiscFallback::Record(1));
    assert!(!art_fallback::Fallbacks::path(&dir).exists(), "no override left: no file");
    // a broken file is reported by `art reload`, changes nothing and is not overwritten
    std::fs::write(art_fallback::Fallbacks::path(&dir), "{ nope").unwrap();
    assert!(b.reload(ArtConfig::default()).is_err());
    assert_eq!(b.cfg.fetch_timeout_secs, 7, "the settings were not replaced either");
    assert_eq!(std::fs::read_to_string(art_fallback::Fallbacks::path(&dir)).unwrap(), "{ nope");
}

#[test]
fn a_full_store_answers_server_full_over_the_wire_and_a_full_player_answers_quota() {
    let t = Tmp::new("server_full_wire");
    let p = png(1);
    let a = state(&t, ArtConfig { total_bytes: 10, ..ArtConfig::default() });
    let mut n = net(&["Alice"], Some(a));
    register(&mut n, 0);
    inbox(&mut n, 0);
    say(&mut n, 0, &ToServer::Begin(begin_of(&p, PAINTING)));
    assert_eq!(only_result(inbox(&mut n, 0)), (Code::ServerFull, 0));
    assert_eq!(Code::ServerFull as u8, 10);
    // a player over their own limit is told Quota, not that the server is full
    let t2 = Tmp::new("quota_wire");
    let b = state(&t2, ArtConfig { max_paintings: 1, ..ArtConfig::default() });
    let mut m = net(&["Alice"], Some(b));
    register(&mut m, 0);
    inbox(&mut m, 0);
    let (first, second) = (png(2), png(3));
    say(&mut m, 0, &ToServer::Begin(begin_of(&first, PAINTING)));
    assert_eq!(only_result(inbox(&mut m, 0)), (Code::Continue, 0));
    say(&mut m, 0, &ToServer::Chunk { hash: ch::sha256(&first), offset: 0, data: first.clone() });
    tick_until_idle(&mut m);
    assert_eq!(only_result(inbox(&mut m, 0).into_iter().filter(|x| matches!(x, ToClient::Result { .. })).collect()).0, Code::Ok);
    say(&mut m, 0, &ToServer::Begin(begin_of(&second, PAINTING)));
    assert_eq!(only_result(inbox(&mut m, 0)), (Code::Quota, 0));
}

#[test]
fn art_instead_names_a_stand_in_of_the_same_kind_and_size_and_tells_the_clients() {
    let t = Tmp::new("instead");
    let mut a = state(&t, ArtConfig::default());
    let one = put(&mut a, b"one", PAINTING, "alice");
    let two = put(&mut a, b"two", PAINTING, "bob");
    let big = put(&mut a, b"big", Meta::Painting { w: 2, h: 2, px: 32 }, "bob");
    let snd = put(&mut a, b"snd", Meta::Disc { seconds: 5, signal: 3 }, "bob");
    assert_eq!(run(&mut a, &format!("instead {one} {two}")).unwrap().lines, vec![format!("[art] instead hash={one} other={two}")]);
    assert_eq!(a.store().unwrap().row(&one).unwrap().instead.as_deref(), Some(two.as_str()));
    assert!(run(&mut a, &format!("instead {one} {big}")).is_err(), "another size");
    assert!(run(&mut a, &format!("instead {one} {snd}")).is_err(), "another kind");
    assert!(run(&mut a, &format!("instead {one} {one}")).is_err(), "itself");
    // on a removed file the clients are told again
    run(&mut a, &format!("delete {one}")).unwrap();
    a.take_pushes();
    assert!(run(&mut a, &format!("instead {one} none")).unwrap().changed);
    assert_eq!(a.take_pushes(), vec![ToClient::Revoked(vec![(ch::unhex(&one).unwrap(), None)])]);
    assert_eq!(a.store().unwrap().row(&one).unwrap().instead, None);
    // and it survives a reopen
    run(&mut a, &format!("instead {one} {two}")).unwrap();
    drop(a);
    assert_eq!(state(&t, ArtConfig::default()).store().unwrap().row(&one).unwrap().instead.as_deref(), Some(two.as_str()));
}

// ---------------------------------------------------------------------------------------------------------------- ART-MANAGE M3: "My Art"

/// The rows of every `MyList` page in `msgs` (the last page ends the list), and how many pages there were.
fn rows_of(msgs: &[ToClient]) -> (Vec<ch::MyRow>, usize) {
    let pages: Vec<(bool, &Vec<ch::MyRow>)> = msgs.iter().filter_map(|m| if let ToClient::MyList { more, rows } = m { Some((*more, rows)) } else { None }).collect();
    for (i, (more, _)) in pages.iter().enumerate() {
        assert_eq!(*more, i + 1 < pages.len(), "`more` says another page follows");
    }
    (pages.iter().flat_map(|(_, r)| r.iter().cloned()).collect(), pages.len())
}

fn hello_of(msgs: &[ToClient]) -> Hello {
    msgs.iter().rev().find_map(|m| if let ToClient::Hello(h) = m { Some(*h) } else { None }).expect("a Hello")
}

fn result_of(msgs: &[ToClient]) -> (Hash, bool, Code) {
    msgs.iter().find_map(|m| if let ToClient::MineResult { hash, restore, code } = m { Some((*hash, *restore, *code)) } else { None }).expect("a MineResult")
}

fn trash_exists(n: &Net, hex: &str) -> bool {
    art_store::trash_path(n.art.store().unwrap().dir(), hex, Kind::Painting).is_some_and(|p| p.exists())
}

/// The art messages of a player's outbox, skipping the chat packets.
fn inbox_channel_only(n: &mut Net, i: usize) -> Vec<ToClient> {
    let out = std::mem::take(&mut n.players[i].outbox);
    let mut r = mc_net::In::new(&out);
    let mut v = Vec::new();
    while let Ok(id) = r.byte() {
        match id as u8 {
            250 => {
                let mut p = CustomPayload::default();
                p.read(&mut r).unwrap();
                v.push(ToClient::decode(p.data.as_deref().unwrap()).unwrap());
            }
            3 => {
                let mut c = mc_net::packets_gen::ChatMessage { message: JString::from(""), system: true };
                c.read(&mut r).unwrap();
            }
            other => panic!("unexpected packet {other}"),
        }
    }
    v
}

#[test]
fn the_list_request_returns_only_the_requesters_files_newest_first_and_the_trash_they_may_restore() {
    let t = Tmp::new("mylist");
    let mut a = state(&t, ArtConfig::default());
    a.clock = Some(5_000_000);
    let mine_old = put(&mut a, b"a1", PAINTING, "Alice");
    let mut disc = Row::new(hex_of(b"a2"), Meta::Disc { seconds: 40, signal: 5 }, "Alice", 2_000, 2, "Song".into());
    disc.owners = vec!["Alice".into(), "Bob".into()];
    art_store::write_blob(a.store().unwrap().dir(), &disc.hash, Kind::Disc, b"a2").unwrap();
    a.store_mut().unwrap().add(disc).unwrap();
    let bobs = put(&mut a, b"b1", PAINTING, "Bob");
    let removed_by_op = put(&mut a, b"a3", PAINTING, "Alice");
    run(&mut a, &format!("delete {removed_by_op}")).unwrap();
    let own_trash = put(&mut a, b"a4", PAINTING, "Alice");
    run(&mut a, &format!("delete {own_trash} Alice")).unwrap();
    let mut n = net(&["Alice", "Bob", "Carol"], Some(a));
    for i in 0..3 {
        register(&mut n, i);
        inbox(&mut n, i);
    }
    say(&mut n, 0, &ToServer::ListMine);
    let (rows, pages) = rows_of(&inbox(&mut n, 0));
    assert_eq!(pages, 1);
    let hashes: Vec<String> = rows.iter().map(|r| ch::hex(&r.hash)).collect();
    assert_eq!(hashes, vec![hex_of(b"a2"), mine_old.clone(), own_trash.clone()], "live ones newest first, then her own trash; Bob's file and the operator's removal are not named");
    assert!(rows[0].shared && !rows[1].shared && !rows[0].trashed && rows[2].trashed);
    assert_eq!(rows[2].days_left, 30, "deleted just now: the full trash time");
    assert_eq!((rows[0].title.as_str(), rows[0].bytes, rows[0].uses), ("Song", 2, ch::USES_UNKNOWN));
    // Bob sees his own and the shared one; Carol has none: one empty page
    say(&mut n, 1, &ToServer::ListMine);
    let bob: Vec<String> = rows_of(&inbox(&mut n, 1)).0.iter().map(|r| ch::hex(&r.hash)).collect();
    assert_eq!(bob, vec![hex_of(b"a2"), bobs]);
    say(&mut n, 2, &ToServer::ListMine);
    assert_eq!(inbox(&mut n, 2), vec![ToClient::MyList { more: false, rows: Vec::new() }]);
    // a client that never registered is not answered
    let mut v = net(&["Vanilla"], Some(state(&Tmp::new("mylist_v"), ArtConfig::default())));
    say(&mut v, 0, &ToServer::ListMine);
    assert!(v.players[0].outbox.is_empty());
    // the days left count down on the clock
    n.art.clock = Some(5_000_000 + 10 * art_store::DAY_SECS + 1);
    say(&mut n, 0, &ToServer::ListMine);
    assert_eq!(rows_of(&inbox(&mut n, 0)).0[2].days_left, 20);
}

#[test]
fn a_long_list_comes_in_pages_of_a_hundred() {
    let t = Tmp::new("mylist_pages");
    let mut a = state(&t, ArtConfig { max_paintings: 500, ..ArtConfig::default() });
    for i in 0..230u32 {
        put(&mut a, format!("file {i}").as_bytes(), PAINTING, "Alice");
    }
    let mut n = net(&["Alice"], Some(a));
    register(&mut n, 0);
    inbox(&mut n, 0);
    say(&mut n, 0, &ToServer::ListMine);
    let msgs = inbox(&mut n, 0);
    let sizes: Vec<(bool, usize)> = msgs.iter().map(|m| if let ToClient::MyList { more, rows } = m { (*more, rows.len()) } else { panic!("{m:?}") }).collect();
    assert_eq!(sizes, vec![(true, 100), (true, 100), (false, 30)]);
}

#[test]
fn the_hello_carries_the_usage_per_kind_against_the_limits_and_the_store_against_its_cap() {
    let t = Tmp::new("usage");
    let mut a = state(&t, ArtConfig { max_paintings: 7, painting_quota_bytes: 5 << 20, max_discs: 2, disc_quota_bytes: 9 << 20, total_bytes: 100 << 20, trash_days: 12, ..ArtConfig::default() });
    put(&mut a, b"p1", PAINTING, "Alice");
    put(&mut a, b"p2", PAINTING, "Alice");
    put(&mut a, b"d1", Meta::Disc { seconds: 9, signal: 1 }, "Alice");
    put(&mut a, b"x", PAINTING, "Bob");
    let alice = Who { conn: 1, name: "Alice", op: false };
    let u = a.hello(&alice).usage;
    assert_eq!((u.paintings.count, u.paintings.count_limit(), u.paintings.bytes, u.paintings.bytes_limit()), (2, Some(7), 4, Some(5 << 20)));
    assert_eq!((u.discs.count, u.discs.count_limit(), u.discs.bytes, u.discs.bytes_limit()), (1, Some(2), 2, Some(9 << 20)));
    assert_eq!((u.store_bytes, u.store_cap, u.trash_days), (7, 100 << 20, 12));
    // an operator has no limit of their own (the cap stays)
    let boss = Who { conn: 2, name: "Boss", op: true };
    let u = a.hello(&boss).usage;
    assert_eq!((u.paintings.count_limit(), u.paintings.bytes_limit(), u.discs.count_limit(), u.discs.bytes_limit(), u.store_cap), (None, None, None, None, 100 << 20));
    // a server with Custom Art off sends no usage
    assert_eq!(ArtState::disabled().hello(&alice).usage, ch::ArtUsage::default());
}

#[test]
fn delete_and_restore_round_trip_through_the_wire_and_keep_the_bars_and_the_other_clients_right() {
    let t = Tmp::new("mine_roundtrip");
    let mut a = state(&t, ArtConfig::default());
    a.clock = Some(9_000);
    let p = put(&mut a, b"mine", PAINTING, "Alice");
    let hash = ch::unhex(&p).unwrap();
    let mut n = net(&["Alice", "Bob"], Some(a));
    register(&mut n, 0);
    register(&mut n, 1);
    inbox(&mut n, 0);
    inbox(&mut n, 1);
    // delete: Ok, the list now shows it in the trash, the Hello says she keeps nothing, and Bob's client is told to drop it
    say(&mut n, 0, &ToServer::DeleteMine(hash));
    let msgs = inbox(&mut n, 0);
    assert_eq!(result_of(&msgs), (hash, false, Code::Ok));
    let (rows, _) = rows_of(&msgs);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].trashed);
    let u = hello_of(&msgs).usage;
    assert_eq!((u.paintings.count, u.paintings.bytes), (0, 0));
    assert_eq!(n.art.store().unwrap().row(&p).unwrap().state, State::Removed);
    assert!(trash_exists(&n, &p));
    tick(&mut n);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Revoked(vec![(hash, None)])]);
    // deleting it again is Ok (a double click); someone else's or an unknown file is refused and changes nothing
    say(&mut n, 0, &ToServer::DeleteMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 0)).2, Code::Ok);
    say(&mut n, 1, &ToServer::DeleteMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 1)).2, Code::NotAllowed);
    say(&mut n, 0, &ToServer::DeleteMine([9; 32]));
    assert_eq!(result_of(&inbox(&mut n, 0)).2, Code::Invalid);
    // Bob cannot restore her file either
    say(&mut n, 1, &ToServer::RestoreMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 1)).2, Code::NotAllowed);
    assert_eq!(n.art.store().unwrap().row(&p).unwrap().state, State::Removed);
    // restore: Ok, live again with the bar back, everybody is told
    say(&mut n, 0, &ToServer::RestoreMine(hash));
    let msgs = inbox(&mut n, 0);
    assert_eq!(result_of(&msgs), (hash, true, Code::Ok));
    assert!(!rows_of(&msgs).0[0].trashed);
    assert_eq!(hello_of(&msgs).usage.paintings.count, 1);
    assert!(!trash_exists(&n, &p));
    tick(&mut n);
    assert_eq!(inbox(&mut n, 1), vec![ToClient::Restored(hash)]);
    // restoring a live file is Ok and changes nothing
    say(&mut n, 0, &ToServer::RestoreMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 0)).2, Code::Ok);
}

#[test]
fn a_co_owners_delete_keeps_the_file_live_for_the_other_and_the_rules_of_restore_hold() {
    let t = Tmp::new("mine_rules");
    let mut a = state(&t, ArtConfig { max_paintings: 1, ..ArtConfig::default() });
    let p = png(1);
    assert_eq!(upload(&mut a, &who("Alice", 1), &p, PAINTING), Code::Ok);
    assert_eq!(only_result(a.begin(&who("Bob", 2), begin_of(&p, PAINTING), 1)).0, Code::Ok);
    let hash = ch::sha256(&p);
    let mut n = net(&["Alice", "Bob"], Some(a));
    register(&mut n, 0);
    register(&mut n, 1);
    inbox(&mut n, 0);
    inbox(&mut n, 1);
    // Alice leaves it: Bob still has it live and nobody is told to drop it
    say(&mut n, 0, &ToServer::DeleteMine(hash));
    let msgs = inbox(&mut n, 0);
    assert_eq!(result_of(&msgs).2, Code::Ok);
    assert!(rows_of(&msgs).0.is_empty(), "no longer hers, and not in the trash");
    assert_eq!(n.art.store().unwrap().row(&hex_of(&p)).unwrap().owners, ["Bob"]);
    tick(&mut n);
    assert!(n.players[1].outbox.is_empty());
    // Bob deletes the last share: it is in the trash and his to restore, not Alice's
    say(&mut n, 1, &ToServer::DeleteMine(hash));
    inbox(&mut n, 1);
    say(&mut n, 0, &ToServer::RestoreMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 0)).2, Code::NotAllowed);
    // his count is free (one allowed): a second file fills it, then the restore is Quota; the list still shows the trashed one
    let q = png(2);
    say(&mut n, 1, &ToServer::Begin(begin_of(&q, PAINTING)));
    assert_eq!(only_result(inbox(&mut n, 1)).0, Code::Continue);
    say(&mut n, 1, &ToServer::Chunk { hash: ch::sha256(&q), offset: 0, data: q.clone() });
    tick_until_idle(&mut n);
    inbox(&mut n, 1);
    say(&mut n, 1, &ToServer::RestoreMine(hash));
    let msgs = inbox(&mut n, 1);
    assert_eq!(result_of(&msgs).2, Code::Quota);
    assert!(rows_of(&msgs).0.iter().any(|r| r.hash == hash && r.trashed));
    // an upload ban stops a restore too
    say(&mut n, 1, &ToServer::DeleteMine(ch::sha256(&q)));
    inbox(&mut n, 1);
    n.art.store_mut().unwrap().players_mut().edit("bob", |e| e.uploads_off = true).unwrap();
    say(&mut n, 1, &ToServer::RestoreMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 1)).2, Code::NotAllowed);
    n.art.store_mut().unwrap().players_mut().edit("bob", |e| e.uploads_off = false).unwrap();
    say(&mut n, 1, &ToServer::RestoreMine(hash));
    assert_eq!(result_of(&inbox(&mut n, 1)).2, Code::Ok);
}

#[test]
fn an_operators_removal_is_not_listed_and_cannot_be_restored_by_the_player() {
    let t = Tmp::new("mine_op_removal");
    let mut a = state(&t, ArtConfig::default());
    let p = put(&mut a, b"banned", PAINTING, "Alice");
    run(&mut a, &format!("delete {p}")).unwrap();
    let mut n = net(&["Alice"], Some(a));
    register(&mut n, 0);
    inbox(&mut n, 0);
    say(&mut n, 0, &ToServer::RestoreMine(ch::unhex(&p).unwrap()));
    let msgs = inbox(&mut n, 0);
    assert_eq!(result_of(&msgs).2, Code::NotAllowed);
    assert!(rows_of(&msgs).0.is_empty());
}

#[test]
fn with_custom_art_off_the_my_art_messages_are_ignored() {
    let mut n = net(&["Alice"], None);
    register(&mut n, 0);
    inbox(&mut n, 0);
    say(&mut n, 0, &ToServer::DeleteMine([1; 32]));
    say(&mut n, 0, &ToServer::RestoreMine([1; 32]));
    assert!(n.players[0].outbox.is_empty());
    say(&mut n, 0, &ToServer::ListMine);
    assert_eq!(inbox(&mut n, 0), vec![ToClient::MyList { more: false, rows: Vec::new() }]);
}

#[test]
fn art_mine_opens_the_screen_for_a_client_that_has_it_and_prints_the_text_list_for_one_that_does_not() {
    use crate::commands::Source;
    let t = Tmp::new("mine_cmd");
    let mut a = state(&t, ArtConfig::default());
    put(&mut a, b"one", PAINTING, "Alice");
    put(&mut a, b"two", Meta::Disc { seconds: 9, signal: 1 }, "Alice");
    let who_a = Who { conn: 1, name: "Alice", op: false };
    // the text: the usage line, then (no screen) the files
    let lines = a.mine_lines(&who_a, false);
    assert_eq!(lines, vec!["Your art: paintings 1 / 100 (0.0 / 32.0 MB), discs 1 / 20 (0.0 / 128.0 MB)".to_string()]);
    let lines = a.mine_lines(&who_a, true);
    assert_eq!(lines.len(), 3);
    assert!(lines[1].contains("t (") && lines[2].contains("t ("), "{lines:?}");
    // an operator is shown without limits
    assert_eq!(a.mine_lines(&Who { conn: 1, name: "Alice", op: true }, false)[0], "Your art: paintings 1 (0.0 MB), discs 1 (0.0 MB)");
    let mut n = net(&["Alice", "Vanilla"], Some(a));
    register(&mut n, 0);
    inbox(&mut n, 0);
    n.art_mine(&Source::Player(1));
    assert_eq!(inbox_channel_only(&mut n, 0), vec![ToClient::OpenMine], "the screen opens");
    // a client without the channel gets chat text only, never a channel message
    n.art_mine(&Source::Player(2));
    assert!(!n.players[1].outbox.is_empty());
    assert!(inbox_channel_only(&mut n, 1).is_empty());
    // the console has no art of its own
    n.art_mine(&Source::Console);
    assert!(n.console_lines.last().unwrap().contains("art list <player>"));
    // Custom Art off
    let mut off = net(&["Alice"], None);
    off.art_mine(&Source::Player(1));
    assert!(!off.players[0].outbox.is_empty());
}

/// Audit 1115 #6 (`server-hardening`): the hash of someone else's file makes nobody a co-owner (the bytes have to be sent), and a trashed file comes back only for an owner.
#[test]
fn with_hardening_a_hash_alone_claims_nothing_and_a_trashed_file_is_not_restored_for_a_stranger() {
    let t = Tmp::new("claim_hardening");
    let mut a = state(&t, ArtConfig::default());
    a.hardening = true;
    a.clock = Some(1_800_000_000);
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    let p = png(1);
    assert_eq!(upload(&mut a, &alice, &p, PAINTING), Code::Ok);
    // Bob names the hash: he is asked for the bytes and owns nothing yet
    assert_eq!(only_result(a.begin(&bob, begin_of(&p, PAINTING), 1)).0, Code::Continue);
    assert_eq!(a.store().unwrap().row(&hex_of(&p)).unwrap().owners, ["Alice"]);
    assert!(!a.may_write(&hex_of(&p), "bob", false));
    // ... and owns it once the bytes arrived (the same hash, the same file)
    assert!(send_all(&mut a, &bob, &p, 0, 7000).is_empty());
    let done = finish(&mut a);
    assert_eq!((done.len(), done[0].code), (1, Code::Ok));
    assert_eq!(a.store().unwrap().row(&hex_of(&p)).unwrap().owners, ["Alice", "Bob"]);
    // the owners' own claim is still served at once
    assert_eq!(only_result(a.begin(&alice, begin_of(&p, PAINTING), 1)).0, Code::Ok);

    // a file trashed by its owner: a stranger cannot bring it back, with the hash or with the bytes; the owner can
    let q = png(2);
    assert_eq!(upload(&mut a, &alice, &q, PAINTING), Code::Ok);
    let now = a.now();
    assert!(matches!(a.store_mut().unwrap().remove_owner(&hex_of(&q), "alice", now), Ok(crate::art_store::OwnerRemoved::Trashed)));
    assert_eq!(only_result(a.begin(&bob, begin_of(&q, PAINTING), 1)).0, Code::NotAllowed);
    assert_eq!(a.store().unwrap().row(&hex_of(&q)).unwrap().state, State::Removed);
    assert_eq!(only_result(a.begin(&alice, begin_of(&q, PAINTING), 1)).0, Code::Ok);
    assert_eq!(a.store().unwrap().row(&hex_of(&q)).unwrap().state, State::Live);
}

/// MEDIA audit 1115 #6: the hash is checked off the tick, and a file the server got meanwhile is claimed only by bytes that really are that file.
#[test]
fn a_mismatching_upload_of_a_file_the_server_has_by_now_claims_nothing() {
    let t = Tmp::new("claim_mismatch");
    let mut a = state(&t, ArtConfig::default());
    let p = png(11);
    let hash = ch::sha256(&p);
    let (alice, bob, mallory) = (who("Alice", 1), who("Bob", 2), who("Mallory", 3));
    // Bob and Mallory both begin the upload before the server has the file
    assert_eq!(only_result(a.begin(&bob, begin_of(&p, PAINTING), 1)).0, Code::Continue);
    let junk = vec![7u8; p.len()];
    assert_eq!(only_result(a.begin(&mallory, begin_of(&p, PAINTING), 1)).0, Code::Continue);
    // Alice stores the file meanwhile
    assert_eq!(upload(&mut a, &alice, &p, PAINTING), Code::Ok);
    // Mallory sends garbage under that hash: refused, and she owns nothing
    assert!(a.upload_chunk(&mallory, hash, 0, &junk, 5).is_empty());
    let done = finish(&mut a);
    assert_eq!(done[0].code, Code::Mismatch);
    assert!(!a.store().unwrap().row(&ch::hex(&hash)).unwrap().owned_by("Mallory"));
    // Bob sends the real bytes: he co-owns it, and there is still one copy
    assert!(a.upload_chunk(&bob, hash, 0, &p, 5).is_empty());
    let done = finish(&mut a);
    assert_eq!(done[0].code, Code::Ok);
    assert!(a.store().unwrap().row(&ch::hex(&hash)).unwrap().owned_by("Bob"));
    assert_eq!(a.store().unwrap().len(), 1);
}

// ---------------------------------------------------------------------------------------------------------------- server robustness audit 1122 (#3, #4)

/// #3: with `server-hardening` a player's upload starts and My Art listings are one per 10 ticks (a flood of fresh hashes was a quota pass over the index each); a normal
/// rate, and a server without hardening, are unchanged.
#[test]
fn a_flood_of_upload_starts_and_listings_is_one_each_per_ten_ticks_with_hardening() {
    let t = Tmp::new("flood_begin");
    let mut a = state(&t, ArtConfig::default());
    put(&mut a, b"mine", PAINTING, "Alice");
    let mut n = net(&["Alice", "Bob"], Some(a));
    n.hardening = true;
    for i in 0..2 {
        register(&mut n, i);
        inbox(&mut n, i);
    }
    n.ticks = 100;
    for i in 0..200u8 {
        say(&mut n, 0, &ToServer::Begin(begin_of(&png(i), PAINTING)));
        say(&mut n, 0, &ToServer::ListMine);
    }
    let msgs = inbox(&mut n, 0);
    let results: Vec<Code> = msgs.iter().filter_map(|m| if let ToClient::Result { code, .. } = m { Some(*code) } else { None }).collect();
    assert_eq!(results.iter().filter(|c| **c == Code::Continue).count(), 1, "one start taken");
    assert_eq!(results.iter().filter(|c| **c == Code::Busy).count(), 199, "the others told the server is busy (a small answer)");
    assert_eq!(msgs.iter().filter(|m| matches!(m, ToClient::MyList { .. })).count(), 1, "one listing");
    assert_eq!(n.art.partials(), 1);
    // Bob is not affected by Alice's flood
    say(&mut n, 1, &ToServer::Begin(begin_of(&png(250), PAINTING)));
    assert!(matches!(inbox(&mut n, 1)[..], [ToClient::Result { code: Code::Continue, .. }]));
    // ten ticks later Alice's next start and listing are taken again
    n.ticks += 10;
    say(&mut n, 0, &ToServer::Begin(begin_of(&png(251), PAINTING)));
    say(&mut n, 0, &ToServer::ListMine);
    let msgs = inbox(&mut n, 0);
    assert!(matches!(msgs[0], ToClient::Result { code: Code::Continue, .. }), "{msgs:?}");
    assert!(matches!(msgs[1], ToClient::MyList { .. }));
    // without hardening the always-on gap (packets audit 1125 S1: 2 ticks) holds: a flood in one tick is one listing, a message two ticks later is taken
    n.hardening = false;
    n.ticks += 10;
    for _ in 0..3u8 {
        say_now(&mut n, 0, &ToServer::ListMine);
    }
    assert_eq!(inbox(&mut n, 0).iter().filter(|m| matches!(m, ToClient::MyList { .. })).count(), 1, "one listing of three in one tick");
    n.ticks += 2;
    say_now(&mut n, 0, &ToServer::ListMine);
    assert_eq!(inbox(&mut n, 0).iter().filter(|m| matches!(m, ToClient::MyList { .. })).count(), 1, "the next one, two ticks later");
}

/// #4: with `server-hardening` one address holds at most 3 partial uploads and the last 4 slots are an operator's; the 33rd name still gets a slot when the address holds
/// few; without hardening the old rule (32 slots, first come first served) stays.
#[test]
fn with_hardening_one_address_cannot_hold_every_upload_slot() {
    let t = Tmp::new("ip_slots");
    let mut a = state(&t, ArtConfig::default());
    a.hardening = true;
    a.caller_ip = Some("10.0.0.1".into());
    for i in 0..3 {
        let name = format!("Bot{i}");
        assert_eq!(only_result(a.begin(&who(&name, i), begin_of(&png(i as u8), PAINTING), 1)).0, Code::Continue);
    }
    assert_eq!(only_result(a.begin(&who("Bot3", 3), begin_of(&png(3), PAINTING), 1)).0, Code::Busy, "the fourth name of one address");
    assert_eq!(only_result(a.begin(&who("Bot0", 0), begin_of(&png(77), PAINTING), 1)).0, Code::Continue, "a partial of the address may be replaced");
    a.caller_ip = Some("10.0.0.2".into());
    assert_eq!(only_result(a.begin(&who("Carol", 10), begin_of(&png(100), PAINTING), 1)).0, Code::Continue, "another address is not affected");
    // fill up to the operators' reserve with other addresses
    let mut i = 20u32;
    while a.partials() + crate::hardening::ART_PARTIALS_OP_RESERVE < MAX_PARTIALS {
        a.caller_ip = Some(format!("10.1.{i}.1"));
        assert_eq!(only_result(a.begin(&who(&format!("P{i}"), i), begin_of(&png(i as u8), PAINTING), 1)).0, Code::Continue);
        i += 1;
    }
    a.caller_ip = Some("10.9.9.9".into());
    assert_eq!(only_result(a.begin(&who("Late", 99), begin_of(&png(200), PAINTING), 1)).0, Code::Busy, "the last slots are not for players");
    let op = Who { op: true, ..who("Opal", 98) };
    assert_eq!(only_result(a.begin(&op, begin_of(&png(201), PAINTING), 1)).0, Code::Continue, "an operator gets one");
    // an unknown address (the integrated server's) is not limited by address
    a.hardening = false;
    a.caller_ip = None;
    for k in 0..3 {
        let _ = a.begin(&who(&format!("Local{k}"), 200 + k), begin_of(&png(210 + k as u8), PAINTING), 1);
    }
    assert!(a.partials() <= MAX_PARTIALS);
}

/// The bytes the live files and the trash hold together.
fn held(a: &ArtState) -> u64 {
    a.store().unwrap().total_bytes() + a.store().unwrap().trash_stats().1
}

/// Audit 1124 M1: upload, delete, upload again used to leave every deleted blob in the trash outside the cap.
#[test]
fn trashed_files_count_toward_the_cap_and_the_oldest_are_purged_first() {
    let t = Tmp::new("trash_cap");
    let (p1, p2, p3) = (png(1), png(2), png(3));
    let cap = 2 * [&p1, &p2, &p3].iter().map(|p| p.len()).max().unwrap() as u64 + 1;
    let mut a = state(&t, ArtConfig { total_bytes: cap, ..ArtConfig::default() });
    a.clock = Some(1_800_000_000);
    let alice = who("Alice", 1);
    for (i, p) in [&p1, &p2].into_iter().enumerate() {
        assert_eq!(upload(&mut a, &alice, p, PAINTING), Code::Ok);
        let now = a.now() + i as u64;
        assert!(matches!(a.store_mut().unwrap().remove_owner(&hex_of(p), "alice", now), Ok(crate::art_store::OwnerRemoved::Trashed)));
    }
    assert_eq!(a.store().unwrap().trash_stats().0, 2);
    assert_eq!(upload(&mut a, &alice, &p3, PAINTING), Code::Ok);
    assert!(held(&a) <= cap, "the trash counts: {} > {cap}", held(&a));
    assert!(a.store().unwrap().row(&hex_of(&p1)).is_none(), "the oldest trashed file was purged");
    assert_eq!(a.store().unwrap().row(&hex_of(&p2)).unwrap().state, State::Removed, "the newer one stays");
    assert_eq!(a.store().unwrap().row(&hex_of(&p3)).unwrap().state, State::Live);
    assert!(!art_store::trash_path(&t.0, &hex_of(&p1), Kind::Painting).unwrap().exists());
}

#[test]
fn a_full_store_of_live_files_purges_no_trash_and_loses_no_art() {
    let t = Tmp::new("trash_cap_live");
    let (p1, p2, p3) = (png(1), png(2), png(3));
    let cap = 2 * [&p1, &p2, &p3].iter().map(|p| p.len()).max().unwrap() as u64 + 1;
    let mut a = state(&t, ArtConfig { total_bytes: cap, ..ArtConfig::default() });
    let (alice, bob) = (who("Alice", 1), who("Bob", 2));
    assert_eq!(upload(&mut a, &alice, &p1, PAINTING), Code::Ok);
    assert_eq!(upload(&mut a, &bob, &p2, PAINTING), Code::Ok);
    let now = a.now();
    assert!(a.store_mut().unwrap().trash(&hex_of(&p2), "Bob", now).unwrap());
    assert_eq!(upload(&mut a, &bob, &p3, PAINTING), Code::Ok, "the trash made room");
    assert!(a.store().unwrap().row(&hex_of(&p2)).is_none());
    assert_eq!(upload(&mut a, &bob, &png(4), PAINTING), Code::ServerFull, "p1 and p3 are live and fill the store");
    assert_eq!(a.store().unwrap().row(&hex_of(&p1)).unwrap().state, State::Live);
    assert_eq!(a.store().unwrap().row(&hex_of(&p3)).unwrap().state, State::Live);
}

/// Audit 1124 S1: parallel uploads overshot the cap by one file each, and every finished upload got its own thread.
#[test]
fn parallel_uploads_cannot_overshoot_the_cap_and_only_a_few_checks_run_at_once() {
    let t = Tmp::new("checks");
    let files: Vec<Vec<u8>> = (1..=8).map(png).collect();
    let cap = 2 * files.iter().map(|p| p.len()).max().unwrap() as u64 + 1;
    let mut a = state(&t, ArtConfig { total_bytes: cap, ..ArtConfig::default() });
    let mut refused = 0;
    for (i, p) in files.iter().enumerate() {
        let name = format!("P{i}");
        let w = who(&name, i as u32);
        assert_eq!(only_result(a.begin(&w, begin_of(p, PAINTING), 1)).0, Code::Continue);
        let early = send_all(&mut a, &w, p, 0, 7000);
        match early.as_slice() {
            [] => {}
            [ToClient::Result { code: Code::ServerFull, .. }] => refused += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(refused, 6, "the cap is held back for the checks that run");
    finish(&mut a);
    assert_eq!(a.store().unwrap().len(), 2);
    assert!(a.store().unwrap().total_bytes() <= cap);

    // more finished uploads than workers: the rest wait and are all checked in the end
    let t2 = Tmp::new("checks_queue");
    let mut b = state(&t2, ArtConfig::default());
    for i in 0..10u8 {
        let name = format!("Q{i}");
        let w = who(&name, i as u32);
        let p = png(100 + i);
        assert_eq!(only_result(b.begin(&w, begin_of(&p, PAINTING), 1)).0, Code::Continue);
        assert!(send_all(&mut b, &w, &p, 0, 7000).is_empty());
        assert!(b.checks_running() <= MAX_CHECKS, "{}", b.checks_running());
    }
    assert_eq!(b.validating(), 10);
    finish(&mut b);
    assert_eq!(b.store().unwrap().len(), 10);
}

/// Audit 1124 S5: the partial uploads together hold at most [`MAX_PARTIAL_BYTES`] of declared bytes.
#[test]
fn the_partial_uploads_have_a_byte_budget() {
    let t = Tmp::new("partial_budget");
    let third = (MAX_PARTIAL_BYTES / 3) as u32;
    let mut a = state(&t, ArtConfig { max_disc_bytes: third, ..ArtConfig::default() });
    let disc = Meta::Disc { seconds: 10, signal: 1 };
    let big = |seed: u8| Begin { hash: ch::sha256(&[seed]), total: third, window: 13, meta: disc, title: String::new() };
    let w = |n: &'static str, c| Who { conn: c, name: n, op: true };
    for (i, n) in ["A", "B", "C"].into_iter().enumerate() {
        assert_eq!(only_result(a.begin(&w(n, i as u32), big(i as u8), 1)).0, Code::Continue);
    }
    assert_eq!(only_result(a.begin(&w("D", 9), big(9), 1)).0, Code::Busy, "the budget is spent");
    assert_eq!(only_result(a.begin(&w("A", 0), big(50), 1)).0, Code::Continue, "a player may replace their own partial");
}
