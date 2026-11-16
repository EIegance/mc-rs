//! `Text` as the commands build it (`Text.translatable`, `Text.literal`, `setColor`, `setItalic`), its JSON as the chat packet
//! carries it (`Text.Serializer`, Gson) and its English rendering for the server console (`Text.toString`, `I18n.translate`).

use crate::chat::gson_escape;
use std::collections::HashMap;

/// A `Text`: a literal, or a translation key with arguments, with an optional color and the italic flag.
#[derive(Clone, Debug, PartialEq)]
pub enum Tx {
    Lit { text: String, color: Option<&'static str>, italic: bool },
    /// `Text.literal(a).appendLiteral(b).appendLiteral(c)`: the pieces as siblings, serialized as `{"text":["a","b","c"]}`.
    Seq(Vec<String>),
    Tr { key: String, args: Vec<Tx>, color: Option<&'static str>, italic: bool },
    /// `head` followed by a green `label` that carries a `clickEvent` (`action`: `run_command` or `suggest_command`, `value`): ours (the `/locate`
    /// Teleport button), serialized as `{"text":[head,{"color":"green","text":label,"clickEvent":{"action":..,"value":..}}]}`.
    Click { head: String, label: String, action: &'static str, value: String },
}

impl Tx {
    /// `Text.literal(s)`; as an argument of `translatable` a plain literal is the string itself (Java `String` or the
    /// `toString()` of a number, `Text.appendTranslatable` wraps it in `literal`).
    pub fn lit(s: impl Into<String>) -> Tx {
        Tx::Lit { text: s.into(), color: None, italic: false }
    }

    /// `Text.translatable(key)`.
    pub fn key(key: &str) -> Tx {
        Tx::Tr { key: key.to_string(), args: Vec::new(), color: None, italic: false }
    }

    /// `Text.translatable(key, args...)`.
    pub fn tr(key: &str, args: Vec<Tx>) -> Tx {
        Tx::Tr { key: key.to_string(), args, color: None, italic: false }
    }

    /// An integer argument (`Integer.toString`).
    pub fn int(v: i64) -> Tx {
        Tx::lit(v.to_string())
    }

    pub fn color(mut self, c: &'static str) -> Tx {
        match &mut self {
            Tx::Lit { color, .. } | Tx::Tr { color, .. } => *color = Some(c),
            Tx::Seq(_) | Tx::Click { .. } => panic!("a colored sibling text is not ported"),
        }
        self
    }

    pub fn italic(mut self) -> Tx {
        match &mut self {
            Tx::Lit { italic, .. } | Tx::Tr { italic, .. } => *italic = true,
            Tx::Seq(_) | Tx::Click { .. } => panic!("an italic sibling text is not ported"),
        }
        self
    }

    pub fn red(self) -> Tx {
        self.color("red")
    }

    /// `Text.serialize()`.
    pub fn to_json(&self) -> String {
        self.object_json()
    }

    fn object_json(&self) -> String {
        let (color, italic) = match self {
            Tx::Lit { color, italic, .. } | Tx::Tr { color, italic, .. } => (*color, *italic),
            Tx::Seq(parts) => {
                let items: Vec<String> = parts.iter().map(|p| format!("\"{}\"", gson_escape(p))).collect();
                return format!("{{\"text\":[{}]}}", items.join(","));
            }
            Tx::Click { head, label, action, value } => {
                return format!(
                    "{{\"text\":[\"{}\",{{\"color\":\"green\",\"text\":\"{}\",\"clickEvent\":{{\"action\":\"{action}\",\"value\":\"{}\"}}}}]}}",
                    gson_escape(head),
                    gson_escape(label),
                    gson_escape(value)
                );
            }
        };
        let mut s = String::from("{");
        if let Some(c) = color {
            s.push_str(&format!("\"color\":\"{c}\","));
        }
        if italic {
            s.push_str("\"italic\":true,");
        }
        match self {
            Tx::Lit { text, .. } => s.push_str(&format!("\"text\":\"{}\"", gson_escape(text))),
            Tx::Seq(_) | Tx::Click { .. } => unreachable!("handled above"),
            Tx::Tr { key, args, .. } => {
                s.push_str(&format!("\"translate\":\"{}\"", gson_escape(key)));
                if !args.is_empty() {
                    // (`serializeSiblings`: a sibling that is plain text goes in as a JSON string)
                    let items: Vec<String> = args
                        .iter()
                        .map(|a| match a {
                            Tx::Lit { text, color: None, italic: false } => format!("\"{}\"", gson_escape(text)),
                            other => other.object_json(),
                        })
                        .collect();
                    s.push_str(&format!(",\"using\":[{}]", items.join(",")));
                }
            }
        }
        s.push('}');
        s
    }

    /// `Text.toString()` with the language `lang` (keys that are not in it translate to themselves).
    pub fn render(&self, lang: &Lang) -> String {
        match self {
            Tx::Lit { text, .. } => text.clone(),
            Tx::Seq(parts) => parts.concat(),
            Tx::Click { head, label, .. } => format!("{head}{label}"),
            Tx::Tr { key, args, .. } => {
                let rendered: Vec<String> = args.iter().map(|a| a.render(lang)).collect();
                lang.format(key, &rendered)
            }
        }
    }
}

/// `Language.ILLEGAL_CHARACTERS_PATTERN` (`%(\d+\$)?[\d\.]*[df]`) replaced by `%$1s` when a translation is loaded
/// (`Language`, `Locale.loadFrom`): every `%d`, `%5d`, `%.2f`, `%1$d` of the .lang files becomes a `%s` (`%1$s`), so the arguments
/// (always strings: `Text` renders a number argument with `toString`) are never run through a numeric conversion.
pub fn replace_illegal_format(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        if c[i] == '%' {
            // the optional group `(\d+\$)?`
            let mut j = i + 1;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            let group_end = if j > i + 1 && j < c.len() && c[j] == '$' { Some(j + 1) } else { None };
            // `[\d\.]*[df]`
            let mut k = group_end.unwrap_or(i + 1);
            while k < c.len() && (c[k].is_ascii_digit() || c[k] == '.') {
                k += 1;
            }
            if k < c.len() && (c[k] == 'd' || c[k] == 'f') {
                out.push('%');
                if let Some(g) = group_end {
                    out.extend(&c[i + 1..g]);
                }
                out.push('s');
                i = k + 1;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// `I18n` / `StringTranslate`: the `key=value` lines of `lang/en_US.lang`.
#[derive(Default, Debug)]
pub struct Lang {
    map: HashMap<String, String>,
}

impl Lang {
    pub fn load(bytes: &[u8]) -> Self {
        let mut map = HashMap::new();
        for line in String::from_utf8_lossy(bytes).lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.to_string(), replace_illegal_format(v));
            }
        }
        Self { map }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// `translateKey(key)`: the key itself when it is not there.
    pub fn get(&self, key: &str) -> String {
        self.map.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    /// `translateKeyFormat(key, args)`: `String.format` with `%s`, `%d` and `%n$s`.
    pub fn format(&self, key: &str, args: &[String]) -> String {
        let fmt = self.get(key);
        let chars: Vec<char> = fmt.chars().collect();
        let mut out = String::new();
        let mut next = 0;
        let mut i = 0;
        while i < chars.len() {
            if chars[i] != '%' || i + 1 >= chars.len() {
                out.push(chars[i]);
                i += 1;
                continue;
            }
            let mut j = i + 1;
            let mut index = None;
            let start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > start && j < chars.len() && chars[j] == '$' {
                index = chars[start..j].iter().collect::<String>().parse::<usize>().ok();
                j += 1;
            } else {
                j = start;
            }
            match chars.get(j) {
                Some('s') | Some('d') => {
                    let n = match index {
                        Some(n) => n.saturating_sub(1),
                        None => {
                            next += 1;
                            next - 1
                        }
                    };
                    out.push_str(args.get(n).map(|s| s.as_str()).unwrap_or(""));
                    i = j + 1;
                }
                Some('%') => {
                    out.push('%');
                    i = j + 1;
                }
                _ => {
                    out.push('%');
                    i += 1;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_matches_gson() {
        let t = Tx::tr("chat.type.admin", vec![Tx::lit("Server"), Tx::tr("commands.time.set", vec![Tx::int(100)])]).color("gray").italic();
        assert_eq!(t.to_json(), r#"{"color":"gray","italic":true,"translate":"chat.type.admin","using":["Server",{"translate":"commands.time.set","using":["100"]}]}"#);
        assert_eq!(Tx::lit("probe, probe2").to_json(), r#"{"text":"probe, probe2"}"#);
        assert_eq!(Tx::key("commands.generic.permission").red().to_json(), r#"{"color":"red","translate":"commands.generic.permission"}"#);
    }

    #[test]
    fn illegal_format_characters_become_s() {
        // Locale.loadFrom: `%.2f` / `%d` / `%1$d` are `%s` / `%s` / `%1$s`; `%%` and `%s` stay
        assert_eq!(replace_illegal_format("Teleported %s to %.2f,%.2f,%.2f"), "Teleported %s to %s,%s,%s");
        assert_eq!(replace_illegal_format("+%d%% %s"), "+%s%% %s");
        assert_eq!(replace_illegal_format("Cost: %1$d / %2$5.1f %3$s %"), "Cost: %1$s / %2$s %3$s %");
        assert_eq!(replace_illegal_format("100% accurate %5x %.f"), "100% accurate %5x %s");
        // (a digit run at the end of the text: no `$` to look for)
        assert_eq!(replace_illegal_format("ends 12%12"), "ends 12%12");
        // (a width without an index, an index without digits)
        assert_eq!(replace_illegal_format("%12d %$$d %1$.3f"), "%s %$$d %1$s");
    }

    #[test]
    fn tp_coordinates_render_as_double_to_string() {
        // 1.6.4 en_US: `commands.tp.success.coordinates=Teleported %s to %.2f,%.2f,%.2f`; the Doubles are `Double.toString`
        let l = Lang::load(b"commands.tp.success.coordinates=Teleported %s to %.2f,%.2f,%.2f\n");
        let args: Vec<String> = ["Player", "100000.0", "64.0", "-1.0E7"].iter().map(|s| s.to_string()).collect();
        assert_eq!(l.format("commands.tp.success.coordinates", &args), "Teleported Player to 100000.0,64.0,-1.0E7");
    }

    #[test]
    fn format() {
        let l = Lang::load(b"a.b=Hello %s and %s\nc.d=%2$s then %1$s\n");
        assert_eq!(l.format("a.b", &["x".into(), "y".into()]), "Hello x and y");
        assert_eq!(l.format("c.d", &["x".into(), "y".into()]), "y then x");
        assert_eq!(l.format("missing", &[]), "missing");
    }
}
