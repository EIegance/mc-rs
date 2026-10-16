//! Reader for oracle golden files written by `oracle/java/src/oracle/Probe.java`.
//!
//! One record per line: `<op> <value> <value> ...`. Values are typed tokens:
//! `i:<i32>`, `l:<i64>`, `z:<0|1>`, `f:<f32 raw bits hex>`, `d:<f64 raw bits hex>`, `x:<bytes hex>`,
//! plus bare marker words such as `in` / `out` that split value lists.

use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum Value {
    I(i32),
    L(i64),
    Z(bool),
    /// Raw bits, so comparisons are exact (NaN payloads, signed zero).
    F(u32),
    D(u64),
}

impl Value {
    pub fn i(self) -> i32 {
        match self {
            Value::I(v) => v,
            other => panic!("expected i32, got {other:?}"),
        }
    }
    pub fn l(self) -> i64 {
        match self {
            Value::L(v) => v,
            other => panic!("expected i64, got {other:?}"),
        }
    }
    pub fn z(self) -> bool {
        match self {
            Value::Z(v) => v,
            other => panic!("expected bool, got {other:?}"),
        }
    }
    pub fn f(self) -> f32 {
        f32::from_bits(self.f_bits())
    }
    pub fn f_bits(self) -> u32 {
        match self {
            Value::F(v) => v,
            other => panic!("expected f32, got {other:?}"),
        }
    }
    pub fn d(self) -> f64 {
        f64::from_bits(self.d_bits())
    }
    pub fn d_bits(self) -> u64 {
        match self {
            Value::D(v) => v,
            other => panic!("expected f64, got {other:?}"),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Value::I(v) => write!(f, "i:{v}"),
            Value::L(v) => write!(f, "l:{v}"),
            Value::Z(v) => write!(f, "z:{}", v as u8),
            Value::F(v) => write!(f, "f:{v:08x} ({})", f32::from_bits(v)),
            Value::D(v) => write!(f, "d:{v:016x} ({})", f64::from_bits(v)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Val(Value),
    Bytes(Vec<u8>),
    /// `u:<hex>`: a Java string as UTF-16 code units (4 hex digits each).
    Units(Vec<u16>),
    Word(String),
}

#[derive(Clone, Debug)]
pub struct Record {
    pub line: usize,
    pub op: String,
    pub tokens: Vec<Token>,
}

impl Record {
    /// The `n`-th token, which must be a value.
    pub fn v(&self, n: usize) -> Value {
        match &self.tokens[n] {
            Token::Val(v) => *v,
            other => panic!("line {}: token {n} is not a value: {other:?}", self.line),
        }
    }

    pub fn bytes(&self, n: usize) -> &[u8] {
        match &self.tokens[n] {
            Token::Bytes(b) => b,
            other => panic!("line {}: token {n} is not bytes: {other:?}", self.line),
        }
    }

    /// The `n`-th token as UTF-16 code units.
    pub fn units(&self, n: usize) -> &[u16] {
        match &self.tokens[n] {
            Token::Units(u) => u,
            other => panic!("line {}: token {n} is not a string: {other:?}", self.line),
        }
    }

    /// Raw tokens after the marker word `word` up to (not including) the marker `until`, or the end.
    pub fn tokens_between(&self, word: &str, until: Option<&str>) -> &[Token] {
        let start = self
            .tokens
            .iter()
            .position(|t| matches!(t, Token::Word(w) if w == word))
            .unwrap_or_else(|| panic!("line {}: no '{word}' marker", self.line))
            + 1;
        let end = until
            .and_then(|u| self.tokens[start..].iter().position(|t| matches!(t, Token::Word(w) if w == u)))
            .map_or(self.tokens.len(), |p| start + p);
        &self.tokens[start..end]
    }

    /// Values following the marker word `word`, up to the next marker or the end of the record.
    pub fn section(&self, word: &str) -> Vec<Value> {
        let start = self
            .tokens
            .iter()
            .position(|t| matches!(t, Token::Word(w) if w == word))
            .unwrap_or_else(|| panic!("line {}: no '{word}' section", self.line));
        self.tokens[start + 1..]
            .iter()
            .take_while(|t| !matches!(t, Token::Word(_)))
            .map(|t| match t {
                Token::Val(v) => *v,
                other => panic!("line {}: unexpected {other:?} in section '{word}'", self.line),
            })
            .collect()
    }
}

/// The directories goldens are looked up in, in order: this checkout's own overlay `oracle/golden-overlay/` (a worktree's
/// captures, see tools/scripts/golden_paths.py; skipped when it does not exist) and the shared `oracle/golden/`.
fn golden_dirs() -> Vec<PathBuf> {
    let oracle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle");
    vec![oracle.join("golden-overlay"), oracle.join("golden")]
}

/// `name` in the first of `dirs` that has it, plain or gzip-framed (`<name>.gz`); the last dir's path when none has it, so
/// the caller's error names the shared file.
fn resolve_in(dirs: &[PathBuf], name: &str) -> PathBuf {
    let gz = format!("{name}.gz");
    dirs.iter()
        .find(|d| d.join(name).exists() || d.join(&gz).exists())
        .or(dirs.last())
        .expect("a golden dir")
        .join(name)
}

fn gz_of(p: &std::path::Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".gz");
    PathBuf::from(s)
}

/// Path of a golden file: in the worktree's `oracle/golden-overlay/` when the overlay has it (plain or `.gz`), else under
/// the shared `oracle/golden/` at the repository root. A `.gz`-only copy is read through `load` / `Lines`, not this path.
pub fn path(name: &str) -> PathBuf {
    resolve_in(&golden_dirs(), name)
}

/// Load and parse a golden file. Panics with a clear message if the oracle has not been run. A golden that only exists
/// gzip-framed (`<name>.gz`) is read from there.
pub fn load(name: &str) -> Vec<Record> {
    load_in(&golden_dirs(), name)
}

fn load_in(dirs: &[PathBuf], name: &str) -> Vec<Record> {
    let p = resolve_in(dirs, name);
    if !p.exists() && gz_of(&p).exists() {
        let mut lines = Lines::open_in(dirs, name);
        return std::iter::from_fn(|| lines.next_record()).collect();
    }
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "cannot read golden file {} ({e}). Generate it with: python -I tools/scripts/oracle.py",
            p.display()
        )
    });
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.is_empty())
        .map(|(n, l)| parse_line(n + 1, l))
        .collect()
}

/// A golden file read lazily, line by line: the plain file when it exists, else `<name>.gz` (gzip-framed: the streamed
/// soak suites, and goldens compressed to save disk on the VMs). The plain file wins as in `load`, so a fresh capture
/// is never shadowed by an older compressed copy. Nothing is kept but the current line.
pub struct Lines {
    reader: Box<dyn std::io::BufRead + Send>,
    line: usize,
    buf: String,
}

impl Lines {
    pub fn open(name: &str) -> Lines {
        Lines::open_in(&golden_dirs(), name)
    }

    /// `open` over an explicit list of dirs (first match wins, the plain file before its `.gz` in a dir).
    fn open_in(dirs: &[PathBuf], name: &str) -> Lines {
        let plain = resolve_in(dirs, name);
        let p = if plain.exists() { plain } else { gz_of(&plain) };
        let f = std::fs::File::open(&p).unwrap_or_else(|e| {
            panic!(
                "cannot read golden file {} ({e}). Generate it with: python -I tools/scripts/oracle.py",
                p.display()
            )
        });
        let reader: Box<dyn std::io::BufRead + Send> = if p.extension().is_some_and(|e| e == "gz") {
            Box::new(std::io::BufReader::with_capacity(1 << 20, flate2::read::GzDecoder::new(std::io::BufReader::with_capacity(1 << 20, f))))
        } else {
            Box::new(std::io::BufReader::with_capacity(1 << 20, f))
        };
        Lines { reader, line: 0, buf: String::new() }
    }

    /// The next non-empty line and its number (from 1), or `None` at the end of the file.
    pub fn next_line(&mut self) -> Option<(usize, &str)> {
        loop {
            self.buf.clear();
            let n = self.reader.read_line(&mut self.buf).unwrap_or_else(|e| panic!("golden line {}: {e}", self.line + 1));
            if n == 0 {
                return None;
            }
            self.line += 1;
            if !self.buf.trim_end_matches(['\n', '\r']).is_empty() {
                break;
            }
        }
        Some((self.line, self.buf.trim_end_matches(['\n', '\r'])))
    }

    /// The next record, or `None` at the end of the file.
    pub fn next_record(&mut self) -> Option<Record> {
        self.next_line().map(|(n, l)| parse_line(n, l))
    }
}

/// A long golden read tick by tick (the soak suites: gigabytes of records, nothing kept that the test has used).
///
/// Records of the `tick_ops` (first value: the tick they belong to) are put into per-tick buckets; records of the
/// `global_ops` are handed out in file order as they are read ([`TickStream::globals`]); every other record after the
/// header is skipped unparsed. The file is in tick order except that a tick's last records may follow the next tick's
/// first ones, so a bucket is complete once a bucketed record `lead` ticks later has been read. After the header a
/// thread of its own reads, decompresses and parses ahead (a bounded queue of batches), while the test runs its ticks.
pub struct TickStream {
    /// The file until the reader thread takes it (the first [`TickStream::take`]).
    lines: Option<Lines>,
    feed: Option<std::sync::mpsc::Receiver<Vec<(bool, Record)>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    tick_ops: Vec<String>,
    global_ops: Vec<String>,
    lead: i32,
    buckets: std::collections::BTreeMap<i32, Vec<Record>>,
    globals: Vec<Record>,
    /// The highest tick of a bucketed record read so far.
    seen: i32,
    eof: bool,
}

impl TickStream {
    pub fn new(name: &str, tick_ops: &[&str], global_ops: &[&str], lead: i32) -> TickStream {
        TickStream {
            lines: Some(Lines::open(name)),
            feed: None,
            reader: None,
            tick_ops: tick_ops.iter().map(|s| s.to_string()).collect(),
            global_ops: global_ops.iter().map(|s| s.to_string()).collect(),
            lead,
            buckets: Default::default(),
            globals: Vec::new(),
            seen: i32::MIN,
            eof: false,
        }
    }

    /// Every record (of any op, parsed) before the first bucketed record of tick `first` or later, which is kept for
    /// its bucket. Called once, first.
    pub fn header(&mut self, first: i32) -> Vec<Record> {
        let lines = self.lines.as_mut().expect("the header is read first");
        let mut out = Vec::new();
        while let Some(r) = lines.next_record() {
            if self.tick_ops.contains(&r.op) {
                let t = r.v(0).i();
                if t >= first {
                    self.seen = t;
                    self.buckets.entry(t).or_default().push(r);
                    return out;
                }
            }
            out.push(r);
        }
        self.eof = true;
        out
    }

    /// The reader thread: the rest of the file's wanted records, parsed, in batches (`true`: bucketed).
    fn start_feed(&mut self) {
        let Some(mut lines) = self.lines.take() else { return };
        let (tick_ops, global_ops) = (self.tick_ops.clone(), self.global_ops.clone());
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<(bool, Record)>>(32);
        self.reader = Some(std::thread::spawn(move || {
            let mut batch = Vec::with_capacity(1024);
            while let Some((n, l)) = lines.next_line() {
                let op = l.split(' ').next().unwrap_or("");
                let bucketed = tick_ops.iter().any(|o| o == op);
                if bucketed || global_ops.iter().any(|o| o == op) {
                    batch.push((bucketed, parse_line(n, l)));
                    if batch.len() == 1024 && tx.send(std::mem::replace(&mut batch, Vec::with_capacity(1024))).is_err() {
                        return;
                    }
                }
            }
            let _ = tx.send(batch);
        }));
        self.feed = Some(rx);
    }

    /// The records of tick `t` in file order (read up to a bucketed record of tick `t + lead`); the buckets of earlier
    /// ticks are dropped.
    pub fn take(&mut self, t: i32) -> Vec<Record> {
        if !self.eof && self.feed.is_none() {
            self.start_feed();
        }
        while !self.eof && self.seen < t + self.lead {
            let Ok(batch) = self.feed.as_ref().expect("the reader").recv() else {
                // the end of the file, or a panic of the reader (a bad token), which fails the test here too
                if self.reader.take().is_some_and(|h| h.join().is_err()) {
                    panic!("the golden's reader thread failed");
                }
                self.eof = true;
                break;
            };
            for (bucketed, r) in batch {
                if bucketed {
                    let k = r.v(0).i();
                    self.seen = self.seen.max(k);
                    self.buckets.entry(k).or_default().push(r);
                } else {
                    self.globals.push(r);
                }
            }
        }
        while self.buckets.first_key_value().is_some_and(|(&k, _)| k < t) {
            self.buckets.pop_first();
        }
        self.buckets.remove(&t).unwrap_or_default()
    }

    /// The global records read so far and not yet handed out, in file order.
    pub fn globals(&mut self) -> Vec<Record> {
        std::mem::take(&mut self.globals)
    }

    /// The highest tick a bucketed record has been read for (the file's last tick once [`TickStream::take`] has passed
    /// it).
    pub fn seen(&self) -> i32 {
        self.seen
    }

    /// Whether the whole file has been read.
    pub fn at_end(&self) -> bool {
        self.eof
    }
}

fn parse_line(line: usize, text: &str) -> Record {
    let mut parts = text.split(' ');
    let op = parts.next().unwrap().to_string();
    let tokens = parts.map(|t| parse_token(line, t)).collect();
    Record { line, op, tokens }
}

fn parse_token(line: usize, t: &str) -> Token {
    let bad = || -> ! { panic!("line {line}: bad token {t:?}") };
    match t.split_once(':') {
        Some(("i", v)) => Token::Val(Value::I(v.parse().unwrap_or_else(|_| bad()))),
        Some(("l", v)) => Token::Val(Value::L(v.parse().unwrap_or_else(|_| bad()))),
        Some(("z", "1")) => Token::Val(Value::Z(true)),
        Some(("z", "0")) => Token::Val(Value::Z(false)),
        Some(("f", v)) => Token::Val(Value::F(u32::from_str_radix(v, 16).unwrap_or_else(|_| bad()))),
        Some(("d", v)) => Token::Val(Value::D(u64::from_str_radix(v, 16).unwrap_or_else(|_| bad()))),
        Some(("x", v)) => {
            let nib = |c: u8| match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => bad(),
            };
            if v.len() % 2 != 0 {
                bad();
            }
            Token::Bytes(v.as_bytes().as_chunks::<2>().0.iter().map(|&[h, l]| nib(h) << 4 | nib(l)).collect())
        }
        Some(("u", v)) => Token::Units(
            (0..v.len())
                .step_by(4)
                .map(|k| u16::from_str_radix(&v[k..k + 4], 16).unwrap_or_else(|_| bad()))
                .collect(),
        ),
        // Result markers such as `err:EOFException` or `werr:UTFDataFormatException` are words.
        None | Some(("err" | "werr", _)) => Token::Word(t.to_string()),
        // `s:` names and `id:count:meta` stacks are words too
        Some(("s", _)) => Token::Word(t.to_string()),
        Some((p, _)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => Token::Word(t.to_string()),
        _ => bad(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A scratch (base, overlay, shared) under the OS temp dir; the shared dir exists, the overlay does not yet.
    fn scratch(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("mc-golden-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (ov, sh) = (base.join("golden-overlay"), base.join("golden"));
        std::fs::create_dir_all(&sh).unwrap();
        (base, ov, sh)
    }

    fn gz(text: &str) -> Vec<u8> {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(text.as_bytes()).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn overlay_wins_and_missing_names_fall_back_to_shared() {
        let (base, ov, sh) = scratch("wins");
        std::fs::write(sh.join("a.golden"), "op i:9\n").unwrap();
        std::fs::write(sh.join("b.golden"), "op i:2\n").unwrap();
        let dirs = [ov.clone(), sh.clone()];
        // no overlay dir at all: everything comes from the shared dir
        assert_eq!(resolve_in(&dirs, "a.golden"), sh.join("a.golden"));
        std::fs::create_dir_all(&ov).unwrap();
        std::fs::write(ov.join("a.golden"), "op i:1\n").unwrap();
        assert_eq!(resolve_in(&dirs, "a.golden"), ov.join("a.golden"));
        assert_eq!(resolve_in(&dirs, "b.golden"), sh.join("b.golden"));
        assert_eq!(load_in(&dirs, "a.golden")[0].v(0).i(), 1);
        assert_eq!(load_in(&dirs, "b.golden")[0].v(0).i(), 2);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_gz_in_the_overlay_shadows_a_plain_shared_file_and_both_forms_read() {
        let (base, ov, sh) = scratch("gz");
        std::fs::create_dir_all(&ov).unwrap();
        std::fs::write(sh.join("c.golden"), "op i:9\n").unwrap();
        std::fs::write(ov.join("c.golden.gz"), gz("op i:1\nop i:2\n")).unwrap();
        std::fs::write(sh.join("d.golden.gz"), gz("op i:3\n")).unwrap();
        let dirs = [ov.clone(), sh.clone()];
        let c = load_in(&dirs, "c.golden");
        assert_eq!(c.iter().map(|r| r.v(0).i()).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(load_in(&dirs, "d.golden")[0].v(0).i(), 3);
        let mut lines = Lines::open_in(&dirs, "c.golden");
        assert_eq!(lines.next_record().unwrap().v(0).i(), 1);
        // a plain file beats its own .gz within a dir, as before
        std::fs::write(ov.join("c.golden"), "op i:5\n").unwrap();
        assert_eq!(load_in(&dirs, "c.golden")[0].v(0).i(), 5);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_missing_golden_resolves_to_the_shared_path() {
        let (base, ov, sh) = scratch("missing");
        let dirs = [ov, sh.clone()];
        assert_eq!(resolve_in(&dirs, "nope.golden"), sh.join("nope.golden"));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_real_dirs_are_the_overlay_then_the_shared_dir() {
        let d = golden_dirs();
        assert!(d[0].ends_with("oracle/golden-overlay") && d[1].ends_with("oracle/golden"), "{d:?}");
    }
}
