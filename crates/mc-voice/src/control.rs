//! `MCRS|Voice`, the control channel of proximity voice (PLAN section 2.2, slice V2), a plugin channel of the game connection (packet 250). Every message is
//! `[VERSION][type u8][body]`, big endian. A client lists the channel in its `REGISTER`; a server with voice on answers with the [`Hello`]; a server with voice
//! off sends nothing. The audio itself rides UDP ([`crate::wire`]) or, as the fallback, packet 248 on the same connection.
//!
//! | type | direction | body |
//! |---|---|---|
//! | 1 `Hello` | S2C | `[udp port u16][session u32][key 32][range u16][shout range u16][whisper range u16][max bitrate kbit/s u16]` |
//! | 2 `Ready` | C2S | `[flags u8]` the client built its end of the session (it will be sent voice from now on) |
//! | 3 `Transport` | C2S | `[tcp u8]` 1: this client's audio goes over the game connection (UDP does not get through), 0: UDP again |
//! | 4 `State` | C2S | `[flags u8]` bit 0: this client turned voice off (V4: it is neither heard nor sent voice until it turns it on) |
//! | 5 `GroupCreate` | C2S | `[kind u8][name][password]` (V4; kind 0 normal, 1 isolated; a string is `[len u8][utf-8]`) |
//! | 6 `GroupJoin` | C2S | `[name][password]` |
//! | 7 `GroupLeave` | C2S | empty |
//! | 8 `PlayerStates` | S2C | `[n u8]{[entity i32][flags u8][name]}`: who has voice (bit 0 connected, bit 1 turned off); flags 0 = left |
//! | 9 `Group` | S2C | `[present u8]`, then `[kind u8][name][n u8]{[entity i32]}`: this player's group and its members |
//! | 10 `Notice` | S2C | `[code u8]` why a group request was refused ([`Notice`]) |
//!
//! A message that does not decode is ignored (a vanilla client ignores the whole channel).

use crate::wire::KEY_LEN;

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Voice";
/// The first byte of every message.
pub const VERSION: u8 = 1;
/// A message is at most this long (the Hello is 56 bytes, a `PlayerStates` chunk [`STATES_PER_MESSAGE`] players).
pub const MAX_PAYLOAD: usize = 1024;
/// The players one `PlayerStates` message carries (22 bytes at most each).
pub const STATES_PER_MESSAGE: usize = 40;
/// Longest group name and password, in characters.
pub const MAX_GROUP_TEXT: usize = 16;
/// `Hello.flags`: the server allows groups.
pub const HELLO_GROUPS: u8 = 1;
/// `PlayerState.flags`.
pub const STATE_CONNECTED: u8 = 1;
pub const STATE_DISABLED: u8 = 2;

/// Whether a `REGISTER` payload (NUL-separated channel names) lists [`CHANNEL`].
pub fn registers(data: &[u8]) -> bool {
    data.len() <= 4096 && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// What the server tells a client when voice is on for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    /// The UDP port of the server's voice socket; 0: the server has no UDP socket (TCP only).
    pub udp_port: u16,
    pub session: u32,
    pub key: [u8; KEY_LEN],
    /// The conversational range in blocks, the end of the shout tail, the whisper range.
    pub range: u16,
    pub shout_range: u16,
    pub whisper_range: u16,
    /// The most a client may encode at, kbit/s.
    pub max_bitrate_kbps: u16,
    /// [`HELLO_GROUPS`] (V4).
    pub flags: u8,
}

impl Hello {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![VERSION, 1];
        v.extend_from_slice(&self.udp_port.to_be_bytes());
        v.extend_from_slice(&self.session.to_be_bytes());
        v.extend_from_slice(&self.key);
        for n in [self.range, self.shout_range, self.whisper_range, self.max_bitrate_kbps] {
            v.extend_from_slice(&n.to_be_bytes());
        }
        v.push(self.flags);
        v
    }

    /// Whether the server allows groups.
    pub fn groups_allowed(&self) -> bool {
        self.flags & HELLO_GROUPS != 0
    }
}

/// The kind of a group (V4): a **normal** group's members hear each other at any distance and still hear and are heard by the players near them; an
/// **isolated** group's members hear only each other and nobody outside hears them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Normal,
    Isolated,
}

impl GroupKind {
    fn byte(self) -> u8 {
        match self {
            GroupKind::Normal => 0,
            GroupKind::Isolated => 1,
        }
    }

    fn of(b: u8) -> Option<GroupKind> {
        match b {
            0 => Some(GroupKind::Normal),
            1 => Some(GroupKind::Isolated),
            _ => None,
        }
    }
}

/// Why the server refused a group request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    GroupsOff = 1,
    NameTaken = 2,
    NoSuchGroup = 3,
    WrongPassword = 4,
    BadName = 5,
    TooManyTries = 6,
    TooManyGroups = 7,
    /// A group request came within a second of the last one (`server-hardening`): ask again.
    TooFast = 8,
}

impl Notice {
    pub fn of(code: u8) -> Option<Notice> {
        Some(match code {
            1 => Notice::GroupsOff,
            2 => Notice::NameTaken,
            3 => Notice::NoSuchGroup,
            4 => Notice::WrongPassword,
            5 => Notice::BadName,
            6 => Notice::TooManyTries,
            7 => Notice::TooManyGroups,
            8 => Notice::TooFast,
            _ => return None,
        })
    }

    /// The line the client shows.
    pub fn text(self) -> &'static str {
        match self {
            Notice::GroupsOff => "Groups are turned off on this server.",
            Notice::NameTaken => "A group with that name exists.",
            Notice::NoSuchGroup => "There is no group with that name.",
            Notice::WrongPassword => "Wrong password.",
            Notice::BadName => "Use 1 to 16 letters, digits or spaces.",
            Notice::TooManyTries => "Too many wrong tries, wait a moment.",
            Notice::TooManyGroups => "The server has too many groups.",
            Notice::TooFast => "Wait a moment and try again.",
        }
    }
}

/// One player's voice state as the server announces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub eid: i32,
    pub flags: u8,
    pub name: String,
}

/// The group a client is in, with its members' entity ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupInfo {
    pub kind: GroupKind,
    pub name: String,
    pub members: Vec<i32>,
}

fn put_str(v: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(255);
    v.push(n as u8);
    v.extend_from_slice(&b[..n]);
}

/// Reads a `[len][utf-8]` string at `*at`.
fn take_str(d: &[u8], at: &mut usize) -> Option<String> {
    let n = *d.get(*at)? as usize;
    let bytes = d.get(*at + 1..*at + 1 + n)?;
    *at += 1 + n;
    String::from_utf8(bytes.to_vec()).ok()
}

/// A decoded message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Hello(Hello),
    Ready { flags: u8 },
    Transport { tcp: bool },
    State { disabled: bool },
    GroupCreate { kind: GroupKind, name: String, password: String },
    GroupJoin { name: String, password: String },
    GroupLeave,
    PlayerStates(Vec<PlayerState>),
    Group(Option<GroupInfo>),
    Notice(Notice),
}

const HELLO_LEN: usize = 2 + 2 + 4 + KEY_LEN + 8 + 1;

/// Decodes a message; `None` for another version, an unknown type, a cut or over-long body.
pub fn decode(d: &[u8]) -> Option<Message> {
    if d.len() < 2 || d.len() > MAX_PAYLOAD || d[0] != VERSION {
        return None;
    }
    let body = &d[2..];
    match d[1] {
        1 => {
            if d.len() != HELLO_LEN {
                return None;
            }
            let u16_at = |i: usize| u16::from_be_bytes([body[i], body[i + 1]]);
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&body[6..6 + KEY_LEN]);
            let t = 6 + KEY_LEN;
            Some(Message::Hello(Hello {
                udp_port: u16_at(0),
                session: u32::from_be_bytes([body[2], body[3], body[4], body[5]]),
                key,
                range: u16_at(t),
                shout_range: u16_at(t + 2),
                whisper_range: u16_at(t + 4),
                max_bitrate_kbps: u16_at(t + 6),
                flags: body[t + 8],
            }))
        }
        2 if body.len() == 1 => Some(Message::Ready { flags: body[0] }),
        3 if body.len() == 1 && body[0] <= 1 => Some(Message::Transport { tcp: body[0] == 1 }),
        4 if body.len() == 1 => Some(Message::State { disabled: body[0] & 1 != 0 }),
        5 => {
            let kind = GroupKind::of(*body.first()?)?;
            let mut at = 1;
            let name = take_str(body, &mut at)?;
            let password = take_str(body, &mut at)?;
            (at == body.len()).then_some(Message::GroupCreate { kind, name, password })
        }
        6 => {
            let mut at = 0;
            let name = take_str(body, &mut at)?;
            let password = take_str(body, &mut at)?;
            (at == body.len()).then_some(Message::GroupJoin { name, password })
        }
        7 if body.is_empty() => Some(Message::GroupLeave),
        8 => {
            let n = *body.first()? as usize;
            let mut at = 1;
            let mut v = Vec::with_capacity(n.min(STATES_PER_MESSAGE));
            for _ in 0..n {
                let eid = i32::from_be_bytes(body.get(at..at + 4)?.try_into().ok()?);
                let flags = *body.get(at + 4)?;
                at += 5;
                v.push(PlayerState { eid, flags, name: take_str(body, &mut at)? });
            }
            (at == body.len()).then_some(Message::PlayerStates(v))
        }
        9 => match *body.first()? {
            0 if body.len() == 1 => Some(Message::Group(None)),
            1 => {
                let kind = GroupKind::of(*body.get(1)?)?;
                let mut at = 2;
                let name = take_str(body, &mut at)?;
                let n = *body.get(at)? as usize;
                at += 1;
                let mut members = Vec::with_capacity(n);
                for _ in 0..n {
                    members.push(i32::from_be_bytes(body.get(at..at + 4)?.try_into().ok()?));
                    at += 4;
                }
                (at == body.len()).then_some(Message::Group(Some(GroupInfo { kind, name, members })))
            }
            _ => None,
        },
        10 if body.len() == 1 => Notice::of(body[0]).map(Message::Notice),
        _ => None,
    }
}

pub fn encode_ready(flags: u8) -> Vec<u8> {
    vec![VERSION, 2, flags]
}

pub fn encode_transport(tcp: bool) -> Vec<u8> {
    vec![VERSION, 3, tcp as u8]
}

pub fn encode_state(disabled: bool) -> Vec<u8> {
    vec![VERSION, 4, disabled as u8]
}

pub fn encode_group_create(kind: GroupKind, name: &str, password: &str) -> Vec<u8> {
    let mut v = vec![VERSION, 5, kind.byte()];
    put_str(&mut v, name);
    put_str(&mut v, password);
    v
}

pub fn encode_group_join(name: &str, password: &str) -> Vec<u8> {
    let mut v = vec![VERSION, 6];
    put_str(&mut v, name);
    put_str(&mut v, password);
    v
}

pub fn encode_group_leave() -> Vec<u8> {
    vec![VERSION, 7]
}

/// One `PlayerStates` message for at most [`STATES_PER_MESSAGE`] players (the caller chunks).
pub fn encode_player_states(states: &[PlayerState]) -> Vec<u8> {
    let states = &states[..states.len().min(STATES_PER_MESSAGE)];
    let mut v = vec![VERSION, 8, states.len() as u8];
    for s in states {
        v.extend_from_slice(&s.eid.to_be_bytes());
        v.push(s.flags);
        put_str(&mut v, &s.name);
    }
    v
}

pub fn encode_group(info: Option<&GroupInfo>) -> Vec<u8> {
    let mut v = vec![VERSION, 9];
    match info {
        None => v.push(0),
        Some(g) => {
            v.push(1);
            v.push(g.kind.byte());
            put_str(&mut v, &g.name);
            let members = &g.members[..g.members.len().min(255)];
            v.push(members.len() as u8);
            for m in members {
                v.extend_from_slice(&m.to_be_bytes());
            }
        }
    }
    v
}

pub fn encode_notice(n: Notice) -> Vec<u8> {
    vec![VERSION, 10, n as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        Hello { udp_port: 25565, session: 0xCAFE_F00D, key: core::array::from_fn(|i| i as u8), range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48, flags: HELLO_GROUPS }
    }

    #[test]
    fn every_message_round_trips() {
        let h = hello();
        assert_eq!(h.encode().len(), HELLO_LEN);
        assert_eq!(decode(&h.encode()), Some(Message::Hello(h.clone())));
        assert_eq!(decode(&encode_ready(3)), Some(Message::Ready { flags: 3 }));
        assert_eq!(decode(&encode_transport(true)), Some(Message::Transport { tcp: true }));
        assert_eq!(decode(&encode_transport(false)), Some(Message::Transport { tcp: false }));
        assert!(h.groups_allowed());
    }

    #[test]
    fn the_v4_messages_round_trip() {
        assert_eq!(decode(&encode_state(true)), Some(Message::State { disabled: true }));
        assert_eq!(decode(&encode_state(false)), Some(Message::State { disabled: false }));
        let m = decode(&encode_group_create(GroupKind::Isolated, "Miners", "pw")).unwrap();
        assert_eq!(m, Message::GroupCreate { kind: GroupKind::Isolated, name: "Miners".into(), password: "pw".into() });
        assert_eq!(decode(&encode_group_join("Miners", "")), Some(Message::GroupJoin { name: "Miners".into(), password: String::new() }));
        assert_eq!(decode(&encode_group_leave()), Some(Message::GroupLeave));
        let states = vec![PlayerState { eid: 7, flags: STATE_CONNECTED, name: "Alice".into() }, PlayerState { eid: -3, flags: 0, name: "Bob".into() }];
        assert_eq!(decode(&encode_player_states(&states)), Some(Message::PlayerStates(states)));
        assert_eq!(decode(&encode_player_states(&[])), Some(Message::PlayerStates(vec![])));
        let g = GroupInfo { kind: GroupKind::Normal, name: "Home".into(), members: vec![1, 2, 300] };
        assert_eq!(decode(&encode_group(Some(&g))), Some(Message::Group(Some(g))));
        assert_eq!(decode(&encode_group(None)), Some(Message::Group(None)));
        for n in 1..=8u8 {
            let notice = Notice::of(n).unwrap();
            assert_eq!(decode(&encode_notice(notice)), Some(Message::Notice(notice)));
            assert!(!notice.text().is_empty());
        }
        // a full chunk of long names fits a message
        let full: Vec<PlayerState> = (0..STATES_PER_MESSAGE as i32).map(|i| PlayerState { eid: i, flags: 1, name: "x".repeat(16) }).collect();
        let bytes = encode_player_states(&full);
        assert!(bytes.len() <= MAX_PAYLOAD, "{}", bytes.len());
        assert_eq!(decode(&bytes), Some(Message::PlayerStates(full)));
    }

    #[test]
    fn cut_or_forged_v4_messages_are_refused() {
        let create = encode_group_create(GroupKind::Normal, "Home", "pw");
        for cut in 2..create.len() {
            assert_eq!(decode(&create[..cut]), None, "cut at {cut}");
        }
        let mut extra = create.clone();
        extra.push(0);
        assert_eq!(decode(&extra), None);
        assert_eq!(decode(&[VERSION, 5, 2, 0, 0]), None, "unknown group kind");
        assert_eq!(decode(&[VERSION, 6, 5, b'a']), None, "length past the end");
        assert_eq!(decode(&[VERSION, 6, 2, 0xFF, 0xFE, 0]), None, "not utf-8");
        assert_eq!(decode(&[VERSION, 7, 0]), None);
        assert_eq!(decode(&[VERSION, 8, 3]), None, "count without entries");
        assert_eq!(decode(&[VERSION, 9, 2]), None);
        assert_eq!(decode(&[VERSION, 10, 0]), None);
        assert_eq!(decode(&[VERSION, 10, 99]), None);
        assert_eq!(decode(&[VERSION, 4]), None);
    }

    #[test]
    fn bad_messages_are_refused() {
        let good = hello().encode();
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[1]), None);
        let mut other_version = good.clone();
        other_version[0] = 2;
        assert_eq!(decode(&other_version), None);
        assert_eq!(decode(&good[..good.len() - 1]), None, "cut");
        let mut long = good.clone();
        long.push(0);
        assert_eq!(decode(&long), None, "trailing byte");
        assert_eq!(decode(&[VERSION, 99, 0]), None, "unknown type");
        assert_eq!(decode(&[VERSION, 3, 2]), None, "transport must be 0 or 1");
        assert_eq!(decode(&[VERSION, 2]), None);
        assert_eq!(decode(&vec![VERSION; MAX_PAYLOAD + 1]), None);
    }

    #[test]
    fn the_register_list_names_the_channel() {
        assert!(registers(b"MCRS|Skin\0MCRS|Voice"));
        assert!(registers(CHANNEL.as_bytes()));
        assert!(!registers(b"MCRS|Voice2"));
        assert!(!registers(b""));
        assert!(CHANNEL.len() <= 20);
    }
}
