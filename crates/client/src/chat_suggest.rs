//! CMD-SUGGEST (`command_suggestions`, not vanilla): the suggestion popup of the chat line. While the line starts with `/` the popup lists the
//! candidates for the word before the cursor (the server's structured answer of `MCRS|Sugg`, or the plain list of packet 203 from a server
//! without the channel) and the usage of the rest of the command. Up / Down select, Tab inserts the selected one (Tab again cycles through the
//! rest), Escape closes the popup before it closes the screen. Like modern Minecraft's chat the line itself is coloured (each argument its own
//! colour, the invalid part red), the selected candidate shows greyed after the cursor, the mouse hovers / clicks / scrolls the list, and a
//! line that cannot be right says why above the input (the server's `Marks`; a server without them leaves the line plain).
//!
//! [`Popup`] is the state machine alone (no drawing, no network): the screen feeds it the line before the cursor every tick, sends the request
//! it returns (typing is debounced, an older request is dropped when a newer one was sent: only the newest answer counts) and applies the [`Edit`]
//! a Tab gives. [`draw`] paints it in the chat's dark translucent box style.

use mc_net::suggest_channel::{Answer, Item, Kind, Marks, WORD_ARGUMENT};

/// The ticks the line must stay unchanged before a request is sent (a tick is 50 ms). 0: the request of a changed line goes out in the same tick, so the
/// answer is on its way (prefetched) before the player presses Tab; an older request is dropped when a newer one was sent, so typing on costs nothing.
pub const DEBOUNCE_TICKS: u32 = 0;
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

impl Shown {
    /// What is wrong with the line (the server's words), or "".
    fn error(&self) -> &str {
        self.marks.as_ref().map_or("", |m| if m.bad.is_some() { m.error.as_str() } else { "" })
    }
}

struct Shown {
    /// The line the answer was asked for.
    line: String,
    start: usize,
    usage: String,
    items: Vec<Item>,
    marks: Option<Marks>,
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
    /// Up / Down recalled a sent line (modern vanilla's `setAllowSuggestions(false)`): no popup for this line until the player edits it or presses Tab,
    /// so Up / Down keep walking the history. Survives `reset`.
    history_hold: bool,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The answer of packet 203's plain list (a server without `MCRS|Sugg`): the candidates replace the word before the cursor.
pub fn plain_answer(seq: u32, line: &str, list: Vec<String>) -> Answer {
    let start = line.rfind(' ').map_or(0, |i| chars(&line[..i + 1]));
    Answer { seq, start, usage: String::new(), items: list.into_iter().filter(|s| !s.is_empty()).map(|t| Item::new(Kind::Other, &t)).collect(), marks: None }
}

impl Popup {
    /// Nothing is active (the line is not a command, the option is off or the screen closes).
    pub fn reset(&mut self) {
        let seq = self.seq;
        let hold = self.history_hold;
        *self = Popup::default();
        self.seq = seq;
        self.history_hold = hold;
    }

    /// Up / Down put a line from the sent history in the field: the popup is hidden for it and Up / Down stay the history's.
    pub fn history_recalled(&mut self) {
        self.reset();
        self.history_hold = true;
    }

    /// The line was edited or Tab was pressed: the popup applies again.
    pub fn allow(&mut self) {
        self.history_hold = false;
    }

    /// A recalled history line holds the popup back.
    pub fn held(&self) -> bool {
        self.history_hold
    }

    /// A request is on its way and the plain (203) protocol has no sequence numbers: only one may be.
    pub fn waiting(&self) -> bool {
        self.in_flight
    }

    /// Notes the line before the cursor (`None`: no popup for this line).
    fn observe(&mut self, line: Option<&str>) {
        let line = if self.history_hold { None } else { line };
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
        // (`quiet >= DEBOUNCE_TICKS`, written so that a debounce of 0 is not an always-true comparison)
        let ready = self.quiet.saturating_add(1) > DEBOUNCE_TICKS || self.tab_pending;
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
        // an answer that starts past the end of the line it answers cannot be applied (`to - from` underflowed in `Chat::apply_edit`)
        if a.start > chars(&self.sent_line) {
            self.in_flight = false;
            return None;
        }
        self.in_flight = false;
        if self.cycle.is_some() {
            // (the player is cycling through candidates a Tab put in the line from the list it has: a late answer must not end the cycle)
            return None;
        }
        self.cycle = None;
        self.selected = 0;
        self.scroll = 0;
        self.shown = Some(Shown { line: self.sent_line.clone(), start: a.start, usage: a.usage, items: a.items, marks: a.marks });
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
        !self.dismissed && self.seen.is_some() && self.shown.as_ref().is_some_and(|s| !s.items.is_empty() || !s.usage.is_empty() || !s.error().is_empty())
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
        self.history_hold = false;
        self.observe(line);
        let line = self.seen.clone()?;
        self.dismissed = false;
        if let (Some(c), Some(s)) = (self.cycle.as_ref(), self.shown.as_ref()) {
            if s.items.is_empty() {
                return None;
            }
            return self.cycle_to((c.idx + 1) % s.items.len());
        }
        let mut fresh = self.shown.as_ref().is_some_and(|s| s.line == line);
        if !fresh && self.narrow_to(&line) {
            // (instant Tab: the word was typed on after the answer came; the candidates that still match are completed from the list the server gave,
            // so the permissions stay the server's, and the answer for the longer line, if it comes, is not waited for)
            self.pending = false;
            fresh = true;
        }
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

    /// The shown answer was for a shorter line and the player typed on within the same word (no space): the candidates are cut down to the ones that
    /// still start with the typed word (case-blind, as the server filters) and the answer now counts for `line`. `false`: nothing to narrow (another
    /// word, a deleted character, no candidate left): the Tab asks the server.
    fn narrow_to(&mut self, line: &str) -> bool {
        let Some(s) = self.shown.as_mut() else { return false };
        let Some(extra) = line.strip_prefix(s.line.as_str()) else { return false };
        if extra.contains(' ') || s.start > chars(&s.line) {
            return false;
        }
        let typed: String = line.chars().skip(s.start).collect::<String>().to_lowercase();
        let kept: Vec<Item> = s.items.iter().filter(|i| i.text.to_lowercase().starts_with(&typed)).cloned().collect();
        if kept.is_empty() {
            return false;
        }
        s.items = kept;
        s.line = line.to_string();
        s.marks = None;
        self.selected = 0;
        self.scroll = 0;
        true
    }

    /// The edit that puts candidate `idx` in place of the one the last Tab inserted.
    fn cycle_to(&mut self, idx: usize) -> Option<Edit> {
        let (c, s) = (self.cycle.as_mut()?, self.shown.as_ref()?);
        let text = s.items.get(idx)?.text.clone();
        c.idx = idx;
        let edit = Edit { from: c.start, to: c.start + c.len, text };
        self.selected = idx;
        self.keep_selected_in_view();
        Some(edit)
    }

    /// A click on candidate `idx` (index into all of them) with the line before the cursor: inserts it, as a Tab on it would.
    pub fn click(&mut self, idx: usize, line: &str) -> Option<Edit> {
        if !self.visible() || idx >= self.shown.as_ref().map_or(0, |s| s.items.len()) {
            return None;
        }
        self.selected = idx;
        self.keep_selected_in_view();
        if self.cycle.is_some() {
            return self.cycle_to(idx);
        }
        self.tab(Some(line))
    }

    /// The mouse is over candidate `idx`: it becomes the selected one.
    pub fn hover(&mut self, idx: usize) {
        if self.visible() && idx < self.shown.as_ref().map_or(0, |s| s.items.len()) {
            self.selected = idx;
            if let Some(c) = self.cycle.as_mut() {
                c.idx = idx;
            }
        }
    }

    /// The wheel over the list: `delta` notches (positive: up) move the window of rows; the selection stays in it. `false`: nothing to scroll.
    pub fn scroll_by(&mut self, delta: i32) -> bool {
        let n = self.shown.as_ref().map_or(0, |s| s.items.len());
        if !self.visible() || n <= MAX_ROWS {
            return false;
        }
        let max = (n - MAX_ROWS) as i32;
        self.scroll = (self.scroll as i32 - delta).clamp(0, max) as usize;
        self.selected = self.selected.clamp(self.scroll, self.scroll + MAX_ROWS - 1);
        true
    }

    /// The part of the selected candidate the player has not typed yet (modern Minecraft shows it greyed after the cursor), for a cursor at the
    /// end of `line`. Nothing while the candidate was found by a `_word` inside its name, the answer is for another line or the popup is closed.
    pub fn ghost(&self, line: &str) -> Option<String> {
        let s = self.shown.as_ref()?;
        if !self.visible() || s.line != line || self.cycle.is_some() {
            return None;
        }
        let text = &s.items.get(self.selected)?.text;
        let typed: String = line.chars().skip(s.start).collect();
        let n = typed.chars().count();
        let head: String = text.chars().take(n).collect();
        if n == 0 && line.chars().count() != s.start || !head.eq_ignore_ascii_case(&typed) {
            return None;
        }
        let rest: String = text.chars().skip(n).collect();
        (!rest.is_empty()).then_some(rest)
    }

    /// The colour of each character of the line (`text`, the whole chat line): the arguments each in their own colour (modern Minecraft's
    /// aqua, yellow, green, light purple, gold), the invalid word and what follows it red, the rest `plain`. `None` without a server's marks.
    pub fn char_colors(&self, text: &str, plain: i32) -> Option<Vec<i32>> {
        const ARGUMENT: [i32; 5] = [0x55FFFF, 0xFFFF55, 0x55FF55, 0xFF55FF, 0xFFAA00];
        const RED: i32 = 0xFF5555;
        self.seen.as_ref()?;
        let m = self.shown.as_ref()?.marks.as_ref()?;
        let mut out = Vec::with_capacity(text.len());
        let (mut word, mut args) = (0usize, 0usize);
        let mut color = plain;
        let mut at_start = true;
        for c in text.chars() {
            if c == ' ' {
                word += 1;
                at_start = true;
                out.push(plain);
                continue;
            }
            if at_start {
                at_start = false;
                color = if m.bad.is_some_and(|b| word >= b) {
                    RED
                } else if word > 0 && m.words.get(word - 1) == Some(&WORD_ARGUMENT) {
                    args += 1;
                    ARGUMENT[(args - 1) % ARGUMENT.len()]
                } else {
                    plain
                };
            }
            out.push(color);
        }
        Some(out)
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
        Some(View { rows, selected: self.selected - self.scroll.min(self.selected), start: s.start, hint, error: s.error(), first: self.scroll, total: s.items.len() })
    }

    /// A popup with this answer shown for `line` (the screen scenes).
    pub fn preset(&mut self, line: &str, a: Answer) {
        self.seen = Some(line.to_string());
        self.seq = a.seq;
        self.sent_line = line.to_string();
        self.shown = Some(Shown { line: line.to_string(), start: a.start, usage: a.usage, items: a.items, marks: a.marks });
    }
}

pub struct View<'a> {
    pub rows: Vec<&'a Item>,
    pub selected: usize,
    pub start: usize,
    pub hint: &'a str,
    /// What is wrong with the line, or "" (shown instead of the usage when there are no candidates).
    pub error: &'a str,
    /// The index of the first row among all candidates, and how many there are (the list scrolls).
    pub first: usize,
    pub total: usize,
}

const ROW: i32 = 12;

/// The dark box of modern Minecraft's suggestions: nearly opaque.
const BOX: i32 = 0xD0000000u32 as i32;

/// The boxes of the popup: the candidates (x1, y1, x2, y2; each row `ROW` high, the text 2 px in) and the line of text above them or, with
/// no candidates, above the input (the error, else the usage, else the selected candidate's detail).
pub struct Layout {
    pub rows: Option<(i32, i32, i32, i32)>,
    pub note: Option<(i32, i32, i32, i32)>,
}

/// Where the boxes go (`input_top`: the chat line's top edge; `before`: the line up to the word being completed). The candidates start
/// under that word and move left when they would leave the screen.
pub fn layout(width_of: &dyn Fn(&str) -> i32, v: &View, before: &str, screen_w: i32, input_top: i32) -> Layout {
    let bottom = input_top - 2;
    let mut lay = Layout { rows: None, note: None };
    let note_text = if v.rows.is_empty() && !v.error.is_empty() { v.error } else { v.hint };
    let mut note_bottom = bottom;
    if !v.rows.is_empty() {
        let width = v.rows.iter().map(|r| width_of(&r.text)).max().unwrap_or(0) + 4;
        let x = (4 + width_of(before) - 2).min(screen_w - width - 1).max(1);
        let top = bottom - v.rows.len() as i32 * ROW;
        lay.rows = Some((x, top, x + width, bottom));
        note_bottom = top - 1;
    }
    if !note_text.is_empty() {
        let width = width_of(note_text) + 4;
        let x = if v.rows.is_empty() { 2 } else { (4 + width_of(before) - 2).min(screen_w - width - 1).max(1) };
        lay.note = Some((x, note_bottom - ROW, x + width.min(screen_w - x - 1), note_bottom));
    }
    lay
}

/// The candidate under the mouse (index among all of them), if the mouse is over the rows.
pub fn row_at(lay: &Layout, v: &View, mx: i32, my: i32) -> Option<usize> {
    let (x1, y1, x2, y2) = lay.rows?;
    (mx >= x1 && mx < x2 && my >= y1 && my < y2).then(|| v.first + ((my - y1) / ROW) as usize)
}

/// The popup above the chat line, in modern Minecraft's layout: the candidates in a dark box that starts at the word being completed (the
/// selected one yellow, the others grey; a dashed edge says the list goes on above or below), and above it, in a box of its own, the usage of
/// what follows (or, with no candidates, the red error text instead).
pub fn draw(ctx: &mut crate::Ctx, v: &View, before: &str, screen_w: i32, input_top: i32) {
    let lay = layout(&|t| ctx.font.width(t), v, before, screen_w, input_top);
    if let Some((x1, y1, x2, y2)) = lay.rows {
        crate::gui::fill(&mut ctx.tess, x1, y1, x2, y2, BOX);
        for (i, r) in v.rows.iter().enumerate() {
            let color = if i == v.selected { 0xFFFF55 } else { 0xAAAAAA };
            crate::gui::draw_string(ctx, &r.text, x1 + 2, y1 + i as i32 * ROW + 2, color);
        }
        let edge = |ctx: &mut crate::Ctx, y: i32| {
            let mut x = x1;
            while x < x2 {
                crate::gui::fill(&mut ctx.tess, x, y, (x + 1).min(x2), y + 1, -1);
                x += 2;
            }
        };
        if v.first > 0 {
            edge(ctx, y1);
        }
        if v.first + v.rows.len() < v.total {
            edge(ctx, y2 - 1);
        }
    }
    if let Some((x1, y1, x2, y2)) = lay.note {
        let (text, color) = if v.rows.is_empty() && !v.error.is_empty() { (v.error, 0xFF5555) } else { (v.hint, 0xAAAAAA) };
        crate::gui::fill(&mut ctx.tess, x1, y1, x2, y2, BOX);
        crate::gui::draw_string(ctx, text, x1 + 2, y1 + 2, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(t: &str) -> Item {
        Item::new(Kind::Option, t)
    }

    fn answer(seq: u32, start: usize, usage: &str, items: &[&str]) -> Answer {
        Answer { seq, start, usage: usage.to_string(), items: items.iter().map(|t| item(t)).collect(), marks: None }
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

    /// Crash audit 1115 #9: an answer whose `start` is past the end of the typed line is dropped (its Tab edit would underflow).
    #[test]
    fn an_answer_starting_past_the_line_is_dropped() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/g");
        assert_eq!(p.answer(answer(r.seq, 9, "", &["x"])), None);
        assert!(p.shown.is_none());
        // an answer inside the line still shows
        let r = type_line(&mut p, "/ga");
        p.answer(answer(r.seq, 1, "", &["gamemode"]));
        assert!(p.shown.is_some());
    }

    #[test]
    fn a_changed_line_is_requested_in_the_same_tick_and_only_once() {
        let mut p = Popup::default();
        assert_eq!(p.tick(Some("/g"), false).expect("prefetched at once").line, "/g");
        // the player types on: each change asks again, the newest answer counts
        assert_eq!(p.tick(Some("/ga"), false).unwrap().line, "/ga");
        let r = p.tick(Some("/gam"), false).unwrap();
        assert_eq!(r.line, "/gam");
        // nothing more is sent for the same line
        assert_eq!(p.tick(Some("/gam"), false), None);
        assert_eq!(p.tick(Some("/gam"), false), None);
    }

    /// Modern vanilla's `moveInHistory`: a recalled sent line hides the popup, so Up / Down keep walking the history (`nav` is false).
    #[test]
    fn recalled_history_lines_keep_up_and_down_for_the_history() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/ga");
        p.answer(answer(r.seq, 1, "", &["gamemode", "gamerule"]));
        assert!(p.nav(1), "while the popup is shown it takes Up / Down");
        for line in ["/give a b", "/gamemode 1", "/time set 0"] {
            p.history_recalled();
            assert_eq!(p.tick(Some(line), false), None, "no request for a recalled line");
            assert!(!p.visible());
            assert!(!p.nav(-1), "Up goes on to the history");
            assert!(!p.nav(1), "Down too");
        }
        // an answer that was on its way is dropped
        assert_eq!(p.answer(answer(p.seq, 1, "", &["x"])), None);
        assert!(!p.visible());
    }

    #[test]
    fn typing_after_a_recall_brings_the_popup_back_and_the_arrows_navigate_it() {
        let mut p = Popup::default();
        p.history_recalled();
        assert_eq!(p.tick(Some("/gamemode 1"), false), None);
        assert!(p.held());
        // the player types a character: the screen calls allow()
        p.allow();
        let r = p.tick(Some("/gamemode 12"), false).expect("asks again once edited");
        p.answer(answer(r.seq, 10, "", &["a", "b", "c"]));
        assert!(p.visible());
        assert!(p.nav(1));
        assert_eq!(p.view().unwrap().selected, 1);
        assert!(p.nav(-1));
        assert_eq!(p.view().unwrap().selected, 0);
    }

    #[test]
    fn tab_brings_the_popup_back_for_a_recalled_line() {
        let mut p = Popup::default();
        p.history_recalled();
        assert_eq!(p.tick(Some("/ga"), false), None);
        // Tab: no fresh answer yet, so the request goes out and the Tab waits for it
        assert_eq!(p.tab(Some("/ga")), None);
        assert!(!p.held());
        let r = p.tick(Some("/ga"), false).expect("the Tab's request");
        let edit = p.answer(answer(r.seq, 1, "", &["gamemode"])).expect("the waiting Tab is applied");
        assert_eq!(edit.text, "gamemode");
    }

    #[test]
    fn an_empty_line_never_has_the_popup_so_up_is_history() {
        let mut p = Popup::default();
        assert_eq!(p.tick(None, false), None);
        assert!(!p.nav(-1) && !p.nav(1));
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
    fn a_tab_after_typing_on_completes_at_once_from_the_answer_it_has() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/gam");
        p.answer(answer(r.seq, 1, "", &["gamemode", "gamerule", "give"]));
        // "e" and "r" are typed before the next request is even sent: Tab completes from the list, no round trip
        assert_eq!(p.tick(Some("/gamer"), false).unwrap().line, "/gamer", "the prefetch still goes out");
        let e = p.tab(Some("/gamer")).expect("instant");
        assert_eq!(e, Edit { from: 1, to: 6, text: "gamerule".into() });
        p.edited("/gamerule");
        // the late answer of the request for "/gamer" does not end the cycle (it is dropped while the player cycles)
        assert_eq!(p.answer(answer(2, 1, "", &["gamerule"])), None);
        assert!(p.visible() && p.view().unwrap().total == 1, "the narrowed list stays");
        // case does not matter, as on the server
        let mut p = Popup::default();
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["gamemode", "give"]));
        assert_eq!(p.tab(Some("/gAm")).unwrap().text, "gamemode");
        // another word, a shorter line or no match: the server is asked and the Tab waits for the answer
        let mut p = Popup::default();
        let r = type_line(&mut p, "/give ");
        p.answer(answer(r.seq, 6, "", &["Steve", "Alex"]));
        assert_eq!(p.tab(Some("/give Z")), None, "nothing matches");
        let mut p = Popup::default();
        let r = type_line(&mut p, "/gamemode c");
        p.answer(answer(r.seq, 10, "", &["creative"]));
        assert_eq!(p.tab(Some("/gamemode ")), None, "deleted a character");
        let mut p = Popup::default();
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert_eq!(p.tab(Some("/give ")), None, "a space starts the next word");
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

    fn marked(seq: u32, start: usize, items: &[&str], words: &[u8], bad: Option<usize>, error: &str) -> Answer {
        Answer { marks: Some(Marks { words: words.to_vec(), bad, error: error.to_string() }), ..answer(seq, start, "", items) }
    }

    #[test]
    fn the_line_is_coloured_by_argument_and_red_from_the_invalid_word() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/give Steve stone 64");
        p.answer(marked(r.seq, 18, &[], &[WORD_ARGUMENT; 3], None, ""));
        let c = p.char_colors("/give Steve stone 64", 7).unwrap();
        let at = |i: usize| c[i];
        assert_eq!((at(0), at(4)), (7, 7), "the command name is plain");
        assert_eq!(at(6), 0x55FFFF, "the first argument aqua");
        assert_eq!(at(12), 0xFFFF55, "the second yellow");
        assert_eq!(at(18), 0x55FF55, "the third green");
        assert_eq!(c.len(), "/give Steve stone 64".len());
        // keywords stay plain and do not use up a colour
        let r = type_line(&mut p, "/time set day");
        p.answer(marked(r.seq, 10, &[], &[sc_literal(), WORD_ARGUMENT], None, ""));
        let c = p.char_colors("/time set day", 7).unwrap();
        assert_eq!((c[6], c[10]), (7, 0x55FFFF));
        // the first invalid word and all after it are red
        let r = type_line(&mut p, "/give Steve stone abc 5");
        p.answer(marked(r.seq, 18, &[], &[WORD_ARGUMENT; 2], Some(3), "Expected integer"));
        let c = p.char_colors("/give Steve stone abc 5", 7).unwrap();
        assert_eq!((c[7], c[13]), (0x55FFFF, 0xFFFF55));
        assert_eq!((c[18], c[22]), (0xFF5555, 0xFF5555));
        // an unknown command is red from its name
        let r = type_line(&mut p, "/nope 1");
        p.answer(marked(r.seq, 6, &[], &[], Some(0), "Unknown command"));
        assert!(p.char_colors("/nope 1", 7).unwrap().iter().enumerate().all(|(i, c)| i == 5 || *c == 0xFF5555));
        // no marks (an old server, packet 203) or no command line: the field is plain
        let r = type_line(&mut p, "/g");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert_eq!(p.char_colors("/g", 7), None);
        p.tick(None, false);
        assert_eq!(p.char_colors("/g", 7), None);
    }

    fn sc_literal() -> u8 {
        mc_net::suggest_channel::WORD_LITERAL
    }

    #[test]
    fn a_line_that_cannot_be_right_shows_the_error_and_closes_with_escape() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/nope ");
        p.answer(marked(r.seq, 6, &[], &[], Some(0), "Unknown command"));
        assert!(p.visible(), "the error alone opens the popup");
        let v = p.view().unwrap();
        assert!(v.rows.is_empty());
        assert_eq!(v.error, "Unknown command");
        assert!(p.escape());
        // a valid line (bad = none) has no error even when the server sent some text
        let r = type_line(&mut p, "/gamemode ");
        p.answer(marked(r.seq, 10, &[], &[], None, "stale"));
        assert!(!p.visible());
    }

    #[test]
    fn the_selected_candidate_shows_greyed_after_the_cursor() {
        let mut p = Popup::default();
        let r = type_line(&mut p, "/gamemode cr");
        p.answer(answer(r.seq, 10, "", &["creative", "crafting"]));
        assert_eq!(p.ghost("/gamemode cr").as_deref(), Some("eative"));
        p.nav(1);
        assert_eq!(p.ghost("/gamemode cr").as_deref(), Some("afting"));
        // case of the typed text does not matter, a longer / different one or another line gives nothing
        assert_eq!(p.ghost("/gamemode CR").as_deref(), None, "the answer is for another line");
        assert_eq!(p.ghost("/gamemode crafting"), None);
        // nothing typed in the word yet: the first candidate shows whole
        let r = type_line(&mut p, "/gamemode ");
        p.answer(answer(r.seq, 10, "", &["survival", "creative"]));
        assert_eq!(p.ghost("/gamemode ").as_deref(), Some("survival"));
        // a word found inside the name (the server's `_word` match) is not a completion
        let r = type_line(&mut p, "/give a sword");
        p.answer(answer(r.seq, 8, "", &["diamond_sword"]));
        assert_eq!(p.ghost("/give a sword"), None);
        // closed popup, an inserted candidate: none
        let r = type_line(&mut p, "/gam");
        p.answer(answer(r.seq, 1, "", &["gamemode"]));
        let e = p.tab(Some("/gam")).unwrap();
        p.edited("/gamemode");
        assert_eq!((e.text.as_str(), p.ghost("/gamemode")), ("gamemode", None));
        let r = type_line(&mut p, "/gi");
        p.answer(answer(r.seq, 1, "", &["give"]));
        assert!(p.escape());
        assert_eq!(p.ghost("/gi"), None);
    }

    #[test]
    fn the_mouse_hovers_clicks_and_scrolls_the_list() {
        let mut p = Popup::default();
        let names: Vec<String> = (0..25).map(|i| format!("n{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let r = type_line(&mut p, "/give a ");
        p.answer(answer(r.seq, 8, "", &refs));
        // hovering selects; Tab then inserts that one
        p.hover(3);
        assert_eq!(p.view().unwrap().selected, 3);
        // the wheel moves the window (up = earlier rows) within its limits and keeps the selection in it
        assert!(p.scroll_by(-4));
        let v = p.view().unwrap();
        assert_eq!((v.first, v.rows[0].text.as_str(), v.selected), (4, "n04", 0));
        assert!(p.scroll_by(-100));
        assert_eq!(p.view().unwrap().first, 15);
        assert!(p.scroll_by(100));
        assert_eq!(p.view().unwrap().first, 0);
        // a click inserts the candidate under it; another click cycles the same place
        let e = p.click(12, "/give a ").unwrap();
        assert_eq!(e, Edit { from: 8, to: 8, text: "n12".into() });
        p.edited("/give a n12");
        let e = p.click(2, "/give a n12").unwrap();
        assert_eq!(e, Edit { from: 8, to: 11, text: "n02".into() });
        assert_eq!(p.click(99, "/give a n02"), None, "outside the list");
        // a list that fits does not scroll; a closed popup takes no mouse
        let mut q = Popup::default();
        let r = type_line(&mut q, "/g");
        q.answer(answer(r.seq, 1, "", &["give", "gamemode"]));
        assert!(!q.scroll_by(1));
        q.escape();
        q.hover(1);
        assert_eq!(q.click(1, "/g"), None);
    }

    #[test]
    fn the_boxes_stay_on_the_screen_and_the_mouse_finds_its_row() {
        let font = |t: &str| t.chars().count() as i32 * 6;
        let items: Vec<Item> = ["alpha", "beta"].iter().map(|t| item(t)).collect();
        let v = View { rows: items.iter().collect(), selected: 0, start: 3, hint: "<x>", error: "", first: 0, total: 2 };
        let lay = layout(&font, &v, "/ab ", 320, 226);
        let (x1, y1, x2, y2) = lay.rows.unwrap();
        assert_eq!((y2, y2 - y1), (224, 2 * ROW));
        assert!(x1 >= 1 && x2 <= 320);
        let (_, ny1, _, ny2) = lay.note.unwrap();
        assert!(ny2 < y1, "the usage sits above the candidates");
        assert_eq!(ny2 - ny1, ROW);
        assert_eq!(row_at(&lay, &v, x1 + 1, y1 + 1), Some(0));
        assert_eq!(row_at(&lay, &v, x1 + 1, y1 + ROW), Some(1));
        assert_eq!(row_at(&lay, &v, x1 + 1, y2), None);
        assert_eq!(row_at(&lay, &v, x1 - 1, y1), None);
        // near the right edge the box moves left
        let far = layout(&font, &v, &"w".repeat(80), 320, 226).rows.unwrap();
        assert!(far.2 <= 320);
        // the error alone, left aligned
        let e = View { rows: Vec::new(), selected: 0, start: 1, hint: "<x>", error: "Unknown command", first: 0, total: 0 };
        let lay = layout(&font, &e, "/", 320, 226);
        assert!(lay.rows.is_none());
        assert_eq!(lay.note.unwrap().0, 2);
    }
}
