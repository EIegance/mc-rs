//! CUSTOM-ART A2: the server's store of uploaded art (`docs/extensions/custom-art/PLAN.md` section 4). Content addressed: a blob is named by the sha256 of its bytes
//! (64 lowercase hex digits; the name is the only thing ever taken from the network and it is never joined to a path unless it is exactly that), kept in the world
//! folder as `<world>/custom_art/blobs/<hh>/<sha256>.<png|ogg>` with an index `<world>/custom_art/index.json` (written to a temporary file and renamed). The index is
//! owned by the server thread; the blob files are written by the validation worker before the index row exists, so a row always has its file.

use mc_net::art_channel::{self as ch, Kind, Meta};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The state of a stored file. Removal never deletes (items in a chest or a far chunk still point at the hash): a removed hash serves a placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Live,
    /// Waiting for an operator (`ca_approval`, a later slice); served like a live one for now.
    Pending,
    Removed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Live => "live",
            State::Pending => "pending",
            State::Removed => "removed",
        }
    }
    fn from_name(s: &str) -> Option<State> {
        Some(match s {
            "live" => State::Live,
            "pending" => State::Pending,
            "removed" => State::Removed,
            _ => return None,
        })
    }
}

/// One stored file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The 64 lowercase hex digits of the sha256 of the file.
    pub hash: String,
    pub meta: Meta,
    pub uploader: String,
    /// Unix seconds.
    pub created: u64,
    pub bytes: u64,
    pub title: String,
    pub state: State,
}

impl Row {
    pub fn kind(&self) -> Kind {
        self.meta.kind()
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "hash": self.hash, "uploader": self.uploader, "created": self.created, "bytes": self.bytes,
            "title": self.title, "state": self.state.name(),
        });
        match self.meta {
            Meta::Painting { w, h, px } => {
                v["kind"] = "painting".into();
                v["w"] = w.into();
                v["h"] = h.into();
                v["px"] = px.into();
            }
            Meta::Disc { seconds, signal } => {
                v["kind"] = "disc".into();
                v["seconds"] = seconds.into();
                v["signal"] = signal.into();
            }
        }
        v
    }

    fn from_json(v: &Value) -> Option<Row> {
        let hash = v.get("hash")?.as_str()?.to_string();
        if !mc_core::custom_art::tag::valid_hash(&hash) {
            return None;
        }
        let num = |k: &str| v.get(k).and_then(Value::as_u64);
        let meta = match v.get("kind")?.as_str()? {
            "painting" => Meta::Painting { w: num("w")?.try_into().ok()?, h: num("h")?.try_into().ok()?, px: num("px")?.try_into().ok()? },
            "disc" => Meta::Disc { seconds: num("seconds")?.try_into().ok()?, signal: num("signal")?.try_into().ok()? },
            _ => return None,
        };
        Some(Row {
            hash,
            meta,
            uploader: v.get("uploader")?.as_str()?.to_string(),
            created: num("created")?,
            bytes: num("bytes")?,
            title: v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
            state: State::from_name(v.get("state")?.as_str()?)?,
        })
    }
}

/// What a player has stored (live and pending files; removed ones are free again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub bytes: u64,
    pub paintings: u32,
    pub discs: u32,
}

/// The index and the blobs of one world.
pub struct ArtStore {
    dir: PathBuf,
    rows: BTreeMap<String, Row>,
}

/// The path of a blob under `dir` (the world's `custom_art` folder): `blobs/<first two digits>/<hash>.<ext>`. `hash` must be 64 lowercase hex digits.
pub fn blob_path(dir: &Path, hash: &str, kind: Kind) -> Option<PathBuf> {
    mc_core::custom_art::tag::valid_hash(hash).then(|| dir.join("blobs").join(&hash[..2]).join(format!("{hash}.{}", kind.ext())))
}

/// Writes a blob (temporary name, then rename). Called by the validation worker.
pub fn write_blob(dir: &Path, hash: &str, kind: Kind, bytes: &[u8]) -> std::io::Result<()> {
    let path = blob_path(dir, hash, kind).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a hash"))?;
    std::fs::create_dir_all(path.parent().expect("a blob folder"))?;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)
}

impl ArtStore {
    /// Opens (and creates) the store in `dir`. A missing index is an empty store; an index that does not parse is an error (nothing is overwritten).
    pub fn open(dir: impl Into<PathBuf>) -> std::io::Result<ArtStore> {
        let dir = dir.into();
        std::fs::create_dir_all(dir.join("blobs"))?;
        let mut rows = BTreeMap::new();
        match std::fs::read(dir.join("index.json")) {
            Ok(bytes) => {
                let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("custom_art/index.json: {what}"));
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
                for r in v.get("files").and_then(Value::as_array).ok_or_else(|| bad("no files list"))? {
                    let row = Row::from_json(r).ok_or_else(|| bad("a row is malformed"))?;
                    rows.insert(row.hash.clone(), row);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(ArtStore { dir, rows })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, hash_hex: &str) -> Option<&Row> {
        self.rows.get(hash_hex)
    }

    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.values()
    }

    /// What `uploader` has stored (names compare case-insensitively, as player names do).
    pub fn usage(&self, uploader: &str) -> Usage {
        let mut u = Usage::default();
        for r in self.rows.values().filter(|r| r.state != State::Removed && r.uploader.eq_ignore_ascii_case(uploader)) {
            u.bytes += r.bytes;
            match r.kind() {
                Kind::Painting => u.paintings += 1,
                Kind::Disc => u.discs += 1,
            }
        }
        u
    }

    /// Adds a row whose blob file already exists, and saves the index.
    pub fn add(&mut self, row: Row) -> std::io::Result<()> {
        self.rows.insert(row.hash.clone(), row);
        self.save()
    }

    /// Changes a file's state (an operator's removal, a later slice's approval); false for an unknown hash.
    pub fn set_state(&mut self, hash_hex: &str, state: State) -> std::io::Result<bool> {
        let Some(r) = self.rows.get_mut(hash_hex) else { return Ok(false) };
        r.state = state;
        self.save()?;
        Ok(true)
    }

    fn save(&self) -> std::io::Result<()> {
        let v = json!({ "version": 1, "files": self.rows.values().map(Row::to_json).collect::<Vec<_>>() });
        let tmp = self.dir.join("index.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&v).expect("the index serialises"))?;
        std::fs::rename(&tmp, self.dir.join("index.json"))
    }

    /// Up to `len` bytes of the file from `offset` (fewer at its end).
    pub fn read_range(&self, row: &Row, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        let path = blob_path(&self.dir, &row.hash, row.kind()).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a hash"))?;
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::new();
        f.take(len as u64).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

/// The hash of a file as a row key.
pub fn key(hash: &ch::Hash) -> String {
    ch::hex(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("mc_art_store_{}_{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn row(seed: u8, uploader: &str, meta: Meta, bytes: u64) -> Row {
        Row { hash: key(&ch::sha256(&[seed])), meta, uploader: uploader.into(), created: 1_700_000_000, bytes, title: format!("t{seed}"), state: State::Live }
    }

    const PAINTING: Meta = Meta::Painting { w: 2, h: 1, px: 16 };
    const DISC: Meta = Meta::Disc { seconds: 30, signal: 7 };

    #[test]
    fn blob_names_are_only_ever_64_lowercase_hex_digits() {
        let d = Path::new("/w/custom_art");
        let h = ch::hex(&ch::sha256(b"x"));
        assert_eq!(blob_path(d, &h, Kind::Painting).unwrap(), d.join("blobs").join(&h[..2]).join(format!("{h}.png")));
        assert!(blob_path(d, &h, Kind::Disc).unwrap().to_string_lossy().ends_with(".ogg"));
        for bad in ["", "../../etc/passwd", &h[..63], &h.to_uppercase(), &format!("{h}0"), "..", &format!("{}/..", &h[..61])] {
            assert!(blob_path(d, bad, Kind::Painting).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn rows_survive_a_restart_and_usage_counts_per_uploader() {
        let t = Tmp::new("restart");
        let mut s = ArtStore::open(&t.0).unwrap();
        assert!(s.is_empty());
        s.add(row(1, "Alice", PAINTING, 1000)).unwrap();
        s.add(row(2, "alice", DISC, 5000)).unwrap();
        s.add(row(3, "Bob", PAINTING, 700)).unwrap();
        assert_eq!(s.usage("ALICE"), Usage { bytes: 6000, paintings: 1, discs: 1 });
        assert_eq!(s.usage("bob"), Usage { bytes: 700, paintings: 1, discs: 0 });
        assert_eq!(s.usage("nobody"), Usage::default());
        assert!(s.set_state(&key(&ch::sha256(&[2])), State::Removed).unwrap());
        assert!(!s.set_state(&key(&ch::sha256(&[99])), State::Removed).unwrap());
        assert_eq!(s.usage("alice"), Usage { bytes: 1000, paintings: 1, discs: 0 }, "removing frees the quota");
        drop(s);
        let s = ArtStore::open(&t.0).unwrap();
        assert_eq!(s.len(), 3);
        let r = s.row(&key(&ch::sha256(&[1]))).unwrap();
        assert_eq!((r.meta, r.uploader.as_str(), r.bytes, r.title.as_str(), r.state, r.created), (PAINTING, "Alice", 1000, "t1", State::Live, 1_700_000_000));
        assert_eq!(s.row(&key(&ch::sha256(&[2]))).unwrap().state, State::Removed);
        assert_eq!(s.row(&key(&ch::sha256(&[2]))).unwrap().meta, DISC);
        assert!(!t.0.join("index.json.tmp").exists(), "written by rename");
    }

    #[test]
    fn a_broken_index_is_an_error_and_is_not_overwritten() {
        let t = Tmp::new("broken");
        std::fs::create_dir_all(&t.0).unwrap();
        for text in ["not json", "{}", r#"{"files":[{"hash":"../x"}]}"#, r#"{"files":[{"hash":"zz"}]}"#] {
            std::fs::write(t.0.join("index.json"), text).unwrap();
            assert!(ArtStore::open(&t.0).is_err(), "{text}");
            assert_eq!(std::fs::read_to_string(t.0.join("index.json")).unwrap(), text);
        }
    }

    #[test]
    fn blobs_are_written_whole_and_read_in_ranges() {
        let t = Tmp::new("blobs");
        let mut s = ArtStore::open(&t.0).unwrap();
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let hash = key(&ch::sha256(&bytes));
        write_blob(s.dir(), &hash, Kind::Painting, &bytes).unwrap();
        s.add(Row { hash: hash.clone(), meta: PAINTING, uploader: "a".into(), created: 1, bytes: 1000, title: String::new(), state: State::Live }).unwrap();
        let r = s.row(&hash).unwrap().clone();
        assert_eq!(s.read_range(&r, 0, 1000).unwrap(), bytes);
        assert_eq!(s.read_range(&r, 990, 100).unwrap(), bytes[990..]);
        assert_eq!(s.read_range(&r, 400, 10).unwrap(), bytes[400..410]);
        assert!(s.read_range(&r, 5000, 10).unwrap().is_empty());
        assert!(write_blob(s.dir(), "../evil", Kind::Disc, b"x").is_err());
    }
}
