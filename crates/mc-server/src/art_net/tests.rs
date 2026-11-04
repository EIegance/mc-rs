//! Tests of the server's `MCRS|Art` (CUSTOM-ART A2): the registration, the upload (chunks, hash, quota, permissions, validation, dedup, resume, hostile input) and
//! the download (rate, resume, missing / removed files). The loop over a real socket is `tests/art_live.rs`.

use super::*;
use crate::art_validate::encode_png;
use crate::ServerPlayer;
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
    assert_eq!((h.enabled, h.may_upload, h.max_px, h.max_disc_secs, h.quota_bytes, h.used_bytes, h.rate_kbps), (true, true, 64, 360, 64 << 20, 0, 512));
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
    assert_eq!((row.uploader.as_str(), row.title.as_str(), row.bytes, row.state), ("Alice", "Sunset", bytes.len() as u64, State::Live));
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
    let r = a.upload_chunk(&w, ch::sha256(&good), 0, &other, 1);
    assert_eq!(only_result(r).0, Code::Mismatch);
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
    let ogg = include_bytes!("../../tests/data/sine_44100_mono_1s.ogg");
    assert_eq!(upload(&mut a, &w, ogg, PAINTING), Code::Invalid);
    assert_eq!(upload(&mut a, &w, &p, Meta::Disc { seconds: 1, signal: 1 }), Code::Invalid, "a PNG declared as a disc");
    assert!(a.store().unwrap().is_empty());
    for bytes in [&text[..], &p[..], &ogg[..]] {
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
    let cfg = ArtConfig { quota_bytes: (p1.len() + p2.len() + 200) as u64, max_paintings: 2, ..ArtConfig::default() };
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
    let mut b = state(&t2, ArtConfig { quota_bytes: 100, ..ArtConfig::default() });
    assert_eq!(upload(&mut b, &alice, &p1, PAINTING), Code::Quota);
    // discs have their own count
    let t3 = Tmp::new("quota_discs");
    let mut c = state(&t3, ArtConfig { max_discs: 0, ..ArtConfig::default() });
    let ogg = include_bytes!("../../tests/data/sine_44100_mono_1s.ogg");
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
        (begin(&|b| b.meta = Meta::Painting { w: 3, h: 3, px: 16 }), Code::Invalid),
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
    let sent = a.poll_downloads(|_| true);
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
        a.store_mut().unwrap().add(art_store::Row { hash, meta: Meta::Disc { seconds: 5, signal: 1 }, uploader: "Op".into(), created: 1, bytes: 100_000, title: String::new(), state: State::Live }).unwrap();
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
