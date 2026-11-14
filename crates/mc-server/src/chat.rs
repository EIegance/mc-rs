//! Chat: `ServerPlayNetworkHandler.handleChatMessage` and the JSON the chat packets carry (`Text.serialize`, Gson).

use crate::Net;
use mc_core::world::World;
use mc_net::packets_gen::ChatMessage;
use mc_net::JString;

/// A JSON string body as Gson writes it (HTML-safe by default: `<`, `>`, `&`, `=`, `'` as `\u00xx`).
pub fn gson_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '<' | '>' | '&' | '=' | '\'' | '\u{2028}' | '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// `StringUtils.normalizeSpace` (commons-lang3): `String.trim`, then every run of `\s` characters becomes one space.
pub fn normalize_space(s: &str) -> String {
    let t = s.trim_matches(|c: char| c <= ' ');
    let ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r');
    let mut out = String::new();
    let mut in_ws = false;
    for c in t.chars() {
        if ws(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `SharedConstants.isValidChatChar(c)`: `c != 167 && (VALID_CHAT_CHARACTERS.indexOf(c) >= 0 || c > ' ')`. The server jar's `font.txt`
/// has no character below a space except the space itself, so this is every character from 32 up but the section sign. DEL (127)
/// counts: it is above a space (found by the crashfix oracle).
pub(crate) fn valid_chat_char(c: u16) -> bool {
    c != 167 && c >= 32
}

/// `Text.translatable(key, args...)` with an optional color, as serialized (color first, then translate, using).
pub fn translatable(key: &str, color: Option<&str>, args: &[&str]) -> String {
    let using: Vec<String> = args.iter().map(|a| format!("\"{}\"", gson_escape(a))).collect();
    let color = color.map(|c| format!("\"color\":\"{c}\",")).unwrap_or_default();
    if args.is_empty() {
        // (no arguments: Text.translatable leaves `using` out)
        return format!("{{{color}\"translate\":\"{key}\"}}");
    }
    format!("{{{color}\"translate\":\"{key}\",\"using\":[{}]}}", using.join(","))
}

impl Net {
    /// `ServerPlayNetworkHandler.handleChatMessage(packet)` (chat visibility is full: client settings are not ported).
    pub(crate) fn handle_chat(&mut self, world: &mut World, mut idx: usize, message: &JString) {
        let tick = self.ticks;
        let refused = || ChatMessage { message: JString::from(translatable("chat.cannotSend", Some("red"), &[]).as_str()), system: true };
        if self.players[idx].chat_visibility == 2 {
            return self.send_chat(idx, tick, &refused());
        }
        if message.len() > 100 {
            return self.disconnect(world, idx, "Chat message too long");
        }
        let text = normalize_space(&message.to_string_lossy());
        if JString::from(text.as_str()).units().iter().any(|&c| !valid_chat_char(c)) {
            return self.disconnect(world, idx, "Illegal characters in chat");
        }
        if text.starts_with('/') {
            // runCommand (the chat visibility is not checked for commands)
            let conn = self.players[idx].conn;
            self.run_command(world, &crate::commands::Source::Player(conn), &text);
            // (a command can take the player off the list: `/kick` of itself)
            match self.players.iter().position(|p| p.conn == conn) {
                Some(i) => idx = i,
                None => return,
            }
        } else {
            if self.players[idx].chat_visibility == 1 {
                return self.send_chat(idx, tick, &refused());
            }
            let name = self.players[idx].name.clone();
            // (the console shows what is said: `PlayerManager.sendMessage` logs the text)
            crate::slog!("<{}> {text}", world.player_display_name(&name));
            // (getDisplayName: the team's prefix and suffix around the name)
            let display = world.player_display_name(&name);
            let json = translatable("chat.type.text", None, &[&display, &text]);
            // PlayerManager.sendMessage(text, false): to everyone
            self.broadcast_chat(tick, &ChatMessage { message: JString::from(json.as_str()), system: false });
        }
        self.players[idx].message_cooldown += 20;
        let name = self.players[idx].name.clone();
        if self.players[idx].message_cooldown > 200 && !self.is_op(&name) {
            self.disconnect(world, idx, "disconnect.spam");
        }
    }
}
