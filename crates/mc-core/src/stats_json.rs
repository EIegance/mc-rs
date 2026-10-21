//! The JSON reader behind `PlayerStats.deserialize`: argo 2.25's `JdomParser` (`SajParser` + `JsonListenerToJdomAdapter`), bug-for-bug,
//! as the bytecode of `argo-2.25_fixed.jar` reads (checked against the original by `oracle/golden/statsfile.golden`).
//!
//! What the reader does (and a plain JSON reader does not):
//! - the document must start with `{` or `[` at once (no white space before it); only white space (tab, line feed, carriage return,
//!   space) may follow it;
//! - a string holds every character but `"` and `\` as it is (control characters too); `\u` takes the next four characters through
//!   `Integer.parseInt(text, 16)` (a sign and non-ASCII digits are accepted; the value is cast to `char`);
//! - a number is `-? (0 | [1-9][0-9]*) (. [0-9]+)? ((. | E | e) [+-]? [0-9]+)?` (a second `.` after the number reads as an exponent mark);
//! - `true`, `false`, `null` are the next characters after `t`, `f`, `n`, no more is checked;
//! - an object is a `HashMap` of its fields (a repeated name keeps the first position and the last value), copied into a second
//!   `HashMap` (`new HashMap(map)`): `getFields().entrySet().iterator().next()` is the first entry of the copy.
//!
//! Text is kept as UTF-16 code units, as Java strings are.

/// `InvalidSyntaxException`.
#[derive(Debug)]
pub struct Syntax;

/// A `JsonNode`.
#[derive(Debug, Clone)]
pub enum Node {
    /// The fields in file order with a repeated name already merged (first position, last value).
    Object(Vec<(Vec<u16>, Node)>),
    Array(Vec<Node>),
    String(Vec<u16>),
    Number(Vec<u16>),
    /// `true`, `false` or `null`.
    Constant,
}

/// `Character.digit(ch, radix)` for a `char` (Unicode 6.2, as Java 8 has it).
pub fn java_digit(c: u16, radix: u32) -> Option<u32> {
    // the first digit of each run of ten decimal digits (general category Nd) in the Basic Multilingual Plane
    const ZEROS: [u16; 35] = [
        0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946,
        0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let v = if let Some(z) = ZEROS.iter().find(|&&z| c >= z && c < z + 10) {
        Some((c - z) as u32)
    } else if (0x61..=0x7A).contains(&c) {
        Some(c as u32 - 0x61 + 10)
    } else if (0x41..=0x5A).contains(&c) {
        Some(c as u32 - 0x41 + 10)
    } else if (0xFF21..=0xFF3A).contains(&c) {
        Some(c as u32 - 0xFF21 + 10)
    } else if (0xFF41..=0xFF5A).contains(&c) {
        Some(c as u32 - 0xFF41 + 10)
    } else {
        None
    };
    v.filter(|&d| d < radix)
}

/// `Integer.parseInt(s, radix)`; None is a `NumberFormatException`.
pub fn java_parse_int(s: &[u16], radix: u32) -> Option<i32> {
    if s.is_empty() {
        return None;
    }
    let (negative, digits) = match s[0] {
        0x2D => (true, &s[1..]),
        0x2B => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() {
        return None;
    }
    let mut acc: i64 = 0;
    for &c in digits {
        let d = java_digit(c, radix)? as i64;
        acc = acc * radix as i64 + d;
        if acc > i32::MAX as i64 + 1 {
            return None;
        }
    }
    let v = if negative { -acc } else { acc };
    i32::try_from(v).ok()
}

/// `String.hashCode()`.
fn string_hash(s: &[u16]) -> i32 {
    s.iter().fold(0i32, |h, &c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// The iteration order (indices) of a `HashMap` that got `keys` (distinct) one after the other: the table has 16 slots and doubles
/// when it holds more than three quarters of them; a slot keeps its entries in insertion order.
fn hash_map_order(hashes: &[i32]) -> Vec<usize> {
    let mut cap = 16usize;
    while hashes.len() > cap * 3 / 4 {
        cap *= 2;
    }
    order_by_slot(hashes, &(0..hashes.len()).collect::<Vec<_>>(), cap)
}

fn order_by_slot(hashes: &[i32], insertion: &[usize], cap: usize) -> Vec<usize> {
    let slot = |i: usize| ((hashes[i] ^ ((hashes[i] as u32) >> 16) as i32) as usize) & (cap - 1);
    let mut v = insertion.to_vec();
    v.sort_by_key(|&i| slot(i));
    v
}

/// The first entry of `new HashMap(map)` for a map that got `keys` (distinct) in this order: the copy is sized for the entries
/// (`tableSizeFor(size / 0.75 + 1)`) and filled in the first map's iteration order.
pub fn first_of_copy(keys: &[&[u16]]) -> Option<usize> {
    if keys.is_empty() {
        return None;
    }
    let hashes: Vec<i32> = keys.iter().map(|k| string_hash(k)).collect();
    let first_order = hash_map_order(&hashes);
    let t = (keys.len() as f32 / 0.75f32 + 1.0f32) as usize;
    let cap = t.next_power_of_two().max(1);
    order_by_slot(&hashes, &first_order, cap).first().copied()
}

struct Reader<'a> {
    s: &'a [u16],
    i: usize,
    /// `PositionTrackingPushbackReader`'s pushed-back characters (the last pushed is read first).
    back: Vec<u16>,
}

impl Reader<'_> {
    /// `read()`: -1 at the end.
    fn read(&mut self) -> i32 {
        if let Some(c) = self.back.pop() {
            return c as i32;
        }
        match self.s.get(self.i) {
            Some(&c) => {
                self.i += 1;
                c as i32
            }
            None => -1,
        }
    }

    fn unread(&mut self, c: u16) {
        self.back.push(c);
    }

    /// `read(char[n])`: up to `n` characters.
    fn read_n(&mut self, n: usize) -> Vec<u16> {
        let mut out = Vec::new();
        for _ in 0..n {
            let c = self.read();
            if c < 0 {
                break;
            }
            out.push(c as u16);
        }
        out
    }

    /// `readNextNonWhitespaceChar()`: white space is tab, line feed, carriage return and space.
    fn next(&mut self) -> i32 {
        loop {
            let c = self.read();
            if !matches!(c, 9 | 10 | 13 | 32) {
                return c;
            }
        }
    }

    /// `(char) read()`: the end reads as 0xFFFF.
    fn read_char(&mut self) -> u16 {
        self.read() as u16
    }

    fn next_char(&mut self) -> u16 {
        self.next() as u16
    }

    fn object(&mut self) -> Result<Node, Syntax> {
        if self.next_char() != b'{' as u16 {
            return Err(Syntax);
        }
        let mut fields: Vec<(Vec<u16>, Node)> = Vec::new();
        let c = self.next_char();
        self.unread(c);
        if c != b'}' as u16 {
            self.field(&mut fields)?;
        }
        loop {
            match self.next_char() {
                0x2C => self.field(&mut fields)?,
                0x7D => break,
                _ => return Err(Syntax),
            }
        }
        Ok(Node::Object(fields))
    }

    fn field(&mut self, fields: &mut Vec<(Vec<u16>, Node)>) -> Result<(), Syntax> {
        let c = self.next_char();
        if c != b'"' as u16 {
            return Err(Syntax);
        }
        self.unread(c);
        let key = self.string()?;
        if self.next_char() != b':' as u16 {
            return Err(Syntax);
        }
        let value = self.value()?;
        match fields.iter_mut().find(|f| f.0 == key) {
            Some(slot) => slot.1 = value,
            None => fields.push((key, value)),
        }
        Ok(())
    }

    fn array(&mut self) -> Result<Node, Syntax> {
        if self.next_char() != b'[' as u16 {
            return Err(Syntax);
        }
        let mut items = Vec::new();
        let c = self.next_char();
        self.unread(c);
        if c != b']' as u16 {
            items.push(self.value()?);
        }
        loop {
            match self.next_char() {
                0x2C => items.push(self.value()?),
                0x5D => break,
                _ => return Err(Syntax),
            }
        }
        Ok(Node::Array(items))
    }

    fn value(&mut self) -> Result<Node, Syntax> {
        let c = self.next_char();
        match c {
            0x22 => {
                self.unread(c);
                Ok(Node::String(self.string()?))
            }
            0x2D | 0x30..=0x39 => {
                self.unread(c);
                Ok(Node::Number(self.number()?))
            }
            0x5B => {
                self.unread(c);
                self.array()
            }
            0x7B => {
                self.unread(c);
                self.object()
            }
            0x74 => self.word(b"rue"),
            0x66 => self.word(b"alse"),
            0x6E => self.word(b"ull"),
            _ => Err(Syntax),
        }
    }

    /// The characters after `t` / `f` / `n`.
    fn word(&mut self, rest: &[u8]) -> Result<Node, Syntax> {
        let got = self.read_n(rest.len());
        if got.len() == rest.len() && got.iter().zip(rest).all(|(a, b)| *a == *b as u16) {
            Ok(Node::Constant)
        } else {
            Err(Syntax)
        }
    }

    fn string(&mut self) -> Result<Vec<u16>, Syntax> {
        if self.read_char() != b'"' as u16 {
            return Err(Syntax);
        }
        let mut out = Vec::new();
        loop {
            match self.read_char() {
                0x22 => return Ok(out),
                0x5C => out.push(self.escape()?),
                0xFFFF => return Err(Syntax),
                c => out.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<u16, Syntax> {
        Ok(match self.read_char() {
            0x22 => 0x22,
            0x5C => 0x5C,
            0x2F => 0x2F,
            0x62 => 8,
            0x66 => 12,
            0x6E => 10,
            0x72 => 13,
            0x74 => 9,
            0x75 => {
                let hex = self.read_n(4);
                if hex.len() != 4 {
                    return Err(Syntax);
                }
                java_parse_int(&hex, 16).ok_or(Syntax)? as u16
            }
            _ => return Err(Syntax),
        })
    }

    fn digit_token(&mut self, out: &mut Vec<u16>) -> Result<(), Syntax> {
        let c = self.read_char();
        if (0x30..=0x39).contains(&c) {
            out.push(c);
            Ok(())
        } else {
            Err(Syntax)
        }
    }

    fn digit_string(&mut self, out: &mut Vec<u16>) {
        loop {
            let c = self.read_char();
            if (0x30..=0x39).contains(&c) {
                out.push(c);
            } else {
                self.unread(c);
                return;
            }
        }
    }

    fn possible_sign(&mut self, out: &mut Vec<u16>) {
        let c = self.read_char();
        if c == 0x2B || c == 0x2D {
            out.push(c);
        } else {
            self.unread(c);
        }
    }

    fn number(&mut self) -> Result<Vec<u16>, Syntax> {
        let mut out = Vec::new();
        let c = self.read_char();
        if c == 0x2D {
            out.push(c);
        } else {
            self.unread(c);
        }
        let c = self.read_char();
        if c == 0x30 {
            out.push(c);
        } else {
            self.unread(c);
            let c = self.read_char();
            if (0x31..=0x39).contains(&c) {
                out.push(c);
            } else {
                return Err(Syntax);
            }
            self.digit_string(&mut out);
        }
        // possibleFractionalComponent
        let c = self.read_char();
        if c == 0x2E {
            out.push(c);
            self.digit_token(&mut out)?;
            self.digit_string(&mut out);
        } else {
            self.unread(c);
        }
        // possibleExponent: '.' and 'E' write an 'E', 'e' an 'e'
        let c = self.read_char();
        if c == 0x2E || c == 0x45 || c == 0x65 {
            out.push(if c == 0x65 { 0x65 } else { 0x45 });
            self.possible_sign(&mut out);
            self.digit_token(&mut out)?;
            self.digit_string(&mut out);
        } else {
            self.unread(c);
        }
        Ok(out)
    }
}

/// `new JdomParser().parse(text)`: the root node (an object or an array), or `InvalidSyntaxException`.
pub fn parse(text: &str) -> Result<Node, Syntax> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut r = Reader { s: &units, i: 0, back: Vec::new() };
    let c = r.read_char();
    let root = match c {
        0x5B => {
            r.unread(c);
            r.array()?
        }
        0x7B => {
            r.unread(c);
            r.object()?
        }
        _ => return Err(Syntax),
    };
    if r.next() != -1 {
        return Err(Syntax);
    }
    Ok(root)
}
