//! `ChatGui` (the chat lines above the hotbar: 100 kept, 200 ticks visible, the last 20 fading) and `ChatScreen` (the input
//! line, the history of sent lines, Page Up / Down and the wheel scrolling, Tab completion), bug-for-bug.
//!
//! The links in the chat: `ChatGui.getUriAt` / `ChatMessageUri` find the word under the mouse, `ChatScreen.mouseClicked` asks for it
//! when `chatLinks` is on and opens `ConfirmChatLinkScreen` (or the browser at once when `chatLinksPrompt` is off).

use crate::font::TextRenderer;
use crate::gui;
use crate::options::GameOptions;
use crate::screen::{Action, Base, Screen};
use crate::widgets::TextField;
use crate::Ctx;
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;

/// `ChatMessage`: the tick it was added at, the text, and its id (0 for a plain line; a line added with an id replaces the older
/// line of that id).
#[derive(Clone)]
struct ChatLine {
    created: i32,
    text: String,
    id: i32,
    /// The clickable words of the message (`clickEvent`, the extension `/locate` Teleport button); empty for vanilla lines.
    clicks: Vec<ChatClick>,
}

/// A clickable word of a chat message: `label` (formatting removed) runs / suggests `value` (`action`: `run_command` or `suggest_command`).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatClick {
    pub label: String,
    pub action: String,
    pub value: String,
}

/// Takes the click markers of `net_client::text` out of a message: the text without them and the clickable words.
pub fn extract_clicks(message: &str) -> (String, Vec<ChatClick>) {
    use crate::net_client::text::{CLICK_CLOSE, CLICK_OPEN, CLICK_SEP};
    if !message.contains(CLICK_OPEN) {
        return (message.to_string(), Vec::new());
    }
    let mut out = String::new();
    let mut clicks = Vec::new();
    let mut rest = message;
    while let Some(i) = rest.find(CLICK_OPEN) {
        out.push_str(&rest[..i]);
        let after = &rest[i + CLICK_OPEN.len_utf8()..];
        let parsed = (|| {
            let (action, r) = after.split_once(CLICK_SEP)?;
            let (value, r) = r.split_once(CLICK_SEP)?;
            let (label, r) = r.split_once(CLICK_CLOSE)?;
            Some((action, value, label, r))
        })();
        match parsed {
            Some((action, value, label, r)) => {
                out.push_str(label);
                let word = strip_formatting(label);
                if !word.is_empty() && !word.contains(' ') {
                    clicks.push(ChatClick { label: word, action: action.to_string(), value: value.to_string() });
                }
                rest = r;
            }
            None => {
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, clicks)
}

/// `StringUtils.stripFormatting` / `Formatting.strip`: `(?i)§[0-9A-FK-OR]` removed.
pub fn strip_formatting(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\u{a7}' && i + 1 < chars.len() && matches!(chars[i + 1], '0'..='9' | 'a'..='f' | 'A'..='F' | 'k'..='o' | 'K'..='O' | 'r' | 'R') {
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `ChatGui`. The shared state of the chat: the game adds lines, the screen reads the history and scrolls.
#[derive(Default)]
pub struct ChatGui {
    recent: Vec<String>,
    messages: Vec<ChatLine>,
    trimmed: Vec<ChatLine>,
    scroll: i32,
    has_new_messages: bool,
    /// `GameGui.ticks`.
    pub ticks: i32,
    /// `isChatFocused()`: the chat screen is open.
    pub focused: bool,
    /// Lines the player sent (`player.sendChat`), for the game to deliver.
    pub outgoing: Vec<String>,
    /// Tab-completion requests (`CommandSuggestionsPacket`), for the game to send.
    pub completions: Vec<String>,
    /// The server's answer (`handleCommandSuggestions`), for the chat screen.
    pub suggestions: Option<Vec<String>>,
    /// CMD-SUGGEST: the popup's requests (the game sends them: `MCRS|Sugg`, or packet 203 when the server has no such channel), the server's
    /// structured answer, whether the server said Hello (the game sets it every tick), and a popup the scenes preset.
    pub suggest_requests: Vec<crate::chat_suggest::Req>,
    pub suggest_answer: Option<mc_net::suggest_channel::Answer>,
    pub suggest_server: bool,
    pub suggest_preview: Option<(String, mc_net::suggest_channel::Answer)>,
    /// The clickable words of the message being added (set by `add_message_with_id` around `add_split`).
    cur_clicks: Vec<ChatClick>,
}

impl ChatGui {
    /// `ChatGui.getUriAt(x, y)` with the raw window pixels of the mouse (`Mouse.getX()` / `getY()`, the origin at the bottom left) and the
    /// GUI scale factor: the word under it as `ChatMessageUri` reads it (`rawUri`), `None` when the chat is closed or no line is there.
    pub fn raw_uri_at(&self, font: &TextRenderer, o: &GameOptions, scale: i32, x: i32, y: i32) -> Option<String> {
        let (line, var10) = self.line_at(font, o, scale, x, y)?;
        Some(find_uri(font, &line.text, var10))
    }

    /// The clickable word (`clickEvent`) under the mouse, same coordinates as [`ChatGui::raw_uri_at`].
    pub fn click_at(&self, font: &TextRenderer, o: &GameOptions, scale: i32, x: i32, y: i32) -> Option<ChatClick> {
        let (line, var10) = self.line_at(font, o, scale, x, y)?;
        if line.clicks.is_empty() {
            return None;
        }
        let word = find_uri(font, &line.text, var10);
        line.clicks.iter().find(|c| c.label == word).cloned()
    }

    /// The split line under the mouse and the x in it (`ChatGui.getUriAt`'s arithmetic).
    fn line_at(&self, font: &TextRenderer, o: &GameOptions, scale: i32, x: i32, y: i32) -> Option<(&ChatLine, i32)> {
        if !self.focused {
            return None;
        }
        let chat_scale = o.chat_scale;
        // (`x / scale - 3`: int division, then the float `var6 / var5` floored)
        let var6 = x / scale - 3;
        let var7 = y / scale - 25;
        let var10 = (var6 as f32 / chat_scale).floor() as i32;
        let var11 = (var7 as f32 / chat_scale).floor() as i32;
        if var10 < 0 || var11 < 0 {
            return None;
        }
        let lines = (self.visible_lines(o)).min(self.trimmed.len() as i32);
        let fh = font.font_height;
        if var10 <= (Self::width(o) as f32 / chat_scale).floor() as i32 && var11 < fh * lines + lines {
            let index = var11 / (fh + 1) + self.scroll;
            // (`trimmedMessages.get(index)`: an index past the end is an exception in vanilla; here no link)
            let message = self.trimmed.get(index as usize)?;
            return Some((message, var10));
        }
        None
    }

    /// `ChatGui.getWidth(chatWidth)`.
    pub fn width_of(chat_width: f32) -> i32 {
        (chat_width * (320 - 40) as f32 + 40_f32).floor() as i32
    }

    /// `ChatGui.getHeight(chatHeight)`.
    pub fn height_of(chat_height: f32) -> i32 {
        (chat_height * (180 - 20) as f32 + 20_f32).floor() as i32
    }

    pub fn width(o: &GameOptions) -> i32 {
        Self::width_of(o.chat_width)
    }

    pub fn height(&self, o: &GameOptions) -> i32 {
        Self::height_of(if self.focused { o.chat_height_focused } else { o.chat_height_unfocused })
    }

    /// `getVisibleLineCount()`.
    pub fn visible_lines(&self, o: &GameOptions) -> i32 {
        self.height(o) / 9
    }

    /// `getRecentMessages()`.
    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// `addRecentMessage(message)`: not twice in a row.
    pub fn add_recent(&mut self, message: &str) {
        if self.recent.last().is_none_or(|l| l != message) {
            self.recent.push(message.to_string());
        }
    }

    pub fn reset_scroll(&mut self) {
        self.scroll = 0;
        self.has_new_messages = false;
    }

    /// `scroll(lines)`.
    pub fn scroll(&mut self, o: &GameOptions, lines: i32) {
        self.scroll += lines;
        let n = self.trimmed.len() as i32;
        let visible = self.visible_lines(o);
        if self.scroll > n - visible {
            self.scroll = n - visible;
        }
        if self.scroll <= 0 {
            self.scroll = 0;
            self.has_new_messages = false;
        }
    }

    /// `clear()`.
    pub fn clear(&mut self) {
        self.trimmed.clear();
        self.messages.clear();
        self.recent.clear();
    }

    /// `addMessage(message)`.
    pub fn add_message(&mut self, font: &TextRenderer, o: &GameOptions, message: &str) {
        self.add_message_with_id(font, o, message, 0);
    }

    /// `addMessage(message, index)`: logged as `[CHAT] ...`.
    pub fn add_message_with_id(&mut self, font: &TextRenderer, o: &GameOptions, message: &str, index: i32) {
        let (message, clicks) = extract_clicks(message);
        let message = message.as_str();
        self.cur_clicks = clicks;
        self.add_full(font, o, message, index, self.ticks, false);
        self.cur_clicks.clear();
        eprintln!("[CHAT] {}", strip_formatting(message));
    }

    fn add_full(&mut self, font: &TextRenderer, o: &GameOptions, message: &str, index: i32, created: i32, keep_old: bool) {
        self.add_split(&|t, w| font.split(t, w), o, message, index, created, keep_old);
    }

    fn add_split(&mut self, split: &dyn Fn(&str, i32) -> Vec<String>, o: &GameOptions, message: &str, index: i32, created: i32, keep_old: bool) {
        let focused = self.focused;
        let mut first = true;
        if index != 0 {
            self.remove_message(index);
        }
        let width = (Self::width(o) as f32 / o.chat_scale).floor() as i32;
        for line in split(message, width) {
            if focused && self.scroll > 0 {
                self.has_new_messages = true;
                self.scroll(o, 1);
            }
            let line = if first { line } else { format!(" {line}") };
            first = false;
            self.trimmed.insert(0, ChatLine { created, text: line, id: index, clicks: self.cur_clicks.clone() });
        }
        while self.trimmed.len() > 100 {
            self.trimmed.pop();
        }
        if !keep_old {
            self.messages.insert(0, ChatLine { created, text: message.trim_matches(|c: char| c <= ' ').to_string(), id: index, clicks: self.cur_clicks.clone() });
            while self.messages.len() > 100 {
                self.messages.pop();
            }
        }
    }

    /// `reset()`: the lines are split again (the chat width or scale changed).
    pub fn reset(&mut self, font: &TextRenderer, o: &GameOptions) {
        self.trimmed.clear();
        self.reset_scroll();
        for m in self.messages.clone().iter().rev() {
            self.cur_clicks = m.clicks.clone();
            self.add_full(font, o, &m.text, m.id, m.created, true);
            self.cur_clicks.clear();
        }
    }

    /// `removeMessage(id)`: the first line of that id from the split lines, else from the whole messages.
    fn remove_message(&mut self, id: i32) {
        if let Some(i) = self.trimmed.iter().position(|m| m.id == id) {
            self.trimmed.remove(i);
            return;
        }
        if let Some(i) = self.messages.iter().position(|m| m.id == id) {
            self.messages.remove(i);
        }
    }

    /// No line is shown.
    pub fn is_empty(&self) -> bool {
        self.trimmed.is_empty()
    }

    /// The lines as shown, newest first (the checks read them).
    pub fn lines(&self) -> Vec<String> {
        self.trimmed.iter().map(|m| m.text.clone()).collect()
    }

    /// `ChatGui.render(ticks)`, in the GUI's coordinates with the origin moved to `(0, height - 48)` by the caller.
    pub fn render(&self, ctx: &mut Ctx) {
        let o = &ctx.options;
        if o.chat_visibility == 2 {
            return;
        }
        let visible = self.visible_lines(o);
        let mut focused = false;
        let mut shown = 0;
        let total = self.trimmed.len() as i32;
        let opacity = o.chat_opacity * 0.9f32 + 0.1f32;
        // (HUD-FADE: the chat opacity slider of the HUD page scales the alpha; at 100 % this line changes nothing)
        let opacity = crate::hud_fade::chat_opacity(opacity, crate::gfx_options::hud().chat);
        if total == 0 {
            return;
        }
        if self.focused {
            focused = true;
        }
        let scale = o.chat_scale;
        let box_width = (Self::width(o) as f32 / scale).ceil() as i32;
        let colors = o.chat_colors;
        unsafe {
            gl::PushMatrix();
            gl::Translatef(2.0, 20.0, 0.0);
            gl::Scalef(scale, scale, 1.0);
        }
        let mut i = 0;
        while i + self.scroll < total && i < visible {
            let m = &self.trimmed[(i + self.scroll) as usize];
            let age = self.ticks - m.created;
            if let Some(alpha) = line_alpha(age, focused, opacity) {
                shown += 1;
                if alpha > 3 {
                    let y = -i * 9;
                    gui::fill(&mut ctx.tess, 0, y - 9, box_width + 4, y, (alpha / 2) << 24);
                    unsafe { gl::Enable(gl::BLEND) };
                    let text = if colors { m.text.clone() } else { strip_formatting(&m.text) };
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, 0, y - 8, 16777215i32.wrapping_add(alpha << 24));
                }
            }
            i += 1;
        }
        if focused {
            let fh = ctx.font.font_height;
            unsafe { gl::Translatef(-3.0, 0.0, 0.0) };
            let full = total * fh + total;
            let used = shown * fh + shown;
            let offset = self.scroll * used / total;
            let bar = used * used / full;
            if full != used {
                let a = if offset > 0 { 170 } else { 96 };
                let color = if self.has_new_messages { 13382451 } else { 3355562 };
                gui::fill(&mut ctx.tess, 0, -offset, 2, -offset - bar, color + (a << 24));
                gui::fill(&mut ctx.tess, 2, -offset, 1, -offset - bar, 13421772 + (a << 24));
            }
        }
        unsafe { gl::PopMatrix() };
    }
}

/// `ChatMessageUri.findUri()`: the word of `text` the mouse is on (`width` pixels from the left edge of the line), formatting codes removed:
/// from after the last space of the text trimmed to `width` to the next space.
fn find_uri(font: &TextRenderer, text: &str, width: i32) -> String {
    let trimmed: Vec<char> = font.trim(text, width, false).chars().collect();
    let chars: Vec<char> = text.chars().collect();
    let start = trimmed.iter().rposition(|&c| c == ' ').map_or(0, |i| i + 1);
    let end = chars.iter().skip(start).position(|&c| c == ' ').map_or(chars.len(), |i| i + start);
    strip_formatting(&chars[start.min(chars.len())..end.max(start.min(chars.len()))].iter().collect::<String>())
}

/// `ChatMessageUri.getUri()`: the link the word is, as the text `new URI(...)` makes of it (`http://` is added when the word has no scheme),
/// or `None` for a word that is not one (`URI_PATTERN` is `^(?:(https?)://)?([-\w_\.]{2,}\.[a-z]{2,4})(/\S*)?$`) or that `URI` refuses.
pub fn link_of(raw: &str) -> Option<String> {
    let (scheme, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        (true, r)
    } else {
        (false, raw)
    };
    // the host part: `[-\w_.]` up to the first `/` (or the end), ending in `.xx` .. `.xxxx` after at least two characters
    let host_end = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(host_end);
    if !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return None;
    }
    let dot = host.rfind('.')?;
    let tld = &host[dot + 1..];
    if dot < 2 || !(2..=4).contains(&tld.len()) || !tld.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    // `\S*`: no white space (`[ \t\n\x0B\f\r]`)
    if path.chars().any(|c| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')) {
        return None;
    }
    // `new URI(text)`: the characters of the path, query and fragment must be legal (an escape is `%` and two hex digits)
    let b: Vec<char> = path.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let ok = c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')' | ';' | '/' | '?' | ':' | '@' | '&' | '=' | '+' | '$' | ',' | '#')
            || (c as u32 > 127 && !c.is_control() && !c.is_whitespace());
        if c == '%' {
            if !(b.get(i + 1).is_some_and(|h| h.is_ascii_hexdigit()) && b.get(i + 2).is_some_and(|h| h.is_ascii_hexdigit())) {
                return None;
            }
            i += 3;
            continue;
        }
        if !ok {
            return None;
        }
        i += 1;
    }
    Some(if scheme { raw.to_string() } else { format!("http://{raw}") })
}

/// `Desktop.getDesktop().browse(uri)`: the system's browser opens the link (not in tests; a failure is only printed, as `printStackTrace`).
pub fn open_link(link: &str) {
    eprintln!("[client] opening {link}");
    #[cfg(test)]
    {
        OPENED.with(|o| o.borrow_mut().push(link.to_string()));
    }
    #[cfg(not(test))]
    {
        if std::env::var_os("MC_NO_OPEN").is_some() {
            return;
        }
        #[cfg(windows)]
        let result = std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(link).spawn();
        #[cfg(not(windows))]
        let result = std::process::Command::new("xdg-open").arg(link).spawn();
        if let Err(e) = result {
            eprintln!("[client] could not open the link: {e}");
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The links `open_link` was asked for in this test.
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The alpha of a line `age` ticks old (`ChatGui.render`): none once it is 200 ticks old (unless the chat is open), full for the
/// first 180 and fading (squared) over the last 20, then scaled by the chat opacity option.
pub fn line_alpha(age: i32, focused: bool, opacity: f32) -> Option<i32> {
    if age >= 200 && !focused {
        return None;
    }
    let mut f = age as f64 / 200.0;
    f = 1.0 - f;
    let mut g = f * 10.0;
    g = g.clamp(0.0, 1.0);
    f = g * g;
    let mut alpha = (255.0 * f) as i32;
    if focused {
        alpha = 255;
    }
    Some((alpha as f32 * opacity) as i32)
}

/// The sent-history part of a line sent from the bed chat (`bed_chat_history`): the line joins the history as the normal chat's Enter adds
/// it (`addRecentMessage`), and the history cursor moves to the new end, so Up brings the line back first (`go_through_history`).
pub fn remember_bed_line(chat: &mut ChatGui, history_size: &mut i32, text: &str) {
    chat.add_recent(text);
    *history_size = chat.recent().len() as i32;
}

/// `ChatScreen`.
pub struct ChatScreen {
    base: Base,
    chat: Rc<RefCell<ChatGui>>,
    last_chat_message: String,
    history_size: i32,
    reset: bool,
    completed: bool,
    current_message_id: usize,
    message_history: Vec<String>,
    initial: String,
    field: TextField,
    /// `uri`: the link the confirm screen is asked about.
    uri: Option<String>,
    /// CMD-SUGGEST (`command_suggestions`): the popup of the command line.
    popup: crate::chat_suggest::Popup,
    /// Where the mouse was at the last render (the list selects only when it moves, so the arrow keys still work over it).
    last_mouse: (i32, i32),
}

impl ChatScreen {
    pub fn new(ctx: &Ctx, initial: &str) -> Self {
        Self {
            base: Base::default(),
            chat: ctx.chat.clone(),
            last_chat_message: String::new(),
            history_size: -1,
            reset: false,
            completed: false,
            current_message_id: 0,
            message_history: Vec::new(),
            initial: initial.to_string(),
            field: TextField::new(0, 0, 0, 0),
            uri: None,
            popup: Default::default(),
            last_mouse: (i32::MIN, i32::MIN),
        }
    }

    /// CMD-SUGGEST: the candidate of the popup's list under the mouse.
    fn popup_row_at(&self, ctx: &Ctx, mx: i32, my: i32) -> Option<usize> {
        let v = self.popup.view()?;
        let text = self.field.text();
        let before: String = text.chars().take(v.start).collect();
        let lay = crate::chat_suggest::layout(&|t| ctx.font.width(t), &v, &before, self.base.width, self.base.height - 14);
        crate::chat_suggest::row_at(&lay, &v, mx, my)
    }

    /// CMD-SUGGEST: the line before the cursor while the popup applies (the option is on and the line is a command).
    fn popup_line(&self) -> Option<String> {
        if !crate::ext_options::command_suggestions() || self.popup.held() {
            return None;
        }
        let text = self.field.text();
        if !text.starts_with('/') {
            return None;
        }
        Some(text.chars().take(self.field.cursor()).collect())
    }

    /// CMD-SUGGEST: a Tab's edit of the line (the cursor is at the end of the characters it replaces).
    fn apply_edit(&mut self, ctx: &Ctx, e: crate::chat_suggest::Edit) {
        // (with a selection, erase_chars would delete the whole selection and the command with it)
        self.field.collapse_selection();
        self.field.erase_chars(&ctx.font, -((e.to - e.from) as i32));
        self.field.write(&ctx.font, &e.text);
        let text = self.field.text();
        let before: String = text.chars().take(self.field.cursor()).collect();
        self.popup.edited(&before);
    }

    /// CMD-SUGGEST, every tick: the request when the typing paused, and the answers that came.
    fn popup_tick(&mut self, ctx: &Ctx) {
        let line = self.popup_line();
        let serial = !self.chat.borrow().suggest_server;
        if let Some(req) = self.popup.tick(line.as_deref(), serial) {
            self.chat.borrow_mut().suggest_requests.push(req);
        }
        let answer = self.chat.borrow_mut().suggest_answer.take();
        if let Some(e) = answer.and_then(|a| self.popup.answer(a)) {
            self.apply_edit(ctx, e);
        }
        // (the plain list of a server without the channel: packet 203's answer to the request on its way)
        if self.popup.waiting() {
            let plain = self.chat.borrow_mut().suggestions.take();
            if let Some(e) = plain.and_then(|l| self.popup.plain(l)) {
                self.apply_edit(ctx, e);
            }
        }
    }

    /// `goThroughHistory(offset)`: Up and Down walk the sent lines.
    fn go_through_history(&mut self, ctx: &Ctx, offset: i32) {
        let chat = self.chat.clone();
        let chat = chat.borrow();
        let mut at = self.history_size + offset;
        let n = chat.recent().len() as i32;
        if at < 0 {
            at = 0;
        }
        if at > n {
            at = n;
        }
        if at != self.history_size {
            // modern vanilla's `moveInHistory`: the popup stays away from the recalled line (Up / Down keep walking the history)
            if at == n {
                // back at the half-typed line: it keeps its suggestions
                self.popup.allow();
                self.history_size = n;
                let last = self.last_chat_message.clone();
                self.field.set_text(&ctx.font, &last);
            } else {
                self.popup.history_recalled();
                if self.history_size == n {
                    self.last_chat_message = self.field.text();
                }
                let text = chat.recent()[at as usize].clone();
                self.field.set_text(&ctx.font, &text);
                self.history_size = at;
            }
        }
    }

    /// `reset()` (Tab): complete the word before the cursor from the server's list.
    fn tab(&mut self, ctx: &Ctx) {
        let cursor = self.field.cursor();
        if self.reset {
            let from = self.field.word_skip_position(-1, cursor, false);
            self.field.erase_chars(&ctx.font, from as i32 - cursor as i32);
            if self.current_message_id >= self.message_history.len() {
                self.current_message_id = 0;
            }
        } else {
            let from = self.field.word_skip_position(-1, cursor, false);
            self.message_history.clear();
            self.current_message_id = 0;
            let text = self.field.text();
            let chars: Vec<char> = text.chars().collect();
            let before: String = chars[..cursor].iter().collect();
            // goThroughHistory(text, cursor): the request
            if !before.is_empty() {
                self.chat.borrow_mut().completions.push(before);
                self.completed = true;
            }
            if self.message_history.is_empty() {
                return;
            }
            self.reset = true;
            self.field.erase_chars(&ctx.font, from as i32 - cursor as i32);
        }
        if self.message_history.len() > 1 {
            let joined = self.message_history.join(", ");
            self.chat.borrow_mut().add_message_with_id(&ctx.font, &ctx.options, &joined, 1);
        }
        let pick = self.message_history[self.current_message_id].clone();
        self.current_message_id += 1;
        self.field.write(&ctx.font, &pick);
    }

    /// `SleepingChatScreen.keyPressed` for Enter: `sendChat(trimmed)` when not empty, the field is cleared and the scroll reset; the
    /// screen stays open. Vanilla keeps the line out of the sent history (Up cannot bring it back); with `bed_chat_history` (not vanilla,
    /// default on) it joins the history as the normal chat's Enter does (`remember_bed_line`).
    pub fn send_line_and_clear(&mut self, ctx: &Ctx) {
        let text = self.field.text();
        let text = text.trim_matches(|c: char| c <= ' ');
        if !text.is_empty() {
            let mut chat = self.chat.borrow_mut();
            if crate::ext_options::bed_chat_history() {
                remember_bed_line(&mut chat, &mut self.history_size, text);
            }
            chat.outgoing.push(text.to_string());
        }
        self.field.set_text(&ctx.font, "");
        self.chat.borrow_mut().reset_scroll();
    }

    /// `setMessageHistory(messages)`: the server's answer to a Tab.
    fn set_message_history(&mut self, ctx: &Ctx, messages: Vec<String>) {
        if self.completed {
            self.message_history.clear();
            for m in messages {
                if !m.is_empty() {
                    self.message_history.push(m);
                }
            }
            if !self.message_history.is_empty() {
                self.reset = true;
                self.tab(ctx);
            }
        }
    }
}

impl Screen for ChatScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        {
            let mut chat = self.chat.borrow_mut();
            self.history_size = chat.recent().len() as i32;
            chat.focused = true;
        }
        self.field = TextField::new(4, height - 12, width - 4, 12);
        self.field.set_max_length(100);
        self.field.has_border = false;
        self.field.set_focused(true);
        let initial = self.initial.clone();
        self.field.set_text(&ctx.font, &initial);
        self.field.focus_unlocked = false;
        if let Some((line, answer)) = self.chat.borrow_mut().suggest_preview.take() {
            self.popup.preset(&line, answer);
        }
    }

    fn repeat_events(&self) -> bool {
        true
    }

    fn removed(&mut self) {
        self.popup.reset();
        let mut chat = self.chat.borrow_mut();
        chat.focused = false;
        chat.reset_scroll();
    }

    fn pauses_game(&self) -> bool {
        false
    }

    fn is_chat(&self) -> bool {
        true
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.field.tick();
        self.popup_tick(ctx);
        let answer = self.chat.borrow_mut().suggestions.take();
        if let Some(a) = answer {
            self.set_message_history(ctx, a);
        }
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        self.completed = false;
        if key == 15 {
            // (Tab brings the popup back for a recalled line)
            self.popup.allow();
        }
        // CMD-SUGGEST: on a command line (option on) Tab, Up / Down and Escape belong to the popup; plain chat keeps vanilla's
        if let Some(line) = self.popup_line() {
            match key {
                15 => {
                    self.reset = false;
                    if let Some(e) = self.popup.tab(Some(&line)) {
                        self.apply_edit(ctx, e);
                    }
                    return Action::None;
                }
                1 if self.popup.escape() => return Action::None,
                200 if self.popup.nav(-1) => return Action::None,
                208 if self.popup.nav(1) => return Action::None,
                _ => {}
            }
        }
        if key == 15 {
            self.tab(ctx);
        } else {
            self.reset = false;
        }
        if key == 1 {
            return Action::Close;
        } else if key == 28 || key == 156 {
            let text = self.field.text();
            let text = text.trim_matches(|c: char| c <= ' ').to_string();
            if !text.is_empty() {
                let mut chat = self.chat.borrow_mut();
                chat.add_recent(&text);
                // (isIllegalChatMessage is false)
                chat.outgoing.push(text);
            }
            return Action::Close;
        } else if key == 200 {
            self.go_through_history(ctx, -1);
        } else if key == 208 {
            self.go_through_history(ctx, 1);
        } else if key == 201 {
            let mut chat = self.chat.borrow_mut();
            let n = chat.visible_lines(&ctx.options) - 1;
            chat.scroll(&ctx.options, n);
        } else if key == 209 {
            let mut chat = self.chat.borrow_mut();
            let n = -chat.visible_lines(&ctx.options) + 1;
            chat.scroll(&ctx.options, n);
        } else {
            let before = self.field.text();
            self.field.key_pressed(ctx, chr, key);
            if self.popup.held() && self.field.text() != before {
                // typing re-allows the popup
                self.popup.allow();
            }
        }
        Action::None
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        // CMD-SUGGEST: a click on a candidate inserts it
        if button == 0 {
            if let (Some(idx), Some(line)) = (self.popup_row_at(ctx, mouse_x, mouse_y), self.popup_line()) {
                if let Some(e) = self.popup.click(idx, &line) {
                    self.apply_edit(ctx, e);
                }
                return Action::None;
            }
        }
        // `clickEvent` (the extension `/locate` Teleport button): a click on the word runs the command or puts it in the input line
        if button == 0 {
            let scale = crate::gui_scale_factor(ctx.display_width, ctx.display_height, ctx.options.gui_scale);
            let click = self.chat.borrow().click_at(&ctx.font, &ctx.options, scale, ctx.mouse_px.0, ctx.mouse_px.1);
            if let Some(c) = click {
                if c.action == "run_command" {
                    self.chat.borrow_mut().outgoing.push(c.value);
                    return Action::Close;
                }
                self.field.set_text(&ctx.font, &c.value);
                return Action::None;
            }
        }
        if button == 0 && ctx.options.chat_links {
            let scale = crate::gui_scale_factor(ctx.display_width, ctx.display_height, ctx.options.gui_scale);
            let raw = self.chat.borrow().raw_uri_at(&ctx.font, &ctx.options, scale, ctx.mouse_px.0, ctx.mouse_px.1);
            if let Some(raw) = raw {
                if let Some(link) = link_of(&raw) {
                    if ctx.options.chat_links_prompt {
                        self.uri = Some(link);
                        return Action::Open(Box::new(crate::screen::ConfirmChatLinkScreen::new(ctx, &raw, 0, false)));
                    }
                    open_link(&link);
                    return Action::None;
                }
            }
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    /// `confirmResult(result, id)`: the link is opened when the player said yes; the screen is opened again (and starts over).
    fn confirm_result(&mut self, _ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if id == 0 {
            if result {
                if let Some(link) = self.uri.as_deref() {
                    open_link(link);
                }
            }
            self.uri = None;
        }
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        // CMD-SUGGEST: the mouse over the list selects (when it moved), the wheel over it scrolls it
        let over_list = self.popup_row_at(ctx, mouse_x, mouse_y);
        if let Some(idx) = over_list {
            if (mouse_x, mouse_y) != self.last_mouse {
                self.popup.hover(idx);
            }
        }
        self.last_mouse = (mouse_x, mouse_y);
        // handleMouse: the wheel scrolls the chat (7 lines a notch, 1 with Shift)
        let wheel = std::mem::take(&mut ctx.wheel);
        for d in wheel {
            if d != 0 {
                let mut d = d.clamp(-1, 1);
                if over_list.is_some() && self.popup.scroll_by(d) {
                    continue;
                }
                if !ctx.shift {
                    d *= 7;
                }
                self.chat.borrow_mut().scroll(&ctx.options, d);
            }
        }
        let (w, h) = (self.base.width, self.base.height);
        gui::fill(&mut ctx.tess, 2, h - 14, w - 2, h - 2, i32::MIN);
        // CMD-SUGGEST: the arguments of the command in their colours, the invalid part red
        let text = self.field.text();
        self.field.char_colors = self.popup.char_colors(&text, self.field.editable_color);
        self.field.render(ctx);
        // the selected candidate greyed after the cursor (modern Minecraft's inline completion)
        if self.field.cursor() == text.chars().count() {
            if let Some(g) = self.popup.ghost(&text) {
                let x = 4 + ctx.font.width(&text);
                if x + ctx.font.width(&g) < w - 4 {
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &g, x, h - 12, 0x808080);
                }
            }
        }
        if let Some(v) = self.popup.view() {
            let before: String = text.chars().take(v.start).collect();
            crate::chat_suggest::draw(ctx, &v, &before, w, h - 14);
        }
    }
}

/// `Minecraft.tick`: the chat key and the command key open the chat only when `chatVisibility != 2` (Hidden).
pub fn key_opens(chat_visibility: i32) -> bool {
    chat_visibility != 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::split_text;

    /// PARITY-CLIENT 8: with the chat Hidden, T and / open nothing.
    #[test]
    fn hidden_chat_is_not_opened_by_its_keys() {
        assert!(key_opens(0) && key_opens(1));
        assert!(!key_opens(2));
    }

    fn w(c: char) -> i32 {
        if c == ' ' {
            4
        } else {
            6
        }
    }

    fn options() -> (tempfile::TempDir, GameOptions) {
        let dir = tempfile::tempdir().unwrap();
        let o = GameOptions::new(dir.path());
        (dir, o)
    }

    fn add(chat: &mut ChatGui, o: &GameOptions, text: &str, index: i32) {
        let created = chat.ticks;
        chat.add_split(&|t, width| split_text(t, width, w), o, text, index, created, false);
    }

    #[test]
    fn a_line_is_visible_for_200_ticks_and_fades_over_the_last_20() {
        assert_eq!(line_alpha(0, false, 1.0), Some(255));
        assert_eq!(line_alpha(179, false, 1.0), Some(255));
        // (age 180: (1 - 0.9) * 10 is 0.9999999999999998 in double arithmetic, squared and cut: 254, as in vanilla)
        assert_eq!(line_alpha(180, false, 1.0), Some(254));
        let a = line_alpha(190, false, 1.0).unwrap();
        assert!(a > 3 && a < 255, "{a}");
        assert_eq!(line_alpha(190, false, 1.0), Some(63));
        assert_eq!(line_alpha(199, false, 1.0), Some(0));
        assert_eq!(line_alpha(200, false, 1.0), None);
        assert_eq!(line_alpha(5000, false, 1.0), None);
        // an open chat shows everything, at full strength
        assert_eq!(line_alpha(5000, true, 1.0), Some(255));
        // the opacity option (0.9 * option + 0.1 in render) scales it
        assert_eq!(line_alpha(0, false, 0.5), Some(127));
    }

    #[test]
    fn the_click_markers_are_taken_out_and_every_split_line_keeps_the_clickable_word() {
        use crate::net_client::text::{CLICK_CLOSE, CLICK_OPEN, CLICK_SEP};
        let marked = format!("{} {CLICK_OPEN}run_command{CLICK_SEP}/tp @s 1 ~ 2{CLICK_SEP}\u{a7}a[Teleport]{CLICK_CLOSE}", vec!["word"; 40].join(" "));
        let (clean, clicks) = extract_clicks(&marked);
        assert!(!clean.contains([CLICK_OPEN, CLICK_SEP, CLICK_CLOSE]) && clean.ends_with("\u{a7}a[Teleport]"), "{clean:?}");
        assert_eq!(clicks, vec![ChatClick { label: "[Teleport]".into(), action: "run_command".into(), value: "/tp @s 1 ~ 2".into() }]);
        let (_d, o) = options();
        let mut c = ChatGui { cur_clicks: clicks, ..Default::default() };
        add(&mut c, &o, &clean, 0);
        c.cur_clicks.clear();
        assert!(c.trimmed.len() > 1 && c.trimmed.iter().all(|l| l.clicks.len() == 1), "the lines of one message share its clicks");
        assert_eq!(c.messages[0].clicks.len(), 1, "and the message keeps them for a re-split");
        // a line without markers is untouched; a broken marker loses only itself; a label with a space is not a word and is not clickable
        assert_eq!(extract_clicks("plain \u{a7}ctext"), ("plain \u{a7}ctext".to_string(), vec![]));
        let (t, c2) = extract_clicks(&format!("a{CLICK_OPEN}run_command{CLICK_SEP}oops"));
        assert!(!t.contains(CLICK_OPEN) && c2.is_empty(), "{t:?}");
        let (t, c3) = extract_clicks(&format!("{CLICK_OPEN}run_command{CLICK_SEP}/x{CLICK_SEP}two words{CLICK_CLOSE}"));
        assert_eq!((t.as_str(), c3.len()), ("two words", 0));
    }

    #[test]
    fn a_hundred_lines_are_kept_newest_first() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        for i in 0..130 {
            add(&mut c, &o, &format!("m{i}"), 0);
            c.ticks += 1;
        }
        let lines = c.lines();
        assert_eq!(lines.len(), 100);
        assert_eq!(lines[0], "m129");
        assert_eq!(lines[99], "m30");
    }

    #[test]
    fn a_long_line_is_wrapped_and_the_continuation_starts_with_a_space() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        // the chat is 320 wide: 6 per glyph and a space between the words
        let text = vec!["word"; 30].join(" ");
        add(&mut c, &o, &text, 0);
        let lines = c.lines();
        assert!(lines.len() > 1);
        // newest first: the last line (the first inserted) is at the end
        assert!(lines.last().unwrap().starts_with("word"));
        assert!(lines[..lines.len() - 1].iter().all(|l| l.starts_with(' ')), "{lines:?}");
    }

    #[test]
    fn a_line_with_an_id_replaces_the_older_one_of_that_id() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        add(&mut c, &o, "first", 1);
        add(&mut c, &o, "other", 0);
        add(&mut c, &o, "second", 1);
        assert_eq!(c.lines(), vec!["second", "other"]);
    }

    #[test]
    fn scrolling_stops_at_the_oldest_line_and_at_the_newest() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        for i in 0..40 {
            add(&mut c, &o, &format!("m{i}"), 0);
        }
        // unfocused: 10 lines visible
        assert_eq!(c.visible_lines(&o), 10);
        c.scroll(&o, 1000);
        assert_eq!(c.scroll, 30);
        c.scroll(&o, -1000);
        assert_eq!(c.scroll, 0);
    }

    /// `getVisibleLineCount()` = `getHeight() / 9`: the open chat screen (focused, 1.0 -> 180 px) shows 20 lines, the closed chat
    /// (0.44366196 -> 90 px) 10. The history is kept at 100 lines either way.
    #[test]
    fn the_open_chat_shows_twenty_lines_and_the_closed_one_ten() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        for i in 0..120 {
            add(&mut c, &o, &format!("m{i}"), 0);
        }
        assert_eq!(c.trimmed.len(), 100);
        assert_eq!(c.visible_lines(&o), 10);
        c.focused = true;
        assert_eq!(ChatGui::height_of(o.chat_height_focused), 180);
        assert_eq!(c.visible_lines(&o), 20);
        // scrolling the open chat stops with 20 lines still on the screen: 100 - 20 = 80 lines back
        c.scroll(&o, 1000);
        assert_eq!(c.scroll, 80);
        c.scroll(&o, -1000);
        assert_eq!(c.scroll, 0);
        // one line past the last full page is clamped too
        c.scroll(&o, 81);
        assert_eq!(c.scroll, 80);
        c.scroll(&o, -1000);
    }

    /// Page Up on the open chat moves `visible - 1` lines (`getVisibleLineCount() - 1`), Page Down back by the same.
    #[test]
    fn the_open_chat_pages_by_nineteen_lines() {
        let (_d, o) = options();
        let mut c = ChatGui { focused: true, ..Default::default() };
        for i in 0..100 {
            add(&mut c, &o, &format!("m{i}"), 0);
        }
        let page = c.visible_lines(&o) - 1;
        assert_eq!(page, 19);
        c.scroll(&o, page);
        assert_eq!(c.scroll, 19);
        c.scroll(&o, -page);
        assert_eq!(c.scroll, 0);
    }

    /// A line that arrives while the chat is open and scrolled back moves the view with it (`addMessage`'s `scroll(1)`).
    #[test]
    fn a_new_line_keeps_a_scrolled_open_chat_on_the_same_lines() {
        let (_d, o) = options();
        let mut c = ChatGui::default();
        for i in 0..50 {
            add(&mut c, &o, &format!("m{i}"), 0);
        }
        c.focused = true;
        c.scroll(&o, 5);
        assert_eq!(c.scroll, 5);
        add(&mut c, &o, "new", 0);
        assert_eq!(c.scroll, 6);
        assert!(c.has_new_messages);
    }

    #[test]
    fn the_sent_lines_are_remembered_once_in_a_row() {
        let mut c = ChatGui::default();
        c.add_recent("a");
        c.add_recent("a");
        c.add_recent("b");
        c.add_recent("a");
        assert_eq!(c.recent(), ["a", "b", "a"]);
    }

    /// A line sent from the bed chat is the first one Up brings back: it is the newest sent line, and the cursor sits past it (the
    /// `go_through_history` at `history_size - 1`). Sent twice in a row it is kept once.
    #[test]
    fn a_line_sent_from_bed_is_the_top_of_the_sent_history() {
        let mut c = ChatGui::default();
        c.add_recent("earlier");
        let mut history_size = c.recent().len() as i32;
        remember_bed_line(&mut c, &mut history_size, "in bed");
        assert_eq!(c.recent().last().map(String::as_str), Some("in bed"));
        assert_eq!(c.recent()[(history_size - 1) as usize], "in bed", "Up starts at the bed line");
        remember_bed_line(&mut c, &mut history_size, "in bed");
        assert_eq!(c.recent(), ["earlier", "in bed"]);
        assert_eq!(history_size, 2);
    }

    #[test]
    fn formatting_codes_are_stripped_as_vanilla_does() {
        assert_eq!(strip_formatting("\u{a7}ehello \u{a7}Rworld\u{a7}"), "hello world\u{a7}");
        assert_eq!(strip_formatting("\u{a7}zkept"), "\u{a7}zkept");
    }

    /// The words `ChatMessageUri.getUri()` accepts and refuses (the same answers as the original on the scene `gui_chatlinks`).
    #[test]
    fn a_link_is_a_word_of_the_uri_pattern_whose_uri_is_legal() {
        assert_eq!(link_of("www.example.com").as_deref(), Some("http://www.example.com"));
        assert_eq!(link_of("https://minecraft.net/store?source=demo").as_deref(), Some("https://minecraft.net/store?source=demo"));
        assert_eq!(link_of("www.a.com/p%20q#frag").as_deref(), Some("http://www.a.com/p%20q#frag"));
        // (a scheme needs a dotted host; the top level domain is two to four lower case letters)
        assert_eq!(link_of("http://127.0.0.1/"), None);
        assert_eq!(link_of("http://a.b"), None);
        assert_eq!(link_of("WWW.UPPER.COM"), None);
        assert_eq!(link_of("ftp://x.com"), None);
        assert_eq!(link_of("end.com."), None);
        assert_eq!(link_of("(www.paren.com)"), None);
        // (`new URI` refuses a bad escape and a bracket in the path)
        assert_eq!(link_of("www.a.com/path?q=%zz"), None);
        assert_eq!(link_of("www.test.com/a[b"), None);
        assert_eq!(link_of("a.b.example.org/x").as_deref(), Some("http://a.b.example.org/x"));
    }

    /// `ChatMessageUri.findUri()`: the start is after the last space of the text trimmed to the mouse, the end at the next space.
    #[test]
    fn the_word_under_the_mouse_is_found_from_the_text_trimmed_to_the_mouse() {
        let widths = |c: char| if c == ' ' { 4 } else { 6 };
        let trim = |text: &str, width: i32| {
            let mut total = 0;
            let mut out = String::new();
            for c in text.chars() {
                total += widths(c);
                if total > width {
                    break;
                }
                out.push(c);
            }
            out
        };
        let text = "see www.a.com now";
        let at = |w: i32| {
            let t: Vec<char> = trim(text, w).chars().collect();
            let chars: Vec<char> = text.chars().collect();
            let start = t.iter().rposition(|&c| c == ' ').map_or(0, |i| i + 1);
            let end = chars.iter().skip(start).position(|&c| c == ' ').map_or(chars.len(), |i| i + start);
            chars[start..end].iter().collect::<String>()
        };
        assert_eq!(at(3), "see");
        assert_eq!(at(30), "www.a.com");
        assert_eq!(at(200), "now");
    }

    #[test]
    fn the_size_options_give_vanilla_pixels() {
        assert_eq!(ChatGui::width_of(1.0), 320);
        assert_eq!(ChatGui::width_of(0.0), 40);
        assert_eq!(ChatGui::height_of(1.0), 180);
        assert_eq!(ChatGui::height_of(0.44366196), 90);
    }
}
