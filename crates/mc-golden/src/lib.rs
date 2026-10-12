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

/// Path of a golden file under `oracle/golden/` at the repository root.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/golden").join(name)
}

/// Load and parse a golden file. Panics with a clear message if the oracle has not been run.
pub fn load(name: &str) -> Vec<Record> {
    let p = path(name);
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
        Some(("x", v)) => Token::Bytes(
            (0..v.len())
                .step_by(2)
                .map(|k| u8::from_str_radix(&v[k..k + 2], 16).unwrap_or_else(|_| bad()))
                .collect(),
        ),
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
