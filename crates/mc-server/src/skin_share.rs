//! The server's side of `MCRS|Skin` (see `mc_net::skin_channel`; an extension, no vanilla behaviour): a Rust client announces the
//! channel with a `REGISTER` message and uploads its own skin; the server keeps it for the session in the player's record and
//! relays it to every other registered client, and sends a client that registers the skins already there. A client that never
//! registered (a vanilla one) is sent nothing, and its `REGISTER` / `MCRS|Skin` payloads (unknown channels to vanilla) are ignored
//! when `share-skins` is off.

use mc_net::packets::CustomPayload;
use mc_net::skin_channel as ch;
use mc_net::JString;

use crate::Net;

/// A client may replace its skin this many times in a session; a flood of uploads costs the server more than the others' textures.
pub const MAX_UPLOADS: u8 = 8;

impl Net {
    fn skin_payload(&mut self, to: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(to, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Skin` the player gets the skins of the others that are already shared.
    pub(crate) fn skin_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.share_skins || self.players[idx].skin_channel || !data.is_some_and(ch::registers) {
            return;
        }
        self.players[idx].skin_channel = true;
        let mut out = Vec::new();
        for (i, p) in self.players.iter().enumerate() {
            if i == idx {
                continue;
            }
            if let Some(Ok(d)) = p.skin.as_deref().map(|s| ch::encode_relay(&p.name, s)) {
                out.push(d);
            }
        }
        for d in out {
            self.skin_payload(idx, d);
        }
    }

    /// `MCRS|Skin` from player `idx`: its own skin. Refused (ignored) when it is malformed, when the player did not register the
    /// channel, or after [`MAX_UPLOADS`] uploads; else stored and relayed to every other registered player.
    pub(crate) fn skin_upload(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.share_skins || !self.players[idx].skin_channel || self.players[idx].skin_uploads >= MAX_UPLOADS {
            return;
        }
        let Some(Ok(sheet)) = data.map(ch::decode_upload) else { return };
        let Ok(relay) = ch::encode_relay(&self.players[idx].name, sheet) else { return };
        let p = &mut self.players[idx];
        p.skin = Some(sheet.to_vec());
        p.skin_uploads += 1;
        for i in 0..self.players.len() {
            if i != idx && self.players[i].skin_channel {
                self.skin_payload(i, relay.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerPlayer;

    fn player(name: &str) -> ServerPlayer {
        ServerPlayer::new(1, 1, name.to_string(), 0)
    }

    fn net(names: &[&str]) -> Net {
        let mut n = Net::new(3, 10, 0);
        n.net_mode = true;
        for name in names {
            n.players.push(player(name));
        }
        n
    }

    /// The `MCRS|Skin` relays in a player's outbox: (name, first byte of the sheet).
    fn relays(n: &mut Net, i: usize) -> Vec<(String, u8)> {
        let out = std::mem::take(&mut n.players[i].outbox);
        let mut r = mc_net::In::new(&out);
        let mut v = Vec::new();
        while let Ok(id) = r.byte() {
            assert_eq!(id as u8, 250, "only this channel is sent in these tests");
            let mut p = CustomPayload::default();
            mc_net::Packet::read(&mut p, &mut r).unwrap();
            assert_eq!(p.channel.to_string_lossy(), ch::CHANNEL);
            let (name, sheet) = ch::decode_relay(p.data.as_deref().unwrap()).unwrap();
            v.push((name, sheet[0]));
        }
        v
    }

    fn sheet(first: u8) -> Vec<u8> {
        let mut s = vec![0u8; ch::SHEET_BYTES];
        s[0] = first;
        s
    }

    fn up(n: &mut Net, i: usize, first: u8) {
        let d = ch::encode_upload(&sheet(first)).unwrap();
        n.skin_upload(i, Some(&d));
    }

    #[test]
    fn a_skin_reaches_the_registered_players_only() {
        let mut n = net(&["Alice", "Bob", "Vanilla"]);
        n.skin_register(0, Some(&ch::register_payload()));
        n.skin_register(1, Some(b"MC|Other\0MCRS|Skin"));
        // (Vanilla never registers)
        up(&mut n, 0, 11);
        assert_eq!(relays(&mut n, 1), vec![("Alice".to_string(), 11)]);
        assert!(relays(&mut n, 0).is_empty(), "the sender does not get its own skin back");
        assert!(n.players[2].outbox.is_empty(), "a client that did not register gets nothing");
        // a vanilla client's upload of the channel is ignored: it did not register
        up(&mut n, 2, 99);
        assert!(n.players[2].skin.is_none());
        assert!(relays(&mut n, 0).is_empty() && relays(&mut n, 1).is_empty());
    }

    #[test]
    fn a_late_joiner_gets_the_skins_already_there() {
        let mut n = net(&["Alice", "Bob"]);
        n.skin_register(0, Some(&ch::register_payload()));
        up(&mut n, 0, 5);
        n.skin_register(1, Some(&ch::register_payload()));
        up(&mut n, 1, 6);
        assert_eq!(relays(&mut n, 1), vec![("Alice".to_string(), 5)], "at registration");
        assert_eq!(relays(&mut n, 0), vec![("Bob".to_string(), 6)]);
        // a third player: registers, gets both; a player that has no skin is not listed
        n.players.push(player("Carol"));
        n.players.push(player("Dave"));
        n.skin_register(3, Some(&ch::register_payload()));
        assert_eq!(relays(&mut n, 3).len(), 2);
        // registering twice sends nothing more
        n.skin_register(3, Some(&ch::register_payload()));
        assert!(relays(&mut n, 3).is_empty());
    }

    #[test]
    fn a_new_skin_replaces_the_old_one_and_the_uploads_are_limited() {
        let mut n = net(&["Alice", "Bob"]);
        n.skin_register(0, Some(&ch::register_payload()));
        n.skin_register(1, Some(&ch::register_payload()));
        for k in 0..MAX_UPLOADS {
            up(&mut n, 0, k + 1);
        }
        assert_eq!(relays(&mut n, 1).len(), MAX_UPLOADS as usize);
        up(&mut n, 0, 200);
        assert!(relays(&mut n, 1).is_empty(), "the ninth upload is ignored");
        assert_eq!(n.players[0].skin.as_ref().unwrap()[0], MAX_UPLOADS, "and the stored skin is the eighth");
    }

    #[test]
    fn malformed_uploads_and_registers_are_ignored() {
        let mut n = net(&["Alice", "Bob"]);
        n.skin_register(0, None);
        n.skin_register(0, Some(b"nothing"));
        assert!(!n.players[0].skin_channel);
        n.skin_register(0, Some(&ch::register_payload()));
        n.skin_register(1, Some(&ch::register_payload()));
        n.skin_upload(0, None);
        n.skin_upload(0, Some(&[1, 2, 3]));
        n.skin_upload(0, Some(&vec![ch::VERSION; ch::MAX_PAYLOAD + 1]));
        let mut bad = ch::encode_upload(&sheet(1)).unwrap();
        bad[0] = 7;
        n.skin_upload(0, Some(&bad));
        assert!(n.players[0].skin.is_none() && n.players[0].skin_uploads == 0);
        assert!(relays(&mut n, 1).is_empty());
    }

    #[test]
    fn share_skins_off_shares_nothing() {
        let mut n = net(&["Alice", "Bob"]);
        n.share_skins = false;
        n.skin_register(0, Some(&ch::register_payload()));
        n.skin_register(1, Some(&ch::register_payload()));
        assert!(!n.players[0].skin_channel && !n.players[1].skin_channel);
        up(&mut n, 0, 1);
        assert!(n.players[0].skin.is_none() && relays(&mut n, 1).is_empty());
    }
}
