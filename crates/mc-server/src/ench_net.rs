//! The server's side of `MCRS|Ench` (see `mc_net::ench_channel`; the enchanting rework, ENCH-4, an extension with no vanilla
//! behaviour): a Rust client announces the channel in its `REGISTER` message; a server with `enchanting-rework` on answers with its
//! configuration, and the client's `Ack` makes it "ext-capable" (the table window with the lapis slot). A server with the switch off
//! ignores the `REGISTER` entry and the channel altogether: not one byte is sent, so every vanilla-visible behaviour stays vanilla.

use mc_net::ench_channel as ch;
use mc_net::packets::CustomPayload;
use mc_net::packets_gen::ChatMessage;
use mc_net::JString;

use crate::Net;

impl Net {
    fn ench_send(&mut self, to: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(to, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Ench` and the rework is on, the player is sent the Config, once.
    pub(crate) fn ench_register(&mut self, idx: usize, data: Option<&[u8]>) {
        let Some(cfg) = self.ench_config.clone() else { return };
        if self.players[idx].ench_registered || !data.is_some_and(ch::registers) {
            return;
        }
        let Ok(config) = ch::encode_config(&cfg.to_text()) else { return };
        self.players[idx].ench_registered = true;
        self.ench_send(idx, config);
    }

    /// `MCRS|Ench` from player `idx`: only the `Ack` of the Config it was sent counts (the player is then ext-capable); a message
    /// from a player that was never sent the Config, from a server with the rework off, or one that does not decode is ignored.
    pub(crate) fn ench_message(&mut self, idx: usize, data: Option<&[u8]>) {
        if self.ench_config.is_none() || !self.players[idx].ench_registered {
            return;
        }
        if let Some(Ok(ch::Message::Ack { version })) = data.map(ch::decode) {
            if version == ch::VERSION {
                self.players[idx].ench_capable = true;
            }
        }
    }

    /// A line of chat for the player alone (a system message, like the death messages).
    pub(crate) fn ench_chat(&mut self, idx: usize, text: &str) {
        let json = crate::commands::Tx::lit(text).to_json();
        let tick = self.ticks;
        self.send_chat(idx, tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// The reason a click was refused: a `Notice` for an ext-capable client (its UI shows it), a chat line for a vanilla one.
    pub(crate) fn ench_notice(&mut self, idx: usize, code: u8, text: &str) {
        if self.players[idx].ench_capable {
            if let Ok(d) = ch::encode_notice(code, text) {
                self.ench_send(idx, d);
            }
        } else {
            self.ench_chat(idx, text);
        }
    }
}
