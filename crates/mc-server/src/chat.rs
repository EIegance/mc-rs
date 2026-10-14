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

/// `SharedConstants.isValidChatChar(c)`.
fn valid_chat_char(c: u16) -> bool {
    c != 167 && c >= 32 && c != 127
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

/// The commands `CommandManager` registers on a dedicated server, with their aliases (`CommandRegistry.register`).
const COMMANDS: &[(&str, &[&str])] = &[
    ("time", &[]),
    ("gamemode", &[]),
    ("difficulty", &[]),
    ("defaultgamemode", &[]),
    ("kill", &[]),
    ("toggledownfall", &[]),
    ("weather", &[]),
    ("xp", &[]),
    ("tp", &[]),
    ("give", &[]),
    ("effect", &[]),
    ("enchant", &[]),
    ("me", &[]),
    ("seed", &[]),
    ("help", &["?"]),
    ("debug", &[]),
    ("tell", &["w", "msg"]),
    ("say", &[]),
    ("spawnpoint", &[]),
    ("gamerule", &[]),
    ("clear", &[]),
    ("testfor", &[]),
    ("spreadplayers", &[]),
    ("playsound", &[]),
    ("scoreboard", &[]),
    ("op", &[]),
    ("deop", &[]),
    ("stop", &[]),
    ("save-all", &[]),
    ("save-off", &[]),
    ("save-on", &[]),
    ("ban-ip", &[]),
    ("pardon-ip", &[]),
    ("ban", &[]),
    ("banlist", &[]),
    ("pardon", &[]),
    ("kick", &[]),
    ("list", &[]),
    ("whitelist", &[]),
    ("setidletimeout", &[]),
];

/// The canonical name of a registered command or alias (`CommandRegistry.commandsByName`), or None.
fn command_name(name: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|(n, aliases)| *n == name || aliases.contains(&name)).map(|c| c.0)
}

/// `ServerPlayerEntity.canUseCommand` for a player that is not an operator: the names exempt there (`tell`, `help`, `me`
/// at level 0) are the only ones it may use; the others need the operator level and so are refused.
fn player_may_use(canon: &str) -> bool {
    matches!(canon, "tell" | "help" | "me")
}

/// `Text.serialize` of a translatable text: color, italic, then translate and using (each argument already JSON).
fn text_json(key: &str, color: Option<&str>, italic: bool, using: &[String]) -> String {
    let mut s = String::from("{");
    if let Some(c) = color {
        s.push_str(&format!("\"color\":\"{c}\","));
    }
    if italic {
        s.push_str("\"italic\":true,");
    }
    s.push_str(&format!("\"translate\":\"{key}\""));
    if !using.is_empty() {
        s.push_str(&format!(",\"using\":[{}]", using.join(",")));
    }
    s.push('}');
    s
}

/// A text argument that is a plain string in JSON.
fn quoted(s: &str) -> String {
    format!("\"{}\"", gson_escape(s))
}

/// `CommandRegistry.run`'s `CommandException` reply for a usage error: `commands.generic.usage` with the usage text.
fn usage_error(usage: &str) -> String {
    text_json("commands.generic.usage", Some("red"), false, &[text_json(usage, None, false, &[])])
}

impl Net {
    /// Sends one chat packet to a player as `ServerPlayerEntity.sendMessage(Text)` does (a system message, so only
    /// the chat visibility `hidden` filters it).
    fn command_reply(&mut self, idx: usize, json: String) {
        let tick = self.ticks;
        self.send_chat(idx, tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// `CommandRegistry.run(player, command)` for a player that is not an operator, on a normalized chat line that starts
    /// with '/'. Only `me`, `tell` and `help` can run; the rest say `commands.generic.permission`.
    fn run_command(&mut self, idx: usize, line: &str) {
        // (trim, substring(1), split(" "): the name, then the arguments)
        let parts: Vec<&str> = line[1..].split(' ').collect();
        let args = &parts[1..];
        let Some(canon) = command_name(parts[0]) else {
            return self.command_reply(idx, text_json("commands.generic.notFound", Some("red"), false, &[]));
        };
        if !player_may_use(canon) {
            return self.command_reply(idx, text_json("commands.generic.permission", Some("red"), false, &[]));
        }
        match canon {
            "me" => self.command_me(idx, args),
            "tell" => self.command_tell(idx, args),
            _ => self.command_help(idx, args),
        }
    }

    /// `MeCommand.run`: `chat.type.emote` with the sender's name and the text, to everyone as a system message.
    fn command_me(&mut self, idx: usize, args: &[&str]) {
        if args.is_empty() {
            return self.command_reply(idx, usage_error("commands.me.usage"));
        }
        // (parseText with target selectors: a selector argument is not ported)
        if args.iter().any(|a| a.starts_with('@')) {
            panic!("target selectors in commands are not ported");
        }
        let text = args.join(" ");
        let name = self.players[idx].name.clone();
        let json = text_json("chat.type.emote", None, false, &[quoted(&name), quoted(&text)]);
        let tick = self.ticks;
        // PlayerManager.sendSystemMessage: to every player
        self.broadcast_chat(tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// `TellCommand.run`: the target gets the incoming line, then the sender the outgoing one (gray, italic).
    fn command_tell(&mut self, idx: usize, args: &[&str]) {
        if args.len() < 2 {
            return self.command_reply(idx, usage_error("commands.message.usage"));
        }
        if args[0].starts_with('@') {
            panic!("target selectors in commands are not ported");
        }
        // parsePlayer: the name, ignoring case, among the players on the server
        let Some(target) = self.players.iter().position(|p| p.name.eq_ignore_ascii_case(args[0])) else {
            return self.command_reply(idx, text_json("commands.generic.player.notFound", Some("red"), false, &[]));
        };
        if target == idx {
            return self.command_reply(idx, text_json("commands.message.sameTarget", Some("red"), false, &[]));
        }
        let text = args[1..].join(" ");
        let me = self.players[idx].name.clone();
        let to = self.players[target].name.clone();
        let incoming = text_json("commands.message.display.incoming", Some("gray"), true, &[quoted(&me), quoted(&text)]);
        self.command_reply(target, incoming);
        let outgoing = text_json("commands.message.display.outgoing", Some("gray"), true, &[quoted(&to), quoted(&text)]);
        self.command_reply(idx, outgoing);
    }

    /// `HelpCommand.run` for the commands a player may use (`help`, `me`, `tell`, one page): the header, each usage,
    /// the footer. A page or a command name that is not a page is looked up as a command.
    fn command_help(&mut self, idx: usize, args: &[&str]) {
        const USABLE: [(&str, &str); 3] = [("help", "commands.help.usage"), ("me", "commands.me.usage"), ("tell", "commands.message.usage")];
        const PER_PAGE: usize = 7;
        let pages = ((USABLE.len() - 1) / PER_PAGE) as i32;
        let page = if args.is_empty() {
            0
        } else {
            match args[0].parse::<i32>() {
                Ok(n) if (1..=pages + 1).contains(&n) => n - 1,
                // InvalidNumberException: the argument is looked up as a command
                _ => return self.help_lookup(idx, args[0]),
            }
        };
        let first = page as usize * PER_PAGE;
        let last = ((page as usize + 1) * PER_PAGE).min(USABLE.len());
        let header = text_json(
            "commands.help.header",
            Some("dark_green"),
            false,
            &[quoted(&(page + 1).to_string()), quoted(&(pages + 1).to_string())],
        );
        self.command_reply(idx, header);
        for (_, usage) in &USABLE[first..last] {
            self.command_reply(idx, text_json(usage, None, false, &[]));
        }
        if page == 0 {
            self.command_reply(idx, text_json("commands.help.footer", Some("green"), false, &[]));
        }
    }

    /// The `HelpCommand` lookup of an argument that is not a page: the usage of a registered command, or not found.
    fn help_lookup(&mut self, idx: usize, arg: &str) {
        let Some(canon) = command_name(arg) else {
            return self.command_reply(idx, text_json("commands.generic.notFound", Some("red"), false, &[]));
        };
        let usage = match canon {
            "help" => "commands.help.usage",
            "me" => "commands.me.usage",
            "tell" => "commands.message.usage",
            _ => panic!("the usage of /{canon} for /help is not ported"),
        };
        self.command_reply(idx, usage_error(usage));
    }
}

impl Net {
    /// `ServerPlayNetworkHandler.handleChatMessage(packet)` (chat visibility is full: client settings are not ported).
    pub(crate) fn handle_chat(&mut self, world: &mut World, idx: usize, message: &JString) {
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
            self.run_command(idx, &text);
        } else {
            if self.players[idx].chat_visibility == 1 {
                return self.send_chat(idx, tick, &refused());
            }
            let name = self.players[idx].name.clone();
            // (the console shows what is said: `PlayerManager.sendMessage` logs the text)
            eprintln!("<{name}> {text}");
            let json = translatable("chat.type.text", None, &[&name, &text]);
            // PlayerManager.sendMessage(text, false): to everyone
            self.broadcast_chat(tick, &ChatMessage { message: JString::from(json.as_str()), system: false });
        }
        self.players[idx].message_cooldown += 20;
        // (no operators)
        if self.players[idx].message_cooldown > 200 {
            self.disconnect(world, idx, "disconnect.spam");
        }
    }
}
