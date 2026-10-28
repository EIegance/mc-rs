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
    pub fn set_content_offer(&mut self, offer: Option<ServerOffer>) {
        self.content_offer = offer.map(Arc::new);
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
        let Some(offer) = self.content_offer.clone() else { return };
        let stale = match &self.players[idx].content.session {
            None => true,
            Some(_) => !self.players[idx].content_offer.as_ref().is_some_and(|o| o.same_as(&offer)),
        };
        if stale {
            self.content_send(idx, offer.offer_payload());
            let p = &mut self.players[idx];
            p.content.session = Some(ServerSession::new(offer.clone()));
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
