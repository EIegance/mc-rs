//! The server's side of proximity voice (VOICE slice V2, `docs/extensions/voice/PLAN.md`; **not vanilla**): the control channel `MCRS|Voice` on the game
//! connection, the per-connection session (id + key), the tick thread's snapshot of where the players are, and the bridge to the relay thread
//! (`mc_voice::relay`), which owns the UDP socket. The relay thread never runs game code; this file is the only place the tick thread touches voice, and every
//! entry point starts with `if self.voice.is_none() { return }`: with voice off (the default of a bare `Net`, `voice-enabled=false`) no byte of the game changes.
//!
//! Identity is the game connection: whoever holds the TCP session of player X speaks as X. The key and session id are made here per connection and sent to
//! that client only, over its encrypted connection (offline accounts: no account passwords, hard rule 1).

use crate::Net;
use mc_net::packets::CustomPayload;
use mc_net::voice_packet::VoiceFrame;
use mc_net::JString;
use mc_voice::control::{self, GroupInfo, Message, Notice, PlayerState, STATES_PER_MESSAGE, STATE_CONNECTED, STATE_DISABLED};
use mc_voice::group::{Change, Groups};
use mc_voice::relay::{RelayConfig, VoiceHost};
use mc_voice::route::{Place, Ranges, Snapshot};
use std::collections::{HashMap, HashSet};

/// The server settings of voice (`voice-*` in `server.properties`, the registry rows of the Server Manager's Voice Chat page).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceConfig {
    pub enabled: bool,
    /// The UDP port; 0: the game port's number.
    pub port: u16,
    /// The conversational range in blocks (8..=64) and the end of the shout tail (96..=128).
    pub range: i32,
    pub shout_range: i32,
    /// The most a client may encode at, kbit/s.
    pub max_bitrate_kbps: i32,
    /// `voice-groups` (V4): players may make and join groups.
    pub groups: bool,
    /// `voice-group-cross-dimension` (V4): members of a group hear each other across dimensions.
    pub group_cross_dimension: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        VoiceConfig { enabled: false, port: 0, range: 48, shout_range: 112, max_bitrate_kbps: 48, groups: true, group_cross_dimension: false }
    }
}

/// A player's last place, from the tick thread.
#[derive(Clone, Copy, Debug)]
struct Sample {
    dim: i32,
    pos: [f32; 3],
    alive: bool,
}

/// The running voice relay and what the tick thread keeps for it.
pub struct VoiceState {
    pub host: VoiceHost,
    /// The connections that got a Hello this session (a connection is registered once).
    registered: HashSet<u32>,
    places: HashMap<u32, Sample>,
    /// The groups (V4) and the connections that turned their voice off (`State`): neither heard nor sent voice.
    groups: Groups,
    disabled: HashSet<u32>,
    /// The entity id and name each registered connection was announced with (to say it left).
    who: HashMap<u32, (i32, String)>,
    allow_groups: bool,
    started: std::time::Instant,
}

/// The head of a standing player above the feet (the listener's ears are at the camera).
const HEAD: f32 = 1.62;

impl Net {
    /// Starts the relay on `ip:port` (an empty `ip` is every interface; `cfg.port` 0 is `tcp_port`). Returns the UDP port, or the error (the game goes on without voice).
    pub fn start_voice(&mut self, ip: &str, tcp_port: u16, cfg: &VoiceConfig) -> std::io::Result<u16> {
        self.voice = None;
        if !cfg.enabled {
            return Ok(0);
        }
        let port = if cfg.port == 0 { tcp_port } else { cfg.port };
        let host_ip = if ip.is_empty() { "0.0.0.0" } else { ip };
        let bind = std::net::ToSocketAddrs::to_socket_addrs(&(host_ip, port))?.next().ok_or_else(|| std::io::Error::other("no address"))?;
        // (V5: nobody is heard from beyond the entity tracking range: the client has no place for a speaker it is not sent)
        let tracking = (self.chunk_map.view_distance * 16 - 16) as f32;
        let ranges = Ranges { group_cross_dimension: cfg.group_cross_dimension, ..Ranges::capped(cfg.range as f32, cfg.shout_range as f32, tracking) };
        let relay = RelayConfig { ranges, max_bitrate_kbps: cfg.max_bitrate_kbps.clamp(8, 256) as u32, groups: cfg.groups };
        let host = VoiceHost::start(bind, relay)?;
        let port = host.port();
        self.voice = Some(VoiceState {
            host,
            registered: HashSet::new(),
            places: HashMap::new(),
            groups: Groups::new(),
            disabled: HashSet::new(),
            who: HashMap::new(),
            allow_groups: cfg.groups,
            started: std::time::Instant::now(),
        });
        Ok(port)
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Voice` and voice is on, it gets a session and the Hello (once per connection).
    pub(crate) fn voice_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !data.is_some_and(control::registers) {
            return;
        }
        // (kept with voice off too: an Open to LAN starts the relay after the host's REGISTER)
        self.players[idx].voice_listed = true;
        self.voice_session(idx);
    }

    /// The players whose REGISTER listed `MCRS|Voice` before the relay started (Open to LAN) get their session and Hello now.
    pub fn voice_register_listed(&mut self) {
        for idx in 0..self.players.len() {
            if self.players[idx].voice_listed && !self.players[idx].disconnected {
                self.voice_session(idx);
            }
        }
    }

    /// Makes the session of player `idx` (who listed the channel) and sends the Hello, once per connection; nothing with voice off.
    fn voice_session(&mut self, idx: usize) {
        if self.voice.is_none() {
            return;
        }
        let conn = self.players[idx].conn;
        let tick = self.ticks;
        let Some(v) = self.voice.as_mut() else { return };
        if !v.registered.insert(conn) {
            return;
        }
        use rand::RngCore;
        let mut rng = rand::thread_rng();
        let mut key = [0u8; mc_voice::wire::KEY_LEN];
        rng.fill_bytes(&mut key);
        let session = loop {
            let s = rng.next_u32();
            if s != 0 && !v.host.has_session_id(s) {
                break s;
            }
        };
        v.host.register(conn, session, &key);
        v.who.insert(conn, (self.players[idx].network_id, self.players[idx].name.clone()));
        let hello = v.host.hello(session, key).encode();
        let size = hello.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(control::CHANNEL), size, data: Some(hello) });
        // (V4: the newcomer learns who has voice, the others learn about the newcomer)
        let states = self.voice_states();
        for chunk in states.chunks(STATES_PER_MESSAGE) {
            self.voice_write(idx, control::encode_player_states(chunk));
        }
        if let Some(own) = states.iter().find(|s| s.eid == self.players[idx].network_id).cloned() {
            self.voice_broadcast(own, Some(idx));
        }
    }

    /// A `MCRS|Voice` message to player `idx`.
    fn voice_write(&mut self, idx: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(control::CHANNEL), size, data: Some(data) });
    }

    /// The voice state of every connected player who has a voice session.
    fn voice_states(&self) -> Vec<PlayerState> {
        let Some(v) = self.voice.as_ref() else { return Vec::new() };
        self.players
            .iter()
            .filter(|p| !p.disconnected && v.registered.contains(&p.conn))
            .map(|p| PlayerState { eid: p.network_id, flags: STATE_CONNECTED | if v.disabled.contains(&p.conn) { STATE_DISABLED } else { 0 }, name: p.name.clone() })
            .collect()
    }

    /// One player's state to everybody with a voice session (but `except`).
    fn voice_broadcast(&mut self, state: PlayerState, except: Option<usize>) {
        let Some(v) = self.voice.as_ref() else { return };
        let to: Vec<usize> = (0..self.players.len()).filter(|&i| Some(i) != except && !self.players[i].disconnected && v.registered.contains(&self.players[i].conn)).collect();
        let msg = control::encode_player_states(&[state]);
        for i in to {
            self.voice_write(i, msg.clone());
        }
    }

    /// Tells the players what a group request changed: each remaining member the group and its members, each player who left a group that it has none.
    fn voice_group_changed(&mut self, change: &Change) {
        let Some(v) = self.voice.as_ref() else { return };
        let mut out: Vec<(u32, Vec<u8>)> = Vec::new();
        for gid in &change.groups {
            let Some(g) = v.groups.get(*gid) else { continue };
            let members: Vec<i32> = g.members.iter().filter_map(|m| self.players.iter().find(|p| p.conn == *m && !p.disconnected).map(|p| p.network_id)).collect();
            let bytes = control::encode_group(Some(&GroupInfo { kind: g.kind, name: g.name.clone(), members }));
            out.extend(g.members.iter().map(|m| (*m, bytes.clone())));
        }
        out.extend(change.ungrouped.iter().map(|c| (*c, control::encode_group(None))));
        for (conn, bytes) in out {
            if let Some(i) = self.players.iter().position(|p| p.conn == conn && !p.disconnected) {
                self.voice_write(i, bytes);
            }
        }
    }

    fn voice_group_result(&mut self, idx: usize, result: Result<Change, Notice>) {
        match result {
            Ok(change) => self.voice_group_changed(&change),
            Err(n) => self.voice_write(idx, control::encode_notice(n)),
        }
    }

    /// `MCRS|Voice` from player `idx`: `Ready` (the client built its end) or `Transport` (UDP or the game connection). Anything else is ignored.
    pub(crate) fn voice_message(&mut self, idx: usize, data: Option<&[u8]>) {
        let Some(v) = self.voice.as_mut() else { return };
        let conn = self.players[idx].conn;
        if !v.registered.contains(&conn) {
            return;
        }
        let now = v.started.elapsed().as_millis() as u64;
        let msg = data.and_then(control::decode);
        // `server-hardening` (audit 1115 #9): a state toggle or a group create / join / leave is broadcast to every voice player: one per second per player.
        // A State is always applied (it is idempotent: the last one wins) and only its broadcast waits (`voice_publish` flushes it); a gated group
        // request is answered with a notice (not silence).
        let mut gated = false;
        // (packets audit 1125 S1: a shorter gap without the switch)
        if matches!(msg, Some(Message::State { .. } | Message::GroupCreate { .. } | Message::GroupJoin { .. } | Message::GroupLeave)) {
            if self.ticks.wrapping_sub(self.players[idx].voice_change_tick) < crate::hardening::gap(self.hardening, crate::hardening::VOICE_GAP) {
                if !matches!(msg, Some(Message::State { .. })) {
                    self.voice_write(idx, control::encode_notice(Notice::TooFast));
                    return;
                }
                gated = true;
            } else {
                self.players[idx].voice_change_tick = self.ticks;
            }
        }
        let Some(v) = self.voice.as_mut() else { return };
        match msg {
            Some(Message::Ready { .. }) => v.host.set_ready(conn),
            Some(Message::Transport { tcp }) => v.host.set_tcp(conn, tcp),
            Some(Message::State { disabled }) => {
                let changed = if disabled { v.disabled.insert(conn) } else { v.disabled.remove(&conn) };
                if changed && gated {
                    self.players[idx].voice_state_pending = true;
                } else if changed {
                    self.players[idx].voice_state_pending = false;
                    let state = PlayerState { eid: self.players[idx].network_id, flags: STATE_CONNECTED | if disabled { STATE_DISABLED } else { 0 }, name: self.players[idx].name.clone() };
                    self.voice_broadcast(state, None);
                }
            }
            Some(Message::GroupCreate { kind, name, password }) => {
                let r = if v.allow_groups { v.groups.create(conn, kind, &name, &password) } else { Err(Notice::GroupsOff) };
                self.voice_group_result(idx, r);
            }
            Some(Message::GroupJoin { name, password }) => {
                // (voice audit 1125 S1: wrong tries are counted per remote address, so a reconnect or another name does not start again; the
                // integrated server's owner has no address and is "local")
                let ip = self.players[idx].ip.as_deref().unwrap_or("local");
                let r = if v.allow_groups { v.groups.join_from(conn, ip, &name, &password, now) } else { Err(Notice::GroupsOff) };
                self.voice_group_result(idx, r);
            }
            Some(Message::GroupLeave) => {
                let change = v.groups.leave(conn);
                self.voice_group_changed(&change);
            }
            _ => {}
        }
    }

    /// Packet 248 from connection `conn`: a voice frame of the TCP fallback, handed to the relay thread. Read by the socket layer when it arrives (not
    /// queued for the tick: voice must not wait up to 50 ms for it).
    pub fn voice_tcp_frame(&self, conn: u32, frame: &VoiceFrame) {
        let Some(v) = self.voice.as_ref() else { return };
        if v.registered.contains(&conn) {
            v.host.tcp_frame(conn, frame.to_mic_payload());
        }
    }

    /// A packet 248 as the integrated server's memory pipe read it (`raw`: the id, then the body): the owner's fallback frame, same as a socket's.
    pub fn voice_tcp_raw(&self, conn: u32, raw: &[u8]) {
        use mc_net::Packet;
        if self.voice.is_none() || raw.first() != Some(&mc_net::voice_packet::ID) {
            return;
        }
        let mut f = VoiceFrame::default();
        if f.read(&mut mc_net::In::new(&raw[1..])).is_ok() {
            self.voice_tcp_frame(conn, &f);
        }
    }

    /// Between ticks (the socket layer polls about every millisecond): the frames the relay has for listeners on the fallback become packet 248 in their outbox.
    pub fn voice_pump(&mut self) {
        let Some(v) = self.voice.as_ref() else { return };
        let mut out = Vec::new();
        v.host.take_tcp_out(&mut out);
        for (conn, body) in out {
            let Some(idx) = self.players.iter().position(|p| p.conn == conn && !p.disconnected) else { continue };
            let Some(frame) = VoiceFrame::from_voice_payload(&body) else { continue };
            let tick = self.ticks;
            self.send(idx, tick, &frame);
        }
    }

    /// After a player's handler tick (in its dimension's world): where its head is and whether it is alive.
    pub(crate) fn voice_sample(&mut self, world: &mut mc_core::world::World, conn: u32) {
        if self.voice.as_ref().is_none_or(|v| !v.registered.contains(&conn)) {
            return;
        }
        let Some(idx) = self.players.iter().position(|p| p.conn == conn) else { return };
        // (a player who changed dimension in its tick is in another world: sampled next tick)
        if !self.in_world(world, idx) {
            // (its old place is of the old dimension: no frame is routed from it until the next sample)
            if let Some(v) = self.voice.as_mut() {
                v.places.remove(&conn);
            }
            return;
        }
        let dim = self.players[idx].dim;
        let eid = self.players[idx].eid;
        let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get(&eid) else { return };
        let sample = Sample { dim, pos: [p.base.x as f32, p.base.y as f32 + HEAD, p.base.z as f32], alive: !p.base.removed && p.living.health > 0.0 };
        if let Some(v) = self.voice.as_mut() {
            v.places.insert(conn, sample);
        }
    }

    /// At the end of the tick's handlers: the snapshot for the relay thread; sessions of connections that are gone are closed.
    pub(crate) fn voice_publish(&mut self) {
        let Some(v) = self.voice.as_mut() else { return };
        let live: HashSet<u32> = self.players.iter().filter(|p| !p.disconnected).map(|p| p.conn).collect();
        let gone: Vec<u32> = v.registered.iter().filter(|c| !live.contains(c)).copied().collect();
        let mut changes = Vec::new();
        let mut left = Vec::new();
        for c in gone {
            v.registered.remove(&c);
            v.places.remove(&c);
            v.disabled.remove(&c);
            v.host.unregister(c);
            changes.push(v.groups.disconnect(c));
            if let Some((eid, name)) = v.who.remove(&c) {
                left.push(PlayerState { eid, flags: 0, name });
            }
        }
        // (the others hear that the player left and that its group lost a member)
        for change in changes.iter().filter(|c| !c.groups.is_empty()) {
            self.voice_group_changed(change);
        }
        for state in left {
            self.voice_broadcast(state, None);
        }
        // (V2: a State the gate held back is announced once the gap has passed: the latest state, whatever came between)
        let due: Vec<usize> = (0..self.players.len())
            .filter(|&i| self.players[i].voice_state_pending && self.ticks.wrapping_sub(self.players[i].voice_change_tick) >= crate::hardening::gap(self.hardening, crate::hardening::VOICE_GAP))
            .collect();
        for i in due {
            self.players[i].voice_state_pending = false;
            self.players[i].voice_change_tick = self.ticks;
            let conn = self.players[i].conn;
            let Some(v) = self.voice.as_ref() else { break };
            if !v.registered.contains(&conn) || self.players[i].disconnected {
                continue;
            }
            let disabled = v.disabled.contains(&conn);
            let state = PlayerState { eid: self.players[i].network_id, flags: STATE_CONNECTED | if disabled { STATE_DISABLED } else { 0 }, name: self.players[i].name.clone() };
            self.voice_broadcast(state, None);
        }
        let Some(v) = self.voice.as_mut() else { return };
        // (a player who turned voice off is neither a speaker nor a listener: it is left out)
        let players = self
            .players
            .iter()
            .filter(|p| !p.disconnected && !v.disabled.contains(&p.conn))
            .filter_map(|p| {
                v.places.get(&p.conn).map(|s| Place { conn: p.conn, eid: p.network_id, dim: s.dim, pos: s.pos, alive: s.alive, group: v.groups.id_of(p.conn), isolated: v.groups.is_isolated(p.conn) })
            })
            .collect();
        v.host.publish(Snapshot { players });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerPlayer;
    use mc_net::Packet;

    /// `voice_message` as a person sends them: without `server-hardening` the always-on gap (packets audit 1125 S1) is let pass between two messages.
    trait Say {
        fn say(&mut self, i: usize, d: Option<&[u8]>);
    }
    impl Say for Net {
        fn say(&mut self, i: usize, d: Option<&[u8]>) {
            if !self.hardening {
                self.ticks += 5;
            }
            self.voice_message(i, d);
        }
    }

    fn net(names: &[&str], on: bool) -> Net {
        let mut n = Net::new(10, 10, 0);
        n.net_mode = true;
        for (i, name) in names.iter().enumerate() {
            let mut p = ServerPlayer::new(1, 1, name.to_string(), 0);
            p.conn = i as u32 + 1;
            p.network_id = 100 + i as i32;
            n.players.push(p);
        }
        if on {
            n.start_voice("127.0.0.1", 0, &VoiceConfig { enabled: true, ..VoiceConfig::default() }).unwrap();
        }
        n
    }

    fn register_list() -> Vec<u8> {
        mc_net::ench_channel::register_list(&["MCRS|Skin", control::CHANNEL])
    }

    /// The payloads of the packets in a player's outbox: `(id, channel, data)` for 250 and `(id, "", body)` for others.
    fn outbox(n: &mut Net, i: usize) -> Vec<(u8, String, Vec<u8>)> {
        let out = std::mem::take(&mut n.players[i].outbox);
        let mut r = mc_net::In::new(&out);
        let mut v = Vec::new();
        while let Ok(id) = r.byte() {
            match id as u8 {
                250 => {
                    let mut p = CustomPayload::default();
                    p.read(&mut r).unwrap();
                    v.push((250, p.channel.to_string_lossy().to_string(), p.data.unwrap_or_default()));
                }
                248 => {
                    let mut p = VoiceFrame::default();
                    p.read(&mut r).unwrap();
                    v.push((248, String::new(), p.to_voice_payload()));
                }
                other => panic!("unexpected packet {other}"),
            }
        }
        v
    }

    #[test]
    fn with_voice_off_nothing_is_sent_and_nothing_is_kept() {
        let mut n = net(&["Alice"], false);
        n.voice_register(0, Some(&register_list()));
        n.say(0, Some(&control::encode_ready(0)));
        n.voice_publish();
        n.voice_pump();
        n.voice_tcp_frame(1, &VoiceFrame::default());
        assert!(n.players[0].outbox.is_empty());
        assert!(n.voice.is_none());
        // a disabled config starts nothing either
        assert_eq!(n.start_voice("127.0.0.1", 0, &VoiceConfig::default()).unwrap(), 0);
        assert!(n.voice.is_none());
    }

    #[test]
    fn a_client_that_registers_the_channel_gets_a_hello_with_its_own_key_once() {
        let mut n = net(&["Alice", "Bob", "Vanilla"], true);
        n.voice_register(0, Some(&register_list()));
        n.voice_register(1, Some(&register_list()));
        n.voice_register(2, Some(b"MC|Other"));
        n.voice_register(0, Some(&register_list()));
        let a = outbox(&mut n, 0);
        let b = outbox(&mut n, 1);
        let hellos = |v: &[(u8, String, Vec<u8>)]| v.iter().filter(|m| matches!(control::decode(&m.2), Some(Message::Hello(_)))).count();
        assert_eq!((hellos(&a), hellos(&b)), (1, 1), "one Hello each, none for the second REGISTER");
        let a = [a[0].clone()];
        let b = [b[0].clone()];
        assert!(outbox(&mut n, 2).is_empty(), "a client that did not register the channel gets nothing");
        let (Some(Message::Hello(ha)), Some(Message::Hello(hb))) = (control::decode(&a[0].2), control::decode(&b[0].2)) else { panic!("hellos") };
        assert_eq!(a[0].1, control::CHANNEL);
        assert_ne!(ha.key, hb.key, "a key per connection");
        assert_ne!(ha.session, hb.session);
        assert!(ha.udp_port != 0);
        assert_eq!((ha.range, ha.shout_range, ha.whisper_range, ha.max_bitrate_kbps), (48, 112, 8, 48));
        // the relay knows both sessions
        let host = &n.voice.as_ref().unwrap().host;
        assert!(host.has_session(1) && host.has_session(2) && !host.has_session(3));
    }

    #[test]
    fn ready_and_transport_messages_reach_the_relay_and_only_for_registered_players() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(0, Some(&register_list()));
        // Bob never registered: his messages are ignored
        n.say(1, Some(&control::encode_transport(true)));
        n.say(0, Some(&control::encode_transport(true)));
        assert_eq!(n.voice.as_ref().unwrap().host.transport_of(1).map(|t| t.0), Some(true));
        n.say(0, Some(&control::encode_transport(false)));
        assert_eq!(n.voice.as_ref().unwrap().host.transport_of(1).map(|t| t.0), Some(false));
        // junk is ignored
        n.say(0, Some(&[1, 2, 3]));
        n.say(0, None);
        n.say(0, Some(&control::encode_ready(0)));
    }

    #[test]
    fn the_fallback_frames_of_listeners_become_packet_248_in_their_outbox() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(0, Some(&register_list()));
        n.voice_register(1, Some(&register_list()));
        outbox(&mut n, 0);
        outbox(&mut n, 1);
        for i in [0usize, 1] {
            n.say(i, Some(&control::encode_ready(0)));
        }
        // Bob is on the fallback; both are in range
        n.say(1, Some(&control::encode_transport(true)));
        let v = n.voice.as_mut().unwrap();
        for (c, x) in [(1u32, 0.0f32), (2, 10.0)] {
            v.places.insert(c, Sample { dim: 0, pos: [x, 64.0, 0.0], alive: true });
        }
        n.voice_publish();
        // Alice speaks over the fallback herself too (packet 248 from the socket layer)
        n.say(0, Some(&control::encode_transport(true)));
        n.voice_tcp_frame(1, &VoiceFrame { speaker: 77, seq: 5, flags: 1, data: vec![9; 40] });
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut got = Vec::new();
        while std::time::Instant::now() < end && got.is_empty() {
            n.voice_pump();
            got = outbox(&mut n, 1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(got.len(), 1, "the frame arrived at Bob");
        let f = VoiceFrame::from_voice_payload(&got[0].2).unwrap();
        // the speaker is Alice's entity id, not the 77 the client wrote
        assert_eq!((got[0].0, f.speaker, f.seq, f.flags, f.data), (248, 100, 5, 1, vec![9; 40]));
        assert!(outbox(&mut n, 0).is_empty(), "the speaker gets nothing");
    }

    #[test]
    fn a_frame_from_an_unregistered_connection_is_dropped() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(1, Some(&register_list()));
        n.voice_tcp_frame(1, &VoiceFrame { data: vec![1; 10], ..Default::default() });
        n.voice_tcp_frame(99, &VoiceFrame { data: vec![1; 10], ..Default::default() });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(n.voice.as_ref().unwrap().host.stats().frames_in, 0);
    }

    #[test]
    fn the_publish_closes_the_sessions_of_connections_that_left() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(0, Some(&register_list()));
        n.voice_register(1, Some(&register_list()));
        n.voice_publish();
        assert!(n.voice.as_ref().unwrap().host.has_session(1) && n.voice.as_ref().unwrap().host.has_session(2));
        n.players.remove(0);
        n.voice_publish();
        let v = n.voice.as_ref().unwrap();
        assert!(!v.host.has_session(1) && v.host.has_session(2));
        assert!(!v.registered.contains(&1));
        // an empty server publishes an empty snapshot without trouble
        n.players.clear();
        n.voice_publish();
        n.voice_pump();
    }

    #[test]
    fn a_dimension_change_or_an_unregistered_player_is_not_sampled() {
        let mut n = net(&["Alice"], true);
        let mut w = mc_core::world::World::new(true);
        // not registered: nothing sampled (and no panic on a world without the player)
        n.voice_sample(&mut w, 1);
        assert!(n.voice.as_ref().unwrap().places.is_empty());
        n.voice_register(0, Some(&register_list()));
        // registered, but the player's entity is not in this world and its dimension is another one
        n.players[0].dim = -1;
        n.voice_sample(&mut w, 1);
        assert!(n.voice.as_ref().unwrap().places.is_empty());
        // a place sampled in the old dimension is dropped, not kept for the tick (voice audit 2026-11-11, 9)
        n.voice.as_mut().unwrap().places.insert(1, Sample { dim: 0, pos: [0.0; 3], alive: true });
        n.voice_sample(&mut w, 1);
        assert!(n.voice.as_ref().unwrap().places.is_empty(), "no stale routing after a dimension change");
    }

    // ---- V4: the voice states of the players and the groups ----

    /// The `MCRS|Voice` messages in a player's outbox, decoded.
    fn messages(n: &mut Net, i: usize) -> Vec<Message> {
        outbox(n, i).into_iter().filter(|(id, ch, _)| *id == 250 && ch == control::CHANNEL).filter_map(|(_, _, d)| control::decode(&d)).collect()
    }

    /// All the players registered for voice, their outboxes emptied.
    fn registered(names: &[&str]) -> Net {
        let mut n = net(names, true);
        for i in 0..names.len() {
            n.voice_register(i, Some(&register_list()));
        }
        for i in 0..names.len() {
            outbox(&mut n, i);
        }
        n
    }

    fn create(n: &mut Net, i: usize, kind: control::GroupKind, name: &str, pw: &str) {
        n.say(i, Some(&control::encode_group_create(kind, name, pw)));
    }

    fn group_of(msgs: &[Message]) -> Option<Option<GroupInfo>> {
        msgs.iter().rev().find_map(|m| if let Message::Group(g) = m { Some(g.clone()) } else { None })
    }

    #[test]
    fn a_new_voice_player_gets_the_list_and_the_others_hear_about_it() {
        let mut n = net(&["Alice", "Bob", "Vanilla"], true);
        n.voice_register(0, Some(&register_list()));
        assert!(matches!(messages(&mut n, 0)[..], [Message::Hello(_), Message::PlayerStates(_)]));
        n.voice_register(1, Some(&register_list()));
        let b = messages(&mut n, 1);
        let Message::PlayerStates(list) = &b[1] else { panic!("{b:?}") };
        assert_eq!(list.iter().map(|s| (s.eid, s.flags, s.name.as_str())).collect::<Vec<_>>(), [(100, STATE_CONNECTED, "Alice"), (101, STATE_CONNECTED, "Bob")]);
        // Alice is told about Bob only
        assert_eq!(messages(&mut n, 0), [Message::PlayerStates(vec![PlayerState { eid: 101, flags: STATE_CONNECTED, name: "Bob".into() }])]);
        // a client without the channel is in nobody's list and gets nothing
        n.voice_register(2, Some(b"MC|Other"));
        assert!(outbox(&mut n, 2).is_empty());
        assert!(messages(&mut n, 0).is_empty());
    }

    #[test]
    fn turning_voice_off_is_announced_and_takes_the_player_out_of_the_snapshot() {
        let mut n = registered(&["Alice", "Bob"]);
        for (c, x) in [(1u32, 0.0f32), (2, 5.0)] {
            n.voice.as_mut().unwrap().places.insert(c, Sample { dim: 0, pos: [x, 64.0, 0.0], alive: true });
        }
        n.voice_publish();
        assert_eq!(n.voice.as_ref().unwrap().host.snapshot().players.len(), 2);
        n.say(1, Some(&control::encode_state(true)));
        let expect = Message::PlayerStates(vec![PlayerState { eid: 101, flags: STATE_CONNECTED | STATE_DISABLED, name: "Bob".into() }]);
        assert_eq!(messages(&mut n, 0), std::slice::from_ref(&expect));
        assert_eq!(messages(&mut n, 1), [expect], "the player gets its own change too");
        n.voice_publish();
        let snap = n.voice.as_ref().unwrap().host.snapshot();
        assert_eq!(snap.players.iter().map(|p| p.conn).collect::<Vec<_>>(), [1], "a player with voice off is neither heard nor hearing");
        // the same state again is not announced twice; turning it back on is
        n.say(1, Some(&control::encode_state(true)));
        assert!(messages(&mut n, 0).is_empty());
        n.say(1, Some(&control::encode_state(false)));
        assert_eq!(messages(&mut n, 0), [Message::PlayerStates(vec![PlayerState { eid: 101, flags: STATE_CONNECTED, name: "Bob".into() }])]);
        n.voice_publish();
        assert_eq!(n.voice.as_ref().unwrap().host.snapshot().players.len(), 2);
    }

    #[test]
    fn a_player_who_leaves_is_announced_as_gone() {
        let mut n = registered(&["Alice", "Bob"]);
        n.players.remove(1);
        n.voice_publish();
        assert_eq!(messages(&mut n, 0), [Message::PlayerStates(vec![PlayerState { eid: 101, flags: 0, name: "Bob".into() }])]);
    }

    #[test]
    fn groups_are_created_joined_with_a_password_and_left() {
        let mut n = registered(&["Alice", "Bob", "Carol"]);
        create(&mut n, 0, control::GroupKind::Normal, "Miners", "pw");
        let a = messages(&mut n, 0);
        assert_eq!(group_of(&a), Some(Some(GroupInfo { kind: control::GroupKind::Normal, name: "Miners".into(), members: vec![100] })));
        assert!(messages(&mut n, 1).is_empty(), "only the members are told");
        // a wrong password and a missing group are refused with a notice, the group is unchanged
        n.say(1, Some(&control::encode_group_join("Miners", "nope")));
        assert_eq!(messages(&mut n, 1), [Message::Notice(Notice::WrongPassword)]);
        n.say(1, Some(&control::encode_group_join("Nobody", "")));
        assert_eq!(messages(&mut n, 1), [Message::Notice(Notice::NoSuchGroup)]);
        assert!(messages(&mut n, 0).is_empty());
        // the right password: both members get the new list
        n.say(1, Some(&control::encode_group_join("miners", "pw")));
        let want = GroupInfo { kind: control::GroupKind::Normal, name: "Miners".into(), members: vec![100, 101] };
        assert_eq!(group_of(&messages(&mut n, 0)), Some(Some(want.clone())));
        assert_eq!(group_of(&messages(&mut n, 1)), Some(Some(want)));
        // a name that exists
        create(&mut n, 2, control::GroupKind::Isolated, "MINERS", "");
        assert_eq!(messages(&mut n, 2), [Message::Notice(Notice::NameTaken)]);
        // Bob leaves: he is told he has no group, Alice sees the group shrink
        n.say(1, Some(&control::encode_group_leave()));
        assert_eq!(messages(&mut n, 1), [Message::Group(None)]);
        assert_eq!(group_of(&messages(&mut n, 0)).flatten().map(|g| g.members), Some(vec![100]));
        // the last member leaving ends the group (the name is free)
        n.say(0, Some(&control::encode_group_leave()));
        assert_eq!(messages(&mut n, 0), [Message::Group(None)]);
        create(&mut n, 2, control::GroupKind::Isolated, "Miners", "");
        assert_eq!(group_of(&messages(&mut n, 2)).flatten().map(|g| g.kind), Some(control::GroupKind::Isolated));
    }

    #[test]
    fn a_server_with_groups_off_refuses_every_group_request() {
        let mut n = net(&["Alice", "Bob"], false);
        n.start_voice("127.0.0.1", 0, &VoiceConfig { enabled: true, groups: false, ..VoiceConfig::default() }).unwrap();
        n.voice_register(0, Some(&register_list()));
        let Message::Hello(h) = messages(&mut n, 0).remove(0) else { panic!("hello") };
        assert!(!h.groups_allowed());
        create(&mut n, 0, control::GroupKind::Normal, "A", "");
        n.say(0, Some(&control::encode_group_join("A", "")));
        assert_eq!(messages(&mut n, 0), [Message::Notice(Notice::GroupsOff), Message::Notice(Notice::GroupsOff)]);
        assert!(n.voice.as_ref().unwrap().groups.is_empty());
        // leaving without a group is harmless
        n.say(0, Some(&control::encode_group_leave()));
        assert!(messages(&mut n, 0).is_empty());
        // and the default server allows them
        let on = net(&["Alice"], true);
        assert!(on.voice.as_ref().unwrap().host.hello(1, [0; 32]).groups_allowed());
    }

    #[test]
    fn the_snapshot_carries_the_groups_and_isolated_groups_are_not_heard_by_outsiders() {
        use mc_voice::route::listeners;
        let mut n = registered(&["Alice", "Bob", "Carol", "Dave"]);
        for (c, x) in [(1u32, 0.0f32), (2, 300.0), (3, 2.0), (4, 302.0)] {
            n.voice.as_mut().unwrap().places.insert(c, Sample { dim: 0, pos: [x, 64.0, 0.0], alive: true });
        }
        create(&mut n, 0, control::GroupKind::Isolated, "Secret", "");
        n.say(1, Some(&control::encode_group_join("Secret", "")));
        n.voice_publish();
        let host = &n.voice.as_ref().unwrap().host;
        let snap = host.snapshot();
        let by_conn = |c: u32| snap.players.iter().find(|p| p.conn == c).copied().unwrap();
        assert_eq!((by_conn(1).group, by_conn(1).isolated), (by_conn(2).group, true));
        assert_ne!(by_conn(1).group, 0);
        assert_eq!((by_conn(3).group, by_conn(3).isolated), (0, false));
        let ranges = host.config().ranges;
        let heard = |speaker: u32| {
            let mut v = Vec::new();
            listeners(&snap, speaker, false, &ranges, &mut v);
            v
        };
        assert_eq!(heard(1), [(2, true)], "the far member by group; Carol two blocks away hears nothing");
        assert_eq!(heard(2), [(1, true)], "Dave next to Bob hears nothing");
        assert!(heard(3).is_empty(), "an outsider is not heard by the isolated group next to nobody and not by the far one");
    }

    #[test]
    fn a_normal_group_is_heard_far_away_and_nearby_too() {
        use mc_voice::route::listeners;
        let mut n = registered(&["Alice", "Bob", "Carol"]);
        for (c, x) in [(1u32, 0.0f32), (2, 300.0), (3, 2.0)] {
            n.voice.as_mut().unwrap().places.insert(c, Sample { dim: 0, pos: [x, 64.0, 0.0], alive: true });
        }
        create(&mut n, 0, control::GroupKind::Normal, "Team", "");
        n.say(1, Some(&control::encode_group_join("Team", "")));
        n.voice_publish();
        let host = &n.voice.as_ref().unwrap().host;
        let mut v = Vec::new();
        listeners(&host.snapshot(), 1, false, &host.config().ranges, &mut v);
        v.sort_unstable();
        assert_eq!(v, [(2, true), (3, false)]);
    }

    #[test]
    fn a_disconnecting_member_leaves_the_group_and_the_rest_are_told() {
        let mut n = registered(&["Alice", "Bob"]);
        create(&mut n, 0, control::GroupKind::Normal, "Team", "");
        n.say(1, Some(&control::encode_group_join("Team", "")));
        messages(&mut n, 0);
        messages(&mut n, 1);
        n.players.remove(1);
        n.voice_publish();
        let a = messages(&mut n, 0);
        assert_eq!(group_of(&a).flatten().map(|g| g.members), Some(vec![100]));
        // the last one going takes the group with it
        n.players.clear();
        n.voice_publish();
        assert!(n.voice.as_ref().unwrap().groups.is_empty());
    }

    /// Voice audit 1125 S1: five wrong passwords lock the address out of the group, however often it reconnects.
    #[test]
    fn wrong_group_passwords_are_counted_per_address_across_reconnects() {
        let mut n = registered(&["Alice", "Bob", "Carol"]);
        n.players[1].ip = Some("10.9.9.9".into());
        n.players[2].ip = Some("10.9.9.9".into());
        create(&mut n, 0, control::GroupKind::Normal, "Miners", "pw");
        messages(&mut n, 0);
        for _ in 0..mc_voice::group::LOCK_AFTER {
            n.say(1, Some(&control::encode_group_join("Miners", "no")));
        }
        assert_eq!(messages(&mut n, 1).last(), Some(&Message::Notice(Notice::WrongPassword)));
        // Bob drops; the same address comes back as Carol (another connection and name) and is still locked out, even with the right password
        n.players.remove(1);
        n.voice_publish();
        messages(&mut n, 0);
        messages(&mut n, 1);
        n.say(1, Some(&control::encode_group_join("Miners", "pw")));
        assert_eq!(messages(&mut n, 1), [Message::Notice(Notice::TooManyTries)]);
        assert_eq!(n.voice.as_ref().unwrap().groups.id_of(3), 0);
    }

    #[test]
    fn group_messages_from_a_player_without_a_session_are_ignored() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(0, Some(&register_list()));
        outbox(&mut n, 0);
        create(&mut n, 1, control::GroupKind::Normal, "A", "");
        assert!(outbox(&mut n, 1).is_empty());
        assert!(n.voice.as_ref().unwrap().groups.is_empty());
        // junk on the channel is ignored
        n.say(0, Some(&[1, 5, 9, 9]));
        assert!(messages(&mut n, 0).is_empty());
    }

    /// Server robustness audit 1122 #2: group joins are under the voice limit (one change per second per player) with `server-hardening` on; the others are not told of the flood.
    #[test]
    fn alternating_group_joins_are_one_change_a_second_and_the_other_group_hears_nothing() {
        let mut n = registered(&["Alice", "Bob", "Carol"]);
        n.hardening = true;
        create(&mut n, 0, control::GroupKind::Normal, "A", "");
        create(&mut n, 1, control::GroupKind::Normal, "B", "");
        for i in 0..3 {
            messages(&mut n, i);
        }
        n.ticks += 1;
        for k in 0..200 {
            n.say(2, Some(&control::encode_group_join(if k % 2 == 0 { "A" } else { "B" }, "")));
        }
        let a = messages(&mut n, 0);
        assert_eq!((a.len(), group_of(&a).flatten().map(|g| g.members)), (1, Some(vec![100, 102])), "A heard of the one join and of nothing else");
        assert!(messages(&mut n, 1).is_empty(), "B hears nothing of the flood");
        // the flooder gets the one join, then a TooFast notice for every request the gate refused (voice-fix-1122: a gated group request is not met with silence)
        let own = messages(&mut n, 2);
        assert!(own.len() > 1 && !matches!(own[0], Message::Notice(_)), "the flooder is answered by the one join first");
        assert!(own[1..].iter().all(|m| *m == Message::Notice(Notice::TooFast)), "and by nothing but TooFast after it");
        // a second later the next join (a normal player changing groups) is taken
        n.ticks += crate::hardening::VOICE_GAP;
        n.say(2, Some(&control::encode_group_join("B", "")));
        assert_eq!(group_of(&messages(&mut n, 1)).flatten().map(|g| g.members), Some(vec![101, 102]));
    }

    #[test]
    fn a_register_before_the_relay_exists_gets_its_session_when_the_relay_starts() {
        // V1: Open to LAN: the host's REGISTER came at login, with voice off
        let mut n = net(&["Host", "Guest"], false);
        n.voice_register(0, Some(&register_list()));
        n.voice_register(1, Some(b"MC|Other"));
        assert!(n.players[0].voice_listed && !n.players[1].voice_listed);
        assert!(n.players[0].outbox.is_empty());
        n.start_voice("127.0.0.1", 0, &VoiceConfig { enabled: true, ..VoiceConfig::default() }).unwrap();
        n.voice_register_listed();
        let host = outbox(&mut n, 0);
        assert_eq!(host.iter().filter(|m| matches!(control::decode(&m.2), Some(Message::Hello(_)))).count(), 1, "the host got its Hello");
        assert!(outbox(&mut n, 1).is_empty());
        assert!(n.voice.as_ref().unwrap().host.has_session(1) && !n.voice.as_ref().unwrap().host.has_session(2));
        // a second call does not make a second session
        n.voice_register_listed();
        assert!(outbox(&mut n, 0).is_empty());
    }

    #[test]
    fn a_state_burst_inside_the_gap_ends_with_the_last_state_and_is_announced_later() {
        // V2: off then on within a second: the server must end up enabled and say so once the gate opens
        let mut n = registered(&["Alice", "Bob"]);
        n.hardening = true;
        n.ticks = 100;
        n.say(1, Some(&control::encode_state(true)));
        assert_eq!(messages(&mut n, 0).len(), 1, "the first is broadcast at once");
        n.ticks = 105;
        n.say(1, Some(&control::encode_state(false)));
        assert!(!n.voice.as_ref().unwrap().disabled.contains(&2), "applied although gated");
        assert!(messages(&mut n, 0).is_empty(), "the broadcast waits");
        n.ticks = 110;
        n.voice_publish();
        assert!(messages(&mut n, 0).is_empty());
        n.ticks = 100 + crate::hardening::VOICE_GAP;
        n.voice_publish();
        assert_eq!(messages(&mut n, 0), [Message::PlayerStates(vec![PlayerState { eid: 101, flags: STATE_CONNECTED, name: "Bob".into() }])]);
        n.voice_publish();
        assert!(messages(&mut n, 0).is_empty(), "announced once");
        // a toggle pair that cancels out inside the gap
        n.ticks += 30;
        n.say(1, Some(&control::encode_state(true)));
        n.ticks += 2;
        n.say(1, Some(&control::encode_state(false)));
        assert!(n.voice.as_ref().unwrap().disabled.is_empty());
    }

    #[test]
    fn a_gated_group_request_is_answered_with_a_notice() {
        let mut n = registered(&["Alice"]);
        n.hardening = true;
        n.ticks = 50;
        create(&mut n, 0, control::GroupKind::Normal, "A", "");
        n.ticks = 52;
        messages(&mut n, 0);
        n.say(0, Some(&control::encode_group_leave()));
        assert_eq!(messages(&mut n, 0), [Message::Notice(Notice::TooFast)]);
        assert!(n.voice.as_ref().unwrap().groups.id_of(1) != 0, "the gated leave did not happen");
    }

    #[test]
    fn a_small_view_distance_caps_the_voice_range_at_the_tracking_range() {
        // V5: view distance 6 tracks entities to 80 blocks; the shout tail must not reach beyond
        let hello = |view: i32| {
            let mut n = Net::new(view, 10, 0);
            n.start_voice("127.0.0.1", 0, &VoiceConfig { enabled: true, ..VoiceConfig::default() }).unwrap();
            let h = n.voice.as_ref().unwrap().host.hello(1, [0; 32]);
            (h.range, h.shout_range)
        };
        assert_eq!(hello(6), (48, 80));
        assert_eq!(hello(10), (48, 112), "a big view distance keeps the configured ranges");
        assert_eq!(hello(3), (32, 32), "very small: the conversation range shrinks too");
    }
}
