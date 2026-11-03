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
use mc_voice::control::{self, Message};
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
}

impl Default for VoiceConfig {
    fn default() -> Self {
        VoiceConfig { enabled: false, port: 0, range: 48, shout_range: 112, max_bitrate_kbps: 48 }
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
        let relay = RelayConfig { ranges: Ranges::new(cfg.range as f32, cfg.shout_range as f32), max_bitrate_kbps: cfg.max_bitrate_kbps.clamp(8, 256) as u32 };
        let host = VoiceHost::start(bind, relay)?;
        let port = host.port();
        self.voice = Some(VoiceState { host, registered: HashSet::new(), places: HashMap::new() });
        Ok(port)
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Voice` and voice is on, it gets a session and the Hello (once per connection).
    pub(crate) fn voice_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if self.voice.is_none() || !data.is_some_and(control::registers) {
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
        let hello = v.host.hello(session, key).encode();
        let size = hello.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(control::CHANNEL), size, data: Some(hello) });
    }

    /// `MCRS|Voice` from player `idx`: `Ready` (the client built its end) or `Transport` (UDP or the game connection). Anything else is ignored.
    pub(crate) fn voice_message(&mut self, idx: usize, data: Option<&[u8]>) {
        let Some(v) = self.voice.as_ref() else { return };
        let conn = self.players[idx].conn;
        if !v.registered.contains(&conn) {
            return;
        }
        match data.and_then(control::decode) {
            Some(Message::Ready { .. }) => v.host.set_ready(conn),
            Some(Message::Transport { tcp }) => v.host.set_tcp(conn, tcp),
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
        for c in gone {
            v.registered.remove(&c);
            v.places.remove(&c);
            v.host.unregister(c);
        }
        let players = self
            .players
            .iter()
            .filter(|p| !p.disconnected)
            .filter_map(|p| v.places.get(&p.conn).map(|s| Place { conn: p.conn, eid: p.network_id, dim: s.dim, pos: s.pos, alive: s.alive }))
            .collect();
        v.host.publish(Snapshot { players });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerPlayer;
    use mc_net::Packet;

    fn net(names: &[&str], on: bool) -> Net {
        let mut n = Net::new(3, 10, 0);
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
        n.voice_message(0, Some(&control::encode_ready(0)));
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
        assert_eq!((a.len(), b.len()), (1, 1), "one Hello each, none for the second REGISTER");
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
        n.voice_message(1, Some(&control::encode_transport(true)));
        n.voice_message(0, Some(&control::encode_transport(true)));
        assert_eq!(n.voice.as_ref().unwrap().host.transport_of(1).map(|t| t.0), Some(true));
        n.voice_message(0, Some(&control::encode_transport(false)));
        assert_eq!(n.voice.as_ref().unwrap().host.transport_of(1).map(|t| t.0), Some(false));
        // junk is ignored
        n.voice_message(0, Some(&[1, 2, 3]));
        n.voice_message(0, None);
        n.voice_message(0, Some(&control::encode_ready(0)));
    }

    #[test]
    fn the_fallback_frames_of_listeners_become_packet_248_in_their_outbox() {
        let mut n = net(&["Alice", "Bob"], true);
        n.voice_register(0, Some(&register_list()));
        n.voice_register(1, Some(&register_list()));
        outbox(&mut n, 0);
        outbox(&mut n, 1);
        for i in [0usize, 1] {
            n.voice_message(i, Some(&control::encode_ready(0)));
        }
        // Bob is on the fallback; both are in range
        n.voice_message(1, Some(&control::encode_transport(true)));
        let v = n.voice.as_mut().unwrap();
        for (c, x) in [(1u32, 0.0f32), (2, 10.0)] {
            v.places.insert(c, Sample { dim: 0, pos: [x, 64.0, 0.0], alive: true });
        }
        n.voice_publish();
        // Alice speaks over the fallback herself too (packet 248 from the socket layer)
        n.voice_message(0, Some(&control::encode_transport(true)));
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
    }
}
