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
    ///
    /// Every such line is a hint: only with `messages.hints=true` (default off, as vanilla says nothing).
    pub(crate) fn ench_chat(&mut self, idx: usize, text: &str) {
        if !self.ench_config.as_ref().is_some_and(|c| c.messages_hints) {
            return;
        }
        self.ench_chat_always(idx, text);
    }

    /// [`Net::ench_chat`] without the `messages.hints` gate: for an error the player must be told (a refused table).
    pub(crate) fn ench_chat_always(&mut self, idx: usize, text: &str) {
        let json = crate::commands::Tx::lit(text).to_json();
        let tick = self.ticks;
        self.send_chat(idx, tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// The rework's anvil finished `updateResult` (ENCH-5, `MenuEvent::AnvilExt`): window property 0 is the real level cost (vanilla's
    /// server sends it only when the window opens, and a vanilla client works out its own); a client that did not acknowledge the
    /// Config (vanilla, or a Rust client before its anvil UI) is also sent the result slot even when it did not change, because it
    /// recomputed a vanilla result locally on every input change, and gets the quote as a chat line (`anvil.vanilla-chat-quotes`,
    /// when the line changed, at most one a second).
    pub(crate) fn ench_anvil(&mut self, idx: usize, levels: i32, result: Option<&mc_core::item::ItemStack>, quote_line: Option<String>) {
        let tick = self.ticks;
        let id = self.menu_id(idx);
        let capable = self.players[idx].ench_capable;
        if !capable {
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: id, slot: 2, item: result.map(crate::tracker::net_item) });
        }
        self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: 0, value: levels });
        let chat = self.ench_config.as_ref().is_some_and(|c| c.anvil_vanilla_chat_quotes);
        if capable || !chat {
            return;
        }
        let Some(line) = quote_line else {
            // no quote now: the same quote later is news again
            self.players[idx].ench_quote_text.clear();
            self.players[idx].ench_quote_pending = None;
            return;
        };
        let p = &self.players[idx];
        if line != p.ench_quote_text {
            if i64::from(tick) - i64::from(p.ench_quote_tick) >= 20 {
                self.players[idx].ench_quote_text = line.clone();
                self.players[idx].ench_quote_tick = tick;
                self.players[idx].ench_quote_pending = None;
                self.ench_chat(idx, &line);
            } else {
                // inside the 1/s window: keep the newest line, `ench_quote_flush` sends it once the window is over
                self.players[idx].ench_quote_pending = Some((id, line));
            }
        } else {
            self.players[idx].ench_quote_pending = None;
        }
    }

    /// The quote line held back by the 1/s limit goes out on the first tick after the window, if its anvil window is still the open one.
    pub(crate) fn ench_quote_flush(&mut self) {
        let tick = self.ticks;
        for idx in 0..self.players.len() {
            let p = &self.players[idx];
            if p.ench_quote_pending.is_none() || i64::from(tick) - i64::from(p.ench_quote_tick) < 20 {
                continue;
            }
            let Some((id, line)) = self.players[idx].ench_quote_pending.take() else { continue };
            if id != self.players[idx].open_id || line == self.players[idx].ench_quote_text {
                continue;
            }
            self.players[idx].ench_quote_text = line.clone();
            self.players[idx].ench_quote_tick = tick;
            self.ench_chat(idx, &line);
        }
    }

    /// The reason a click was refused: a `Notice` for an ext-capable client (its UI shows it), a chat line for a vanilla one.
    ///
    /// Nothing at all without `messages.hints=true`.
    pub(crate) fn ench_notice(&mut self, idx: usize, code: u8, text: &str) {
        if !self.ench_config.as_ref().is_some_and(|c| c.messages_hints) {
            return;
        }
        if self.players[idx].ench_capable {
            if let Ok(d) = ch::encode_notice(code, text) {
                self.ench_send(idx, d);
            }
        } else {
            self.ench_chat(idx, text);
        }
    }
}
