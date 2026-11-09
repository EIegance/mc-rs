//! ART-MANAGE M3: the client's side of "My Art" (`docs/extensions/custom-art/MANAGE-PLAN.md` section 4; not vanilla; the server's `ca-enabled`).
//!
//! The screen (`crate::my_art_screen`) shows the player's own uploads, their usage bars (the server's `Hello`, sent again after every upload, delete and restore) and
//! lets them delete a file (to the server's trash) or bring one back. This module is the connection's part, process-wide like `custom_painting` (one connection, one
//! screen): the requests the screen made go out in [`pump`], the answers ([`on_event`]) fill the list, and `/art mine` (the server's `OpenMine`) asks the game to open
//! the screen ([`take_open_request`]). A disc is previewed through the game's sound system (`sound::play_preview`, the stream the Disc Lathe's preview uses) once its
//! file is in the art cache; the thumbnails of paintings are the pictures of `custom_painting` (`ca:<hash>` textures), wanted for the rows the screen draws.
//! A new connection resets it ([`new_connection`]).

use crate::custom_painting;
use mc_net::art_channel::{self as ch, ArtUsage, Code, Hash, Hello, Kind, Meta, MyRow};
use mc_net::art_client::{ArtClient, ArtEvent};
use std::collections::BTreeSet;
use std::sync::Mutex;

/// What the screen asked for, sent by the next [`pump`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Req {
    List,
    Delete(Hash),
    Restore(Hash),
}

#[derive(Default)]
pub struct MyArt {
    /// The server's `Hello` of this connection (its usage is the bars).
    hello: Option<Hello>,
    /// The player's files, newest first, then the trash; `None` until the server answered.
    rows: Option<Vec<MyRow>>,
    /// A refusal or a problem the screen shows in red (cleared by the next good answer).
    status: Option<String>,
    reqs: Vec<Req>,
    /// A `ListMine` is on its way (a second one is not sent meanwhile).
    list_asked: bool,
    /// `/art mine` asked for the screen.
    open_request: bool,
    /// The disc being previewed, whether its file was asked for, and whether it plays.
    preview: Option<Hash>,
    preview_asked: bool,
    playing: bool,
    /// The paintings the screen draws now (their thumbnails are wanted) and the ones asked for already.
    visible: Vec<Hash>,
    thumbs: BTreeSet<Hash>,
}

static STATE: Mutex<Option<MyArt>> = Mutex::new(None);

/// Runs `f` on the state.
pub fn my_art<R>(f: impl FnOnce(&mut MyArt) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(MyArt::default))
}

impl MyArt {
    /// The usage against the limits, when the server has Custom Art on.
    pub fn usage(&self) -> Option<ArtUsage> {
        self.hello.filter(|h| h.enabled).map(|h| h.usage)
    }

    /// Whether the connection has a server with Custom Art on (the screen says so when not).
    pub fn has_server(&self) -> bool {
        self.hello.is_some_and(|h| h.enabled)
    }

    pub fn rows(&self) -> Option<&[MyRow]> {
        self.rows.as_deref()
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Whether `hash` is the disc that plays or is being fetched for the preview.
    pub fn previewing(&self, hash: &Hash) -> bool {
        self.preview.as_ref() == Some(hash)
    }

    /// Asks for the list, unless it is on its way.
    pub fn request_list(&mut self) {
        if !self.list_asked && !self.reqs.contains(&Req::List) {
            self.reqs.push(Req::List);
        }
    }

    /// Whether the screen has to ask for its list now (there is a server, no list and no question out).
    pub fn needs_list(&self) -> bool {
        self.has_server() && self.rows.is_none() && !self.list_asked && !self.reqs.contains(&Req::List)
    }

    pub fn request_delete(&mut self, hash: Hash) {
        self.status = None;
        self.reqs.push(Req::Delete(hash));
    }

    pub fn request_restore(&mut self, hash: Hash) {
        self.status = None;
        self.reqs.push(Req::Restore(hash));
    }

    /// The paintings the screen draws this frame: their thumbnails are fetched (from the cache or the server).
    pub fn set_visible(&mut self, hashes: Vec<Hash>) {
        self.visible = hashes;
    }

    /// Play / Stop of a disc's preview: starts it (the file is fetched first when it is not cached), or stops the one that plays.
    pub fn toggle_preview(&mut self, hash: Hash) {
        let same = self.preview == Some(hash);
        self.stop_preview();
        if !same {
            self.preview = Some(hash);
            self.status = None;
        }
    }

    pub fn stop_preview(&mut self) {
        if self.playing {
            crate::sound::with(|e| e.stop_preview());
        }
        self.preview = None;
        self.preview_asked = false;
        self.playing = false;
    }

    /// The screen was closed.
    pub fn closed(&mut self) {
        self.stop_preview();
        self.visible.clear();
    }

    /// The payloads for what was asked (a screen with no server to ask says so).
    fn take_requests(&mut self, art: &ArtClient) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for r in std::mem::take(&mut self.reqs) {
            let payload = match r {
                Req::List => art.list_mine(),
                Req::Delete(h) => art.delete_mine(h),
                Req::Restore(h) => art.restore_mine(h),
            };
            match payload {
                Some(p) => {
                    if r == Req::List {
                        self.list_asked = true;
                    }
                    out.push(p);
                }
                None => self.status = Some("This server has no Custom Art".to_string()),
            }
        }
        out
    }
}

/// `/art mine` asked for the screen: true once (cleared by the call).
pub fn take_open_request() -> bool {
    my_art(|m| std::mem::take(&mut m.open_request))
}

/// The connection's part, each tick: the requests of the screen go out, the thumbnails of the visible paintings and the file of a previewed disc are asked for.
pub fn pump(art: &mut ArtClient, out: &mut Vec<Vec<u8>>) {
    let (asks, thumbs, disc) = my_art(|m| {
        let asks = m.take_requests(art);
        let thumbs: Vec<Hash> = m.visible.iter().copied().filter(|h| m.thumbs.insert(*h)).collect();
        let disc = match m.preview {
            Some(h) if !m.preview_asked => {
                m.preview_asked = true;
                Some(h)
            }
            _ => None,
        };
        (asks, thumbs, disc)
    });
    out.extend(asks);
    for h in thumbs {
        custom_painting::wanted(art, h);
    }
    if let Some(h) = disc {
        // (a file in the cache answers at once with a `Ready` event; a removed one with `Removed`)
        art.want(h, Kind::Disc);
    }
}

/// Each frame: a preview that has played to its end is over.
pub fn preview_tick() {
    my_art(|m| {
        if m.playing && !crate::sound::with(|e| e.preview_playing()).unwrap_or(false) {
            m.playing = false;
            m.preview = None;
            m.preview_asked = false;
        }
    });
}

/// The `MCRS|Art` events of the connection (called each tick with what `take_events` returned).
pub fn on_event(art: &ArtClient, ev: &ArtEvent) {
    my_art(|m| match ev {
        ArtEvent::Hello(h) => m.hello = Some(*h),
        ArtEvent::MyList(rows) => {
            m.list_asked = false;
            // (the thumbnails of a restored file are asked for again: it was dropped from the cache when it was removed)
            m.thumbs.retain(|h| rows.iter().any(|r| &r.hash == h && !r.trashed));
            if m.preview.is_some_and(|p| !rows.iter().any(|r| r.hash == p && !r.trashed)) {
                m.stop_preview();
            }
            m.rows = Some(rows.clone());
        }
        ArtEvent::Mine { hash, restore, code } => {
            m.status = (*code != Code::Ok).then(|| format!("Could not {}: {}", if *restore { "restore it" } else { "delete it" }, code.text()));
            if !*restore && *code == Code::Ok && m.preview == Some(*hash) {
                m.stop_preview();
            }
        }
        ArtEvent::OpenMine => m.open_request = true,
        ArtEvent::Ready { hash, kind: Kind::Disc } if m.preview == Some(*hash) && !m.playing => {
            let path = crate::custom_disc::disc_path(art.cache().dir(), hash);
            if crate::sound::with(|e| e.play_preview(&path)).unwrap_or(false) {
                m.playing = true;
            } else {
                m.preview = None;
                m.preview_asked = false;
                m.status = Some("Cannot play it".to_string());
            }
        }
        ArtEvent::Missing(h) | ArtEvent::Removed(h) | ArtEvent::Damaged(h) if m.preview == Some(*h) && !m.playing => {
            m.preview = None;
            m.preview_asked = false;
            m.status = Some("Cannot play it".to_string());
        }
        _ => {}
    });
}

/// A new connection: nothing is known of the old server.
pub fn new_connection() {
    my_art(|m| {
        m.stop_preview();
        let open = m.open_request;
        *m = MyArt::default();
        m.open_request = open;
    });
}

/// A scene's list (`--menu my_art`): the Hello and the rows as if the server had sent them.
pub fn scene_set(hello: Hello, rows: Vec<MyRow>) {
    my_art(|m| {
        m.hello = Some(hello);
        m.rows = Some(rows);
    });
}

// ---------------------------------------------------------------------------------------------------------------- what the screen says

/// "12 / 100" or "12" for a count against its limit.
pub fn count_text(count: u32, limit: Option<u32>) -> String {
    match limit {
        Some(l) => format!("{count} / {l}"),
        None => count.to_string(),
    }
}

/// A byte count as megabytes with one decimal.
pub fn mb_text(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 20) as f64)
}

/// "3.1 / 32 MB" or "3.1 MB".
pub fn bytes_text(bytes: u64, limit: Option<u64>) -> String {
    match limit {
        Some(l) => format!("{} / {} MB", mb_text(bytes), l >> 20),
        None => format!("{} MB", mb_text(bytes)),
    }
}

/// How full a bar is, 0..=1 (the larger of the count's and the bytes' share; an unlimited kind is empty).
pub fn fill(u: &ch::KindUsage) -> f32 {
    let by = |used: f64, limit: f64| if limit > 0.0 { (used / limit).clamp(0.0, 1.0) } else { 1.0 };
    let c = u.count_limit().map_or(0.0, |l| by(u.count as f64, l as f64));
    let b = u.bytes_limit().map_or(0.0, |l| by(u.bytes as f64, l as f64));
    c.max(b) as f32
}

/// Whether the whole store is near the server's cap (the screen then adds a bar for it): 80 % or more.
pub fn store_near_cap(u: &ArtUsage) -> bool {
    u.store_cap != u64::MAX && u.store_cap > 0 && u.store_bytes.saturating_mul(10) >= u.store_cap.saturating_mul(8)
}

/// The left text of a kind's bar: "Paintings 12 / 100" and the right: "3.1 / 32 MB".
pub fn bar_texts(name: &str, u: &ch::KindUsage) -> (String, String) {
    (format!("{name} {}", count_text(u.count, u.count_limit())), bytes_text(u.bytes, u.bytes_limit()))
}

/// The second line of a row: its size and bytes ("2 x 1 blocks, 12 KB" / "1:05, 3.1 MB").
pub fn size_text(r: &MyRow) -> String {
    let bytes = if r.bytes >= 1 << 20 { format!("{} MB", mb_text(r.bytes as u64)) } else { format!("{} KB", (r.bytes as u64).div_ceil(1024).max(1)) };
    match r.meta {
        Meta::Painting { w, h, .. } => format!("{w} x {h} blocks, {bytes}"),
        Meta::Disc { seconds, .. } => format!("{}:{:02}, {bytes}", seconds / 60, seconds % 60),
    }
}

/// The third line of a row: its date, "Shared" when another player has it too, or the days left in the trash.
pub fn date_text(r: &MyRow) -> String {
    if r.trashed {
        return match r.days_left {
            0 => "Deleted, last day".to_string(),
            1 => "Deleted, 1 day left".to_string(),
            d => format!("Deleted, {d} days left"),
        };
    }
    let date = crate::time::format_date(r.created as i64 * 1000);
    if r.shared {
        format!("{date}, Shared")
    } else {
        date
    }
}

/// The confirm screen's two lines for deleting a row: its title, and how many places use it when a scan knows (else nothing: just the question).
pub fn confirm_text(r: &MyRow, trash_days: u16) -> (String, String) {
    let title = format!("Delete '{}'?", r.title);
    let detail = match r.uses {
        ch::USES_UNKNOWN => {
            if trash_days > 0 {
                format!("It can be restored for {trash_days} days.")
            } else {
                String::new()
            }
        }
        0 => "It is not used in the world.".to_string(),
        1 => "It is used in 1 place in the world.".to_string(),
        n => format!("It is used in {n} places in the world."),
    };
    (title, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::art_client::ArtCache;

    /// The state is process-wide: the tests that touch it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn turn() -> std::sync::MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn row(n: u8) -> MyRow {
        MyRow { hash: [n; 32], meta: Meta::Painting { w: 2, h: 1, px: 16 }, bytes: 12_000, created: 1_800_000_000, shared: false, trashed: false, days_left: 0, uses: ch::USES_UNKNOWN, title: format!("Art {n}") }
    }

    fn usage() -> ArtUsage {
        ArtUsage {
            paintings: ch::KindUsage { count: 12, count_limit: 100, bytes: 3_250_000, bytes_limit: 32 << 20 },
            discs: ch::KindUsage { count: 2, count_limit: 20, bytes: 9_800_000, bytes_limit: 128 << 20 },
            store_bytes: 1 << 30,
            store_cap: 2048 << 20,
            trash_days: 30,
        }
    }

    fn hello() -> Hello {
        Hello { enabled: true, may_upload: true, usage: usage(), ..Hello::disabled() }
    }

    fn connected(dir: &std::path::Path) -> ArtClient {
        let mut art = ArtClient::new(ArtCache::new(dir, 1 << 20));
        art.on_message(&ch::ToClient::Hello(hello()).encode().unwrap()).unwrap();
        art
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("mcrs-myart-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    /// Feeds the events of `art` to the state, as the connection's tick does.
    fn deliver(art: &mut ArtClient) {
        for ev in art.take_events() {
            on_event(art, &ev);
        }
    }

    #[test]
    fn the_bars_follow_the_hello_the_server_sent() {
        let _t = turn();
        new_connection();
        let dir = tmp("bars");
        let mut art = connected(&dir);
        assert!(my_art(|m| m.usage()).is_none(), "nothing before the event reaches the screen's state");
        deliver(&mut art);
        let u = my_art(|m| m.usage()).unwrap();
        assert_eq!(bar_texts("Paintings", &u.paintings), ("Paintings 12 / 100".to_string(), "3.1 / 32 MB".to_string()));
        assert_eq!(bar_texts("Discs", &u.discs), ("Discs 2 / 20".to_string(), "9.3 / 128 MB".to_string()));
        assert!((fill(&u.paintings) - 0.12).abs() < 1e-6, "the count's share is the larger one");
        assert!((fill(&u.discs) - 0.1).abs() < 1e-6, "the count's share (2 of 20) is larger than the bytes' (9.3 of 128 MB)");
        // no limit: an empty bar and plain numbers
        let none = ch::KindUsage { count: 5, count_limit: u32::MAX, bytes: 2 << 20, bytes_limit: u64::MAX };
        assert_eq!((bar_texts("Paintings", &none), fill(&none)), (("Paintings 5".to_string(), "2.0 MB".to_string()), 0.0));
        // the server's cap shows only when it is near
        assert!(!store_near_cap(&u));
        assert!(store_near_cap(&ArtUsage { store_bytes: 1700 << 20, ..u }));
        assert!(!store_near_cap(&ArtUsage { store_cap: u64::MAX, store_bytes: u64::MAX / 2, ..u }));
        // a Hello of a server with Custom Art off: no bars, no server
        art.on_message(&ch::ToClient::Hello(Hello::disabled()).encode().unwrap()).unwrap();
        deliver(&mut art);
        assert!(my_art(|m| m.usage().is_none() && !m.has_server()));
        new_connection();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_and_restore_round_trip_through_the_screens_requests() {
        let _t = turn();
        new_connection();
        let dir = tmp("roundtrip");
        let mut art = connected(&dir);
        deliver(&mut art);
        // the list is asked for once, however often the screen asks
        assert!(my_art(|m| m.needs_list()));
        my_art(|m| {
            m.request_list();
            m.request_list();
        });
        assert!(!my_art(|m| m.needs_list()));
        let mut out = Vec::new();
        pump(&mut art, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(ch::ToServer::decode(&out[0]), Ok(ch::ToServer::ListMine));
        my_art(|m| m.request_list());
        let mut out = Vec::new();
        pump(&mut art, &mut out);
        assert!(out.is_empty(), "not again while the answer is out");
        art.on_message(&ch::ToClient::MyList { more: false, rows: vec![row(1), MyRow { trashed: true, days_left: 5, ..row(2) }] }.encode().unwrap()).unwrap();
        deliver(&mut art);
        assert_eq!(my_art(|m| m.rows().map(<[MyRow]>::len)), Some(2));
        // delete and restore: the requests go out in order
        my_art(|m| {
            m.request_delete([1; 32]);
            m.request_restore([2; 32]);
        });
        let mut out = Vec::new();
        pump(&mut art, &mut out);
        assert_eq!(out.iter().map(|p| ch::ToServer::decode(p).unwrap()).collect::<Vec<_>>(), vec![ch::ToServer::DeleteMine([1; 32]), ch::ToServer::RestoreMine([2; 32])]);
        // the server's answer: Ok clears the status, a refusal names the reason
        art.on_message(&ch::ToClient::MineResult { hash: [1; 32], restore: false, code: Code::Ok }.encode().unwrap()).unwrap();
        deliver(&mut art);
        assert_eq!(my_art(|m| m.status().map(String::from)), None);
        art.on_message(&ch::ToClient::MineResult { hash: [2; 32], restore: true, code: Code::Quota }.encode().unwrap()).unwrap();
        deliver(&mut art);
        assert_eq!(my_art(|m| m.status().map(String::from)).as_deref(), Some("Could not restore it: over your space on this server"));
        // the list that follows replaces the old one
        art.on_message(&ch::ToClient::MyList { more: false, rows: vec![MyRow { trashed: true, days_left: 30, ..row(1) }, MyRow { trashed: true, days_left: 5, ..row(2) }] }.encode().unwrap()).unwrap();
        deliver(&mut art);
        assert!(my_art(|m| m.rows().unwrap().iter().all(|r| r.trashed)));
        new_connection();
        assert!(my_art(|m| m.rows().is_none() && m.usage().is_none()), "a new connection forgets the old server");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_without_a_server_say_so_and_a_vanilla_server_gets_nothing() {
        let _t = turn();
        new_connection();
        let dir = tmp("noserver");
        let mut art = ArtClient::new(ArtCache::new(&dir, 1 << 20));
        my_art(|m| m.request_delete([1; 32]));
        let mut out = Vec::new();
        pump(&mut art, &mut out);
        assert!(out.is_empty());
        assert_eq!(my_art(|m| m.status().map(String::from)).as_deref(), Some("This server has no Custom Art"));
        assert!(!my_art(|m| m.needs_list()), "no list is asked for without a server");
        new_connection();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_mine_asks_for_the_screen_once_and_survives_a_new_connection() {
        let _t = turn();
        new_connection();
        let dir = tmp("open");
        let mut art = connected(&dir);
        assert!(!take_open_request());
        art.on_message(&ch::ToClient::OpenMine.encode().unwrap()).unwrap();
        deliver(&mut art);
        new_connection();
        assert!(take_open_request(), "asked, once");
        assert!(!take_open_request());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_visible_paintings_are_asked_for_once_and_a_disc_preview_asks_for_its_file() {
        let _t = turn();
        new_connection();
        let dir = tmp("thumbs");
        let mut art = connected(&dir);
        deliver(&mut art);
        my_art(|m| m.set_visible(vec![[0xE1; 32], [0xE2; 32]]));
        let mut out = Vec::new();
        pump(&mut art, &mut out);
        assert!(art.is_wanted(&[0xE1; 32]) && art.is_wanted(&[0xE2; 32]));
        let sent: Vec<ch::ToServer> = art.poll().iter().map(|p| ch::ToServer::decode(p).unwrap()).collect();
        assert_eq!(sent, vec![ch::ToServer::Want(vec![([0xE1; 32], 0), ([0xE2; 32], 0)])]);
        // a disc: Play asks for the file; Stop, or Play again, ends it
        my_art(|m| m.toggle_preview([7; 32]));
        assert!(my_art(|m| m.previewing(&[7; 32])));
        pump(&mut art, &mut out);
        assert!(art.is_wanted(&[7; 32]));
        // the server has no such file: no preview, a line says so
        art.on_message(&ch::ToClient::Missing([7; 32]).encode().unwrap()).unwrap();
        deliver(&mut art);
        assert!(!my_art(|m| m.previewing(&[7; 32])));
        assert_eq!(my_art(|m| m.status().map(String::from)).as_deref(), Some("Cannot play it"));
        my_art(|m| m.toggle_preview([8; 32]));
        my_art(|m| m.toggle_preview([8; 32]));
        assert!(!my_art(|m| m.previewing(&[8; 32])), "the second press stops it");
        new_connection();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preview_stops_when_its_file_leaves_the_list() {
        let _t = turn();
        new_connection();
        let dir = tmp("gone");
        let mut art = connected(&dir);
        deliver(&mut art);
        my_art(|m| m.toggle_preview([1; 32]));
        art.on_message(&ch::ToClient::MyList { more: false, rows: vec![MyRow { trashed: true, ..row(1) }] }.encode().unwrap()).unwrap();
        deliver(&mut art);
        assert!(!my_art(|m| m.previewing(&[1; 32])));
        new_connection();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_rows_read_like_the_games_own_lists() {
        let _t = turn();
        let r = row(1);
        assert_eq!(size_text(&r), "2 x 1 blocks, 12 KB");
        assert_eq!(size_text(&MyRow { meta: Meta::Disc { seconds: 65, signal: 1 }, bytes: 3_300_000, ..r.clone() }), "1:05, 3.1 MB");
        assert_eq!(size_text(&MyRow { bytes: 10, ..r.clone() }), "2 x 1 blocks, 1 KB");
        assert!(date_text(&r).contains('/'), "{}", date_text(&r));
        assert!(date_text(&MyRow { shared: true, ..r.clone() }).ends_with(", Shared"));
        assert_eq!(date_text(&MyRow { trashed: true, days_left: 12, ..r.clone() }), "Deleted, 12 days left");
        assert_eq!(date_text(&MyRow { trashed: true, days_left: 1, ..r.clone() }), "Deleted, 1 day left");
        assert_eq!(date_text(&MyRow { trashed: true, days_left: 0, ..r.clone() }), "Deleted, last day");
    }

    #[test]
    fn the_delete_confirm_names_the_uses_when_they_are_known_and_is_a_plain_question_otherwise() {
        let _t = turn();
        let r = row(3);
        assert_eq!(confirm_text(&r, 30), ("Delete 'Art 3'?".to_string(), "It can be restored for 30 days.".to_string()));
        assert_eq!(confirm_text(&r, 0), ("Delete 'Art 3'?".to_string(), String::new()), "purged at once: nothing to say");
        assert_eq!(confirm_text(&MyRow { uses: 3, ..r.clone() }, 30).1, "It is used in 3 places in the world.");
        assert_eq!(confirm_text(&MyRow { uses: 1, ..r.clone() }, 30).1, "It is used in 1 place in the world.");
        assert_eq!(confirm_text(&MyRow { uses: 0, ..r }, 30).1, "It is not used in the world.");
    }
}
