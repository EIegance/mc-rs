//! The seam between the game connection (`net_client`, game thread) and the voice thread (VOICE V2): the server's `MCRS|Voice` Hello arrives on the
//! connection and waits here for the voice engine; what the engine's link wants to send over the connection (control messages, the TCP fallback's frames)
//! waits here for the connection to take it, and the frames of packet 248 wait for the engine. Plain queues behind one mutex; the voice thread never touches
//! the connection and the connection never touches audio.
//!
//! V4 adds what the server tells every client about the others: who has voice (`PlayerStates`, the grey "voice off" icon), this player's group
//! (`Group`) and why a group request was refused (`Notice`), and the requests the Voice screen sends (create, join, leave, voice off).

use mc_voice::control::{self, GroupInfo, GroupKind, Hello, Message, Notice, STATE_DISABLED};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a refusal stays on the Voice screen.
const NOTICE_SHOWN: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Bridge {
    /// The Hello of the connection's server and the address its voice socket shares with the game port.
    pub hello: Option<(Hello, IpAddr)>,
    /// Counts every new Hello and every reset, so the engine knows to rebuild its link.
    pub generation: u64,
    /// Packet 248 bodies (`Voice` payloads) from the server, for the link.
    pub tcp_in: Vec<Vec<u8>>,
    /// `MCRS|Voice` messages for the server.
    pub control_out: Vec<Vec<u8>>,
    /// `Mic` payloads for packet 248.
    pub tcp_out: Vec<Vec<u8>>,
    /// Who has voice, by entity id: `(flags, name)` as the server announced (a player not in the table has none).
    pub states: BTreeMap<i32, (u8, String)>,
    /// Counts the changes of `states` (the engine copies the names when it moves).
    pub states_version: u64,
    /// The server's player list arrived at least once (before it, "no entry" says nothing).
    pub states_known: bool,
    /// This player's group.
    pub group: Option<GroupInfo>,
    /// The last refusal and when it came.
    pub notice: Option<(Notice, Instant)>,
    /// The last "voice off" state told to the server (`None`: nothing sent, the server assumes on).
    pub sent_disabled: Option<bool>,
    /// The next UDP datagram counter of this session (the engine writes it back; a rebuilt link resumes there, a new Hello starts at 0).
    pub send_counter: u64,
}

pub static BRIDGE: Mutex<Bridge> = Mutex::new(Bridge {
    hello: None,
    generation: 0,
    tcp_in: Vec::new(),
    control_out: Vec::new(),
    tcp_out: Vec::new(),
    states: BTreeMap::new(),
    states_version: 0,
    states_known: false,
    group: None,
    notice: None,
    sent_disabled: None,
    send_counter: 0,
});

/// The most control messages that wait for the connection (a frame's worth is a handful).
const MAX_CONTROL_OUT: usize = 64;

/// A `MCRS|Voice` message from the server: the Hello starts a session; the player states, the group and the notices are kept while one exists
/// (anything else is ignored; a message that does not decode too).
pub fn on_control(data: &[u8], server_ip: IpAddr) {
    match control::decode(data) {
        Some(Message::Hello(h)) => {
            let mut b = BRIDGE.lock().unwrap();
            b.hello = Some((h, server_ip));
            b.generation += 1;
            b.tcp_in.clear();
            b.control_out.clear();
            b.tcp_out.clear();
            b.states.clear();
            b.states_version += 1;
            b.states_known = false;
            b.group = None;
            b.notice = None;
            b.sent_disabled = None;
            b.send_counter = 0;
        }
        Some(Message::PlayerStates(list)) => {
            let mut b = BRIDGE.lock().unwrap();
            if b.hello.is_none() {
                return;
            }
            for s in list {
                if s.flags == 0 {
                    b.states.remove(&s.eid);
                } else {
                    b.states.insert(s.eid, (s.flags, s.name));
                }
            }
            b.states_known = true;
            b.states_version += 1;
        }
        Some(Message::Group(g)) => {
            let mut b = BRIDGE.lock().unwrap();
            if b.hello.is_some() {
                b.group = g;
                b.notice = None;
            }
        }
        Some(Message::Notice(n)) => {
            let mut b = BRIDGE.lock().unwrap();
            if b.hello.is_some() {
                b.notice = Some((n, Instant::now()));
            }
        }
        _ => {}
    }
}

/// A packet 248 from the server (a `Voice` payload).
pub fn on_tcp_voice(body: Vec<u8>) {
    let mut b = BRIDGE.lock().unwrap();
    // (only while a session exists, and never more than a second of frames per speaker piles up)
    if b.hello.is_some() && b.tcp_in.len() < 512 {
        b.tcp_in.push(body);
    }
}

/// The connection ended or a new one starts: the session is over.
pub fn reset() {
    let mut b = BRIDGE.lock().unwrap();
    if b.hello.is_some() {
        b.generation += 1;
    }
    *b = Bridge { generation: b.generation, states_version: b.states_version + 1, ..Bridge::default() };
}

/// What the connection should send now: `(MCRS|Voice messages, Mic payloads for packet 248)`.
pub fn take_outgoing() -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut b = BRIDGE.lock().unwrap();
    (std::mem::take(&mut b.control_out), std::mem::take(&mut b.tcp_out))
}

/// Whether a session is waiting for (or served by) the engine.
pub fn has_session() -> bool {
    BRIDGE.lock().unwrap().hello.is_some()
}

/// Queues a control message for the server (only while a session exists).
fn send(b: &mut Bridge, msg: Vec<u8>) {
    if b.hello.is_some() && b.control_out.len() < MAX_CONTROL_OUT {
        b.control_out.push(msg);
    }
}

/// Tells the server whether this player has turned voice off (only when it changed since the last time; a player who never turned it off tells nothing).
pub fn sync_state(disabled: bool) {
    let mut b = BRIDGE.lock().unwrap();
    if b.hello.is_none() {
        return;
    }
    if b.sent_disabled.unwrap_or(false) != disabled {
        send(&mut b, control::encode_state(disabled));
    }
    b.sent_disabled = Some(disabled);
}

/// The Voice screen's requests.
pub fn create_group(kind: GroupKind, name: &str, password: &str) {
    send(&mut BRIDGE.lock().unwrap(), control::encode_group_create(kind, name, password));
}

pub fn join_group(name: &str, password: &str) {
    send(&mut BRIDGE.lock().unwrap(), control::encode_group_join(name, password));
}

pub fn leave_group() {
    send(&mut BRIDGE.lock().unwrap(), control::encode_group_leave());
}

/// This player's group, if any.
pub fn group() -> Option<GroupInfo> {
    BRIDGE.lock().unwrap().group.clone()
}

/// Whether the server allows groups (false without a session).
pub fn groups_allowed() -> bool {
    BRIDGE.lock().unwrap().hello.as_ref().is_some_and(|(h, _)| h.groups_allowed())
}

/// The refusal the screen shows, while it is fresh.
pub fn notice() -> Option<Notice> {
    BRIDGE.lock().unwrap().notice.filter(|(_, at)| at.elapsed() < NOTICE_SHOWN).map(|(n, _)| n)
}

/// The name a player of the voice table is announced with.
pub fn name_of_eid(eid: i32) -> Option<String> {
    BRIDGE.lock().unwrap().states.get(&eid).map(|(_, n)| n.clone())
}

/// Whether the voice table says this player (by name, without regard to case) has no voice: not connected or turned off. `false` until the table
/// arrived (no news is not bad news) and without a session.
pub fn is_off(name: &str) -> bool {
    let b = BRIDGE.lock().unwrap();
    if b.hello.is_none() || !b.states_known {
        return false;
    }
    !b.states.values().any(|(flags, n)| n.eq_ignore_ascii_case(name) && flags & STATE_DISABLED == 0)
}

/// Hooks for the tests of other modules (the bridge is a process-wide static: the tests that use it take this lock).
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub fn serial() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a session (as the server's Hello does).
    pub fn start_session() {
        reset();
        let h = Hello { udp_port: 1234, session: 9, key: [1; 32], range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48, flags: mc_voice::control::HELLO_GROUPS };
        on_control(&h.encode(), "10.0.0.5".parse().unwrap());
    }

    /// The fallback frames the engine has not taken yet.
    pub fn tcp_in_len() -> usize {
        BRIDGE.lock().unwrap().tcp_in.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_voice::control::{PlayerState, HELLO_GROUPS, STATE_CONNECTED};

    fn hello() -> Hello {
        Hello { udp_port: 1234, session: 9, key: [1; 32], range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48, flags: HELLO_GROUPS }
    }

    fn ip() -> IpAddr {
        "127.0.0.1".parse().unwrap()
    }

    /// The bridge is a process-wide static: the tests that use it run one at a time.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        super::test_support::serial()
    }

    #[test]
    fn the_hello_starts_a_session_and_reset_ends_it_and_junk_changes_nothing() {
        let _g = serial();
        reset();
        let g0 = BRIDGE.lock().unwrap().generation;
        assert!(!has_session());
        on_control(&[1, 2, 3], "127.0.0.1".parse().unwrap());
        on_control(&control::encode_ready(0), "127.0.0.1".parse().unwrap());
        assert!(!has_session() && BRIDGE.lock().unwrap().generation == g0);
        on_tcp_voice(vec![1; 20]);
        assert!(BRIDGE.lock().unwrap().tcp_in.is_empty(), "no session: no frames kept");
        on_control(&hello().encode(), "10.0.0.5".parse().unwrap());
        assert!(has_session());
        assert_eq!(BRIDGE.lock().unwrap().generation, g0 + 1);
        on_tcp_voice(vec![1; 20]);
        assert_eq!(BRIDGE.lock().unwrap().tcp_in.len(), 1);
        BRIDGE.lock().unwrap().control_out.push(vec![7]);
        BRIDGE.lock().unwrap().tcp_out.push(vec![8]);
        assert_eq!(take_outgoing(), (vec![vec![7]], vec![vec![8]]));
        assert_eq!(take_outgoing(), (vec![], vec![]));
        for _ in 0..600 {
            on_tcp_voice(vec![0; 10]);
        }
        assert!(BRIDGE.lock().unwrap().tcp_in.len() <= 512);
        reset();
        assert!(!has_session());
        assert_eq!(BRIDGE.lock().unwrap().generation, g0 + 2);
        assert!(BRIDGE.lock().unwrap().tcp_in.is_empty());
    }

    #[test]
    fn a_new_hello_and_a_reset_zero_the_send_counter_but_a_rebuilt_link_keeps_it() {
        let _g = serial();
        reset();
        on_control(&hello().encode(), ip());
        BRIDGE.lock().unwrap().send_counter = 77;
        // (the engine rebuilds its link from the same Hello: nothing here touches the counter)
        on_control(&control::encode_ready(0), ip());
        assert_eq!(BRIDGE.lock().unwrap().send_counter, 77);
        on_control(&hello().encode(), ip());
        assert_eq!(BRIDGE.lock().unwrap().send_counter, 0, "a new session starts at 0");
        BRIDGE.lock().unwrap().send_counter = 5;
        reset();
        assert_eq!(BRIDGE.lock().unwrap().send_counter, 0);
    }

    #[test]
    fn leaving_the_world_ends_the_session_and_releases_the_engine() {
        let _g = serial();
        reset();
        on_control(&hello().encode(), "10.0.0.5".parse().unwrap());
        let s = crate::voice::Settings::from_words(&|_| None);
        assert!(s.enabled && !s.mic_test);
        assert!(crate::voice::engine_wanted(&s, has_session()), "a session wants the engine and the microphone");
        // (every exit path of the client calls this: disconnect, kick, Save and Quit)
        crate::voice::end_session();
        assert!(!has_session());
        assert!(!crate::voice::engine_wanted(&s, has_session()), "the title screen keeps no microphone open");
        assert!(crate::voice::engine::HOST.lock().unwrap_or_else(|e| e.into_inner()).is_none());
        // (the Voice screen's mic test is the player's own request and stays)
        let test = crate::voice::Settings { mic_test: true, ..s };
        assert!(crate::voice::engine_wanted(&test, false));
    }

    #[test]
    fn the_server_tells_who_has_voice_and_a_player_without_an_entry_is_off() {
        let _g = serial();
        reset();
        // no session: nothing is "off" (no icons at all)
        assert!(!is_off("Alice"));
        on_control(&control::encode_player_states(&[PlayerState { eid: 1, flags: STATE_CONNECTED, name: "Alice".into() }]), ip());
        assert!(!is_off("Alice"), "states without a session are ignored");
        on_control(&hello().encode(), ip());
        assert!(!is_off("Bob"), "the table has not arrived: no news");
        on_control(
            &control::encode_player_states(&[
                PlayerState { eid: 1, flags: STATE_CONNECTED, name: "Alice".into() },
                PlayerState { eid: 2, flags: STATE_CONNECTED | STATE_DISABLED, name: "Bob".into() },
            ]),
            ip(),
        );
        assert!(!is_off("alice"), "connected, any case");
        assert!(is_off("Bob"), "turned voice off");
        assert!(is_off("Carol"), "never had voice");
        assert_eq!(name_of_eid(2).as_deref(), Some("Bob"));
        // Bob turns it on, Alice leaves
        let v0 = BRIDGE.lock().unwrap().states_version;
        on_control(
            &control::encode_player_states(&[PlayerState { eid: 2, flags: STATE_CONNECTED, name: "Bob".into() }, PlayerState { eid: 1, flags: 0, name: "Alice".into() }]),
            ip(),
        );
        assert!(!is_off("Bob") && is_off("Alice"));
        assert_eq!(name_of_eid(1), None);
        assert!(BRIDGE.lock().unwrap().states_version > v0);
        // a new Hello starts over
        on_control(&hello().encode(), ip());
        assert!(BRIDGE.lock().unwrap().states.is_empty() && !is_off("Alice"));
        reset();
        assert!(!is_off("Alice") && name_of_eid(2).is_none());
    }

    #[test]
    fn the_group_and_the_notices_follow_the_server() {
        let _g = serial();
        reset();
        on_control(&control::encode_notice(Notice::WrongPassword), ip());
        assert_eq!(notice(), None, "no session");
        on_control(&hello().encode(), ip());
        assert!(groups_allowed());
        assert_eq!(group(), None);
        on_control(&control::encode_notice(Notice::WrongPassword), ip());
        assert_eq!(notice(), Some(Notice::WrongPassword));
        let info = GroupInfo { kind: GroupKind::Isolated, name: "Base".into(), members: vec![1, 2] };
        on_control(&control::encode_group(Some(&info)), ip());
        assert_eq!(group(), Some(info), "a group clears the old refusal");
        assert_eq!(notice(), None);
        on_control(&control::encode_group(None), ip());
        assert_eq!(group(), None);
        // an old refusal fades
        BRIDGE.lock().unwrap().notice = Some((Notice::NameTaken, Instant::now() - NOTICE_SHOWN - Duration::from_secs(1)));
        assert_eq!(notice(), None);
        // a server that does not allow groups says so in the Hello
        on_control(&Hello { flags: 0, ..hello() }.encode(), ip());
        assert!(!groups_allowed());
        reset();
        assert!(!groups_allowed());
    }

    #[test]
    fn requests_are_queued_for_the_connection_only_while_a_session_exists() {
        let _g = serial();
        reset();
        create_group(GroupKind::Normal, "Home", "pw");
        join_group("Home", "pw");
        leave_group();
        sync_state(true);
        assert_eq!(take_outgoing().0, Vec::<Vec<u8>>::new(), "no session: nothing queued");
        on_control(&hello().encode(), ip());
        // a player who never turned voice off tells nothing
        sync_state(false);
        sync_state(false);
        assert!(take_outgoing().0.is_empty());
        create_group(GroupKind::Isolated, "Home", "pw");
        join_group("Home", "");
        leave_group();
        sync_state(true);
        sync_state(true);
        sync_state(false);
        let sent: Vec<Message> = take_outgoing().0.iter().map(|m| control::decode(m).unwrap()).collect();
        assert_eq!(
            sent,
            [
                Message::GroupCreate { kind: GroupKind::Isolated, name: "Home".into(), password: "pw".into() },
                Message::GroupJoin { name: "Home".into(), password: String::new() },
                Message::GroupLeave,
                Message::State { disabled: true },
                Message::State { disabled: false },
            ]
        );
        // the queue is bounded
        for _ in 0..200 {
            leave_group();
        }
        assert!(take_outgoing().0.len() <= MAX_CONTROL_OUT);
        reset();
    }
}
