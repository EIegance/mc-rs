//! `MCRS|Sugg` (CMD-SUGGEST, the `command_suggestions` client option): structured command suggestions for the chat line. Vanilla's Tab
//! completion (packet 203) answers a flat list of strings; this channel also says where the completed word starts, what kind of argument
//! each candidate is, and what the rest of the command's arguments look like, so the client can show a popup while the player types.
//!
//! A Rust client lists the channel in its `REGISTER` message; the server then answers with [`ToClient::Hello`] (so the client knows it can
//! ask) and answers each [`Request`] with an [`Answer`] carrying the request's `seq` (the client uses only the newest). A server without the
//! channel ignores the unknown payload and never says Hello: the client then falls back to packet 203's plain list.
//!
//! All big endian. Strings: `u16` byte length, then UTF-8. Anything that does not decode is ignored.
//! - client -> server `[VERSION][1][seq u32][flags u8][x i32, y i32, z i32 when flags & 1][line]`: `line` is the chat line up to the cursor (it
//!   starts with `/`); `flags & 1` says the player looks at the block `(x, y, z)` (offered as the coordinates of a position argument).
//! - server -> client `[VERSION][0]`: Hello.
//! - server -> client `[VERSION][2][seq u32][start u16][usage][count u16]` then per item `[kind u8][text][detail]`: the candidates replace the
//!   characters of the line from `start` (a char index) on; `usage` is the remaining arguments of the command from the word being typed;
//!   `detail` is the usage of a sub-command or command candidate (empty otherwise).
//!   After the items an answer may carry the [`Marks`] of the line (an extension of VERSION 1, appended so that a client that does not know
//!   them ignores the bytes and a server that does not send them leaves `marks` `None`): `[1][bad u16][error][count u16]` then one class
//!   byte per word after the command name (see [`Marks`]).

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Sugg";
/// The payload format.
pub const VERSION: u8 = 1;
/// The longest line a request carries (bytes).
pub const MAX_LINE: usize = 256;
/// The most candidates an answer carries.
pub const MAX_ITEMS: usize = 200;
/// The longest string in an answer (bytes); a longer one is cut.
pub const MAX_STR: usize = 400;
/// The most words an answer's marks carry.
pub const MAX_WORDS: usize = 128;
/// A `REGISTER` over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// The most bytes an answer's payload has: a plugin message's length is a signed 16 bit number (a longer one makes the reader parse the rest
/// as packets), so the items that do not fit are left out (the client shows the first ones; 200 items of two 400 byte strings are ~160 kB).
pub const MAX_ANSWER_BYTES: usize = 32000;

const KIND_HELLO: u8 = 0;
const KIND_REQUEST: u8 = 1;
const KIND_ANSWER: u8 = 2;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// What a candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command = 0,
    Player = 1,
    Position = 2,
    /// A block, item, entity, effect, enchantment or biome name.
    Name = 3,
    /// One of a fixed set (gamemode, difficulty, true / false, a sub-command).
    Option = 4,
    Other = 5,
}

impl Kind {
    fn of(b: u8) -> Option<Kind> {
        Some(match b {
            0 => Kind::Command,
            1 => Kind::Player,
            2 => Kind::Position,
            3 => Kind::Name,
            4 => Kind::Option,
            // (a kind a newer peer made up is shown as the plain candidate it is: one new kind must not make an older peer refuse the whole answer)
            _ => Kind::Other,
        })
    }
}

/// One candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub text: String,
    pub detail: String,
}

impl Item {
    pub fn new(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.to_string(), detail: String::new() }
    }
}

/// The client's question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub seq: u32,
    /// The block the player looks at.
    pub target: Option<(i32, i32, i32)>,
    pub line: String,
}

/// How the typed line reads (modern Minecraft colours the arguments and the invalid part red, and says what is wrong above the line).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Marks {
    /// One class per word after the command name: [`WORD_LITERAL`] (a keyword) or [`WORD_ARGUMENT`] (a value), `0` and `1`.
    pub words: Vec<u8>,
    /// The index of the first invalid word of the line (`0` is the command name, `1` the first argument): that word and all after it are
    /// invalid. `None`: the line is valid so far.
    pub bad: Option<usize>,
    /// What is wrong at `bad` ("Unknown command", "Expected integer"); empty when nothing is.
    pub error: String,
}

pub const WORD_LITERAL: u8 = 0;
pub const WORD_ARGUMENT: u8 = 1;
const MARKS_VERSION: u8 = 1;
const NO_BAD: u16 = u16::MAX;

/// The server's answer.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Answer {
    pub seq: u32,
    pub start: usize,
    pub usage: String,
    pub items: Vec<Item>,
    /// `None` from a server that does not send them.
    pub marks: Option<Marks>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToClient {
    Hello,
    Answer(Answer),
}

fn put_str(v: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(MAX_STR);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    v.extend_from_slice(&(end as u16).to_be_bytes());
    v.extend_from_slice(&s.as_bytes()[..end]);
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
    fn string(&mut self, max: usize) -> Option<String> {
        let n = self.u16()? as usize;
        if n > max {
            return None;
        }
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
}

pub fn encode_request(r: &Request) -> Vec<u8> {
    let mut v = vec![VERSION, KIND_REQUEST];
    v.extend_from_slice(&r.seq.to_be_bytes());
    match r.target {
        Some((x, y, z)) => {
            v.push(1);
            for c in [x, y, z] {
                v.extend_from_slice(&c.to_be_bytes());
            }
        }
        None => v.push(0),
    }
    let line: String = r.line.chars().take(MAX_LINE).collect();
    let mut end = line.len().min(MAX_LINE);
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    v.extend_from_slice(&(end as u16).to_be_bytes());
    v.extend_from_slice(&line.as_bytes()[..end]);
    v
}

/// The request of a payload; `None` for another VERSION, kind or a short / over-long one.
pub fn decode_request(d: &[u8]) -> Option<Request> {
    let mut r = Rd(d);
    if r.u8()? != VERSION || r.u8()? != KIND_REQUEST {
        return None;
    }
    let seq = r.u32()?;
    let flags = r.u8()?;
    let target = if flags & 1 != 0 { Some((r.i32()?, r.i32()?, r.i32()?)) } else { None };
    let line = r.string(MAX_LINE)?;
    Some(Request { seq, target, line })
}

pub fn encode(m: &ToClient) -> Vec<u8> {
    match m {
        ToClient::Hello => vec![VERSION, KIND_HELLO],
        ToClient::Answer(a) => {
            let mut v = vec![VERSION, KIND_ANSWER];
            v.extend_from_slice(&a.seq.to_be_bytes());
            v.extend_from_slice(&(a.start.min(u16::MAX as usize) as u16).to_be_bytes());
            put_str(&mut v, &a.usage);
            let want = a.items.len().min(MAX_ITEMS);
            let count_at = v.len();
            v.extend_from_slice(&[0, 0]);
            let mut n = 0usize;
            for i in &a.items[..want] {
                let mark = v.len();
                v.push(i.kind as u8);
                put_str(&mut v, &i.text);
                put_str(&mut v, &i.detail);
                if v.len() > MAX_ANSWER_BYTES {
                    v.truncate(mark);
                    break;
                }
                n += 1;
            }
            v[count_at..count_at + 2].copy_from_slice(&(n as u16).to_be_bytes());
            if let Some(m) = &a.marks {
                v.push(MARKS_VERSION);
                v.extend_from_slice(&m.bad.map_or(NO_BAD, |b| b.min(NO_BAD as usize - 1) as u16).to_be_bytes());
                put_str(&mut v, &m.error);
                let n = m.words.len().min(MAX_WORDS);
                v.extend_from_slice(&(n as u16).to_be_bytes());
                v.extend_from_slice(&m.words[..n]);
            }
            v
        }
    }
}

pub fn decode(d: &[u8]) -> Option<ToClient> {
    let mut r = Rd(d);
    if r.u8()? != VERSION {
        return None;
    }
    match r.u8()? {
        KIND_HELLO => Some(ToClient::Hello),
        KIND_ANSWER => {
            let seq = r.u32()?;
            let start = r.u16()? as usize;
            let usage = r.string(MAX_STR)?;
            let n = r.u16()? as usize;
            if n > MAX_ITEMS {
                return None;
            }
            let mut items = Vec::with_capacity(n);
            for _ in 0..n {
                let kind = Kind::of(r.u8()?)?;
                let text = r.string(MAX_STR)?;
                let detail = r.string(MAX_STR)?;
                items.push(Item { kind, text, detail });
            }
            let marks = (|| {
                // (an answer without the extension ends here; one with a version this client does not know, or a cut one, has none)
                if r.u8()? != MARKS_VERSION {
                    return None;
                }
                let bad = r.u16()?;
                let error = r.string(MAX_STR)?;
                let n = r.u16()? as usize;
                if n > MAX_WORDS {
                    return None;
                }
                let words = r.take(n)?.to_vec();
                Some(Marks { words, bad: (bad != NO_BAD).then_some(bad as usize), error })
            })();
            Some(ToClient::Answer(Answer { seq, start, usage, items, marks }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_round_trip() {
        assert!(CHANNEL.len() <= 20);
        let r = Request { seq: 7, target: Some((-3, 64, 1200)), line: "/tp Ste".to_string() };
        assert_eq!(decode_request(&encode_request(&r)), Some(r));
        let r = Request { seq: 8, target: None, line: "/gi\u{e4}".to_string() };
        assert_eq!(decode_request(&encode_request(&r)), Some(r));
        let a = Answer {
            seq: 9,
            start: 4,
            usage: "<item> [amount]".to_string(),
            items: vec![Item { kind: Kind::Command, text: "give".into(), detail: "<player> <item>".into() }, Item::new(Kind::Player, "Steve")],
            marks: Some(Marks { words: vec![WORD_ARGUMENT, WORD_LITERAL], bad: Some(3), error: "Expected integer".into() }),
        };
        assert_eq!(decode(&encode(&ToClient::Answer(a.clone()))), Some(ToClient::Answer(a)));
        assert_eq!(decode(&encode(&ToClient::Hello)), Some(ToClient::Hello));
    }

    #[test]
    fn a_huge_answer_is_cut_to_what_a_plugin_message_carries() {
        let long = "x".repeat(MAX_STR);
        let items: Vec<Item> = (0..MAX_ITEMS).map(|i| Item { kind: Kind::Name, text: format!("{i:03}{}", "x".repeat(MAX_STR - 3)), detail: long.clone() }).collect();
        let a = Answer { seq: 3, start: 0, usage: long.clone(), items, marks: None };
        let bytes = encode(&ToClient::Answer(a.clone()));
        assert!(bytes.len() <= MAX_ANSWER_BYTES, "{} bytes", bytes.len());
        let Some(ToClient::Answer(back)) = decode(&bytes) else { panic!("an answer") };
        assert!(!back.items.is_empty() && back.items.len() < MAX_ITEMS, "{} items", back.items.len());
        assert_eq!(back.items[..], a.items[..back.items.len()], "the first items, in order");
        // a small answer is untouched
        let small = Answer { seq: 1, start: 0, usage: String::new(), items: a.items[..5].to_vec(), marks: None };
        assert_eq!(decode(&encode(&ToClient::Answer(small.clone()))), Some(ToClient::Answer(small)));
    }

    #[test]
    fn the_marks_are_optional_at_the_end_of_an_answer() {
        let mut a = Answer { seq: 2, start: 1, usage: String::new(), items: vec![Item::new(Kind::Option, "on")], marks: None };
        let plain = encode(&ToClient::Answer(a.clone()));
        // an old server's answer (no marks) decodes with none
        assert_eq!(decode(&plain), Some(ToClient::Answer(a.clone())));
        a.marks = Some(Marks { words: vec![WORD_LITERAL], bad: None, error: String::new() });
        let with = encode(&ToClient::Answer(a.clone()));
        assert_eq!(decode(&with), Some(ToClient::Answer(a.clone())));
        // the marks are appended: a client that stops after the items reads the same answer
        assert!(with.starts_with(&plain));
        // cut marks or another marks version: the answer is still there, without them
        a.marks = None;
        assert_eq!(decode(&with[..with.len() - 1]), Some(ToClient::Answer(a.clone())));
        let mut other = with.clone();
        other[plain.len()] = 9;
        assert_eq!(decode(&other), Some(ToClient::Answer(a)));
    }

    #[test]
    fn a_payload_of_another_shape_is_refused() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode_request(&[]), None);
        let good = encode_request(&Request { seq: 1, target: None, line: "/x".into() });
        assert_eq!(decode_request(&good[..good.len() - 1]), None, "a short line");
        let mut bad = good.clone();
        bad[0] = 9;
        assert_eq!(decode_request(&bad), None, "another VERSION");
        let mut bad = good.clone();
        bad[1] = 2;
        assert_eq!(decode_request(&bad), None, "an answer is no request");
        let a = encode(&ToClient::Answer(Answer { seq: 1, start: 0, usage: String::new(), items: vec![Item::new(Kind::Option, "on")], marks: None }));
        assert_eq!(decode(&a[..a.len() - 1]), None);
        let mut bad = a.clone();
        let kind_at = a.len() - 7; // kind byte of the one item (kind, text length and "on", detail length)
        bad[kind_at] = 9;
        let Some(ToClient::Answer(back)) = decode(&bad) else { panic!("an unknown kind still decodes") };
        assert_eq!(back.items, vec![Item::new(Kind::Other, "on")], "an unknown kind is an Other candidate");
    }

    #[test]
    fn the_sizes_are_bounded() {
        let long = "a".repeat(1000);
        let enc = encode_request(&Request { seq: 1, target: None, line: long });
        assert_eq!(decode_request(&enc).unwrap().line.len(), MAX_LINE);
        let items: Vec<Item> = (0..500).map(|i| Item::new(Kind::Name, &format!("n{i}"))).collect();
        let Some(ToClient::Answer(a)) = decode(&encode(&ToClient::Answer(Answer { seq: 1, start: 0, usage: "u".repeat(2000), items, marks: None }))) else { panic!() };
        assert_eq!(a.items.len(), MAX_ITEMS);
        assert_eq!(a.usage.len(), MAX_STR);
    }

    #[test]
    fn register_lists_are_found() {
        assert!(registers(b"MCRS|Skin\0MCRS|Sugg"));
        assert!(registers(CHANNEL.as_bytes()));
        assert!(!registers(b"MCRS|Sugg2"));
        assert!(!registers(b"MCRS|Skin"));
    }
}
