//! CMD-SUGGEST (`command_suggestions`, not vanilla): the suggestion popup of the chat line. While the line starts with `/` the popup lists the
//! candidates for the word before the cursor (the server's structured answer of `MCRS|Sugg`, or the plain list of packet 203 from a server
//! without the channel) and the usage of the rest of the command. Up / Down select, Tab inserts the selected one (Tab again cycles through the
//! rest), Escape closes the popup before it closes the screen.
//!
//! [`Popup`] is the state machine alone (no drawing, no network): the screen feeds it the line before the cursor every tick, sends the request
//! it returns (typing is debounced, an older request is dropped when a newer one was sent: only the newest answer counts) and applies the [`Edit`]
//! a Tab gives. [`draw`] paints it in the chat's dark translucent box style.

use mc_net::suggest_channel::{Answer, Item, Kind};

/// The ticks the line must stay unchanged before a request is sent (a tick is 50 ms).
pub const DEBOUNCE_TICKS: u32 = 1;
/// The rows the popup shows at once.
pub const MAX_ROWS: usize = 10;

/// A request to send: `seq` identifies the answer that belongs to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Req {
    pub seq: u32,
    pub line: String,
}

/// A change of the chat line: the characters `from..to` (char indices) become `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

struct Shown {
    /// The line the answer was asked for.
    line: String,
    start: usize,
    usage: String,
    items: Vec<Item>,
}

/// The inserted candidate that the next Tab replaces by the next one.
struct Cycle {
    start: usize,
    len: usize,
    idx: usize,
}

#[derive(Default)]
pub struct Popup {
    seq: u32,
    sent_line: String,
    in_flight: bool,
    shown: Option<Shown>,
    selected: usize,
    scroll: usize,
    dismissed: bool,
    cycle: Option<Cycle>,
    /// The line before the cursor as of the last look (`None`: the popup is not active).
    seen: Option<String>,
    quiet: u32,
    pending: bool,
    tab_pending: bool,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The answer of packet 203's plain list (a server without `MCRS|Sugg`): the candidates replace the word before the cursor.
pub fn plain_answer(seq: u32, line: &str, list: Vec<String>) -> Answer {
    let start = line.rfind(' ').map_or(0, |i| chars(&line[..i + 1]));
    Answer { seq, start, usage: String::new(), items: list.into_iter().filter(|s| !s.is_empty()).map(|t| Item::new(Kind::Other, &t)).collect() }
}

impl Popup {
    /// Nothing is active (the line is not a command, the option is off or the screen closes).
    pub fn reset(&mut self) {
        let seq = self.seq;
        *self = Popup::default();
        self.seq = seq;
    }

    /// A request is on its way and the plain (203) protocol has no sequence numbers: only one may be.
    pub fn waiting(&self) -> bool {
        self.in_flight
    }

    /// Notes the line before the cursor (`None`: no popup for this line).
    fn observe(&mut self, line: Option<&str>) {
        let Some(line) = line else {
            self.reset();
            return;
        };
        if self.seen.as_deref() != Some(line) {
            self.seen = Some(line.to_string());
            self.dismissed = false;
            self.cycle = None;
            self.pending = true;
            self.quiet = 0;
        }
    }

    /// Every tick with the line before the cursor (`None` when the popup does not apply). Returns the request to send, when the typing paused.
    /// `serial`: the answers carry no sequence number (packet 203), so the next request waits for the answer of the one on its way.
    pub fn tick(&mut self, line: Option<&str>, serial: bool) -> Option<Req> {
        self.observe(line);
        let line = self.seen.clone()?;
        if !self.pending {
            return None;
        }
        let ready = self.quiet >= DEBOUNCE_TICKS || self.tab_pending;
        self.quiet = self.quiet.saturating_add(1);
        if !ready || (serial && self.in_flight) {
            return None;
        }
        self.pending = false;
        self.seq = self.seq.wrapping_add(1);
        self.sent_line = line.clone();
        self.in_flight = true;
        Some(Req { seq: self.seq, line })
    }

    /// The answer to a request. An answer that is not for the newest request is dropped. A Tab that was waiting for it is applied.
    pub fn answer(&mut self, a: Answer) -> Option<Edit> {
        if a.seq != self.seq || self.seen.is_none() {
            return None;
        }
        self.in_flight = false;
        self.cycle = None;
        self.selected = 0;
        self.scroll = 0;
        self.shown = Some(Shown { line: self.sent_line.clone(), start: a.start, usage: a.usage, items: a.items });
        if self.tab_pending && self.seen.as_deref() == Some(self.sent_line.as_str()) {
            self.tab_pending = false;
            let line = self.sent_line.clone();
            return self.tab(Some(&line));
        }
        None
    }

    /// The plain (203) answer to the request on its way.
    pub fn plain(&mut self, list: Vec<String>) -> Option<Edit> {
        let a = plain_answer(self.seq, &self.sent_line, list);
        self.answer(a)
    }

    /// The popup is shown: it has candidates or a usage, and was not closed.
    pub fn visible(&self) -> bool {
        !self.dismissed && self.seen.is_some() && self.shown.as_ref().is_some_and(|s| !s.items.is_empty() || !s.usage.is_empty())
    }

    /// Escape: closes the popup (it opens again when the line changes). `false`: there was none, the screen takes the key.
    pub fn escape(&mut self) -> bool {
        if self.visible() {
            self.dismissed = true;
            true
        } else {
            false
        }
    }

    /// Up (`-1`) / Down (`1`): moves the selection (wrapping). `false`: no candidates, the key is the chat's (the sent history).
    pub fn nav(&mut self, delta: i32) -> bool {
        let n = self.shown.as_ref().map_or(0, |s| s.items.len());
        if !self.visible() || n == 0 {
            return false;
        }
        if self.cycle.take().is_some() {
            // the line holds an inserted candidate: ask again for what it is now
            self.pending = true;
            self.quiet = DEBOUNCE_TICKS;
        }
        self.selected = (self.selected as i32 + delta).rem_euclid(n as i32) as usize;
        self.keep_selected_in_view();
        true
    }

    fn keep_selected_in_view(&mut self) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + MAX_ROWS {
            self.scroll = self.selected + 1 - MAX_ROWS;
        }
    }

    /// Tab with the line before the cursor: the edit that inserts the selected candidate (the next one when the last Tab inserted one). With
    /// no fresh answer yet the request goes out at once and the Tab is applied when the answer comes.
    pub fn tab(&mut self, line: Option<&str>) -> Option<Edit> {
        self.observe(line);
        let line = self.seen.clone()?;
        self.dismissed = false;
        if let (Some(c), Some(s)) = (self.cycle.as_mut(), self.shown.as_ref()) {
            if s.items.is_empty() {
                return None;
            }
            c.idx = (c.idx + 1) % s.items.len();
            let text = s.items[c.idx].text.clone();
            let edit = Edit { from: c.start, to: c.start + c.len, text };
            self.selected = c.idx;
            self.keep_selected_in_view();
            return Some(edit);
        }
        let fresh = self.shown.as_ref().is_some_and(|s| s.line == line);
        if !fresh {
            self.tab_pending = true;
            self.pending = true;
            return None;
        }
        let s = self.shown.as_ref()?;
        let it = s.items.get(self.selected)?;
        let edit = Edit { from: s.start, to: chars(&line), text: it.text.clone() };
        self.cycle = Some(Cycle { start: s.start, len: chars(&it.text), idx: self.selected });
        Some(edit)
    }

    /// The screen applied an edit: the line before the cursor is now this (no new request: the popup stays for cycling).
    pub fn edited(&mut self, line: &str) {
        self.seen = Some(line.to_string());
        if let Some(c) = self.cycle.as_mut() {
            c.len = chars(line).saturating_sub(c.start);
        }
    }

    /// What to draw: the window of candidates, which row is selected, the text of the candidates' start (char index) and the hint line.
    pub fn view(&self) -> Option<View<'_>> {
        if !self.visible() {
            return None;
        }
        let s = self.shown.as_ref()?;
        let rows: Vec<&Item> = s.items.iter().skip(self.scroll).take(MAX_ROWS).collect();
        let hint = s.items.get(self.selected).map(|i| i.detail.as_str()).filter(|d| !d.is_empty()).unwrap_or(s.usage.as_str());
        Some(View { rows, selected: self.selected - self.scroll.min(self.selected), start: s.start, hint, more_above: self.scroll > 0, more_below: self.scroll + MAX_ROWS < s.items.len() })
    }

    /// A popup with this answer shown for `line` (the screen scenes).
    pub fn preset(&mut self, line: &str, a: Answer) {
        self.seen = Some(line.to_string());
        self.seq = a.seq;
        self.sent_line = line.to_string();
        self.shown = Some(Shown { line: line.to_string(), start: a.start, usage: a.usage, items: a.items });
    }
}

pub struct View<'a> {
    pub rows: Vec<&'a Item>,
    pub selected: usize,
    pub start: usize,
    pub hint: &'a str,
    pub more_above: bool,
    pub more_below: bool,
}

/// The popup above the chat line (`input_top`: the line's top edge): the dark translucent box of the chat bar, the selected candidate yellow,
/// the others grey, and the usage hint in a darker grey below them. The box starts under the word being completed (`before`: the line up to
/// it) and is moved left when it would leave the screen.
pub fn draw(ctx: &mut crate::Ctx, v: &View, before: &str, screen_w: i32, input_top: i32) {
    const ROW: i32 = 12;
    let mut width = ctx.font.width(v.hint);
    for r in &v.rows {
        width = width.max(ctx.font.width(&r.text));
    }
    let x = (4 + ctx.font.width(before) - 3).min(screen_w - width - 8).max(2);
    let lines = v.rows.len() as i32 + i32::from(!v.hint.is_empty());
    if lines == 0 {
        return;
    }
    let bottom = input_top - 1;
    let top = bottom - lines * ROW - 2;
    crate::gui::fill(&mut ctx.tess, x, top, x + width + 6, bottom, i32::MIN);
    let mut y = top + 3;
    for (i, r) in v.rows.iter().enumerate() {
        let color = if i == v.selected { 0xFFFF55 } else { 0xAAAAAA };
        crate::gui::draw_string(ctx, &r.text, x + 3, y, color);
        y += ROW;
    }
    if !v.hint.is_empty() {
        crate::gui::draw_string(ctx, v.hint, x + 3, y, 0x808080);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(t: &str) -> Item {
        Item::new(Kind::Option, t)
    }

    fn answer(seq: u32, start: usize, usage: &str, items: &[&str]) -> Answer {
        Answer { seq, start, usage: usage.to_string(), items: items.iter().map(|t| item(t)).collect() }
    }

    /// Types `line` and ticks until the request goes out.
    fn type_line(p: &mut Popup, line: &str) -> Req {
        let mut n = 0;
        loop {
            if let Some(r) = p.tick(Some(line), false) {
                return r;
            }
            n += 1;
            assert!(n < 10, "the request never went out");
        }
    }

    #[test]
    fn typing_is_debounced_and_a_pause_sends_one_request() {
        let mut p = Popup::default();
        assert_eq!(p.tick(Some("/g"), false), None, "the first tick of a new line waits");
        // the player types on: each change starts the wait again
        assert_eq!(p.tick(Some("/ga"), false), None);
        assert_eq!(p.tick(Some("/gam"), false), None);
        let r = p.tick(Some("/gam"), false).expect("the pause");
        assert_eq!(r.line, "/gam");
        // nothing more is sent for the same line
        assert_eq!(p.tick(Some("/gam"), false), None);
        assert_eq!(p.tick(Some("/gam"), false), None);
    }

    #[test]
    fn only_the_newest_answer_counts() {
        let mut p = Popup::default();
        let r1 = type_line(&mut p, "/g");
        let r2 = type_line(&mut p, "/ga");
        assert!(r2.seq > r1.seq);
        assert_eq!(p.answer(answer(r1.seq, 1, "", &["give"])), None);
        assert!(!p.visible(), "the old answer is dropped");
        p.answer(answer(r2.seq, 1, "", &["gamemode", "gamerule"]));
        assert!(p.visible());
        assert_eq!(p.view().unwrap().rows.len(), 2);
        // a copy of the old answer arriving late changes nothing
        p.answer(answer(r1.seq, 1, "", &["give"]));
        assert_eq!(p.view().unwrap().rows[0].text, "gamemode");
    }

    #[test]
    fn plain_protocol_keeps_one_request_in_flight() {
        let mut p = Popup::default();
        let mut sent = 0;
        for line in ["/g", "/g", "/g", "/ga", "/ga", "/ga", "/ga"] {
            if p.tick(Some(line), true).is_some() {
                sent += 1;
            }
        }
        assert_eq!(sent, 1, "the second waits for the answer of the first");
        assert!(p.waiting());
        let seq = p.seq;
        p.answer(plain_answer(seq, "/g", vec!["/give".into()]));
        assert!(!p.waiting());
        assert!(p.tick(Some("/ga"), true).is_some(), "the line changed meanwhile: asked again");
    }

    #[test]
    fn plain_answers_replace_the_word_before_the_cursor() {
        assert_eq!(plain_answer(1, "/ga", vec!["/gamemode".into(), "/gamerule".into()]).start, 0);
        assert_eq!(plain_answer(1, "/give Ste", vec!["Steve".into()]).start, 6);
        assert_eq!(plain_answer(1, "/give ", vec!["Steve".into(), String::new()]).items.len(), 1);
        assert_eq!(plain_answer(1, "/tp \u{e4}\u{e4}", vec![]).start, 4);
    }

    #[test]
    fn tab_inserts_the_selected_one_and_again_cycles() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/gamemode c");
        p.answer(answer(r.seq, 10, "<mode> [player]", &["creative", "cave", "chalk"]));
        // down selects the second, Tab inserts it in place of the typed word
        assert!(p.nav(1));
        let e = p.tab(Some("/gamemode c")).unwrap();
        assert_eq!(e, Edit { from: 10, to: 11, text: "cave".into() });
        p.edited("/gamemode cave");
        // the popup stays while cycling, no new request for the inserted text
        assert!(p.visible());
        assert_eq!(p.tick(Some("/gamemode cave"), false), None);
        assert_eq!(p.tick(Some("/gamemode cave"), false), None);
        let e = p.tab(Some("/gamemode cave")).unwrap();
        assert_eq!(e, Edit { from: 10, to: 14, text: "chalk".into() });
        p.edited("/gamemode chalk");
        let e = p.tab(Some("/gamemode chalk")).unwrap();
        assert_eq!(e, Edit { from: 10, to: 15, text: "creative".into() }, "wraps around");
        p.edited("/gamemode creative");
        assert_eq!(p.view().unwrap().selected, 0);
    }

    #[test]
    fn typing_after_a_tab_ends_the_cycle_and_asks_again() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["give", "gamemode"]));
        p.tab(Some("/g")).unwrap();
        p.edited("/give");
        // a space is typed: a new word, a new request, and Tab no longer cycles the old list
        assert_eq!(p.tick(Some("/give "), false), None);
        let r = p.tick(Some("/give "), false).expect("asks for the arguments");
        assert_eq!(r.line, "/give ");
        p.answer(answer(r.seq, 6, "<player> <item>", &["Steve"]));
        assert_eq!(p.tab(Some("/give ")).unwrap().text, "Steve");
    }

    #[test]
    fn a_tab_before_the_answer_waits_for_it() {
        let mut p = Popup::default();
        // the player typed and pressed Tab before the pause: the request goes out at once
        assert_eq!(p.tab(Some("/gam")), None);
        let r = p.tick(Some("/gam"), false).expect("no debounce for a Tab");
        let e = p.answer(answer(r.seq, 1, "", &["gamemode", "gamerule"])).expect("the Tab is applied with the answer");
        assert_eq!(e, Edit { from: 1, to: 4, text: "gamemode".into() });
        // when the line moved on meanwhile the answer is only shown
        let mut p = Popup::default();
        p.tab(Some("/gam"));
        let r = p.tick(Some("/gam"), false).unwrap();
        p.tick(Some("/gamer"), false);
        assert_eq!(p.answer(answer(r.seq, 1, "", &["gamemode"])), None, "an old answer");
    }

    #[test]
    fn up_down_wrap_and_scroll_the_window() {
        let mut p = Popup::default();
        let names: Vec<String> = (0..25).map(|i| format!("n{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let r = type_line(&mut p, "/give a ");
        p.answer(answer(r.seq, 8, "", &refs));
        assert_eq!(p.view().unwrap().rows.len(), MAX_ROWS);
        assert!(p.nav(-1), "Up at the top wraps to the last");
        let v = p.view().unwrap();
        assert_eq!(v.rows.last().unwrap().text, "n24");
        assert_eq!(v.selected, MAX_ROWS - 1);
        assert!(v.more_above && !v.more_below);
        for _ in 0..25 {
            p.nav(1);
        }
        assert_eq!(p.view().unwrap().rows[p.view().unwrap().selected].text, "n24");
        p.nav(1);
        let v = p.view().unwrap();
        assert_eq!((v.selected, v.rows[0].text.as_str()), (0, "n00"));
    }

    #[test]
    fn escape_closes_the_popup_first_and_the_next_typing_opens_it() {
        let mut p = Popup::default();
        assert!(!p.escape(), "no popup: Escape is the screen's");
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert!(p.visible());
        assert!(p.escape());
        assert!(!p.visible());
        assert!(!p.escape(), "the second Escape closes the screen");
        assert!(!p.nav(1), "Up / Down are the history's while it is closed");
        let r = type_line(&mut p, "/gi");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert!(p.visible());
    }

    #[test]
    fn the_hint_is_the_selected_candidates_detail_or_the_usage() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/ti");
        let mut a = answer(r.seq, 1, "", &["time", "tell"]);
        a.items[0].detail = "set <value> | add <ticks>".into();
        p.answer(a);
        assert_eq!(p.view().unwrap().hint, "set <value> | add <ticks>");
        p.nav(1);
        assert_eq!(p.view().unwrap().hint, "", "no detail, no usage");
        // a usage alone (nothing to complete) still shows
        let r = type_line(&mut p, "/give Steve ");
        p.answer(answer(r.seq, 12, "<item> [amount]", &[]));
        let v = p.view().unwrap();
        assert!(v.rows.is_empty());
        assert_eq!(v.hint, "<item> [amount]");
        assert!(!p.nav(1) && p.tab(Some("/give Steve ")).is_none());
        // nothing at all: no popup
        let r = type_line(&mut p, "/nope ");
        p.answer(answer(r.seq, 6, "", &[]));
        assert!(!p.visible());
    }

    #[test]
    fn leaving_the_command_line_resets_everything() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert_eq!(p.tick(None, false), None);
        assert!(!p.visible());
        assert!(p.view().is_none());
        // an answer that was on its way is dropped
        assert_eq!(p.answer(answer(r.seq, 1, "", &["give"])), None);
        assert!(!p.visible());
        // empty answers and Tab on an empty popup are harmless
        let r = type_line(&mut p, "/");
        p.answer(answer(r.seq, 1, "", &[]));
        assert_eq!(p.tab(Some("/")), None);
    }
}
