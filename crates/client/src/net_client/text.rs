//! `Text.deserialize(message).buildString(true)`: the JSON the chat packets carry (`text`, `translate` with `using`, colours
//! and styles), turned into a string with `§` formatting codes. A message that is not JSON is shown as it is.

use crate::lang::Lang;
use serde_json::Value;

#[derive(Default, Clone)]
struct Text {
    color: Option<char>,
    bold: Option<bool>,
    italic: Option<bool>,
    underlined: Option<bool>,
    obfuscated: Option<bool>,
    text: Option<String>,
    translated: Option<String>,
    siblings: Option<Vec<Text>>,
    /// `clickEvent` (`action`, `value`): the extension `/locate` Teleport button; see [`CLICK_OPEN`].
    click: Option<(String, String)>,
}

/// The markers `build` puts around a text with a `clickEvent`: `CLICK_OPEN action CLICK_SEP value CLICK_SEP text CLICK_CLOSE` (private-use characters; the chat
/// takes them out again and keeps the text clickable: `ChatGui::add_message_with_id`).
pub const CLICK_OPEN: char = '\u{e000}';
pub const CLICK_SEP: char = '\u{e001}';
pub const CLICK_CLOSE: char = '\u{e002}';

/// `Formatting.byName(name)` for the colours (`isColor`): the code character.
fn color_code(name: &str) -> Option<char> {
    Some(match name {
        "black" => '0',
        "dark_blue" => '1',
        "dark_green" => '2',
        "dark_aqua" => '3',
        "dark_red" => '4',
        "dark_purple" => '5',
        "gold" => '6',
        "gray" => '7',
        "dark_gray" => '8',
        "blue" => '9',
        "green" => 'a',
        "aqua" => 'b',
        "red" => 'c',
        "light_purple" => 'd',
        "yellow" => 'e',
        "white" => 'f',
        _ => return None,
    })
}

impl Text {
    fn literal(s: &str) -> Text {
        Text { text: Some(s.to_string()), ..Default::default() }
    }

    /// `append(text)` / `appendLiteral` on a text that has content: it becomes a list of itself and the new one.
    fn append(&mut self, t: Text) {
        if self.text.is_some() || self.translated.is_some() {
            let me = Text { siblings: None, ..self.clone() };
            self.siblings = Some(vec![me, t]);
            self.text = None;
            self.translated = None;
        } else if let Some(s) = self.siblings.as_mut() {
            s.push(t);
        } else {
            self.siblings = Some(vec![t]);
        }
    }

    fn append_literal(&mut self, s: &str) {
        if self.text.is_some() || self.translated.is_some() || self.siblings.is_some() {
            self.append(Text::literal(s));
        } else {
            self.text = Some(s.to_string());
        }
    }

    fn from_json(v: &Value) -> Result<Text, String> {
        let o = v.as_object().ok_or("not a JSON object")?;
        let mut t = Text::default();
        if let Some(c) = o.get("color").and_then(|c| c.as_str()) {
            t.color = Some(color_code(c).ok_or_else(|| format!("Given color ({c}) is not a valid selection"))?);
        }
        let flag = |k: &str| o.get(k).and_then(|b| b.as_bool());
        t.bold = flag("bold");
        t.italic = flag("italic");
        t.underlined = flag("underlined");
        t.obfuscated = flag("obfuscated");
        if let Some(c) = o.get("clickEvent").and_then(|c| c.as_object()) {
            if let (Some(a), Some(v)) = (c.get("action").and_then(|a| a.as_str()), c.get("value").and_then(|v| v.as_str())) {
                if matches!(a, "run_command" | "suggest_command") && !v.contains([CLICK_OPEN, CLICK_SEP, CLICK_CLOSE]) {
                    t.click = Some((a.to_string(), v.to_string()));
                }
            }
        }
        if let Some(text) = o.get("text") {
            match text {
                Value::Array(a) => {
                    for e in a {
                        match e {
                            Value::Object(_) => t.append(Text::from_json(e)?),
                            Value::Null | Value::Array(_) => {}
                            p => t.append_literal(&prim(p)),
                        }
                    }
                }
                Value::Object(_) => {}
                p => t.append_literal(&prim(p)),
            }
        } else if let Some(key) = o.get("translate").filter(|k| !k.is_object() && !k.is_array()).map(prim) {
            let using = o.get("using");
            let mut args: Option<Vec<Text>> = None;
            match using {
                Some(Value::Array(a)) => {
                    let mut v = Vec::new();
                    for e in a {
                        match e {
                            Value::Object(_) => v.push(Text::from_json(e)?),
                            Value::Null | Value::Array(_) => {}
                            p => v.push(Text::literal(&prim(p))),
                        }
                    }
                    args = Some(v);
                }
                Some(Value::Object(_)) | Some(Value::Null) | None => {}
                Some(p) => args = Some(vec![Text::literal(&prim(p))]),
            }
            t.translated = Some(key);
            t.siblings = args;
        }
        Ok(t)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(&self, lang: &Lang, formatting: bool, color: Option<char>, bold: bool, italic: bool, underlined: bool, obfuscated: bool) -> String {
        let out = self.build_plain(lang, formatting, color, bold, italic, underlined, obfuscated);
        match &self.click {
            Some((action, value)) if formatting => format!("{CLICK_OPEN}{action}{CLICK_SEP}{value}{CLICK_SEP}{out}{CLICK_CLOSE}"),
            _ => out,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_plain(&self, lang: &Lang, formatting: bool, color: Option<char>, bold: bool, italic: bool, underlined: bool, obfuscated: bool) -> String {
        let mut out = String::new();
        let c = self.color.or(color);
        let b = self.bold.unwrap_or(bold);
        let i = self.italic.unwrap_or(italic);
        let u = self.underlined.unwrap_or(underlined);
        let o = self.obfuscated.unwrap_or(obfuscated);
        let style = |out: &mut String| {
            if let Some(c) = c {
                out.push('\u{a7}');
                out.push(c);
            } else if b || i || u || o {
                out.push_str("\u{a7}r");
            }
            if b {
                out.push_str("\u{a7}l");
            }
            if i {
                out.push_str("\u{a7}o");
            }
            if u {
                out.push_str("\u{a7}n");
            }
            if o {
                out.push_str("\u{a7}k");
            }
        };
        if let Some(key) = &self.translated {
            if formatting {
                style(&mut out);
            }
            match &self.siblings {
                Some(sibs) => {
                    let args: Vec<String> = sibs.iter().map(|s| s.build(lang, formatting, c, b, i, u, o)).collect();
                    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                    out.push_str(&lang.translate_format(key, &refs));
                }
                None => out.push_str(&lang.translate(key)),
            }
        } else if let Some(t) = &self.text {
            if formatting {
                style(&mut out);
            }
            out.push_str(t);
        } else if let Some(sibs) = &self.siblings {
            for s in sibs {
                if formatting {
                    style(&mut out);
                }
                out.push_str(&s.build(lang, formatting, c, b, i, u, o));
            }
        }
        out
    }
}

fn prim(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `Text.deserialize(message).buildString(true)`.
pub fn build_chat_string(lang: &Lang, message: &str) -> String {
    let parsed = serde_json::from_str::<Value>(message).map_err(|e| e.to_string()).and_then(|v| Text::from_json(&v));
    match parsed {
        Ok(t) => t.build(lang, true, None, false, false, false, false),
        Err(_) => message.to_string(),
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;

    /// The JSON of the `/locate` line the server sends to a player who may `/tp` (see `mc-server` `Tx::Click`).
    const LOCATE: &str = r#"{"text":["The nearest village is at [10, ~, 20] (5 blocks away). ",{"color":"green","text":"[Teleport]","clickEvent":{"action":"run_command","value":"/tp @s 10 ~ 20"}}]}"#;

    #[test]
    fn a_click_event_wraps_its_text_in_markers_and_nothing_else_does() {
        let lang = Lang::load(b"");
        let s = build_chat_string(&lang, LOCATE);
        assert!(s.contains(&format!("{CLICK_OPEN}run_command{CLICK_SEP}/tp @s 10 ~ 20{CLICK_SEP}\u{a7}a[Teleport]{CLICK_CLOSE}")), "{s:?}");
        assert!(s.starts_with("The nearest village is at [10, ~, 20] (5 blocks away). "));
        // plain text and a colour without an event carry no marker
        let plain = build_chat_string(&lang, r#"{"color":"red","text":"hi"}"#);
        assert!(!plain.contains([CLICK_OPEN, CLICK_SEP, CLICK_CLOSE]), "{plain:?}");
        // an action the chat does not know, or a value that holds a marker, is dropped
        for bad in [
            r#"{"text":"x","clickEvent":{"action":"open_url","value":"http://a.bc"}}"#,
            "{\"text\":\"x\",\"clickEvent\":{\"action\":\"run_command\",\"value\":\"a\u{e001}b\"}}",
            r#"{"text":"x","clickEvent":{"action":"run_command"}}"#,
            r#"{"text":"x","clickEvent":5}"#,
        ] {
            let s = build_chat_string(&lang, bad);
            assert_eq!(s, "x", "{bad}");
        }
    }
}
