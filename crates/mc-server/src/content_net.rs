//! The server's side of `MCRS|Content` (ST-3, see `mc_content::wire`): a Rust client that lists the channel in its `REGISTER` message is offered the
//! active content packs of the world (by hash); it answers with the ones its cache lacks, which are sent in chunks, a few per tick.
//!
//! A world without active packs (or with the extension off) never gets past the first `if`: no offer, not one extra byte, whoever the client is.

use std::sync::Arc;

use mc_content::wire::{self, Message, ServerOffer, ServerSession};
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

/// Chunks sent per player per tick (30 KB each: about 1.2 MB/s at 20 ticks, a 32 MiB world in half a minute).
const CHUNKS_PER_TICK: usize = 2;

/// What the server knows about one player's `MCRS|Content` state.
#[derive(Debug, Default)]
pub struct ContentLink {
    /// The client listed `MCRS|Content` in its REGISTER.
    pub registered: bool,
    /// The download of the offer this client was last sent (None until an offer went out).
    session: Option<ServerSession>,
    /// The client said it holds every pack of the offer.
    pub ready: bool,
}

impl ContentLink {
    /// Whether this client is getting (or still needs) chunks.
    pub fn downloading(&self) -> bool {
        self.session.as_ref().is_some_and(ServerSession::pending)
    }

    /// Bytes sent to this client so far.
    pub fn sent_bytes(&self) -> u64 {
        self.session.as_ref().map_or(0, |s| s.sent_bytes)
    }
}

impl Net {
    fn content_send(&mut self, idx: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(wire::CHANNEL), size, data: Some(data) });
    }

    /// Set (or clear) what joining clients are offered. Clients already in the game are offered the new set on their next tick.
    ///
    /// ATM-6 (live apply): a changed set is offered again to every client that listed the channel, with no rejoin and no kick; a client that cannot
    /// use it keeps what it has. A set that gives the same packs (the same hashes) as the one a client holds sends that client nothing. Returns how
    /// many registered clients will be sent the new offer.
    pub fn set_content_offer(&mut self, offer: Option<ServerOffer>) -> usize {
        self.content_offer = offer.map(Arc::new);
        let Some(offer) = &self.content_offer else { return 0 };
        self.players.iter().filter(|p| p.content.registered && !p.content_offer.as_ref().is_some_and(|o| o.same_as(offer))).count()
    }

    /// `REGISTER` from player `idx`: it listed `MCRS|Content`. Nothing is sent yet; the next player tick sends the offer.
    pub(crate) fn content_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(wire::registers) {
            self.players[idx].content.registered = true;
        }
    }

    /// A message from the client: `Need` (queue the chunks) or `Ready`.
    pub(crate) fn content_message(&mut self, idx: usize, data: Option<&[u8]>) {
        let Some(data) = data else { return };
        let Ok(msg) = wire::decode(data) else { return };
        let link = &mut self.players[idx].content;
        match msg {
            Message::Need(indices) => {
                if let Some(s) = link.session.as_mut() {
                    s.on_need(&indices);
                }
            }
            Message::Ready => {
                link.ready = true;
                if let Some(s) = link.session.as_mut() {
                    s.on_ready();
                }
            }
            // (an offer or a chunk from a client is nonsense: ignored)
            Message::Offer(_) | Message::Chunk { .. } => {}
        }
    }

    /// The player's tick: the offer when the client lacks the world's current one, then a chunk of what it asked for.
    pub(crate) fn content_tick(&mut self, idx: usize) {
        if !self.players[idx].content.registered {
            return;
        }
        let Some(offer) = self.content_offer.clone() else {
            // (ATM-6: the last pack was removed from a running world: a client that holds packs is told once, with an empty offer, and drops them)
            if self.players[idx].content_offer.take().is_some() {
                self.content_send(idx, wire::encode(&Message::Offer(Vec::new())));
                let p = &mut self.players[idx];
                p.content.session = None;
                p.content.ready = false;
            }
            return;
        };
        let stale = match &self.players[idx].content.session {
            None => true,
            Some(_) => !self.players[idx].content_offer.as_ref().is_some_and(|o| o.same_as(&offer)),
        };
        if stale {
            let hardening = self.hardening;
            self.content_send(idx, offer.offer_payload());
            let p = &mut self.players[idx];
            let mut session = ServerSession::new(offer.clone());
            // (packets audit 1125 S1: a cap without the switch too, four times the packs)
            session.limit_to_packs_times(if hardening { 2 } else { 4 });
            p.content.session = Some(session);
            p.content.ready = false;
            p.content_offer = Some(offer);
            return;
        }
        if self.players[idx].content.downloading() {
            let payloads = self.players[idx].content.session.as_mut().map(|s| s.next_payloads(CHUNKS_PER_TICK)).unwrap_or_default();
            for p in payloads {
                self.content_send(idx, p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerPlayer;
    use mc_content::{ContentPack, Meta};
    use std::collections::BTreeMap;

    fn offer_of(names: &[&str]) -> ServerOffer {
        let dir = std::env::temp_dir().join(format!("mc-content-net-{}-{}", std::process::id(), names.join("-")));
        let _ = std::fs::remove_dir_all(&dir);
        for n in names {
            let extra = BTreeMap::from([("entities/a.json".to_string(), vec![b' '; 60_000].into_iter().chain(*b"{}").collect::<Vec<u8>>())]);
            let bytes = ContentPack::build(&Meta { name: (*n).into(), ..Meta::default() }, "t", None, extra).unwrap().to_bytes().unwrap();
            mc_content::world::add_pack(&dir, &bytes).unwrap();
        }
        let c = mc_content::world::open(&dir).unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        ServerOffer::from_content(&c).unwrap().unwrap()
    }

    /// The `MCRS|Content` payloads in a player's outbox.
    fn sent(n: &mut Net, i: usize) -> Vec<Vec<u8>> {
        let out = std::mem::take(&mut n.players[i].outbox);
        let mut r = mc_net::In::new(&out);
        let mut v = Vec::new();
        while let Ok(id) = r.byte() {
            assert_eq!(id as u8, 250);
            let mut p = CustomPayload::default();
            mc_net::Packet::read(&mut p, &mut r).unwrap();
            assert_eq!(p.channel.to_string_lossy(), wire::CHANNEL);
            v.push(p.data.unwrap());
        }
        v
    }

    #[test]
    fn a_registered_player_gets_the_offer_and_the_packs_it_asks_for_and_nobody_else_gets_a_byte() {
        let mut n = Net::new(3, 10, 0);
        n.net_mode = true;
        for name in ["Alice", "Vanilla"] {
            n.players.push(ServerPlayer::new(1, 1, name.to_string(), 0));
        }
        // no offer: nothing, even for a registered player
        n.content_register(0, Some(&wire::register_payload()));
        n.content_tick(0);
        assert!(sent(&mut n, 0).is_empty());
        n.set_content_offer(Some(offer_of(&["One", "Two"])));
        n.content_tick(1);
        assert!(sent(&mut n, 1).is_empty(), "a client that did not register gets nothing");
        n.content_tick(0);
        let first = sent(&mut n, 0);
        assert_eq!(first.len(), 1);
        let Ok(Message::Offer(items)) = wire::decode(&first[0]) else { panic!("an offer") };
        assert_eq!(items.len(), 2);
        n.content_tick(0);
        assert!(sent(&mut n, 0).is_empty(), "the offer is sent once");

        // the client: empty cache, asks for both, gets the chunks over the ticks
        let cache = std::env::temp_dir().join(format!("mc-content-net-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        let mut client = wire::ClientSession::new(cache.clone());
        let replies = client.on_offer(items).unwrap();
        for r in replies {
            n.content_message(0, Some(&r));
        }
        let mut ready = None;
        for _ in 0..200 {
            n.content_tick(0);
            for payload in sent(&mut n, 0) {
                let Ok(Message::Chunk { index, offset, data }) = wire::decode(&payload) else { panic!("a chunk") };
                ready = client.on_chunk(index, offset, &data).unwrap().or(ready);
            }
            if !n.players[0].content.downloading() {
                break;
            }
        }
        assert!(client.is_complete() && client.packs().len() == 2);
        n.content_message(0, ready.as_deref());
        assert!(n.players[0].content.ready);
        assert!(n.players[0].content.sent_bytes() > 0);
        let _ = std::fs::remove_dir_all(&cache);
    }

    /// ATM-6: a changed offer is sent again to a client already in the game (and counted), the same hashes send nothing, and removing the last pack sends
    /// one empty offer; a client that did not register is never counted or sent anything.
    #[test]
    fn a_changed_offer_reaches_a_client_in_the_game_once_and_an_unchanged_one_not_at_all() {
        let mut n = Net::new(3, 10, 0);
        n.net_mode = true;
        for name in ["Alice", "Vanilla"] {
            n.players.push(ServerPlayer::new(1, 1, name.to_string(), 0));
        }
        n.content_register(0, Some(&wire::register_payload()));
        assert_eq!(n.set_content_offer(Some(offer_of(&["One"]))), 1);
        n.content_tick(0);
        n.content_tick(1);
        assert_eq!(sent(&mut n, 0).len(), 1);
        assert!(sent(&mut n, 1).is_empty());
        // the same packs again: nobody is counted, nothing is sent
        assert_eq!(n.set_content_offer(Some(offer_of(&["One"]))), 0);
        n.content_tick(0);
        assert!(sent(&mut n, 0).is_empty());
        // another pack: counted and offered once
        assert_eq!(n.set_content_offer(Some(offer_of(&["One", "Two"]))), 1);
        n.content_tick(0);
        n.content_tick(0);
        let again = sent(&mut n, 0);
        assert_eq!(again.len(), 1);
        assert!(matches!(wire::decode(&again[0]), Ok(Message::Offer(items)) if items.len() == 2));
        // the last pack removed: one empty offer, then silence
        assert_eq!(n.set_content_offer(None), 0);
        n.content_tick(0);
        n.content_tick(0);
        n.content_tick(1);
        let gone = sent(&mut n, 0);
        assert_eq!(gone.len(), 1);
        assert!(matches!(wire::decode(&gone[0]), Ok(Message::Offer(items)) if items.is_empty()));
        assert!(sent(&mut n, 1).is_empty());
        // (a world that never had a pack sends nothing, as before)
        n.content_tick(0);
        assert!(sent(&mut n, 0).is_empty());
    }
}
